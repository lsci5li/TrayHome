use crate::api::*;
use crate::diagnostic_api::IDesktopWindowXamlSourceNative;
use crate::identity::{IconIdentity, RegistryIcons};
use crate::protocol;
use crate::settings::{GroupId, GroupPosition, RestorePolicy, Settings, Store};
use crate::view::{DragBinding, GroupPopup, Strip};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::Write as _;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use windows_core::{Error, IInspectable, IUnknown, Interface, Result};
use windows_sys::Win32::Foundation::{HMODULE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
    GetModuleFileNameW, GetModuleHandleExW,
};
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, GetCurrentProcessId, GetCurrentThreadId,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_ESCAPE, VK_LBUTTON, VK_RBUTTON,
};
use windows_sys::Win32::UI::Input::Pointer::{
    GetPointerInfo, POINTER_FLAG_CANCELED, POINTER_FLAG_INCONTACT, POINTER_INFO,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GA_ROOT, GUI_POPUPMENUMODE, GUITHREADINFO, GWL_STYLE,
    GetAncestor, GetClassNameW, GetCursorPos, GetGUIThreadInfo, GetSystemMetrics,
    GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, HWND_MESSAGE, KillTimer,
    MB_ICONERROR, MB_OK, MessageBoxW, PostMessageW, RegisterClassW, SM_CXDRAG, SM_CYDRAG, SetTimer,
    WM_TIMER, WNDCLASSW, WS_POPUP, WindowFromPoint,
};
use windows_sys::core::w;

const FRAME: &str = "SystemTray.SystemTrayFrame";
const ISLAND: &str = "Windows.UI.Xaml.Hosting.DesktopWindowXamlSource";
const OVERFLOW: &str = "SystemTray.NotificationAreaOverflow";
const NATIVE_VIEW: &str = "SystemTray.NotifyIconView";
const MODEL: &str = "SystemTray.IconViewModel";
const DRAG_TIMER: usize = 1;
const POPUP_TIMER: usize = 2;
const LAYOUT_TIMER: usize = 3;
const ICON_TIMER: usize = 4;
const ICON_DELAYS: [u32; 5] = [250, 750, 2000, 4000, 8000];
const RETRY_DELAYS: [u32; 3] = [2000, 5000, 10000];
const REFRESH: WPARAM = 6;
const APPLY_ENABLE: WPARAM = 7;
const APPLY_PREFERENCES: WPARAM = 9;
const INVALID_LAYOUT: windows_core::HRESULT = windows_core::HRESULT(0x8007_0490_u32 as i32);

#[derive(Default)]
struct Discovery {
    frames: BTreeMap<u64, DependencyObject>,
    islands: BTreeMap<u64, DesktopWindowXamlSource>,
    overflow: Option<(u64, DependencyObject)>,
    icon_views: BTreeSet<u64>,
}

impl Discovery {
    fn primary_frame(&self) -> Option<(DependencyObject, HWND)> {
        let (taskbar, _, _) = protocol::taskbar().ok()?;
        // The two taskbars can share an Explorer thread. Match each XAML root to its Win32 host.
        let primary_islands: Vec<_> = self
            .islands
            .values()
            .filter_map(|island| {
                let native = island.cast::<IDesktopWindowXamlSourceNative>().ok()?;
                let window: HWND = unsafe { native.WindowHandle().ok()?.cast() };
                if window.is_null() || unsafe { GetAncestor(window, GA_ROOT) } != taskbar {
                    return None;
                }
                Some((island.Content().ok()?, window))
            })
            .collect();
        let missing_host = primary_islands.is_empty();
        for (content, window) in primary_islands {
            let Ok(root) = content.cast::<DependencyObject>() else {
                continue;
            };
            // Match through the visual ancestry too. Some hosts wrap Content in another XamlRoot.
            for frame in self.frames.values() {
                if !loaded(frame) {
                    continue;
                }
                if frame
                    .cast::<UIElement>()
                    .and_then(|ui| ui.XamlRoot()?.Content())
                    .is_ok_and(|c| c == content)
                    || descendant(frame, &root)
                {
                    return Some((frame.clone(), window));
                }
            }
            if let Some(frame) = find(&root, |node| {
                (runtime_name(node) == FRAME || element_name(node) == "SystemTrayFrameGrid")
                    && loaded(node)
            }) {
                return Some((frame, window));
            }
        }
        // Older diagnostics providers may expose the frame without the DesktopWindowXamlSource.
        // Only accept one unambiguous host on a single display.
        if missing_host
            && self.frames.len() == 1
            && unsafe {
                GetSystemMetrics(windows_sys::Win32::UI::WindowsAndMessaging::SM_CMONITORS)
            } == 1
        {
            let frame = self.frames.values().next()?;
            if loaded(frame) {
                use windows_sys::Win32::UI::WindowsAndMessaging::FindWindowExW;
                let class = w!("Windows.UI.Composition.DesktopWindowContentBridge");
                let bridge = unsafe {
                    FindWindowExW(taskbar, std::ptr::null_mut(), class, std::ptr::null())
                };
                if !bridge.is_null()
                    && unsafe { FindWindowExW(taskbar, bridge, class, std::ptr::null()) }.is_null()
                {
                    return Some((frame.clone(), bridge));
                }
            }
        }
        None
    }
}

thread_local! {
    static DISCOVERY: RefCell<Discovery> = RefCell::new(Discovery::default());
    static SESSION: RefCell<Option<Session>> = const { RefCell::new(None) };
    static RETRY_INDEX: Cell<usize> = const{Cell::new(0)};
    static UPDATE_POSTED: Cell<bool> = const { Cell::new(false) };
    static START_RESULT: Cell<isize> = const { Cell::new(0) };
}

pub fn is_taskbar_thread() -> bool {
    protocol::taskbar().is_ok_and(|(_, pid, tid)| unsafe {
        pid == GetCurrentProcessId() && tid == GetCurrentThreadId()
    })
}

pub fn watches_class(class: &str) -> bool {
    matches!(class, ISLAND | FRAME | OVERFLOW)
}

pub fn native_view_added(class: &str, handle: u64) {
    if class == NATIVE_VIEW {
        DISCOVERY.with(|state| {
            if let Ok(mut state) = state.try_borrow_mut() {
                state.icon_views.insert(handle);
            }
        });
        schedule_refresh();
    }
}

pub fn added(class: &str, handle: u64, object: IInspectable) {
    DISCOVERY.with(|state| {
        if let Ok(mut state) = state.try_borrow_mut() {
            match class {
                ISLAND => {
                    if let Ok(island) = object.cast::<DesktopWindowXamlSource>() {
                        state.islands.insert(handle, island);
                    }
                }
                FRAME => {
                    if let Ok(root) = object.cast::<DependencyObject>() {
                        state.frames.insert(handle, root);
                    }
                }
                OVERFLOW => {
                    if let Ok(root) = object.cast::<DependencyObject>() {
                        state.overflow = Some((handle, root));
                    }
                }
                _ => (),
            }
        }
    });
    if matches!(class, FRAME | ISLAND) {
        create_endpoint();
    }
    schedule_refresh();
}

pub fn removed(handle: u64) {
    let changed = DISCOVERY.with(|state| {
        if let Ok(mut state) = state.try_borrow_mut() {
            if state.frames.remove(&handle).is_some() || state.islands.remove(&handle).is_some() {
                return true;
            }
            if state.overflow.as_ref().is_some_and(|root| root.0 == handle) {
                state.overflow = None;
                return true;
            }
            return state.icon_views.remove(&handle);
        }
        false
    });
    if changed {
        schedule_refresh();
    }
}

pub fn schedule_refresh() {
    UPDATE_POSTED.with(|posted| {
        if posted.get() {
            return;
        }
        if let Some(window) = protocol::endpoint(unsafe { GetCurrentProcessId() }, unsafe {
            GetCurrentThreadId()
        }) {
            let queued = unsafe { PostMessageW(window, protocol::control_message(), REFRESH, 0) };
            posted.set(queued != 0);
        }
    });
}

fn create_endpoint() {
    let process = unsafe { GetCurrentProcessId() };
    if protocol::endpoint(process, unsafe { GetCurrentThreadId() }).is_some() {
        return;
    }
    let Some(module) = module() else { return };
    let class = WNDCLASSW {
        hInstance: module,
        lpszClassName: protocol::ENDPOINT_CLASS,
        lpfnWndProc: Some(window_proc),
        ..Default::default()
    };
    unsafe {
        RegisterClassW(&class);
        CreateWindowExW(
            0,
            protocol::ENDPOINT_CLASS,
            w!("TrayHome"),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            std::ptr::null_mut(),
            module,
            std::ptr::null(),
        );
    }
}

unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    command: WPARAM,
    param: LPARAM,
) -> LRESULT {
    if message == WM_TIMER && command == LAYOUT_TIMER {
        let _ = std::panic::catch_unwind(|| retry_layout(window));
        return 0;
    }
    if message == WM_TIMER && command == ICON_TIMER {
        let _ = std::panic::catch_unwind(|| {
            operate(|session| {
                unsafe { KillTimer(window, ICON_TIMER) };
                if session.icon_retry.armed {
                    session.icon_retry.armed = false;
                    session.icon_retry.step += 1;
                    session.refresh()?;
                }
                Ok(())
            });
        });
        return 0;
    }
    if message == WM_TIMER && command == DRAG_TIMER {
        let _ = std::panic::catch_unwind(drag_tick);
        return 0;
    }
    if message == WM_TIMER && command == POPUP_TIMER {
        let _ = std::panic::catch_unwind(popup_tick);
        return 0;
    }
    if message == protocol::control_message() {
        return std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match command {
            protocol::STATUS if !crate::diagnostics::ready() => protocol::BUSY,
            protocol::STATUS => START_RESULT.with(Cell::get),
            protocol::VERSION => protocol::PROTOCOL_VERSION,
            protocol::ENABLE => {
                cancel_retry(window);
                queue_enable(window)
            }
            protocol::RETRY_LAYOUT => {
                if START_RESULT.get() == 1 {
                    return 1;
                }
                if START_RESULT.get() == INVALID_LAYOUT.0 as isize {
                    stop_from_ui();
                    schedule_retry(window, 0);
                }
                0
            }
            APPLY_ENABLE => apply_enable(window),
            protocol::DISABLE => {
                cancel_retry(window);
                stop_from_ui();
                1
            }
            protocol::INSPECT => isize::from(inspect().is_ok()),
            protocol::OPEN_GROUP => {
                open_group(param as u32);
                1
            }
            protocol::WARM_OVERFLOW => query_overflow_position(),
            protocol::RELOAD => unsafe {
                PostMessageW(window, protocol::control_message(), APPLY_PREFERENCES, 0) as isize
            },
            APPLY_PREFERENCES => {
                operate(|session| session.apply_settings(session.store.read()?));
                1
            }
            REFRESH => {
                UPDATE_POSTED.with(|posted| posted.set(false));
                let status = START_RESULT.with(Cell::get);
                if status == 1 || status == INVALID_LAYOUT.0 as isize {
                    update_binding(window);
                }
                1
            }
            _ => 0,
        }))
        .unwrap_or(-1);
    }
    unsafe { DefWindowProcW(window, message, command, param) }
}

fn cancel_retry(window: HWND) {
    RETRY_INDEX.set(0);
    unsafe {
        KillTimer(window, LAYOUT_TIMER);
    }
}
fn schedule_retry(window: HWND, index: usize) {
    cancel_retry(window);
    if let Some(delay) = RETRY_DELAYS.get(index)
        && unsafe { SetTimer(window, LAYOUT_TIMER, *delay, None) } != 0
    {
        RETRY_INDEX.set(index + 1);
    }
}
fn retry_layout(window: HWND) {
    let next = RETRY_INDEX.get();
    cancel_retry(window);
    if next == 0 || START_RESULT.get() != 0 {
        return;
    }
    let result = if crate::diagnostics::ready() {
        update_binding(window)
    } else {
        protocol::BUSY
    };
    if result != 1 {
        stop_from_ui();
        if result == INVALID_LAYOUT.0 as isize || result == protocol::BUSY {
            schedule_retry(window, next);
        }
    }
}

fn queue_enable(window: HWND) -> isize {
    if !crate::diagnostics::ready() {
        return protocol::BUSY;
    }
    START_RESULT.with(|state| {
        if state.get() == protocol::BUSY {
            return 1;
        }
        state.set(protocol::BUSY);
        // Mutate the visual tree from its normal message queue after the initial diagnostics walk.
        if unsafe { PostMessageW(window, protocol::control_message(), APPLY_ENABLE, 0) } != 0 {
            1
        } else {
            let error = Error::from_thread().code().0 as isize;
            state.set(error);
            error
        }
    })
}

fn apply_enable(window: HWND) -> isize {
    let status = START_RESULT.with(Cell::get);
    if status != protocol::BUSY {
        return status;
    }
    update_binding(window)
}

