use crate::{
    compat, options, prepare_profile, reload_shell,
    settings::{GroupId, Settings},
};
use serde_json::{Value, json};
use std::io;
use trayhome_shell::identity::RegistryIcons;

pub fn open(id: Option<GroupId>) -> io::Result<()> {
    let theme = prepare_profile()?.read()?.theme;
    crate::webview::run(id.unwrap_or_default(), options::dark_mode(theme))
}

pub fn request(input: Value) -> io::Result<Value> {
    let store = prepare_profile()?;
    let action = input["action"].as_str().unwrap_or_default();
    let result = match action {
        "load" => json!(store.read()?),
        "inspect" => {
            use crate::protocol::*;
            let (_, pid, tid) = taskbar()?;
            let window = endpoint(pid, tid)
                .ok_or_else(|| io::Error::other("未连接任务栏，请先启动 TrayHome"))?;
            if crate::send(window, VERSION)? != PROTOCOL_VERSION {
                return Err(io::Error::other(
                    "Explorer 仍在使用其他版本，请先重启资源管理器并启动新版",
                ));
            }
            let path = crate::loaded_dll(pid)
                .ok_or_else(|| io::Error::other("未找到已加载的托盘 DLL"))?
                .with_file_name("trayhome-tree.txt");
            if crate::send(window, INSPECT)? != 1 {
                return Err(io::Error::other("无法导出控件树，请检查程序目录写入权限"));
            }
            json!(path.display().to_string())
        }
        "apps" => {
            let apps = compat::inventory()?;
            let registry = RegistryIcons::read();
            let mut labels = registry.labels();
            let s = store.read()?;
            labels.retain(|k, n| {
                s.placements.contains_key(k)
                    || s.excluded.contains(k)
                    || s.automatic(k, n).is_some()
            });
            let mut rows = vec![];
            for (key, name) in apps {
                let aliases: Vec<_> = registry
                    .identify(&name)
                    .filter(|id| id.stable == key)
                    .map(|i| i.keys().map(str::to_owned).collect())
                    .unwrap_or_else(|| vec![key.clone()]);
                rows.push(json!([key, name, aliases]));
            }
            json!({"rows":rows,"labels":labels})
        }
        "status" => json!(format!(
            "{}\n{}\n{}",
            crate::webview::os_version(),
            compat::probe()?,
            if compat::native() {
                "原生托盘模式"
            } else if crate::resident::window().is_null() {
                "后台未运行"
            } else {
                "兼容菜单模式"
            }
        )),
        "history" => json!(
            store
                .history()?
                .iter()
                .filter_map(|p| p.file_name()?.to_str())
                .collect::<Vec<_>>()
        ),
        "restore" => {
            let path = store
                .history()?
                .into_iter()
                .find(|p| p.file_name().and_then(|n| n.to_str()) == input["file"].as_str())
                .ok_or_else(|| io::Error::other("备份已过期，请刷新"))?;
            json!(Settings::from_file(&path)?)
        }
        "import" => json!(Settings::from_file(std::path::Path::new(
            input["file"].as_str().unwrap_or_default()
        ))?),
        "save" => {
            let next: Settings = serde_json::from_value(input["data"].clone())?;
            next.validate()?;
            let old: Settings = serde_json::from_value(input["base"].clone())?;
            let changed = old.auto_start != next.auto_start;
            let saved = store.update(|s| {
                if s != &old {
                    return Err(io::Error::other("其他窗口已修改配置，请重新载入后再编辑"));
                }
                if changed {
                    options::autostart(next.auto_start)?;
                }
                *s = next;
                Ok(())
            });
            if saved.is_err() && changed && store.read().is_ok_and(|s| s == old) {
                let _ = options::autostart(old.auto_start);
            }
            let saved = saved?;
            reload_shell();
            json!({"data":saved,"failed":crate::resident::refresh_keys()})
        }
        _ => return Err(io::Error::other("未知设置操作")),
    };
    Ok(result)
}
