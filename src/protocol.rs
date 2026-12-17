use std::ffi::OsStr;
use std::io;
use std::os::windows::ffi::OsStrExt;
use windows_sys::Win32::Foundation::{HWND, WPARAM};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, FindWindowW, GetWindowThreadProcessId, HWND_MESSAGE, RegisterWindowMessageW,
};
use windows_sys::core::{PCWSTR, w};

pub const ENDPOINT_CLASS: PCWSTR = w!("TrayHome.Explorer.1");
pub const CLSID_ID: u128 = 0x0d613f00f927449c86ab154ded2b7892;

pub const STATUS: WPARAM = 1;
pub const ENABLE: WPARAM = 2;
pub const DISABLE: WPARAM = 3;
pub const INSPECT: WPARAM = 4;
pub const VERSION: WPARAM = 5;
pub const RELOAD: WPARAM = 8;
pub const WARM_OVERFLOW: WPARAM = 10;
pub const REFRESH_KEYS: u32 = windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 39;
pub const OPEN_GROUP: WPARAM = 11;
pub const RETRY_LAYOUT: WPARAM = 12;
pub const PROTOCOL_VERSION: isize = 100;
pub const BUSY: isize = -2;

pub fn wide(value: impl AsRef<OsStr>) -> Vec<u16> {
    value.as_ref().encode_wide().chain([0]).collect()
}

pub fn control_message() -> u32 {
    unsafe { RegisterWindowMessageW(w!("TrayHome.Explorer.Command.1")) }
}

pub fn taskbar() -> io::Result<(HWND, u32, u32)> {
    let window = unsafe { FindWindowW(w!("Shell_TrayWnd"), std::ptr::null()) };
    if window.is_null() {
        return Err(io::Error::new(io::ErrorKind::NotFound, "找不到主任务栏"));
    }
    let mut process = 0;
    let thread = unsafe { GetWindowThreadProcessId(window, &mut process) };
    if thread == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((window, process, thread))
}

pub fn endpoint(process: u32, thread: u32) -> Option<HWND> {
    let mut window = std::ptr::null_mut();
    loop {
        window = unsafe { FindWindowExW(HWND_MESSAGE, window, ENDPOINT_CLASS, std::ptr::null()) };
        if window.is_null() {
            return None;
        }
        let mut owner = 0;
        let owner_thread = unsafe { GetWindowThreadProcessId(window, &mut owner) };
        if owner == process && owner_thread == thread {
            return Some(window);
        }
    }
}
