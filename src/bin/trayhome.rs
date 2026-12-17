#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use trayhome_shell::{protocol, settings};

#[path = "../compat.rs"]
mod compat;
#[path = "../icon_import.rs"]
mod icon_import;
#[path = "../options.rs"]
mod options;
#[path = "../overflow.rs"]
mod overflow;
#[path = "../resident.rs"]
mod resident;
#[path = "../studio.rs"]
mod studio;
#[path = "../webview.rs"]
mod webview;

use std::env;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    CloseHandle, FreeLibrary, HWND, INVALID_HANDLE_VALUE, WPARAM,
};
use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, MODULEENTRY32W, Module32FirstW, Module32NextW, TH32CS_SNAPMODULE,
};
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    MB_ICONERROR, MB_OK, MessageBoxW, SMTO_ABORTIFHUNG, SMTO_BLOCK, SendMessageTimeoutW,
};
use windows_sys::core::{GUID, PCWSTR, w};

const SHELL_DLL: &str = "trayhome_shell.dll";

fn main() -> std::process::ExitCode {
    let mut args = env::args().skip(1);
    let first = args.next();
    if first.is_some() && !cfg!(debug_assertions) {
        unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
    }
    let group = if matches!(
        first.as_deref(),
        Some("--settings" | "--rename-group" | "--group")
    ) {
        args.next()
    } else {
        None
    };
    if args.next().is_some() {
        eprintln!("TrayHome 一次接收一个命令。使用 --help 查看命令。");
        return std::process::ExitCode::FAILURE;
    }
    match run(first.as_deref(), group.as_deref()) {
        Ok(reply) => {
            println!("{reply}");
            std::process::ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("TrayHome：{error}");
            if first.is_none() || first.as_deref() == Some("--menu") {
                let error = protocol::wide(error.to_string());
                unsafe {
                    MessageBoxW(
                        std::ptr::null_mut(),
                        error.as_ptr(),
                        w!("TrayHome"),
                        MB_OK | MB_ICONERROR,
                    );
                }
            }
            std::process::ExitCode::FAILURE
        }
    }
}

fn run(argument: Option<&str>, group: Option<&str>) -> io::Result<String> {
    use protocol::*;

    match argument {
        None | Some("--start") => {
            let store = prepare_profile()?;
            let state = compat::enable()?;
            resident::start()?;
            if store.read()?.auto_start {
                options::autostart(true)?;
            }
            Ok(state.into())
        }
        Some("--resident") => resident::run(false).map(|()| String::new()),
        Some("--autostart") => {
            prepare_profile()?;
            resident::run(true).map(|()| String::new())
        }
        Some("--stop") => {
            resident::stop()?;
            if taskbar().is_ok() {
                shell_command(DISABLE)?;
            }
            Ok("TrayHome 已停用".into())
        }

        Some("--group") => compat::group_menu(Some(group_id(group.unwrap_or(""))?)),
        Some("--settings") => {
            let selected = group.map(group_id).transpose()?;
            studio::open(selected).or_else(|_| options::run(prepare_profile()?, selected))?;
            Ok(String::new())
        }
        Some("--new-group") => options::new_group(prepare_profile()?).map(|()| String::new()),
        Some("--rename-group") => {
            let group = group.ok_or_else(|| io::Error::other("缺少分组编号"))?;
            options::rename_group(prepare_profile()?, group_id(group)?).map(|()| String::new())
        }
        Some("--status") => status(),
        Some("--probe") => compat::probe(),
        Some("--menu") => compat::menu(),
        Some("--inspect") => shell_command(INSPECT).map(str::to_owned),
        Some("--version") => Ok(concat!("TrayHome ", env!("CARGO_PKG_VERSION")).into()),
        Some("--help") => Ok(
            "TrayHome [--start | --stop | --status | --settings | --inspect | --probe | --menu | --version]".into(),
        ),
        Some(argument) => Err(io::Error::other(format!("未知参数 {argument}"))),
    }
}

fn group_id(value: &str) -> io::Result<settings::GroupId> {
    value
        .parse()
        .ok()
        .filter(|id| *id != 0)
        .ok_or_else(|| io::Error::other("分组编号无效"))
}

fn prepare_profile() -> io::Result<settings::Store> {
    let store = settings::Store::local()?;
    if !store.path.exists() {
        if let Some(dll) = protocol::taskbar()
            .ok()
            .and_then(|(_, pid, _)| loaded_dll(pid))
        {
            store.migrate(&dll.with_file_name("trayhome.json"))?;
        }
        store.migrate(&env::current_exe()?.with_file_name("trayhome.json"))?;
    }
    Ok(store)
}

