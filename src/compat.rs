//! Out-of-process fallback for Win32 notification toolbars and unrecognized XAML layouts.
use crate::{
    overflow::{self, api::*},
    protocol::*,
    send,
    settings::{GroupId, Store},
    verify_explorer,
};
use std::{io, ptr::null_mut};
use trayhome_shell::identity::RegistryIcons;
use windows_core::{HRESULT, Interface};
use windows_sys::Win32::{
    Foundation::HWND,
    System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize},
    UI::WindowsAndMessaging::*,
};
use windows_sys::core::w;

fn child(parent: HWND, class: &str) -> HWND {
    if parent.is_null() {
        return null_mut();
    }
    unsafe { FindWindowExW(parent, null_mut(), wide(class).as_ptr(), std::ptr::null()) }
}
fn classic(tray: HWND) -> bool {
    let notify = child(tray, "TrayNotifyWnd");
    !child(child(notify, "SysPager"), "ToolbarWindow32").is_null()
        || !child(notify, "ToolbarWindow32").is_null()
}
pub fn native() -> bool {
    taskbar()
        .ok()
        .and_then(|(_, pid, tid)| endpoint(pid, tid))
        .and_then(|w| send(w, STATUS).ok())
        == Some(1)
}
pub fn enable() -> io::Result<&'static str> {
    let (tray, pid, tid) = taskbar()?;
    verify_explorer(pid)?;
    if let Some(window) = endpoint(pid, tid)
        && send(window, VERSION)? != PROTOCOL_VERSION
    {
        return Err(io::Error::other(
            "资源管理器仍加载着旧版 TrayHome。资源管理器重新启动后可启用新版。",
        ));
    }
    if classic(tray) && !native() {
        return Ok("TrayHome 已启用兼容菜单");
    }
    match crate::shell_command(ENABLE) {
        Ok(message) => Ok(message),
        Err(err) if err.kind() == io::ErrorKind::Unsupported => {
            if let Some(window) = endpoint(pid, tid) {
                if send(window, VERSION)? != PROTOCOL_VERSION {
                    return Err(err);
                }
                let state = send(window, STATUS)?;
                if state == 1 {
                    return Ok("TrayHome 已启用");
                }
                if state as u32 == 0x80070490 {
                    // An incomplete XAML tree may finish populating after the initial wait.
                    if send(window, RETRY_LAYOUT)? == 1 {
                        return Ok("TrayHome 已启用");
                    }
                } else {
                    send(window, DISABLE)?;
                }
            }
            eprintln!("原生连接失败，使用兼容菜单。{err}");
            Ok("TrayHome 已启用兼容菜单")
        }
        Err(err) => Err(err),
    }
}

