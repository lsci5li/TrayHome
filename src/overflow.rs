//! Connect the shell's lazily created overflow view using its native UI Automation action.
use crate::protocol;
use std::time::{Duration, Instant};
use windows_core::{GUID, HRESULT, Interface, Result};
use windows_sys::Win32::Foundation::{HWND, POINT as WinPoint};
use windows_sys::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GA_ROOT, GetAncestor, GetCursorPos, GetWindowThreadProcessId, IsWindowVisible,
    WindowFromPoint,
};
use windows_sys::core::w;

#[allow(
    non_snake_case,
    non_camel_case_types,
    non_upper_case_globals,
    dead_code
)]
#[allow(clippy::upper_case_acronyms)]
pub(crate) mod api {
    include!(concat!(env!("OUT_DIR"), "/uia.rs"));
}
use api::*;

const CLSID_UI_AUTOMATION: windows_sys::core::GUID =
    windows_sys::core::GUID::from_u128(0xff48dba4_60ef_4201_aa87_54103eef594e);
const INVOKE_PATTERN: i32 = 10000;

pub fn warm(endpoint: HWND, process: u32) {
    if !overflow_window(process).is_null() || pointing() {
        return;
    }
    let Ok(encoded) = crate::send(endpoint, protocol::WARM_OVERFLOW) else {
        return;
    };
    if encoded == 0 {
        return;
    }
    let encoded = encoded as u64;
    let (x, y) = (encoded as u32 as i32, (encoded >> 32) as u32 as i32);
    let surface = unsafe { WindowFromPoint(WinPoint { x, y }) };
    let Ok((tray, _, _)) = protocol::taskbar() else {
        return;
    };
    if unsafe { GetAncestor(surface, GA_ROOT) } != tray {
        return;
    }

    let apartment =
        HRESULT(unsafe { CoInitializeEx(std::ptr::null(), COINIT_MULTITHREADED as u32) });
    if apartment.is_err() {
        return;
    }
    if let Ok(action) = chevron_action(POINT { x, y }, process)
        && unsafe { action.Invoke() }.is_ok()
    {
        let deadline = Instant::now() + Duration::from_millis(500);
        let mut shown = overflow_window(process);
        while shown.is_null() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(30));
            shown = overflow_window(process);
        }
        if !shown.is_null() {
            std::thread::sleep(Duration::from_millis(160));
            let mut position = WinPoint::default();
            let on_popup = unsafe { GetCursorPos(&mut position) } != 0
                && unsafe { GetAncestor(WindowFromPoint(position), GA_ROOT) } == shown;
            if !on_popup && !pointing() && overflow_window(process) == shown {
                let _ = unsafe { action.Invoke() };
            }
        }
    }
    unsafe { CoUninitialize() };
}

pub fn automation() -> Result<IUIAutomation> {
    let iid: GUID = IUIAutomation::IID;
    let mut object = std::ptr::null_mut();
    unsafe {
        HRESULT(CoCreateInstance(
            &CLSID_UI_AUTOMATION,
            std::ptr::null_mut(),
            CLSCTX_INPROC_SERVER,
            (&iid as *const GUID).cast(),
            &mut object,
        ))
        .ok()?;
    }
    Ok(unsafe { IUIAutomation::from_raw(object) })
}

fn chevron_action(point: POINT, process: u32) -> Result<IUIAutomationInvokePattern> {
    let automation = automation()?;
    let walker = unsafe { automation.RawViewWalker()? };
    let mut element = unsafe { automation.ElementFromPoint(point)? };
    for _ in 0..5 {
        if unsafe { element.CurrentProcessId()? } as u32 != process {
            break;
        }
        let class = unsafe { element.CurrentClassName()? };
        if matches!(
            String::from_utf16_lossy(&class).as_str(),
            "SystemTray.NormalButton" | "SystemTray.ChevronIconView"
        ) && unsafe { element.CurrentAutomationId() }
            .is_ok_and(|id| String::from_utf16_lossy(&id) != "NotifyItemIcon")
        {
            return unsafe { element.GetCurrentPattern(INVOKE_PATTERN) }?.cast();
        }
        element = unsafe { walker.GetParentElement(&element)? };
    }
    Err(HRESULT(0x8007_0490_u32 as i32).into())
}

fn pointing() -> bool {
    unsafe { GetAsyncKeyState(VK_LBUTTON as i32) < 0 || GetAsyncKeyState(VK_RBUTTON as i32) < 0 }
}

fn overflow_window(process: u32) -> HWND {
    let window =
        unsafe { FindWindowW(w!("TopLevelWindowForOverflowXamlIsland"), std::ptr::null()) };
    let mut owner = 0;
    if !window.is_null() && unsafe { IsWindowVisible(window) } != 0 {
        unsafe { GetWindowThreadProcessId(window, &mut owner) };
    }
    if owner == process {
        window
    } else {
        std::ptr::null_mut()
    }
}