thread_local! {
    static PHASE:Cell<&'static str>=const{Cell::new("未启动")};
    static LAST_FAILURE:Cell<Option<(&'static str,i32)>>=const{Cell::new(None)};
}
fn mark(phase: &'static str) {
    PHASE.set(phase);
}
fn update_binding(window: HWND) -> isize {
    START_RESULT.with(|state| {
        let result = match bind_primary_taskbar(window) {
            Ok(()) => {
                LAST_FAILURE.set(None);
                1
            }
            Err(error) => {
                let code = error.code().0 as isize;
                let key = (PHASE.get(), error.code().0);
                if LAST_FAILURE.replace(Some(key)) != Some(key) {
                    trace_error(&format!("连接主任务栏 [{}] 0x{:08X}", key.0, key.1), &error);
                }
                // Log the actual HRESULT. Layout-specific failures must not prevent the menu from starting.
                if matches!(
                    PHASE.get(),
                    "Grid 挂载分组条" | "检查 Grid 列定义与跨列" | "恢复旧 Grid"
                ) && code != INVALID_LAYOUT.0 as isize
                {
                    crate::grid::UNSUPPORTED.0 as isize
                } else {
                    code
                }
            }
        };
        state.set(result);
        result
    })
}

pub struct NativeIcon {
    pub object_id: usize,
    pub model: IInspectable,
    pub template: DataTemplate,
    container: Option<UIElement>,
    durable_id: Option<IconIdentity>,
    label: String,
}

struct Hidden {
    element: UIElement,
    original_value: Option<IInspectable>,
    original_binding: Option<Binding>,
}

impl Hidden {
    fn new(element: UIElement) -> Result<Self> {
        let property = UIElement::VisibilityProperty()?;
        let object: DependencyObject = element.cast()?;
        let original_value = object.ReadLocalValue(&property).ok();
        let original_binding = element
            .cast::<FrameworkElement>()
            .and_then(|framework| framework.GetBindingExpression(&property))
            .and_then(|expression| expression.ParentBinding())
            .ok();
        element.SetVisibility(Visibility::Collapsed)?;
        Ok(Self {
            element,
            original_value,
            original_binding,
        })
    }
}

impl Drop for Hidden {
    fn drop(&mut self) {
        let restore = || -> Result<()> {
            let property = UIElement::VisibilityProperty()?;
            let element = &self.element;
            if let Some(binding) = &self.original_binding {
                return element
                    .cast::<FrameworkElement>()?
                    .SetBinding(&property, binding);
            }
            let object: DependencyObject = element.cast()?;
            if let Some(value) = &self.original_value
                && *value != DependencyProperty::UnsetValue()?
            {
                return object.SetValue(&property, value);
            }
            object.ClearValue(&property)
        };
        if let Err(error) = restore() {
            trace_error("恢复原托盘图标", &error);
        }
    }
}

#[derive(Clone, Copy)]
enum DragSource {
    Icon {
        object: usize,
        origin: Option<GroupId>,
    },
    Group(GroupId),
}

struct Drag {
    source: DragSource,
    start: POINT,
    last: POINT,
    pointer_id: Option<u32>,
    crossed_threshold: bool,
    target: Option<GroupId>,
    hover_since: Instant,
}

impl Drag {
    fn sample(&mut self, point: POINT, held: bool, dx: i32, dy: i32) {
        self.last = point;
        // A timer can first see cursor movement after the click has ended.
        if held {
            self.crossed_threshold |=
                (point.x - self.start.x).abs() >= dx || (point.y - self.start.y).abs() >= dy;
        }
    }
}

#[derive(Default)]
struct IconRetry {
    pending: BTreeSet<usize>,
    step: usize,
    armed: bool,
}

impl IconRetry {
    // Tooltip changes need not produce another visual-tree notification.
    fn update(&mut self, pending: BTreeSet<usize>) -> Option<u32> {
        let added = !pending.is_subset(&self.pending);
        if added {
            self.step = 0;
        }
        self.pending = pending;
        if self.pending.is_empty() || (self.armed && !added) {
            return None;
        }
        ICON_DELAYS.get(self.step).copied()
    }
}

struct Session {
    window: HWND,
    island: HWND,
    frame: DependencyObject,
    adjacent: Panel,
    grid_mount: Option<crate::grid::Mount>,
    app_icons_area: Option<UIElement>,
    strip: Strip,
    _taskbar_press: DragBinding,
    overflow_press: Option<(u64, DragBinding)>,
    store: Store,
    settings: Settings,
    restore: RestorePolicy,
    icons: Vec<NativeIcon>,
    icon_retry: IconRetry,
    overflow_layout: Option<crate::overflow_layout::Layout>,
    hidden: BTreeMap<usize, Hidden>,
    session_placements: BTreeMap<usize, GroupId>,
    popup: Option<GroupPopup>,
    drag: Option<Drag>,
    suppressed_click: Option<(GroupId, Instant)>,
    popup_buttons: u8,
    menu_requested: bool,
    overflow_requested: bool,
}

fn bind_primary_taskbar(window: HWND) -> Result<()> {
    mark("匹配主屏 XAML 根与宿主");
    let primary = DISCOVERY.with(|state| state.borrow().primary_frame());
    SESSION.with(|state| {
        let mut slot = state.borrow_mut();
        let Some((frame, island)) = primary else {
            drop(slot.take());
            return Err(INVALID_LAYOUT.into());
        };
        if let Some(session) = slot.as_mut()
            && session.frame == frame
            && session.island == island
            && session.attached()
        {
            mark("刷新已有托盘");
            return session.refresh();
        }
        let restore = slot.as_ref().map(|session| session.restore.clone());
        drop(slot.take());
        mark("恢复旧 Grid");
        crate::grid::retry_cleanup()?;
        mark("定位图标插入点");
        let Insertion {
            panel: adjacent,
            index,
            grid,
        } = insertion_point(&frame)?;
        mark("读取配置");
        let store = Store::local()?;
        store.migrate(&module_path()?.with_file_name("trayhome.json"))?;
        let settings = store.read()?;
        let restore = restore.unwrap_or_else(|| RestorePolicy::new(settings.restore_on_start));
        mark("创建分组条");
        let strip = Strip::new(&settings)?;
        let taskbar_press = DragBinding::new(frame.cast()?)?;
        let children = adjacent.Children()?;
        let (grid_mount, app_icons_area) = if let Some(grid) = grid {
            mark("Grid 挂载分组条");
            let icons = children.GetAt(index)?;
            let mount = crate::grid::Mount::attach(&grid, index, &strip.panel, &strip.after_icons)?;
            (Some(mount), Some(icons))
        } else {
            mark("StackPanel 挂载分组条");
            (None, attach_stack(&children, index, &strip)?)
        };
        let mut session = Session {
            window,
            island,
            frame,
            adjacent,
            grid_mount,
            app_icons_area,
            strip,
            _taskbar_press: taskbar_press,
            overflow_press: None,
            store,
            settings,
            restore,
            icons: Vec::new(),
            icon_retry: IconRetry::default(),
            overflow_layout: None,
            hidden: BTreeMap::new(),
            session_placements: BTreeMap::new(),
            popup: None,
            drag: None,
            suppressed_click: None,
            popup_buttons: 0,
            menu_requested: false,
            overflow_requested: false,
        };
        mark("首次刷新托盘图标");
        session.refresh()?;
        *slot = Some(session);
        Ok(())
    })
}

fn operate(action: impl FnOnce(&mut Session) -> Result<()>) {
    SESSION.with(|state| {
        if let Ok(mut state) = state.try_borrow_mut()
            && let Some(session) = state.as_mut()
            && let Err(error) = action(session)
        {
            trace_error("更新 TrayHome", &error);
        }
    });
}

impl Session {
    fn attached(&self) -> bool {
        let Ok(children) = self.adjacent.Children() else {
            return false;
        };
        self.grid_mount
            .as_ref()
            .is_none_or(crate::grid::Mount::intact)
            && descendant(&self.adjacent, &self.frame)
            && [&self.strip.panel, &self.strip.after_icons]
                .iter()
                .all(|panel| {
                    let mut index = 0;
                    children.IndexOf(*panel, &mut index).unwrap_or(false)
                })
    }

    fn refresh(&mut self) -> Result<()> {
        let overflow = DISCOVERY.with(|state| state.borrow().overflow.clone());
        let overflow_handle = overflow.as_ref().map(|(handle, _)| *handle);
        if self.overflow_press.as_ref().map(|(handle, _)| *handle) != overflow_handle {
            self.overflow_press = overflow
                .as_ref()
                .map(|(handle, root)| Ok::<_, Error>((*handle, DragBinding::new(root.cast()?)?)))
                .transpose()?;
        }
        let previous: BTreeMap<_, _> = self
            .icons
            .iter()
            .map(|icon| {
                (
                    icon.object_id,
                    (icon.durable_id.clone(), icon.label.clone()),
                )
            })
            .collect();
        let mut icons = scan_icons(&self.frame);
        if let Some((_, root)) = overflow {
            icons.extend(scan_icons(&root));
        }
        let mut icon_ids = BTreeSet::new();
        icons.retain(|icon| icon_ids.insert(icon.object_id));
        let registry = RegistryIcons::read();
        for icon in &mut icons {
            let old = previous.get(&icon.object_id);
            icon.label = icon
                .container
                .as_ref()
                .and_then(icon_label)
                .filter(|s| !s.is_empty())
                .or_else(|| old.map(|o| o.1.clone()))
                .unwrap_or_default();
            let previous_id = old.and_then(|o| o.0.clone());
            icon.durable_id = match previous_id {
                Some(id) if id.stable.starts_with("label:") => registry
                    .identify(&icon.label)
                    .filter(|next| !next.stable.starts_with("label:"))
                    .or(Some(id)),
                Some(id) => Some(id),
                None => registry.identify(&icon.label),
            };
        }
        let mut counts = BTreeMap::new();
        for id in icons.iter().filter_map(|icon| icon.durable_id.as_ref()) {
            *counts.entry(id.stable.clone()).or_insert(0) += 1;
        }
        for icon in &mut icons {
            if icon
                .durable_id
                .as_ref()
                .is_some_and(|id| counts[&id.stable] != 1)
            {
                icon.durable_id = None;
            }
        }
        // Duplicate keys stay unassigned until the old tray icon disappears.
        let pending = icons
            .iter()
            .filter(|icon| {
                icon.durable_id
                    .as_ref()
                    .is_none_or(|id| id.stable.starts_with("label:"))
            })
            .map(|icon| icon.object_id)
            .collect();
        if let Some(delay) = self.icon_retry.update(pending) {
            self.icon_retry.armed = unsafe { SetTimer(self.window, ICON_TIMER, delay, None) } != 0;
        } else if self.icon_retry.pending.is_empty() && self.icon_retry.armed {
            unsafe { KillTimer(self.window, ICON_TIMER) };
            self.icon_retry.armed = false;
        }
        let live = counts
            .iter()
            .filter(|(_, count)| **count == 1)
            .map(|(key, _)| key.as_str())
            .collect();
        if self
            .settings
            .placements
            .keys()
            .chain(&self.settings.excluded)
            .any(|key| key.starts_with("label:"))
            && registry.migrate_labels(&mut self.settings.clone(), &live)
            && let Ok(next) = self.store.update(|settings| {
                registry.migrate_labels(settings, &live);
                Ok(())
            })
        {
            self.settings.placements = next.placements;
            self.settings.excluded = next.excluded;
        }
        self.session_placements
            .retain(|id, _| icon_ids.contains(id));
        self.icons = icons;
        self.render()
    }

    fn placement(&self, icon: &NativeIcon) -> Option<GroupId> {
        self.session_placements
            .get(&icon.object_id)
            .copied()
            .or_else(|| {
                icon.durable_id.as_ref().and_then(|identity| {
                    identity
                        .keys()
                        .filter(|key| self.restore.includes(key))
                        .find_map(|key| self.settings.placements.get(key).copied())
                })
            })
            .or_else(|| {
                let identity = icon.durable_id.as_ref()?;
                if self.settings.rules.is_empty()
                    || identity
                        .keys()
                        .any(|k| self.settings.placements.contains_key(k))
                {
                    return None;
                }
                self.settings.automatic(&identity.stable, &icon.label)
            })
    }

    fn render(&mut self) -> Result<()> {
        if self.popup.as_ref().is_some_and(|popup| !popup.is_open()) {
            self.close_group();
        }
        let targets: BTreeMap<_, _> = self
            .icons
            .iter()
            .filter_map(|icon| {
                let container = icon.container.as_ref()?;
                self.placement(icon)?;
                Some((container.as_raw() as usize, container.clone()))
            })
            .collect();
        let wrap = targets.values().find_map(|icon| {
            let parent =
                VisualTreeHelper::GetParent(&icon.cast::<DependencyObject>().ok()?).ok()?;
            (runtime_name(&parent) == "Windows.UI.Xaml.Controls.WrapGrid")
                .then(|| parent.cast::<Panel>().ok())
                .flatten()
        });
        self.hidden.retain(|id, _| targets.contains_key(id));
        for (id, element) in targets {
            if let std::collections::btree_map::Entry::Vacant(entry) = self.hidden.entry(id) {
                entry.insert(Hidden::new(element)?);
            }
        }
        if self.overflow_layout.as_ref().map(|layout| &layout.panel) != wrap.as_ref() {
            self.overflow_layout = wrap.map(crate::overflow_layout::Layout::new).transpose()?;
        }
        if let Some(layout) = &mut self.overflow_layout {
            layout.compact()?;
        }
        if let Some(mut popup) = self.popup.take() {
            let icons: Vec<_> = self
                .icons
                .iter()
                .filter(|icon| self.placement(icon) == Some(popup.id))
                .collect();
            let displayed = popup.populate(&icons);
            self.popup = Some(popup);
            displayed?;
        }
        self.render_buttons()
    }

    fn render_buttons(&mut self) -> Result<()> {
        let counts = self.settings.show_counts.then(|| {
            let mut counts = BTreeMap::new();
            for id in self.icons.iter().filter_map(|icon| self.placement(icon)) {
                *counts.entry(id).or_insert(0) += 1;
            }
            counts
        });
        let open = self.popup.as_ref().map(|popup| popup.id);
        let hover = self.drag.as_ref().and_then(|drag| drag.target);
        self.strip.show(open, hover, |id| {
            counts
                .as_ref()
                .map(|counts| counts.get(&id).copied().unwrap_or(0))
        })
    }

    fn apply_settings(&mut self, next: Settings) -> Result<()> {
        let presentation_changed = self.settings.groups != next.groups
            || self.settings.panel != next.panel
            || self.settings.theme != next.theme
            || self.settings.default_look != next.default_look
            || self.settings.icons != next.icons;
        self.restore.apply(next.restore_on_start);
        for (k, v) in &next.placements {
            if self.settings.placements.get(k) != Some(v) {
                self.restore.allow(k);
            }
        }
        if self.settings.shortcuts != next.shortcuts {
            unsafe {
                let w = windows_sys::Win32::UI::WindowsAndMessaging::FindWindowW(
                    w!("TrayHome.Resident.2"),
                    std::ptr::null(),
                );
                if !w.is_null() {
                    PostMessageW(w, protocol::REFRESH_KEYS, 0, 0);
                }
            }
        }
        self.settings = next;
        if presentation_changed {
            self.session_placements
                .retain(|_, id| self.settings.groups.iter().any(|group| group.id == *id));
            self.close_group();
            self.strip.set_groups(&self.settings)?;
        }
        self.render()
    }

    fn move_icon(&mut self, object: usize, group: Option<GroupId>) -> Result<()> {
        let Some(icon) = self.icons.iter().find(|icon| icon.object_id == object) else {
            return Ok(());
        };
        if self.placement(icon) == group {
            return Ok(());
        }
        if let Some(identity) = &icon.durable_id {
            let identity = identity.clone();
            let settings = self.store.update(|settings| {
                for old in identity.keys() {
                    settings.placements.remove(old);
                }
                settings.move_icon(identity.stable.clone(), group)
            })?;
            self.restore.allow(&identity.stable);
            self.session_placements.remove(&object);
            self.apply_settings(settings)
        } else {
            if let Some(group) = group {
                self.session_placements.insert(object, group);
            } else {
                self.session_placements.remove(&object);
            }
            self.render()
        }
    }

    fn close_group(&mut self) {
        if let Some(popup) = self.popup.take() {
            popup.close();
            unsafe { KillTimer(self.window, POPUP_TIMER) };
            self.menu_requested = false;
        }
    }

    fn group_at(&self, point: POINT) -> Option<GroupId> {
        self.strip
            .groups
            .iter()
            .find(|group| hit(&group.button, point, self.island))
            .map(|group| group.id)
    }

    fn move_group(&mut self, id: GroupId, target: Option<GroupId>, point: POINT) -> Result<()> {
        let change = if let Some(target) = target {
            if target == id {
                return Ok(());
            }
            self.store
                .update(|settings| settings.reorder_to(id, target))
        } else {
            let Some(area) = &self.app_icons_area else {
                return Ok(());
            };
            let (left, top, right, bottom) = screen_bounds(area, self.island)?;
            let (x, y) = (f64::from(point.x), f64::from(point.y));
            if x < left || x >= right || y < top || y >= bottom {
                return Ok(());
            }
            let position = if x < (left + right) / 2.0 {
                GroupPosition::BeforeIcons
            } else {
                GroupPosition::AfterIcons
            };
            self.store
                .update(|settings| settings.move_to_position(id, position))
        };
        match change {
            Ok(settings) => self.apply_settings(settings),
            Err(error) => {
                show_error(&format!("无法保存分组位置。{error}"));
                Ok(())
            }
        }
    }

    fn show_group(&mut self, id: GroupId, toggle: bool) -> Result<()> {
        if self
            .popup
            .as_ref()
            .is_some_and(|popup| popup.id == id && popup.is_open())
        {
            if toggle {
                self.close_group();
                self.render_buttons()?;
            }
            return Ok(());
        }
        self.close_group();
        let arrow = self
            .strip
            .groups
            .iter()
            .find(|entry| entry.id == id)
            .ok_or(INVALID_LAYOUT)?;
        let mut popup = GroupPopup::new(id, &self.settings)?;
        let icons: Vec<_> = self
            .icons
            .iter()
            .filter(|icon| self.placement(icon) == Some(id))
            .collect();
        popup.populate(&icons)?;
        popup.show(&arrow.button, &self.adjacent)?;
        self.popup = Some(popup);
        self.popup_buttons = buttons_down();
        unsafe { SetTimer(self.window, POPUP_TIMER, 25, None) };
        self.render_buttons()
    }
}

pub(crate) fn overflow_updated() {
    SESSION.with(|slot| {
        if let Ok(mut session) = slot.try_borrow_mut()
            && let Some(layout) = session.as_mut().and_then(|s| s.overflow_layout.as_mut())
        {
            let _ = layout.compact();
        }
    });
}

impl Drop for Session {
    fn drop(&mut self) {
        unsafe { KillTimer(self.window, ICON_TIMER) };
        unsafe { KillTimer(self.window, DRAG_TIMER) };
        self.close_group();
        self.hidden.clear();
        if self.grid_mount.take().is_some() {
            return;
        }
        if let Ok(children) = self.adjacent.Children() {
            remove_stack(&children, &self.strip);
        }
    }
}

fn query_overflow_position() -> isize {
    SESSION.with(|slot| {
        let Ok(mut slot) = slot.try_borrow_mut() else {
            return 0;
        };
        let Some(session) = slot.as_mut() else {
            return 0;
        };
        if session.overflow_requested
            || !session.settings.restore_on_start
            || session.popup.is_some()
            || DISCOVERY.with(|state| state.borrow().overflow.is_some())
            || session.settings.rules.is_empty()
                && !session.settings.placements.keys().any(|key| {
                    !session.icons.iter().any(|icon| {
                        icon.durable_id
                            .as_ref()
                            .is_some_and(|identity| identity.keys().any(|alias| alias == key))
                    })
                })
        {
            return 0;
        }
        let Some(chevron) = find(&session.frame, |element| {
            runtime_name(element) == "SystemTray.ChevronIconView"
        }) else {
            return 0;
        };
        let Ok((left, top, right, bottom)) = screen_bounds(&chevron, session.island) else {
            return 0;
        };
        if right <= left || bottom <= top {
            return 0;
        }
        let x = ((left + right) / 2.0).round() as i32 as u32;
        let y = ((top + bottom) / 2.0).round() as i32 as u32;
        session.overflow_requested = true;
        ((u64::from(y) << 32) | u64::from(x)) as isize
    })
}

pub fn open_group(id: GroupId) {
    operate(|session| {
        let dragged = session.drag.as_ref().is_some_and(|drag| {
            matches!(drag.source, DragSource::Group(source) if source == id)
                && drag.crossed_threshold
        });
        let just_dropped = session
            .suppressed_click
            .is_some_and(|(source, until)| source == id && Instant::now() < until);
        if dragged || just_dropped {
            return Ok(());
        }
        session.show_group(id, true)
    });
}

pub fn confirm_delete(show: bool) {
    operate(|session| {
        session
            .popup
            .as_ref()
            .map_or(Ok(()), |popup| popup.confirm(show))
    });
}

pub fn delete_group(id: GroupId) {
    operate(|session| {
        let saved = session.store.update(|settings| {
            settings.remove(id);
            Ok(())
        });
        match saved {
            Ok(settings) => session.apply_settings(settings),
            Err(error) => session.popup.as_ref().map_or(Err(error.into()), |popup| {
                popup.error("无法保存分类。请确认配置目录可写。")
            }),
        }
    });
}

pub fn stop_from_ui() {
    SESSION.with(|state| {
        if let Ok(mut state) = state.try_borrow_mut() {
            *state = None;
            if let Err(e) = crate::grid::retry_cleanup() {
                trace_error("停用时恢复 Grid", &e);
            }
            START_RESULT.with(|result| result.set(0));
        }
    });
}

fn launch_group_option(command: &str, id: GroupId) {
    let launch = || -> std::io::Result<()> {
        std::process::Command::new(module_path()?.with_file_name("TrayHome.exe"))
            .arg(command)
            .arg(id.to_string())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map(|_| ())
    };
    if let Err(error) = launch() {
        show_error(&error.to_string());
    }
}

pub fn open_settings(id: GroupId) {
    launch_group_option("--settings", id);
}

pub fn rename_group(id: GroupId) {
    launch_group_option("--rename-group", id);
}

fn show_error(message: &str) {
    let message = protocol::wide(message);
    let _ = std::thread::Builder::new()
        .name("TrayHome message".into())
        .spawn(move || unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                message.as_ptr(),
                w!("TrayHome"),
                MB_ICONERROR | MB_OK,
            );
        });
}

