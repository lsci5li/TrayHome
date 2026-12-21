//! The settings window owns WebView2 on one STA. Only JSON crosses to UI Automation workers.
use crate::{
    options::{self, FileKind},
    protocol::wide,
    studio,
};
use serde_json::{Value, json};
use std::{
    cell::{Cell, RefCell},
    io,
    ptr::{null, null_mut},
    sync::mpsc,
};
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::core::{PCWSTR, PWSTR};
use windows_sys::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::{
            Dwm::{DWMWA_CAPTION_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute},
            Gdi::{GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO,
                  MonitorFromPoint, MonitorFromRect, MonitorFromWindow},
        },
        System::{Com::*, LibraryLoader::GetModuleHandleW, Registry::*},
        UI::{
            HiDpi::{GetDpiForMonitor, GetDpiForSystem, GetDpiForWindow, GetSystemMetricsForDpi, MDT_EFFECTIVE_DPI},
            WindowsAndMessaging::*,
        },
    },
    core::w,
};

const DISPATCH: u32 = WM_APP + 81;
const CLASS: *const u16 = w!("TrayHome.Studio.010");
thread_local! {
    static CONTROLLER:RefCell<Option<ICoreWebView2Controller>>=const{RefCell::new(None)};
    static DIRTY:Cell<bool>=const{Cell::new(false)};
    static SAVING:Cell<bool>=const{Cell::new(false)};
}

fn reg(root: HKEY, path: &str, name: &str) -> String {
    let mut buf = [0u16; 128];
    let mut len = 256;
    let mut kind = 0;
    let result = unsafe {
        RegGetValueW(
            root,
            wide(path).as_ptr(),
            wide(name).as_ptr(),
            RRF_RT_REG_SZ | RRF_RT_REG_DWORD,
            &mut kind,
            buf.as_mut_ptr().cast(),
            &mut len,
        )
    };
    if result != 0 {
        return String::new();
    }
    if kind == REG_DWORD {
        return (buf[0] as u32 | ((buf[1] as u32) << 16)).to_string();
    }
    String::from_utf16_lossy(&buf[..(len as usize / 2).saturating_sub(1)])
}
pub fn os_version() -> String {
    let get = |n| {
        reg(
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
            n,
        )
    };
    format!(
        "Windows {} · Build {}.{}",
        get("DisplayVersion"),
        get("CurrentBuild"),
        get("UBR")
    )
}
fn page(group: u32, dark: bool) -> String {
    let c = reg(
        HKEY_CURRENT_USER,
        r"Software\Microsoft\Windows\DWM",
        "AccentColor",
    )
    .parse::<u32>()
    .unwrap_or(0xffd47800);
    let accent = format!(
        "#{:02x}{:02x}{:02x}",
        c & 255,
        (c >> 8) & 255,
        (c >> 16) & 255
    );
    include_str!("../ui/index.html")
        .replace("/*THEME*/", if dark { "dark" } else { "" })
        .replace("/*STYLE*/", include_str!("../ui/style.css"))
        .replace("/*GROUP*/", &group.to_string())
        .replace("/*ACCENT*/", &accent)
        .replace("/*APP*/", include_str!("../ui/app.js"))
        .replace("/*VERSION*/", env!("CARGO_PKG_VERSION"))
}

fn create_controller(hwnd: HWND) -> webview2_com::Result<ICoreWebView2Controller> {
    let profile = crate::settings::Store::local()
        .map_err(|e| webview2_com::Error::CallbackError(e.to_string()))?
        .path
        .with_file_name("WebView");
    let path = wide(profile);
    let (tx, rx) = mpsc::channel();
    CreateCoreWebView2EnvironmentCompletedHandler::wait_for_async_operation(
        Box::new(move |handler| unsafe {
            CreateCoreWebView2EnvironmentWithOptions(
                PCWSTR::null(),
                PCWSTR(path.as_ptr()),
                None,
                &handler,
            )
            .map_err(Into::into)
        }),
        Box::new(move |hr, env| {
            hr?;
            let _ = tx.send(env);
            Ok(())
        }),
    )?;
    let env = rx
        .recv()
        .ok()
        .flatten()
        .ok_or(webview2_com::Error::TaskCanceled)?;
    let (tx, rx) = mpsc::channel();
    CreateCoreWebView2ControllerCompletedHandler::wait_for_async_operation(
        Box::new(move |handler| unsafe {
            env.CreateCoreWebView2Controller(windows::Win32::Foundation::HWND(hwnd), &handler)
                .map_err(Into::into)
        }),
        Box::new(move |hr, c| {
            hr?;
            let _ = tx.send(c);
            Ok(())
        }),
    )?;
    rx.recv()
        .ok()
        .flatten()
        .ok_or(webview2_com::Error::TaskCanceled)
}