struct Apartment;
impl Apartment {
    fn new() -> io::Result<Self> {
        HRESULT(unsafe { CoInitializeEx(std::ptr::null(), COINIT_MULTITHREADED as u32) })
            .ok()
            .map_err(io::Error::other)?;
        Ok(Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}
struct Icon {
    name: String,
    element: IUIAutomationElement,
    key: Option<String>,
}
fn is_icon(id: &str, toolbar: bool, control: i32) -> bool {
    id == "NotifyItemIcon" || (toolbar && control == 50000 && id != "SystemTrayIcon")
}
fn scan() -> io::Result<Vec<Icon>> {
    let (tray, pid, _) = taskbar()?;
    verify_explorer(pid)?;
    let automation = overflow::automation().map_err(io::Error::other)?;
    let walker = unsafe {
        if classic(tray) {
            automation.RawViewWalker()
        } else {
            automation.ControlViewWalker()
        }
    }
    .map_err(io::Error::other)?;
    let mut icons = Vec::new();
    let mut budget = 1024;
    for (window, is_old) in [
        (tray, false),
        (
            unsafe { FindWindowW(w!("NotifyIconOverflowWindow"), std::ptr::null()) },
            true,
        ),
        (
            unsafe { FindWindowW(w!("TopLevelWindowForOverflowXamlIsland"), std::ptr::null()) },
            false,
        ),
    ] {
        if window.is_null() {
            continue;
        }
        let mut owner = 0;
        unsafe { GetWindowThreadProcessId(window, &mut owner) };
        if owner != pid {
            continue;
        }
        let Ok(root) = (unsafe { automation.ElementFromHandle(window) }) else {
            continue;
        };
        let mut stack = vec![(root, is_old, false, 0)];
        while let Some((node, notify, toolbar, depth)) = stack.pop() {
            if budget == 0 {
                break;
            }
            budget -= 1;
            unsafe {
                if node.CurrentProcessId().ok() != Some(pid as i32) {
                    continue;
                }
                let class = node
                    .CurrentClassName()
                    .map(|s| String::from_utf16_lossy(&s))
                    .unwrap_or_default();
                if class.starts_with("Taskbar.TaskList") || class == "MSTaskSwWClass" {
                    continue;
                }
                let notify = notify || class == "TrayNotifyWnd" || class == "SysPager";
                let id = node
                    .CurrentAutomationId()
                    .map(|s| String::from_utf16_lossy(&s))
                    .unwrap_or_default();
                if is_icon(&id, toolbar, node.CurrentControlType().unwrap_or_default()) {
                    let name = node
                        .CurrentName()
                        .map(|s| String::from_utf16_lossy(&s).trim().to_owned())
                        .unwrap_or_default();
                    if !name.is_empty() && name != "TrayHome 设置" {
                        icons.push(Icon {
                            name,
                            element: node,
                            key: None,
                        });
                    }
                    continue;
                }
                if depth >= 16 {
                    continue;
                }
                let toolbar = toolbar || (notify && class == "ToolbarWindow32");
                let mut next = walker.GetFirstChildElement(&node);
                for _ in 0..256 {
                    let Ok(el) = next else { break };
                    next = walker.GetNextSiblingElement(&el);
                    stack.push((el, notify, toolbar, depth + 1));
                }
            }
        }
    }
    let registry = RegistryIcons::read();
    let keys: Vec<_> = icons
        .iter()
        .map(|icon| {
            registry
                .identify(&icon.name)
                .map(|identity| identity.stable)
                .unwrap_or_else(|| format!("uia:{}", icon.name))
        })
        .collect();
    for (i, icon) in icons.iter_mut().enumerate() {
        if keys.iter().filter(|k| **k == keys[i]).count() == 1 {
            icon.key = Some(keys[i].clone())
        }
    }
    Ok(icons)
}

pub fn probe() -> io::Result<String> {
    let _com = Apartment::new()?;
    let (tray, _, _) = taskbar()?;
    let icons = scan()?;
    Ok(format!(
        "{}\n经典工具栏 {}\nUI Automation 应用图标 {}，可唯一识别 {}",
        crate::status()?,
        classic(tray),
        icons.len(),
        icons.iter().filter(|i| i.key.is_some()).count()
    ))
}

enum Action {
    Open(usize),
    Move(String, Option<GroupId>),
    Remove(GroupId, String),
}
fn label(s: &str) -> String {
    s.replace('&', "&&").replace(['\r', '\n', '\t'], " ")
}
fn submenu(parent: HMENU, title: &str) -> io::Result<HMENU> {
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return Err(io::Error::last_os_error());
        }
        if AppendMenuW(parent, MF_POPUP, menu as usize, wide(label(title)).as_ptr()) == 0 {
            DestroyMenu(menu);
            return Err(io::Error::last_os_error());
        }
        Ok(menu)
    }
}
fn item(menu: HMENU, actions: &mut Vec<Action>, title: &str, action: Action) {
    actions.push(action);
    unsafe {
        AppendMenuW(menu, MF_STRING, actions.len(), wide(label(title)).as_ptr());
    }
}
fn invoke(icon: &Icon) -> windows_core::Result<()> {
    unsafe {
        if let Ok(pattern) = icon
            .element
            .GetCurrentPattern(10000)
            .and_then(|p| p.cast::<IUIAutomationInvokePattern>())
        {
            return pattern.Invoke().ok();
        }
        icon.element
            .GetCurrentPattern(10018)?
            .cast::<IUIAutomationLegacyIAccessiblePattern>()?
            .DoDefaultAction()
            .ok()
    }
}