pub fn pointer_pressed(args: &PointerRoutedEventArgs) {
    let start = || -> Result<()> {
        let properties = args.GetCurrentPoint(None::<&UIElement>)?.Properties()?;
        let icon = args
            .cast::<RoutedEventArgs>()
            .and_then(|event| event.OriginalSource())
            .ok()
            .and_then(|source| icon_at_source(&source));
        let pointer = args.Pointer()?;
        let touch = (pointer.PointerDeviceType()? != PointerDeviceType::Mouse)
            .then(|| pointer.PointerId().ok())
            .flatten();
        let sample = touch.and_then(pointer_sample);
        let start = if let Some(sample) = sample {
            sample.ptPixelLocation
        } else {
            cursor()?
        };
        operate(|session| {
            let native =
                icon.and_then(|id| session.icons.iter().find(|entry| entry.object_id == id));
            let origin = native.and_then(|entry| session.placement(entry));
            if properties.IsRightButtonPressed()? {
                if origin.is_some() && session.popup.is_some() {
                    session.menu_requested = true;
                }
                return Ok(());
            }
            if properties.IsLeftButtonPressed()? || touch.is_some() {
                let source = if let Some(icon) = native {
                    DragSource::Icon {
                        object: icon.object_id,
                        origin,
                    }
                } else if let Some(group) = session.group_at(start) {
                    session.suppressed_click = None;
                    DragSource::Group(group)
                } else {
                    return Ok(());
                };
                session.drag = Some(Drag {
                    source,
                    start,
                    last: start,
                    pointer_id: touch,
                    crossed_threshold: false,
                    target: None,
                    hover_since: Instant::now(),
                });
                unsafe { SetTimer(session.window, DRAG_TIMER, 20, None) };
            }
            Ok(())
        });
        Ok(())
    };
    let _ = start();
}