fn resize(hwnd: HWND, c: &ICoreWebView2Controller) -> windows::core::Result<()> {
    let mut rect = windows::Win32::Foundation::RECT::default();
    unsafe {
        windows::Win32::UI::WindowsAndMessaging::GetClientRect(
            windows::Win32::Foundation::HWND(hwnd),
            &mut rect,
        )?;
        c.SetBounds(rect)
    }
}
fn with_controller(f: impl FnOnce(&ICoreWebView2Controller)) {
    let current = CONTROLLER.with(|c| c.borrow().clone());
    if let Some(c) = current {
        f(&c)
    }
}
fn work_area(monitor: HMONITOR) -> RECT {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        if GetMonitorInfoW(monitor, &mut info) == 0 {
            SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut info.rcWork as *mut RECT).cast(), 0);
        }
    }
    info.rcWork
}

fn window_size(area: RECT, dpi: i32, width: i32, height: i32) -> (i32, i32) {
    (
        (width * dpi / 96).min((area.right - area.left) * 9 / 10),
        (height * dpi / 96).min((area.bottom - area.top) * 9 / 10),
    )
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_GETICON if w == ICON_SMALL as usize || w == ICON_SMALL2 as usize => {
                let dpi = if l > 0 { l as u32 } else { GetDpiForWindow(hwnd) };
                let icon = LoadImageW(
                    GetModuleHandleW(null()),
                    101 as *const u16,
                    IMAGE_ICON,
                    GetSystemMetricsForDpi(SM_CXSMICON, dpi),
                    GetSystemMetricsForDpi(SM_CYSMICON, dpi),
                    LR_SHARED,
                );
                if icon.is_null() {
                    DefWindowProcW(hwnd, msg, w, l)
                } else {
                    icon as LRESULT
                }
            }
            WM_GETMINMAXINFO => {
                let dpi = GetDpiForWindow(hwnd) as i32;
                let m = &mut *(l as *mut MINMAXINFO);
                let area = work_area(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST));
                (m.ptMinTrackSize.x, m.ptMinTrackSize.y) = window_size(area, dpi, 600, 420);
                0
            }
            WM_DPICHANGED => {
                let r = &*(l as *const RECT);
                let area = work_area(MonitorFromRect(r, MONITOR_DEFAULTTONEAREST));
                let width = (r.right - r.left).min(area.right - area.left);
                let height = (r.bottom - r.top).min(area.bottom - area.top);
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    r.left.clamp(area.left, area.right - width),
                    r.top.clamp(area.top, area.bottom - height),
                    width,
                    height,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                0
            }
            WM_SIZE => {
                with_controller(|c| {
                    let _ = c.SetIsVisible(w != SIZE_MINIMIZED as usize);
                    let _ = resize(hwnd, c);
                });
                0
            }
            WM_MOVE => {
                with_controller(|c| {
                    let _ = c.NotifyParentWindowPositionChanged();
                });
                0
            }
            WM_SETFOCUS => {
                with_controller(|c| {
                    let _ = c.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
                });
                0
            }
            WM_CLOSE => {
                if !SAVING.get()
                    && (!DIRTY.get()
                        || MessageBoxW(
                            hwnd,
                            w!("放弃未保存的修改？"),
                            w!("TrayHome"),
                            MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2,
                        ) == IDYES)
                {
                    DestroyWindow(hwnd);
                }
                0
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, w, l),
        }
    }
}

