use crate::diagnostic_api::*;
use crate::{protocol, taskbar};
use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use windows_core::{
    AgileReference, Error, GUID, HRESULT, IUnknown, Interface, Ref, Result, implement,
};
use windows_sys::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};

const E_POINTER: HRESULT = HRESULT(0x8000_4003_u32 as i32);
const E_FAIL: HRESULT = HRESULT(0x8000_4005_u32 as i32);
const CLASS_E_NOAGGREGATION: HRESULT = HRESULT(0x8004_0110_u32 as i32);
const CLASS_E_CLASSNOTAVAILABLE: HRESULT = HRESULT(0x8004_0111_u32 as i32);
const VISUAL_ADD: VisualMutationType = 0;
const VISUAL_REMOVE: VisualMutationType = 1;

static READY: AtomicBool = AtomicBool::new(false);

pub fn ready() -> bool {
    READY.load(Ordering::Acquire)
}

#[implement(IClassFactory)]
struct Factory;

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(
        &self,
        outer: Ref<'_, IUnknown>,
        iid: *const GUID,
        output: *mut *mut c_void,
    ) -> Result<()> {
        if iid.is_null() || output.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe { *output = std::ptr::null_mut() };
        if outer.as_ref().is_some() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        let site: IObjectWithSite = Site {
            site: Mutex::new(None),
        }
        .into();
        unsafe { site.query(iid, output) }.ok()
    }

    fn LockServer(&self, _lock: windows_core::BOOL) -> HRESULT {
        HRESULT(0)
    }
}

#[implement(IObjectWithSite)]
struct Site {
    site: Mutex<Option<AgileReference<IUnknown>>>,
}

impl IObjectWithSite_Impl for Site_Impl {
    fn SetSite(&self, site: Ref<'_, IUnknown>) -> HRESULT {
        self.set_site(site)
            .map_or_else(|error| error.code(), |()| HRESULT(0))
    }

    fn GetSite(&self, iid: *const GUID, output: *mut *mut c_void) -> Result<()> {
        if iid.is_null() || output.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe { *output = std::ptr::null_mut() };
        let site = self.site.lock().map_err(|_| Error::from(E_FAIL))?;
        let site = site.as_ref().ok_or(E_FAIL)?.resolve()?;
        unsafe { site.query(iid, output) }.ok()
    }
}

impl Site_Impl {
    fn set_site(&self, site: Ref<'_, IUnknown>) -> Result<()> {
        let mut current = self.site.lock().map_err(|_| Error::from(E_FAIL))?;
        let Some(site) = site.as_ref() else {
            *current = None;
            READY.store(false, Ordering::Release);
            return Ok(());
        };
        if current.is_some() || !taskbar::is_taskbar_thread() {
            return Err(E_FAIL.into());
        }
        let reference = AgileReference::new(site)?;
        *current = Some(AgileReference::new(site)?);
        drop(current);

        // The diagnostics service dispatches tree callbacks on the thread owning each XAML root.
        // Advising from another thread leaves the thread delivering SetSite free to dispatch them.
        std::thread::Builder::new()
            .name("TrayHome XAML observer".into())
            .spawn(move || {
                let apartment = HRESULT(unsafe {
                    CoInitializeEx(std::ptr::null(), COINIT_MULTITHREADED as u32)
                });
                let outcome = apartment.ok().and_then(|()| {
                    let site = reference.resolve()?;
                    let service = site.cast::<IVisualTreeService>()?;
                    let watcher: IVisualTreeServiceCallback2 = Watcher { site: reference }.into();
                    let watcher = watcher.cast::<IVisualTreeServiceCallback>()?;
                    unsafe { service.AdviseVisualTreeChange(&watcher) }.ok()?;
                    READY.store(true, Ordering::Release);
                    Ok(())
                });
                if let Err(error) = outcome {
                    taskbar::trace_error("AdviseVisualTreeChange", &error);
                }
                if apartment.is_ok() {
                    unsafe { CoUninitialize() };
                }
            })
            .map_err(|_| Error::from(E_FAIL))?;
        Ok(())
    }
}

#[implement(IVisualTreeServiceCallback2)]
struct Watcher {
    site: AgileReference<IUnknown>,
}

impl IVisualTreeServiceCallback2_Impl for Watcher_Impl {
    fn OnElementStateChanged(
        &self,
        _element: InstanceHandle,
        _state: VisualElementState,
        _context: &windows_core::PCWSTR,
    ) -> HRESULT {
        HRESULT(0)
    }
}

impl IVisualTreeServiceCallback_Impl for Watcher_Impl {
    fn OnVisualTreeChange(
        &self,
        _relation: &ParentChildRelation,
        element: &VisualElement,
        mutation: VisualMutationType,
    ) -> HRESULT {
        let receive = || -> Result<()> {
            let on_taskbar = taskbar::is_taskbar_thread();
            if mutation == VISUAL_REMOVE {
                if on_taskbar {
                    taskbar::removed(element.Handle);
                }
                return Ok(());
            }
            if mutation != VISUAL_ADD {
                return Ok(());
            }
            // XamlOM transfers each BSTR in an Add event. Reading the actual BSTR also
            // preserves null pointers, unlike taking a pointer to an empty UTF-16 slice.
            use std::mem::ManuallyDrop;
            let class = unsafe { ManuallyDrop::into_inner(std::ptr::read(&element.Type)) };
            let _name = unsafe { ManuallyDrop::into_inner(std::ptr::read(&element.Name)) };
            let _file =
                unsafe { ManuallyDrop::into_inner(std::ptr::read(&element.SrcInfo.FileName)) };
            let _hash = unsafe { ManuallyDrop::into_inner(std::ptr::read(&element.SrcInfo.Hash)) };
            if on_taskbar {
                let class = String::from_utf16_lossy(&class);
                taskbar::native_view_added(&class, element.Handle);
                if taskbar::watches_class(&class) {
                    let site = self.site.resolve()?.cast::<IXamlDiagnostics>()?;
                    let object = unsafe { site.GetIInspectableFromHandle(element.Handle) }?;
                    taskbar::added(&class, element.Handle, object);
                }
            }
            Ok(())
        };
        receive().map_or_else(|error| error.code(), |()| HRESULT(0))
    }
}

#[unsafe(no_mangle)]
unsafe extern "system" fn DllGetClassObject(
    clsid: *const GUID,
    iid: *const GUID,
    output: *mut *mut c_void,
) -> HRESULT {
    if clsid.is_null() || iid.is_null() || output.is_null() {
        return E_POINTER;
    }
    unsafe { *output = std::ptr::null_mut() };
    if unsafe { *clsid } != GUID::from_u128(protocol::CLSID_ID) {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    let factory: IClassFactory = Factory.into();
    unsafe { factory.query(iid, output) }
}

#[unsafe(no_mangle)]
extern "system" fn DllCanUnloadNow() -> HRESULT {
    // XAML diagnostics owns the module for the lifetime of Explorer's XAML service.
    HRESULT(1)
}