fn drag_tick() {
    operate(|session| {
        let Some(drag) = session.drag.as_ref() else {
            return Ok(());
        };
        let (point, left, cancelled) = if let Some(id) = drag.pointer_id {
            pointer_sample(id).map_or((drag.last, false, false), |sample| {
                (
                    sample.ptPixelLocation,
                    sample.pointerFlags & POINTER_FLAG_INCONTACT != 0,
                    sample.pointerFlags & POINTER_FLAG_CANCELED != 0,
                )
            })
        } else {
            (cursor()?, key_down(VK_LBUTTON), false)
        };
        let target = session.group_at(point);
        let Some(drag) = session.drag.as_mut() else {
            return Ok(());
        };
        if cancelled || key_down(VK_ESCAPE) {
            if let DragSource::Group(id) = drag.source {
                session.suppressed_click = Some((id, Instant::now() + Duration::from_millis(350)));
            }
            session.drag = None;
            unsafe { KillTimer(session.window, DRAG_TIMER) };
            return session.render_buttons();
        }
        let (dx, dy) = unsafe { (GetSystemMetrics(SM_CXDRAG), GetSystemMetrics(SM_CYDRAG)) };
        drag.sample(point, left, dx, dy);
        if left {
            let target = drag.crossed_threshold.then_some(target).flatten();
            if drag.target != target {
                drag.target = target;
                drag.hover_since = Instant::now();
                session.render_buttons()?;
            } else if let Some(id) = target
                && matches!(drag.source, DragSource::Icon { .. })
                && drag.hover_since.elapsed() > Duration::from_millis(550)
                && session.popup.as_ref().is_none_or(|popup| popup.id != id)
            {
                session.show_group(id, false)?;
            }
            return Ok(());
        }
        let Some(drag) = session.drag.take() else {
            return Ok(());
        };
        unsafe { KillTimer(session.window, DRAG_TIMER) };
        session.render_buttons()?;
        if !drag.crossed_threshold {
            return Ok(());
        }
        let (icon, origin) = match drag.source {
            DragSource::Group(id) => {
                session.suppressed_click = Some((id, Instant::now() + Duration::from_millis(350)));
                return session.move_group(id, target, point);
            }
            DragSource::Icon { object, origin } => (object, origin),
        };
        let pane_target = session
            .popup
            .as_ref()
            .filter(|popup| popup_hit(popup, point, session.island))
            .map(|popup| popup.id);
        let destination = target.or(pane_target);
        if (destination.is_some() || origin.is_some())
            && let Err(error) = session.move_icon(icon, destination)
        {
            let message = format!("无法保存图标归属。{error}");
            if let Some(popup) = &session.popup {
                popup.error(&message)?;
            } else {
                show_error(&message);
            }
        }
        if destination.is_none() && origin.is_some() {
            session.close_group();
            session.render_buttons()?;
        }
        Ok(())
    });
}

fn pointer_sample(id: u32) -> Option<POINTER_INFO> {
    let mut sample = POINTER_INFO::default();
    (unsafe { GetPointerInfo(id, &mut sample) } != 0).then_some(sample)
}

fn key_down(key: u16) -> bool {
    (unsafe { GetAsyncKeyState(i32::from(key)) }) < 0
}

fn buttons_down() -> u8 {
    u8::from(key_down(VK_LBUTTON)) | (u8::from(key_down(VK_RBUTTON)) << 1)
}

fn popup_tick() {
    operate(|session| {
        let Some(popup) = session.popup.as_ref() else {
            return Ok(());
        };
        let current = buttons_down();
        let pressed = current & !session.popup_buttons;
        session.popup_buttons = current;
        if pressed == 0 || session.drag.is_some() {
            return Ok(());
        }
        let point = cursor()?;
        if popup_hit(popup, point, session.island)
            || hit(&session.strip.panel, point, session.island)
            || hit(&session.strip.after_icons, point, session.island)
        {
            return Ok(());
        }
        if session.menu_requested && native_menu_at(point) {
            return Ok(());
        }
        session.close_group();
        session.render_buttons()
    });
}

fn popup_hit(popup: &GroupPopup, point: POINT, island: HWND) -> bool {
    if hit(&popup.pane, point, island) {
        return true;
    }
    let window = unsafe { GetAncestor(WindowFromPoint(point), GA_ROOT) };
    let mut process = 0;
    unsafe { GetWindowThreadProcessId(window, &mut process) };
    process == unsafe { GetCurrentProcessId() }
        && window_class(window).starts_with("Xaml_WindowedPopupClass")
}

fn window_class(window: HWND) -> String {
    let mut name = [0_u16; 128];
    let length = unsafe { GetClassNameW(window, name.as_mut_ptr(), name.len() as i32) };
    String::from_utf16_lossy(&name[..length.max(0) as usize])
}