enum Event {
    Request(Value),
    Response(Value),
}
fn response(id: Value, result: io::Result<Value>) -> Value {
    match result {
        Ok(value) => json!({"id":id,"result":value}),
        Err(error) => json!({"id":id,"error":error.to_string()}),
    }
}
fn handle(hwnd: HWND, mut input: Value) -> io::Result<Value> {
    match input["action"].as_str() {
        Some("export") => {
            let Some(path) = options::file_dialog(hwnd, FileKind::Export)? else {
                return Ok(Value::Null);
            };
            let text = input["text"]
                .as_str()
                .ok_or_else(|| io::Error::other("没有可导出的配置"))?;
            std::fs::write(path, text)?;
            Ok(Value::Bool(true))
        }
        Some("import") => {
            let Some(path) = options::file_dialog(hwnd, FileKind::Import)? else {
                return Ok(Value::Null);
            };
            input["file"] = json!(path);
            studio::request(input)
        }
        _ => studio::request(input),
    }
}

fn set_title_theme(hwnd: HWND, dark: bool) {
    // Match the WebView background while retaining the native caption and snap menu.
    let background = if dark { 0x202020 } else { 0xf6f6f6 };
    for (attribute, value) in [
        (DWMWA_USE_IMMERSIVE_DARK_MODE, i32::from(dark)),
        (DWMWA_CAPTION_COLOR, background),
    ] {
        unsafe {
            DwmSetWindowAttribute(
                hwnd,
                attribute as u32,
                (&value as *const i32).cast(),
                size_of::<i32>() as u32,
            );
        }
    }
}