fn loaded_dll(pid: u32) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPMODULE, pid) };
    if snapshot == INVALID_HANDLE_VALUE {
        return None;
    }
    let mut module = MODULEENTRY32W {
        dwSize: std::mem::size_of::<MODULEENTRY32W>() as u32,
        ..Default::default()
    };
    let mut next = unsafe { Module32FirstW(snapshot, &mut module) };
    let mut found = None;
    while next != 0 {
        use std::ffi::OsString;
        let name = OsString::from_wide(
            module
                .szModule
                .split(|value| *value == 0)
                .next()
                .unwrap_or_default(),
        );
        if name.to_string_lossy().eq_ignore_ascii_case(SHELL_DLL) {
            found = Some(
                OsString::from_wide(
                    module
                        .szExePath
                        .split(|value| *value == 0)
                        .next()
                        .unwrap_or_default(),
                )
                .into(),
            );
            break;
        }
        next = unsafe { Module32NextW(snapshot, &mut module) };
    }
    unsafe { CloseHandle(snapshot) };
    found
}

fn status() -> io::Result<String> {
    use protocol::*;
    let (_, pid, tid) = taskbar()?;
    let controller = endpoint(pid, tid);
    let version = controller.and_then(|window| send(window, VERSION).ok());
    let runtime = match version {
        Some(PROTOCOL_VERSION) => env!("CARGO_PKG_VERSION"),
        Some(_) => "其他版本",
        None => "未连接",
    };
    let active = match controller.and_then(|window| send(window, STATUS).ok()) {
        Some(1) => "已启用",
        Some(BUSY) => "正在连接",
        Some(0) | None if !resident::window().is_null() => "兼容菜单可用",
        Some(0) | None => "已停用",
        _ => "任务栏连接失败",
    };
    let dll = loaded_dll(pid)
        .map(|path| path.display().to_string())
        .unwrap_or_else(|| "未加载".into());
    let config = settings::Store::local()?.path;
    let conflict = if version.is_some_and(|version| version != PROTOCOL_VERSION) {
        "\n版本不一致。请在资源管理器重新启动后启用本版本。"
    } else {
        ""
    };
    Ok(format!(
        "TrayHome {active}\n启动器 {}\n运行版本 {runtime}\nDLL {dll}\n配置 {}{conflict}",
        env!("CARGO_PKG_VERSION"),
        config.display()
    ))
}

fn shell_command(command: WPARAM) -> io::Result<&'static str> {
    use protocol::*;
    let (_, process, thread) = taskbar()?;
    verify_explorer(process)?;

    let window = match endpoint(process, thread) {
        Some(window) => window,
        None if matches!(command, STATUS | DISABLE) => return Ok("TrayHome 已停用"),
        None => {
            let module = env::current_exe()?
                .with_file_name(SHELL_DLL)
                .canonicalize()?;
            connect(process, thread, &module)?
        }
    };

    if command != DISABLE && send(window, VERSION)? != PROTOCOL_VERSION {
        return Err(io::Error::other(
            "资源管理器仍加载着旧版 TrayHome。资源管理器重新启动后可启用新版。",
        ));
    }
    if matches!(command, ENABLE | INSPECT) {
        wait_until_ready(window)?;
    }
    let mut reply = send(window, command)?;
    if command == ENABLE && reply == 1 {
        reply = wait_until_ready(window)?;
        for delay in [120, 250, 500, 900] {
            if reply as u32 != 0x80070490 {
                break;
            }
            std::thread::sleep(Duration::from_millis(delay));
            if send(window, STATUS)? == 1 {
                reply = 1;
                break;
            }
            if send(window, ENABLE)? != 1 {
                break;
            }
            reply = wait_until_ready(window)?;
        }
        if reply == 1 {
            overflow::warm(window, process);
        }
    }
    match (command, reply) {
        (STATUS, BUSY) => Ok("TrayHome 正在连接任务栏"),
        (STATUS, 0) => Ok("TrayHome 已停用"),
        (STATUS | ENABLE, 1) => Ok("TrayHome 已启用"),
        (DISABLE, 1) => Ok("TrayHome 已停用"),
        (INSPECT, 1) => Ok("已记录任务栏控件树"),
        (ENABLE, code)
            if matches!(
                code as u32,
                0x80070490
                    | 0x80070032
                    | 0x80004002
                    | 0x80040154
                    | 0x8000000F
                    | 0x802B000A
                    | 0x80004001
            ) =>
        {
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                format!("任务栏布局不兼容 0x{:08X}", code as u32),
            ))
        }
        (_, reply) => Err(io::Error::other(format!(
            "任务栏返回错误 0x{:08X}",
            reply as u32
        ))),
    }
}