fn native_menu_at(point: POINT) -> bool {
    let window = unsafe { GetAncestor(WindowFromPoint(point), GA_ROOT) };
    let class = window_class(window);
    if class == "#32768" || class.contains("PopupMenu") || class.contains("MenuPopup") {
        return true;
    }
    let thread = unsafe { GetWindowThreadProcessId(window, std::ptr::null_mut()) };
    let mut info = GUITHREADINFO {
        cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    if thread != 0
        && unsafe { GetGUIThreadInfo(thread, &mut info) } != 0
        && info.flags & GUI_POPUPMENUMODE != 0
        && (window == info.hwndMenuOwner || class == "#32768")
    {
        return true;
    }
    (class.starts_with("WindowsForms10.Window.") || class.starts_with("HwndWrapper["))
        && (unsafe { GetWindowLongPtrW(window, GWL_STYLE) } as u32) & WS_POPUP != 0
}

fn cursor() -> Result<POINT> {
    let mut point = POINT::default();
    if unsafe { GetCursorPos(&mut point) } == 0 {
        return Err(Error::from_thread());
    }
    Ok(point)
}

fn screen_bounds(element: &impl Interface, island: HWND) -> Result<(f64, f64, f64, f64)> {
    let framework = element.cast::<FrameworkElement>()?;
    let ui = element.cast::<UIElement>()?;
    let root = ui.XamlRoot()?;
    let origin = ui
        .TransformToVisual(&root.Content()?)?
        .TransformPoint(Point { X: 0.0, Y: 0.0 })?;
    let mut window = RECT::default();
    if unsafe { GetWindowRect(island, &mut window) } == 0 {
        return Err(Error::from_thread());
    }
    let scale = root.RasterizationScale()?;
    let left = f64::from(window.left) + f64::from(origin.X) * scale;
    let top = f64::from(window.top) + f64::from(origin.Y) * scale;
    Ok((
        left,
        top,
        left + framework.ActualWidth()? * scale,
        top + framework.ActualHeight()? * scale,
    ))
}

fn hit(element: &impl Interface, point: POINT, island: HWND) -> bool {
    screen_bounds(element, island).is_ok_and(|(left, top, right, bottom)| {
        let (x, y) = (f64::from(point.x), f64::from(point.y));
        x >= left && x < right && y >= top && y < bottom
    })
}

fn loaded(node: &DependencyObject) -> bool {
    node.cast::<FrameworkElement>()
        .and_then(|f| f.IsLoaded())
        .unwrap_or(false)
}

fn descendant(node: &impl Interface, root: &DependencyObject) -> bool {
    let Ok(mut current) = node.cast::<DependencyObject>() else {
        return false;
    };
    for _ in 0..48 {
        if current == *root {
            return true;
        }
        let Ok(parent) = VisualTreeHelper::GetParent(&current) else {
            break;
        };
        current = parent;
    }
    false
}

#[derive(Debug, PartialEq, Eq)]
enum Anchor {
    Apps,
    Chevron,
    Other,
}

fn classify(class: &str, name: &str) -> Anchor {
    if class == "SystemTray.NotificationAreaIcons" || name == "NotificationAreaIcons" {
        Anchor::Apps
    } else if class == "SystemTray.ChevronIconView" || name == "NotifyIconStack" {
        Anchor::Chevron
    } else {
        Anchor::Other
    }
}

fn anchor(node: &DependencyObject) -> Anchor {
    classify(&runtime_name(node), &element_name(node))
}

fn attach_stack(
    children: &UIElementCollection,
    index: u32,
    strip: &Strip,
) -> Result<Option<UIElement>> {
    children.InsertAt(index, &strip.panel)?;
    let host = app_icons_host(children);
    let after = host
        .as_ref()
        .map_or(index + 1, |(position, _)| position + 1);
    if let Err(error) = children.InsertAt(after, &strip.after_icons) {
        remove_stack(children, strip);
        return Err(error);
    }
    Ok(host.map(|(_, element)| element))
}
fn remove_stack(children: &UIElementCollection, strip: &Strip) {
    for panel in [&strip.panel, &strip.after_icons] {
        let mut pos = 0;
        if let Ok(true) = children.IndexOf(panel, &mut pos) {
            let _ = children.RemoveAt(pos);
        }
    }
}
fn app_icons_host(children: &UIElementCollection) -> Option<(u32, UIElement)> {
    (0..children.Size().ok()?).find_map(|index| {
        let element = children.GetAt(index).ok()?;
        let node = element.cast::<DependencyObject>().ok()?;
        (find(&node, |n| anchor(n) == Anchor::Apps).is_some()).then_some((index, element))
    })
}

struct Insertion {
    panel: Panel,
    index: u32,
    grid: Option<Grid>,
}
fn insertion_point(frame: &DependencyObject) -> Result<Insertion> {
    if find(frame, |node| {
        anchor(node) == Anchor::Apps || runtime_name(node) == NATIVE_VIEW
    })
    .is_none()
    {
        return Err(INVALID_LAYOUT.into());
    }
    mark("匹配图标容器与父面板");
    // Enumerate direct children first. GetParent can be unavailable before the visual tree is attached.
    if let Some(host) = find(frame, |node| element_name(node) == "SystemTrayFrameGrid")
        && let Ok(panel) = host.cast::<Panel>()
    {
        let grid = host.cast::<Grid>().ok();
        let horizontal = host
            .cast::<StackPanel>()
            .and_then(|s| s.Orientation())
            .is_ok_and(|o| o == Orientation::Horizontal);
        if grid.is_some() || horizontal {
            let children = panel.Children()?;
            let mut target = None;
            for i in 0..children.Size()? {
                let node = children.GetAt(i)?.cast::<DependencyObject>()?;
                if anchor(&node) == Anchor::Apps && target.replace(i).is_some() {
                    return Err(Error::new(INVALID_LAYOUT, "多个应用图标区域"));
                }
            }
            if let Some(index) = target {
                if let Some(g) = &grid {
                    mark("检查 Grid 列定义与跨列");
                    crate::grid::check(g, index)?;
                }
                return Ok(Insertion { panel, index, grid });
            }
        }
    }
    // Prefer the application list. Never insert into the generated children of an ItemsPresenter.
    for kind in [Anchor::Apps, Anchor::Chevron] {
        let Some(mut previous) = find(frame, |n| anchor(n) == kind) else {
            continue;
        };
        for _ in 0..16 {
            if previous == *frame {
                break;
            }
            let Ok(parent) = VisualTreeHelper::GetParent(&previous) else {
                break;
            };
            if let Ok(stack) = parent.cast::<StackPanel>()
                && stack.Orientation()? == Orientation::Horizontal
                && (parent == *frame
                    || element_name(&parent) == "SystemTrayFrameGrid"
                    || VisualTreeHelper::GetParent(&parent).is_ok_and(|p| p == *frame))
            {
                let panel: Panel = parent.cast()?;
                let mut index = 0;
                if panel
                    .Children()?
                    .IndexOf(&previous.cast::<UIElement>()?, &mut index)?
                {
                    return Ok(Insertion {
                        panel,
                        index: index + u32::from(kind == Anchor::Chevron),
                        grid: None,
                    });
                }
            }
            previous = parent;
        }
    }
    Err(INVALID_LAYOUT.into())
}

fn app_list(name: &str, class: &str) -> bool {
    classify(class, name) == Anchor::Apps || name == "OverflowItemsControl"
}

fn scan_icons(root: &DependencyObject) -> Vec<NativeIcon> {
    let mut icons = Vec::new();
    visit(root, 0, &mut |element| {
        let mut items = || -> Result<()> {
            let list = element.cast::<ItemsControl>()?;
            let template = list.ItemTemplate().ok();
            let application_list = app_list(&element_name(element), &runtime_name(element));
            let items = list.Items()?;
            for index in 0..items.Size()?.min(256) {
                let Ok(item) = items.GetAt(index) else {
                    continue;
                };
                if !application_list && runtime_name(&item) != MODEL {
                    continue;
                }
                let Ok(root) = list.ContainerFromItem(&item) else {
                    continue;
                };
                let has_native = find(&root, |node| {
                    runtime_name(node) == NATIVE_VIEW
                        || AutomationProperties::GetAutomationId(node)
                            .is_ok_and(|id| id == "NotifyItemIcon")
                })
                .is_some();
                if !has_native && (!application_list || runtime_name(&item) != MODEL) {
                    continue;
                }
                let Some(template) = template
                    .clone()
                    .or_else(|| root.cast::<ContentPresenter>().ok()?.ContentTemplate().ok())
                else {
                    continue;
                };
                let container = Some(root);
                if container
                    .as_ref()
                    .and_then(|root| root.cast::<UIElement>().ok())
                    .and_then(|element| icon_label(&element))
                    .is_some_and(|label| label == "TrayHome 设置")
                {
                    continue;
                }
                icons.push(NativeIcon {
                    object_id: object_id(&item)?,
                    model: item,
                    template,
                    container: container.and_then(|node| node.cast().ok()),
                    durable_id: None,
                    label: String::new(),
                });
            }
            Ok(())
        };
        let _ = items();
        true
    });
    icons
}

fn icon_label(element: &UIElement) -> Option<String> {
    let element: DependencyObject = element.cast().ok()?;
    let icon = find(&element, |node| {
        AutomationProperties::GetName(node).is_ok_and(|label| !label.is_empty())
    })?;
    AutomationProperties::GetName(&icon)
        .ok()
        .map(|label| label.to_string_lossy())
}

fn icon_at_source(source: &IInspectable) -> Option<usize> {
    let mut node = source.cast::<DependencyObject>().ok()?;
    for _ in 0..32 {
        let content = node
            .cast::<ContentPresenter>()
            .and_then(|presenter| presenter.Content());
        for model in [
            content,
            node.cast::<FrameworkElement>()
                .and_then(|f| f.DataContext()),
        ]
        .into_iter()
        .flatten()
        {
            let id = object_id(&model).ok()?;
            if SESSION.with(|slot| {
                slot.try_borrow().ok().is_some_and(|s| {
                    s.as_ref()
                        .is_some_and(|s| s.icons.iter().any(|icon| icon.object_id == id))
                })
            }) {
                return Some(id);
            }
        }
        node = VisualTreeHelper::GetParent(&node).ok()?;
    }
    None
}

fn object_id(object: &IInspectable) -> Result<usize> {
    Ok(object.cast::<IUnknown>()?.as_raw() as usize)
}

fn element_name(element: &DependencyObject) -> String {
    element
        .cast::<FrameworkElement>()
        .and_then(|framework| framework.Name())
        .map(|name| name.to_string_lossy())
        .unwrap_or_default()
}

pub(crate) fn find(
    root: &DependencyObject,
    matches: impl Fn(&DependencyObject) -> bool,
) -> Option<DependencyObject> {
    let mut found = None;
    visit(root, 0, &mut |element| {
        if matches(element) {
            found = Some(element.clone());
            return false;
        }
        true
    });
    found
}

fn visit(
    root: &DependencyObject,
    depth: usize,
    action: &mut impl FnMut(&DependencyObject) -> bool,
) -> bool {
    if !action(root) {
        return false;
    }
    if depth < 24
        && let Ok(count) = VisualTreeHelper::GetChildrenCount(root)
    {
        for index in 0..count.min(512) {
            if let Ok(child) = VisualTreeHelper::GetChild(root, index)
                && !visit(&child, depth + 1, action)
            {
                return false;
            }
        }
    }
    true
}

fn inspect() -> std::io::Result<()> {
    let mut output = String::new();
    DISCOVERY.with(|state| {
        let state = state.borrow();
        let _ = writeln!(
            output,
            "islands={} frames={} overflow={}",
            state.islands.len(),
            state.frames.len(),
            state.overflow.is_some()
        );
        let _ = writeln!(
            output,
            "trayhome={} monitors={} status={} last_failure={:?}",
            env!("CARGO_PKG_VERSION"),
            unsafe { GetSystemMetrics(windows_sys::Win32::UI::WindowsAndMessaging::SM_CMONITORS) },
            START_RESULT.get(),
            LAST_FAILURE.get()
        );
        let _ = writeln!(output, "taskbar");
        if let Some((frame, _)) = state.primary_frame() {
            mark("定位图标插入点");
            let result = insertion_point(&frame);
            let _ = writeln!(
                output,
                "insertion={} icons={}",
                result.is_ok(),
                scan_icons(&frame).len()
            );
            match result {
                Ok(point) => {
                    let _ = writeln!(
                        output,
                        "layout={} childIndex={}",
                        if point.grid.is_some() {
                            "Grid"
                        } else {
                            "StackPanel"
                        },
                        point.index
                    );
                }
                Err(e) => {
                    let _ = writeln!(
                        output,
                        "stage={} HRESULT=0x{:08X} {}",
                        PHASE.get(),
                        e.code().0,
                        e
                    );
                }
            }
            dump(&frame, 0, &mut output);
        } else {
            let _ = writeln!(output, "primary_frame=none");
            for frame in state.frames.values() {
                dump(frame, 0, &mut output)
            }
        }
        let _ = writeln!(output, "overflow");
        if let Some((_, root)) = &state.overflow {
            dump(root, 0, &mut output);
        }
    });
    std::fs::write(module_path()?.with_file_name("trayhome-tree.txt"), output)
}

fn dump(element: &DependencyObject, depth: usize, output: &mut String) {
    if depth > 13 {
        return;
    }
    let class = runtime_name(element);
    if let Ok(grid) = element.cast::<Grid>()
        && element_name(element) == "SystemTrayFrameGrid"
    {
        if let Ok(defs) = grid.ColumnDefinitions()
            && let Ok(count) = defs.Size()
        {
            let _ = writeln!(output, "Grid.columns={count}");
            for i in 0..count.min(256) {
                if let Ok(width) = defs.GetAt(i).and_then(|col| col.Width()) {
                    let _ = writeln!(
                        output,
                        "  column[{i}] width={} unit={}",
                        width.Value, width.GridUnitType.0
                    );
                }
            }
        }
        if let Ok(list) = grid.cast::<Panel>().and_then(|p| p.Children())
            && let Ok(count) = list.Size()
        {
            for i in 0..count.min(256) {
                if let Ok(child) = list.GetAt(i).and_then(|u| u.cast::<FrameworkElement>()) {
                    let _ = writeln!(
                        output,
                        "  child[{i}] {} col={} span={} row={} rowSpan={}",
                        child
                            .Name()
                            .map(|s| s.to_string_lossy())
                            .unwrap_or_default(),
                        Grid::GetColumn(&child).unwrap_or(-1),
                        Grid::GetColumnSpan(&child).unwrap_or(-1),
                        Grid::GetRow(&child).unwrap_or(-1),
                        Grid::GetRowSpan(&child).unwrap_or(-1)
                    );
                }
            }
        }
    }
    let framework = element.cast::<FrameworkElement>().ok();
    let name = framework
        .as_ref()
        .and_then(|node| node.Name().ok())
        .map(|name| name.to_string_lossy())
        .unwrap_or_default();
    let model = framework.as_ref().and_then(|node| node.DataContext().ok());
    let size = framework
        .as_ref()
        .and_then(|node| Some((node.ActualWidth().ok()?, node.ActualHeight().ok()?)));
    let items = element.cast::<ItemsControl>().ok().and_then(|items| {
        let models = items.Items().ok()?;
        Some((
            models.Size().ok()?,
            items.ItemTemplate().is_ok(),
            items.ItemsSource().ok().map(|source| runtime_name(&source)),
        ))
    });
    let _ = writeln!(
        output,
        "{:indent$}{class} {name} {size:?} model={} items={items:?}",
        "",
        model.as_ref().map(runtime_name).unwrap_or_default(),
        indent = depth * 2
    );
    if let Ok(count) = VisualTreeHelper::GetChildrenCount(element) {
        for index in 0..count.min(80) {
            if let Ok(child) = VisualTreeHelper::GetChild(element, index) {
                dump(&child, depth + 1, output);
            }
        }
    }
}

pub fn runtime_name(value: &impl Interface) -> String {
    value
        .cast::<IInspectable>()
        .and_then(|value| value.GetRuntimeClassName())
        .map(|name| name.to_string_lossy())
        .unwrap_or_default()
}

fn module() -> Option<HMODULE> {
    let mut handle = std::ptr::null_mut();
    let flags =
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    let success = unsafe { GetModuleHandleExW(flags, window_proc as *const u16, &mut handle) };
    (success != 0).then_some(handle)
}

pub fn module_path() -> std::io::Result<PathBuf> {
    let handle = module().ok_or_else(std::io::Error::last_os_error)?;
    let mut buffer = vec![0u16; 32_768];
    let len = unsafe { GetModuleFileNameW(handle, buffer.as_mut_ptr(), buffer.len() as u32) };
    if len == 0 || len as usize == buffer.len() {
        return Err(std::io::Error::last_os_error());
    }
    use std::os::windows::ffi::OsStringExt;
    Ok(std::ffi::OsString::from_wide(&buffer[..len as usize]).into())
}

pub fn trace_error(operation: &str, error: &Error) {
    if let Ok(path) = module_path()
        && let Ok(mut log) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path.with_file_name("trayhome-errors.log"))
    {
        let _ = writeln!(log, "{operation} {error}");
    }
}

