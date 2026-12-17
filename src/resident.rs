use crate::protocol;
use std::cell::Cell;
use std::io;
use std::os::windows::process::CommandExt;
use std::process::Command;
use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::{CREATE_NO_WINDOW, CreateMutexW};
use windows_sys::Win32::UI::Controls::{LIM_SMALL, LoadIconMetric};
use windows_sys::Win32::UI::Shell::{
    NIF_GUID, NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_SETVERSION,
    NIN_SELECT, NOTIFYICON_VERSION_4, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::{GUID, w};

const CLASS: *const u16 = w!("TrayHome.Resident.2");
const CALLBACK: u32 = WM_APP + 31;
const RETRY_TIMER: usize = 1;
const SETTINGS: usize = 1;
const STOP: usize = 2;
const NEW_GROUP: usize = 3;
const COMPAT: usize = 4;
const TRAY_ICON: GUID = GUID::from_u128(0x99acb97fe57f4c4e926976039e35015f);
const TOOLTIP: &str = "TrayHome 设置";
const NIN_KEYSELECT: u32 = NIN_SELECT | 1;

thread_local! {
    static RETRIES: Cell<u8> = const { Cell::new(0) };
    static ICON: Cell<HICON> = const { Cell::new(std::ptr::null_mut()) };
    static GUID_ICON: Cell<bool> = const { Cell::new(true) };
}

const KEYS: u32 = protocol::REFRESH_KEYS;
thread_local! {static BINDINGS:std::cell::RefCell<std::collections::BTreeMap<usize,u32>>=const{std::cell::RefCell::new(std::collections::BTreeMap::new())};}
pub fn refresh_keys() -> isize {
    let w = window();
    if w.is_null() {
        return -1;
    }
    let mut result = 0;
    if unsafe { SendMessageTimeoutW(w, KEYS, 0, 0, SMTO_ABORTIFHUNG, 1500, &mut result) } == 0 {
        -1
    } else {
        result as isize
    }
}
fn unbind(w: HWND) {
    BINDINGS.with(|b| {
        for key in b.borrow().keys() {
            unsafe {
                windows_sys::Win32::UI::Input::KeyboardAndMouse::UnregisterHotKey(w, *key as i32);
            }
        }
        b.borrow_mut().clear();
    });
}
fn bind_keys(w: HWND) -> isize {
    let Ok(s) = crate::settings::Store::local().and_then(|s| s.read()) else {
        return -1;
    };
    unbind(w);
    let mut failed = 0;
    for (i, (id, key)) in s.shortcuts.iter().enumerate() {
        if let Some((mods, vk)) = crate::settings::hotkey(key) {
            if unsafe {
                windows_sys::Win32::UI::Input::KeyboardAndMouse::RegisterHotKey(
                    w,
                    (i + 1) as i32,
                    mods | 0x4000,
                    vk,
                )
            } != 0
            {
                BINDINGS.with(|b| b.borrow_mut().insert(i + 1, *id));
            } else {
                failed += 1
            }
        }
    }
    failed
}
pub fn window() -> HWND {
    unsafe { FindWindowW(CLASS, std::ptr::null()) }
}

pub fn start() -> io::Result<()> {
    if window().is_null() {
        launch_trayhome("--resident")?;
        let limit = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while window().is_null() {
            if std::time::Instant::now() >= limit {
                return Err(io::Error::other("TrayHome 托盘后台窗口启动超时"));
            }
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
    }
    Ok(())
}

pub fn stop() -> io::Result<()> {
    let window = window();
    if window.is_null() {
        return Ok(());
    }
    if unsafe {
        SendMessageTimeoutW(
            window,
            WM_CLOSE,
            0,
            0,
            SMTO_ABORTIFHUNG,
            5_000,
            std::ptr::null_mut(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn launch_trayhome(argument: &str) -> io::Result<()> {
    Command::new(std::env::current_exe()?)
        .arg(argument)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(|_| ())
}

pub fn run(attach: bool) -> io::Result<()> {
    let mutex = unsafe { CreateMutexW(std::ptr::null(), 0, w!("Local\\TrayHome.Resident.2")) };
    if mutex.is_null() {
        return Err(io::Error::last_os_error());
    }
    let already_running = io::Error::last_os_error().raw_os_error() == Some(183);
    let result = if already_running {
        Ok(())
    } else {
        run_window(attach)
    };
    unsafe { CloseHandle(mutex) };
    result
}

fn run_window(attach: bool) -> io::Result<()> {
    let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
    let class = WNDCLASSW {
        hInstance: instance,
        lpszClassName: CLASS,
        lpfnWndProc: Some(window_proc),
        ..Default::default()
    };
    if unsafe { RegisterClassW(&class) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // TaskbarCreated is broadcast to top-level windows, including this hidden owner.
    let window = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            CLASS,
            w!("TrayHome"),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            instance,
            std::ptr::null(),
        )
    };
    if window.is_null() {
        return Err(io::Error::last_os_error());
    }
    notify(window, NIM_ADD);
    bind_keys(window);
    if attach {
        retry(window);
    }
    let mut message = MSG::default();
    loop {
        let result = unsafe { GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) };
        match result {
            -1 => return Err(io::Error::last_os_error()),
            0 => return Ok(()),
            _ => unsafe {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            },
        }
    }
}

fn retry(window: HWND) {
    RETRIES.with(|attempts| attempts.set(36));
    unsafe { SetTimer(window, RETRY_TIMER, 450, None) };
}

fn notify(window: HWND, command: u32) {
    let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
    let icon = ICON.with(|slot| {
        if slot.get().is_null() {
            let mut icon = std::ptr::null_mut();
            if unsafe { LoadIconMetric(instance, 101_usize as *const u16, LIM_SMALL, &mut icon) }
                >= 0
            {
                slot.set(icon);
            }
        }
        slot.get()
    });
    let mut data = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window,
        uID: 1,
        uFlags: NIF_GUID | NIF_ICON | NIF_TIP | NIF_MESSAGE | NIF_SHOWTIP,
        uCallbackMessage: CALLBACK,
        hIcon: icon,
        guidItem: TRAY_ICON,
        ..Default::default()
    };
    for (to, from) in data.szTip.iter_mut().zip(TOOLTIP.encode_utf16()) {
        *to = from;
    }
    if command != NIM_ADD {
        if !GUID_ICON.with(Cell::get) {
            data.uFlags &= !NIF_GUID;
        }
        unsafe { Shell_NotifyIconW(command, &data) };
        return;
    }
    let mut added = unsafe { Shell_NotifyIconW(NIM_ADD, &data) } != 0;
    GUID_ICON.with(|mode| mode.set(added));
    if !added {
        // Windows associates GUID icons with the original executable path.
        data.uFlags &= !NIF_GUID;
        added = unsafe { Shell_NotifyIconW(NIM_ADD, &data) } != 0;
    }
    if added {
        data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        unsafe { Shell_NotifyIconW(NIM_SETVERSION, &data) };
    }
}

unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) } {
        notify(window, NIM_ADD);
        retry(window);
        return 0;
    }
    match message {
        WM_TIMER if wparam == RETRY_TIMER => {
            let left = RETRIES.with(|attempts| {
                let next = attempts.get().saturating_sub(1);
                attempts.set(next);
                next
            });
            if (protocol::taskbar().is_ok() && crate::compat::enable().is_ok()) || left == 0 {
                unsafe { KillTimer(window, RETRY_TIMER) };
            }
            0
        }
        KEYS => bind_keys(window),
        WM_HOTKEY => {
            if let Some(id) = BINDINGS.with(|b| b.borrow().get(&wparam).copied()) {
                if crate::compat::native() {
                    if let Ok((_, pid, tid)) = protocol::taskbar()
                        && let Some(w) = protocol::endpoint(pid, tid)
                        && crate::send(w, protocol::VERSION).ok()
                            == Some(protocol::PROTOCOL_VERSION)
                    {
                        unsafe {
                            PostMessageW(
                                w,
                                protocol::control_message(),
                                protocol::OPEN_GROUP,
                                id as isize,
                            );
                        }
                    }
                } else if let Ok(path) = std::env::current_exe() {
                    let _ = Command::new(path)
                        .args(["--group", &id.to_string()])
                        .creation_flags(CREATE_NO_WINDOW)
                        .spawn();
                }
            }
            0
        }
        CALLBACK => {
            let event = lparam as u32 & 0xffff;
            match event {
                WM_CONTEXTMENU => show_menu(window),
                NIN_SELECT | NIN_KEYSELECT => {
                    let _ = launch_trayhome("--settings");
                }
                _ => (),
            }
            0
        }
        WM_CLOSE => {
            unsafe { KillTimer(window, RETRY_TIMER) };
            let _ = crate::shell_command(protocol::DISABLE);
            unsafe { DestroyWindow(window) };
            0
        }
        WM_DESTROY => {
            unbind(window);
            notify(window, NIM_DELETE);
            ICON.with(|slot| {
                let icon = slot.replace(std::ptr::null_mut());
                if !icon.is_null() {
                    unsafe { DestroyIcon(icon) };
                }
            });
            unsafe { PostQuitMessage(0) };
            0
        }
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

fn show_menu(window: HWND) {
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        if !crate::compat::native() {
            AppendMenuW(menu, MF_STRING, COMPAT, w!("兼容模式 · 管理分组"));
        }
        AppendMenuW(menu, MF_STRING, NEW_GROUP, w!("新建分组"));
        AppendMenuW(menu, MF_STRING, SETTINGS, w!("设置"));
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        AppendMenuW(menu, MF_STRING, STOP, w!("停用并退出"));
        let mut point = POINT::default();
        GetCursorPos(&mut point);
        SetForegroundWindow(window);
        let selected = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            point.x,
            point.y,
            0,
            window,
            std::ptr::null(),
        ) as usize;
        PostMessageW(window, WM_NULL, 0, 0);
        DestroyMenu(menu);
        match selected {
            COMPAT => {
                let _ = launch_trayhome("--menu");
            }
            NEW_GROUP => {
                let _ = launch_trayhome("--new-group");
            }
            SETTINGS => {
                let _ = launch_trayhome("--settings");
            }
            STOP => {
                PostMessageW(window, WM_CLOSE, 0, 0);
            }
            _ => (),
        }
    }
}