fn initialize(
    hwnd: HWND,
    web: &ICoreWebView2,
    tx: mpsc::Sender<Event>,
    html: &str,
) -> windows::core::Result<()> {
    unsafe {
        let settings = web.Settings()?;
        settings.SetAreDevToolsEnabled(false)?;
        settings.SetAreDefaultContextMenusEnabled(false)?;
        settings.SetIsStatusBarEnabled(false)?;
        settings.SetIsZoomControlEnabled(false)?;
        let mut token = 0;
        web.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(|_, args| {
                if let Some(a) = args {
                    a.SetHandled(true)?;
                }
                Ok(())
            })),
            &mut token,
        )?;
        let mut loaded = false;
        web.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                if let Some(a) = args {
                    let mut p = PWSTR::null();
                    a.Uri(&mut p)?;
                    let uri = CoTaskMemPWSTR::from(p).to_string();
                    if loaded || (uri != "about:blank" && !uri.starts_with("data:text/html")) {
                        a.SetCancel(true)?;
                    } else {
                        loaded = true;
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;
        web.add_WebMessageReceived(
            &WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
                let Some(a) = args else { return Ok(()) };
                let mut p = PWSTR::null();
                a.Source(&mut p)?;
                if CoTaskMemPWSTR::from(p).to_string() != "about:blank" {
                    return Ok(());
                }
                let mut data = PWSTR::null();
                a.WebMessageAsJson(&mut data)?;
                let s = CoTaskMemPWSTR::from(data).to_string();
                if let Ok(input) = serde_json::from_str::<Value>(&s) {
                    match input["action"].as_str() {
                        Some("theme") => {
                            set_title_theme(hwnd, input["dark"] == true);
                            return Ok(());
                        }
                        Some("dirty") => {
                            DIRTY.set(input["value"] == true);
                            return Ok(());
                        }
                        Some("save") => SAVING.set(true),
                        _ => (),
                    }
                    // Dispatch file dialogs outside the COM callback to avoid nested WebView2 calls.
                    if tx.send(Event::Request(input)).is_ok() {
                        PostMessageW(hwnd, DISPATCH, 0, 0);
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;
        web.NavigateToString(PCWSTR(wide(html).as_ptr()))
    }
}

fn show(hwnd: HWND, html: &str) -> io::Result<()> {
    let controller = create_controller(hwnd).map_err(io::Error::other)?;
    CONTROLLER.with(|slot| slot.replace(Some(controller.clone())));
    let web = unsafe { controller.CoreWebView2() }.map_err(io::Error::other)?;
    let (tx, rx) = mpsc::channel();
    resize(hwnd, &controller).map_err(io::Error::other)?;
    initialize(hwnd, &web, tx.clone(), html).map_err(io::Error::other)?;
    unsafe {
        controller.SetIsVisible(true).map_err(io::Error::other)?;
        ShowWindow(hwnd, SW_SHOW);
        if IsWindowVisible(hwnd) == 0 {
            ShowWindow(hwnd, SW_SHOW);
        }
        SetForegroundWindow(hwnd);
    }
    let mut msg = MSG::default();
    loop {
        match unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) } {
            -1 => return Err(io::Error::last_os_error()),
            0 => return Ok(()),
            _ => (),
        }
        if msg.message != DISPATCH || msg.hwnd != hwnd {
            unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            continue;
        }
        while let Ok(event) = rx.try_recv() {
            let reply = match event {
                Event::Response(value) => value,
                Event::Request(input) => {
                    let id = input["id"].clone();
                    if matches!(
                        input["action"].as_str(),
                        Some("apps" | "status" | "inspect")
                    ) {
                        let dest = hwnd as usize;
                        let channel = tx.clone();
                        std::thread::spawn(move || {
                            if channel
                                .send(Event::Response(response(id, studio::request(input))))
                                .is_ok()
                            {
                                unsafe {
                                    PostMessageW(dest as HWND, DISPATCH, 0, 0);
                                }
                            }
                        });
                        continue;
                    }
                    let saving = input["action"] == "save";
                    let result = handle(hwnd, input);
                    if saving {
                        SAVING.set(false);
                    }
                    response(id, result)
                }
            };
            unsafe { web.PostWebMessageAsJson(PCWSTR(wide(reply.to_string()).as_ptr())) }
                .map_err(io::Error::other)?;
        }
    }
}

pub fn run(group: u32, dark: bool) -> io::Result<()> {
    let html = page(group, dark);
    unsafe {
        let hr = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
        if hr < 0 {
            return Err(io::Error::other("设置窗口 COM 初始化失败"));
        }
        let instance = GetModuleHandleW(null());
        let class = WNDCLASSW {
            hInstance: instance,
            lpfnWndProc: Some(proc),
            lpszClassName: CLASS,
            hIcon: LoadIconW(instance, 101 as *const u16),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            ..Default::default()
        };
        RegisterClassW(&class);
        let mut cursor = POINT::default();
        GetCursorPos(&mut cursor);
        let monitor = MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST);
        let area = work_area(monitor);
        let mut dpi = GetDpiForSystem();
        let mut y = dpi;
        GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut y);
        let (width, height) = window_size(area, dpi as i32, 980, 700);
        let hwnd = CreateWindowExW(
            0,
            CLASS,
            w!("TrayHome"),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            (area.left + area.right - width) / 2,
            (area.top + area.bottom - height) / 2,
            width,
            height,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        let result = if hwnd.is_null() {
            Err(io::Error::last_os_error())
        } else {
            set_title_theme(hwnd, dark);
            let result = show(hwnd, &html);
            if let Some(c) = CONTROLLER.with(|slot| slot.take()) {
                let _ = c.Close();
            }
            if IsWindow(hwnd) != 0 {
                DestroyWindow(hwnd);
                let mut m = MSG::default();
                PeekMessageW(&mut m, null_mut(), WM_QUIT, WM_QUIT, PM_REMOVE);
            }
            result
        };
        CoUninitialize();
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sizing_respects_dpi_and_secondary_work_area() {
        let area = RECT { left: -1366, top: 0, right: 0, bottom: 728 };
        assert_eq!(window_size(area, 96, 980, 700), (980, 655));
        assert_eq!(window_size(area, 144, 980, 700), (1229, 655));
        assert_eq!(window_size(area, 192, 600, 420), (1200, 655));
    }

    #[test]
    fn settings_are_embedded() {
        let html = page(87, true);
        assert!(html.contains(r#"<html lang="zh-CN" class="dark">"#));
        assert!(html.contains("initial=87,"));
        assert!(html.contains(env!("CARGO_PKG_VERSION")));
        assert!(html.contains("function bindIconName("));
        assert!(
            !html.contains("/*APP*/")
                && !html.contains("/*STYLE*/")
                && !html.contains("/*ACCENT*/")
        );
    }
    #[test]
    fn replies_preserve_request_ids_and_json() {
        let value = json!({"label":"音乐🎵","id":3});
        assert_eq!(
            response(json!(19), Ok(value.clone())),
            json!({"id":19,"result":value})
        );
        assert_eq!(
            response(json!(5), Err(io::Error::other("取消"))),
            json!({"id":5,"error":"取消"})
        );
    }
}