#[cfg(test)]
mod compatibility_tests {
    use super::*;

    #[test]
    fn movement_after_release_cannot_start_a_drag() {
        let start = POINT { x: 10, y: 10 };
        let mut drag = Drag {
            source: DragSource::Icon {
                object: 1,
                origin: Some(1),
            },
            start,
            last: start,
            pointer_id: None,
            crossed_threshold: false,
            target: None,
            hover_since: Instant::now(),
        };
        drag.sample(POINT { x: 13, y: 10 }, true, 4, 4);
        drag.sample(POINT { x: 100, y: 100 }, false, 4, 4);
        assert!(!drag.crossed_threshold);
        drag.sample(POINT { x: 10, y: 14 }, true, 4, 4);
        drag.sample(start, false, 4, 4);
        assert!(drag.crossed_threshold);
    }

    #[test]
    fn icon_retry_handles_overlap_and_stops_when_resolved() {
        let mut retry = IconRetry::default();
        assert_eq!(retry.update([1].into()), Some(ICON_DELAYS[0]));
        retry.armed = true;
        assert_eq!(retry.update([1].into()), None);
        assert_eq!(retry.update([1, 2].into()), Some(ICON_DELAYS[0]));
        retry.armed = false;
        retry.step += 1;
        assert_eq!(retry.update([2].into()), Some(ICON_DELAYS[1]));
        assert_eq!(retry.update(BTreeSet::new()), None);
        assert_eq!(retry.update([2].into()), Some(ICON_DELAYS[0]));
    }