pub fn inventory() -> io::Result<Vec<(String, String)>> {
    let _com = Apartment::new()?;
    Ok(scan()?
        .into_iter()
        .filter_map(|i| Some((i.key?, i.name)))
        .collect())
}
pub fn menu() -> io::Result<String> {
    group_menu(None)
}
pub fn group_menu(filter: Option<GroupId>) -> io::Result<String> {
    let _com = Apartment::new()?;
    let icons = scan()?;
    let store = Store::local()?;
    let settings = store.read()?;
    let mut actions = Vec::new();
    let owner = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("STATIC"),
            w!("TrayHome"),
            WS_POPUP,
            0,
            0,
            1,
            1,
            null_mut(),
            null_mut(),
            null_mut(),
            std::ptr::null(),
        )
    };
    if owner.is_null() {
        return Err(io::Error::last_os_error());
    }
    let root = unsafe { CreatePopupMenu() };
    let selected = (|| -> io::Result<usize> {
        if root.is_null() {
            return Err(io::Error::last_os_error());
        }
        let group_of = |icon: &Icon| {
            icon.key
                .as_ref()
                .and_then(|k| settings.placements.get(k))
                .copied()
                .or_else(|| settings.automatic(icon.key.as_deref()?, &icon.name))
        };
        for group in &settings.groups {
            if filter.is_some_and(|f| f != group.id) {
                continue;
            }
            let sub = if filter.is_some() {
                root
            } else {
                submenu(root, &group.name)?
            };
            for (i, icon) in icons
                .iter()
                .enumerate()
                .filter(|(_, icon)| group_of(icon) == Some(group.id))
            {
                item(sub, &mut actions, &icon.name, Action::Open(i));
            }
            unsafe {
                AppendMenuW(sub, MF_SEPARATOR, 0, std::ptr::null());
            }
            item(
                sub,
                &mut actions,
                "删除此分组…",
                Action::Remove(group.id, group.name.clone()),
            );
        }
        if filter.is_none() {
            let free = submenu(root, "未分组")?;
            let assign = submenu(root, "分配图标")?;
            for (i, icon) in icons.iter().enumerate() {
                if group_of(icon).is_none() {
                    item(free, &mut actions, &icon.name, Action::Open(i))
                }
                let Some(key) = &icon.key else { continue };
                let sub = submenu(assign, &icon.name)?;
                for group in &settings.groups {
                    item(
                        sub,
                        &mut actions,
                        &group.name,
                        Action::Move(key.clone(), Some(group.id)),
                    );
                }
                item(
                    sub,
                    &mut actions,
                    "移出分组",
                    Action::Move(key.clone(), None),
                );
            }
        }
        unsafe {
            if icons.is_empty() {
                AppendMenuW(root, MF_GRAYED, 0, w!("未发现图标，请先展开隐藏区"));
            }
            if settings.groups.is_empty() {
                AppendMenuW(root, MF_GRAYED, 0, w!("请先右键软件图标新建分组"));
            }
            let mut pt = Default::default();
            GetCursorPos(&mut pt);
            SetForegroundWindow(owner);
            Ok(TrackPopupMenu(
                root,
                TPM_RETURNCMD | TPM_RIGHTBUTTON,
                pt.x,
                pt.y,
                0,
                owner,
                std::ptr::null(),
            ) as usize)
        }
    })();
    unsafe {
        DestroyMenu(root);
        DestroyWindow(owner);
    }
    let selected = selected?;
    if selected == 0 || selected > actions.len() {
        return Ok(String::new());
    }
    match actions.swap_remove(selected - 1) {
        Action::Open(i) => invoke(&icons[i])
            .map_err(|_| io::Error::other("此图标不支持自动调用，请使用原托盘图标。"))?,
        Action::Move(key, group) => {
            store.update(|s| s.move_icon(key, group))?;
            crate::reload_profile();
        }
        Action::Remove(id, name) => {
            if unsafe {
                MessageBoxW(
                    null_mut(),
                    wide(format!("删除分组「{name}」并清除其分组记录？")).as_ptr(),
                    w!("TrayHome"),
                    MB_YESNO | MB_DEFBUTTON2,
                )
            } == IDYES
            {
                store.update(|s| {
                    if s.groups.iter().any(|g| g.id == id && g.name == name) {
                        s.remove(id)
                    }
                    Ok(())
                })?;
                crate::reload_profile();
            }
        }
    }
    Ok(String::new())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_only_accepts_toolbar_buttons() {
        assert!(is_icon("", true, 50000));
        assert!(!is_icon("", false, 50000));
        assert!(!is_icon("", true, 50020));
    }
    #[test]
    fn xaml_excludes_system_controls() {
        assert!(is_icon("NotifyItemIcon", false, 50000));
        assert!(!is_icon("SystemTrayIcon", true, 50000));
        assert!(!is_icon("TrayHome.Group", false, 50000));
    }
    #[test]
    fn menu_text_escapes_accelerators() {
        assert_eq!(label("A&B\tC"), "A&&B C");
    }
}