fn reload_profile() {
    resident::refresh_keys();
    reload_shell();
}
fn reload_shell() {
    if let Ok((_, process, thread)) = protocol::taskbar()
        && let Some(window) = protocol::endpoint(process, thread)
        && send(window, protocol::VERSION).ok() == Some(protocol::PROTOCOL_VERSION)
    {
        let _ = send(window, protocol::RELOAD);
        let window = window as usize;
        let _ = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            overflow::warm(window as HWND, process);
        });
    }
}

fn wait_until_ready(window: HWND) -> io::Result<isize> {
    let limit = Instant::now() + Duration::from_secs(5);
    loop {
        let status = send(window, protocol::STATUS)?;
        if status != protocol::BUSY {
            return Ok(status);
        }
        if Instant::now() >= limit {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "等待任务栏初始化超时",
            ));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn verify_explorer(pid: u32) -> io::Result<()> {
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    let mut path = [0; 1024];
    let mut len = path.len() as u32;
    let ok = unsafe {
        QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, path.as_mut_ptr(), &mut len)
    };
    let result = if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        let observed = String::from_utf16_lossy(&path[..len as usize]);
        let expected = env::var("SystemRoot").unwrap_or_default() + "\\explorer.exe";
        if observed.eq_ignore_ascii_case(&expected) {
            Ok(())
        } else {
            Err(io::Error::other("主任务栏由其他进程提供"))
        }
    };
    unsafe { CloseHandle(handle) };
    result
}

fn connect(process: u32, thread: u32, module: &Path) -> io::Result<HWND> {
    let mut last = None;
    let mut connected = false;
    for connection in 1..=12 {
        match std::thread::scope(|scope| {
            scope
                .spawn(|| connect_once(process, module, connection))
                .join()
        }) {
            Ok(Ok(())) => {
                connected = true;
                let limit = Instant::now() + Duration::from_millis(1_750);
                while Instant::now() < limit {
                    if let Some(window) = protocol::endpoint(process, thread) {
                        return Ok(window);
                    }
                    std::thread::sleep(Duration::from_millis(40));
                }
            }
            Ok(Err(error)) => last = Some(error),
            Err(_) => return Err(io::Error::other("无法运行 XAML 连接线程")),
        }
    }
    if connected {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "XAML 诊断已连接，但未发现本机支持的主通知区域",
        ));
    }
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        last.unwrap_or_else(|| io::Error::other("找不到 XAML 连接")),
    ))
}

fn send(window: HWND, command: WPARAM) -> io::Result<isize> {
    let message = protocol::control_message();
    if message == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut reply = 0;
    let delivered = unsafe {
        SendMessageTimeoutW(
            window,
            message,
            command,
            0,
            SMTO_ABORTIFHUNG | SMTO_BLOCK,
            2_500,
            &mut reply,
        )
    };
    if delivered == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(reply as isize)
}

fn connect_once(process: u32, module: &Path, connection: u8) -> io::Result<()> {
    type Initialize = unsafe extern "system" fn(PCWSTR, u32, PCWSTR, PCWSTR, GUID, PCWSTR) -> i32;

    let xaml = unsafe {
        LoadLibraryExW(
            w!("Windows.UI.Xaml.dll"),
            std::ptr::null_mut(),
            LOAD_LIBRARY_SEARCH_SYSTEM32,
        )
    };
    if xaml.is_null() {
        return Err(io::Error::last_os_error());
    }
    let export = unsafe { GetProcAddress(xaml, c"InitializeXamlDiagnosticsEx".as_ptr().cast()) };
    let result = if let Some(export) = export {
        // Load the documented API from the system XAML runtime that hosts the taskbar.
        let initialize = unsafe {
            std::mem::transmute::<unsafe extern "system" fn() -> isize, Initialize>(export)
        };
        let name = protocol::wide(format!("VisualDiagConnection{connection}"));
        let module = protocol::wide(module);
        let hr = unsafe {
            initialize(
                name.as_ptr(),
                process,
                std::ptr::null(),
                module.as_ptr(),
                GUID::from_u128(protocol::CLSID_ID),
                std::ptr::null(),
            )
        };
        if hr >= 0 {
            Ok(())
        } else {
            Err(io::Error::other(format!(
                "XAML Diagnostics 0x{:08X}",
                hr as u32
            )))
        }
    } else {
        Err(io::Error::last_os_error())
    };
    unsafe { FreeLibrary(xaml) };
    result
}