    #[test]
    fn unresolved_icons_do_not_poll_forever_or_block_new_icons() {
        let mut retry = IconRetry::default();
        for delay in ICON_DELAYS {
            assert_eq!(retry.update([1].into()), Some(delay));
            retry.step += 1;
        }
        assert_eq!(retry.update([1].into()), None);
        assert_eq!(retry.update([1, 2].into()), Some(ICON_DELAYS[0]));
    }
    #[test]
    fn supports_named_wrappers_and_native_classes() {
        assert_eq!(
            classify("SystemTray.NotificationAreaIcons", ""),
            Anchor::Apps
        );
        assert_eq!(
            classify(
                "Windows.UI.Xaml.Controls.ItemsControl",
                "NotificationAreaIcons"
            ),
            Anchor::Apps
        );
        assert_eq!(
            classify("SystemTray.Stack", "NotifyIconStack"),
            Anchor::Chevron
        );
        assert!(app_list("OverflowItemsControl", ""));
    }
    #[test]
    fn system_buttons_are_not_application_lists() {
        for name in [
            "ControlCenterButton",
            "NotificationCenterButton",
            "MainStack",
            "NotifyIconStack",
            "ShowDesktopStack",
        ] {
            assert!(!app_list(name, "SystemTray.Stack"));
        }
    }
}

#[cfg(all(test, feature = "xaml-smoke"))]
#[test]
fn isolated_xaml_layouts() -> Result<()> {
    use windows_sys::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize,
    };
    windows_core::HRESULT(unsafe {
        CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32)
    })
    .ok()?;

    let manager = WindowsXamlManager::InitializeForCurrentThread()?;

    let result = exercise_layouts();

    manager.Close()?;
    unsafe { CoUninitialize() };
    result
}
#[cfg(all(test, feature = "xaml-smoke"))]
fn exercise_layouts() -> Result<()> {
    use crate::view::load;
    let root = |inner: &str| {
        load::<DependencyObject>(&format!(
            r#"<Grid xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation" xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml">{inner}</Grid>"#
        ))
    };
    crate::overflow_layout::exercise()?;
    let old = root(
        r#"<StackPanel x:Name="SystemTrayFrameGrid" Orientation="Horizontal"><Border x:Name="NotifyIconStack"/><Border x:Name="NotificationAreaIcons"/></StackPanel>"#,
    )?;
    let mut log = String::new();
    dump(&old, 0, &mut log);
    assert!(log.contains("StackPanel SystemTrayFrameGrid"));
    for inner in [
        r#"<Grid x:Name="SystemTrayFrameGrid"><Border x:Name="NotificationAreaIcons"/></Grid>"#,
        r#"<Grid x:Name="SystemTrayFrameGrid"><Grid.ColumnDefinitions><ColumnDefinition/><ColumnDefinition/></Grid.ColumnDefinitions><Border/><Border x:Name="NotificationAreaIcons"/></Grid>"#,
        r#"<Grid x:Name="SystemTrayFrameGrid"><Grid.ColumnDefinitions><ColumnDefinition/><ColumnDefinition/></Grid.ColumnDefinitions><Border Grid.ColumnSpan="2"/><Border x:Name="NotificationAreaIcons" Grid.Column="1"/></Grid>"#,
    ] {
        let unsafe_frame = root(inner)?;
        assert_eq!(
            insertion_point(&unsafe_frame).err().unwrap().code().0 as u32,
            0x80070032
        );
    }
    let legacy = insertion_point(&old)?;
    assert!(legacy.grid.is_none() && legacy.index == 1);
    let children = legacy.panel.Children()?;
    let icons = children.GetAt(1)?;
    let strip = Strip::new(&Settings::default())?;
    for _ in 0..10 {
        assert!(attach_stack(&children, 1, &strip)? == Some(icons.clone()));
        assert!(children.Size()? == 4 && children.GetAt(2)? == icons);
        remove_stack(&children, &strip);
        assert!(children.Size()? == 2 && children.GetAt(1)? == icons);
    }
    for target in [0, 1, 7] {
        let defs = r#"<ColumnDefinition Width="Auto"/>"#.repeat(8);
        let elements = (0..8)
            .map(|i| {
                let name = if i == target {
                    "NotificationAreaIcons".to_owned()
                } else {
                    format!("Other{i}")
                };
                let column = if i == 0 {
                    String::new()
                } else {
                    format!(r#"Grid.Column="{i}""#)
                };
                format!(r#"<Border x:Name="{name}" {column}/>"#)
            })
            .collect::<String>();
        let frame = root(&format!(
            r#"<Grid x:Name="SystemTrayFrameGrid"><Grid.ColumnDefinitions>{defs}</Grid.ColumnDefinitions>{elements}</Grid>"#
        ))?;
        let mut log = String::new();
        dump(&frame, 0, &mut log);
        assert!(
            log.contains("Grid.columns=8")
                && log.contains(&format!("NotificationAreaIcons col={target} span=1"))
        );
        let point = insertion_point(&frame)?;
        let grid = point.grid.unwrap();
        let columns = grid.ColumnDefinitions()?;
        let original = columns.GetAt(target)?;
        let children = point.panel.Children()?;
        let original_icon = children.GetAt(target)?;
        let strip = Strip::new(&Settings::default())?;
        crate::grid::FAIL_AFTER_LEFT.store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(
            crate::grid::Mount::attach(&grid, point.index, &strip.panel, &strip.after_icons)
                .is_err()
        );
        assert_eq!((columns.Size()?, children.Size()?), (8, 8));
        assert!(children.GetAt(target)? == original_icon && columns.GetAt(target)? == original);
        for _ in 0..10 {
            let mount =
                crate::grid::Mount::attach(&grid, point.index, &strip.panel, &strip.after_icons)?;
            assert!(mount.intact());
            assert_eq!(columns.Size()?, 10);
            assert_eq!(children.Size()?, 10);
            assert!(columns.GetAt(target + 1)? == original);
            assert!(
                crate::grid::Mount::attach(&grid, target + 1, &strip.panel, &strip.after_icons)
                    .is_err()
            );
            for i in 0..10 {
                assert_eq!(
                    Grid::GetColumn(&children.GetAt(i)?.cast::<FrameworkElement>()?)?,
                    i as i32
                );
            }
            drop(mount);
            assert_eq!(columns.Size()?, 8);
            assert_eq!(children.Size()?, 8);
            assert!(columns.GetAt(target)? == original && children.GetAt(target)? == original_icon);
            for i in 0..8 {
                assert_eq!(
                    Grid::GetColumn(&children.GetAt(i)?.cast::<FrameworkElement>()?)?,
                    i as i32
                );
            }
        }
    }
    Ok(())
}
