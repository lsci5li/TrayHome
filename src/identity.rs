use windows_sys::Win32::Foundation::{ERROR_NO_MORE_ITEMS, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::*;
use windows_sys::core::{PCWSTR, w};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IconIdentity {
    pub stable: String,
    aliases: Vec<String>,
}

impl IconIdentity {
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.stable.as_str()).chain(self.aliases.iter().map(String::as_str))
    }
}

struct Record {
    subkey: String,
    label: String,
    title: String,
    executable: String,
    key: String,
}

#[derive(Default)]
pub struct RegistryIcons(Vec<Record>);

impl RegistryIcons {
    pub fn read() -> Self {
        let mut root = std::ptr::null_mut();
        let opened = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                w!("Control Panel\\NotifyIconSettings"),
                0,
                KEY_READ,
                &mut root,
            )
        };
        if opened != ERROR_SUCCESS {
            return Self::default();
        }
        let root = RegistryKey(root);
        let mut records = Vec::new();
        for index in 0..2048 {
            let mut name = [0_u16; 256];
            let mut len = name.len() as u32;
            let status = unsafe {
                RegEnumKeyExW(
                    root.0,
                    index,
                    name.as_mut_ptr(),
                    &mut len,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            };
            if status == ERROR_NO_MORE_ITEMS {
                break;
            }
            if status != ERROR_SUCCESS {
                continue;
            }
            let subkey = String::from_utf16_lossy(&name[..len as usize]);
            let tool_tip =
                read_string(root.0, name.as_ptr(), w!("InitialTooltip")).unwrap_or_default();
            let path = read_string(root.0, name.as_ptr(), w!("ExecutablePath"))
                .unwrap_or_default()
                .trim()
                .trim_start_matches(r"\\?\")
                .replace('/', "\\")
                .to_lowercase();
            let executable = path
                .rsplit('\\')
                .next()
                .unwrap_or_default()
                .trim_end_matches(".exe")
                .to_owned();
            let key = read_string(root.0, name.as_ptr(), w!("IconGuid"))
                .and_then(|guid| guid_key(&guid))
                .or_else(|| {
                    let uid = read_uid(root.0, name.as_ptr())?;
                    (!path.is_empty()).then(|| format!("process:{path}|{uid}"))
                })
                .unwrap_or_else(|| format!("notify:{subkey}"));
            records.push(Record {
                subkey,
                title: stable_title(&tool_tip),
                label: normalize(&tool_tip),
                executable,
                key,
            });
        }
        Self(records)
    }

    pub fn labels(&self) -> std::collections::BTreeMap<String, String> {
        self.0
            .iter()
            .filter(|r| !r.title.is_empty() || !r.executable.is_empty())
            .map(|r| {
                (
                    r.key.clone(),
                    if r.executable.is_empty() {
                        r.title.clone()
                    } else {
                        r.executable.clone()
                    },
                )
            })
            .collect()
    }

    pub fn identify(&self, text: &str) -> Option<IconIdentity> {
        let label = normalize(text);
        if label.is_empty() || label == "trayhome 设置" {
            return None;
        }
        let title = stable_title(text);
        let mut best = None;
        let mut high_score = 0;
        let mut ambiguous = false;
        for record in &self.0 {
            let score = if label == record.label {
                3
            } else if title.chars().count() >= 3 && title == record.title {
                2
            } else if record.executable.chars().count() >= 4 && title == record.executable {
                1
            } else {
                0
            };
            if score > high_score {
                best = Some(record);
                high_score = score;
                ambiguous = false;
            } else if score != 0
                && score == high_score
                && best.is_some_and(|previous| previous.key != record.key)
            {
                ambiguous = true;
            }
        }
        if ambiguous {
            return None;
        }
        let Some(record) = best else {
            return Some(IconIdentity {
                stable: format!("label:{label}"),
                aliases: Vec::new(),
            });
        };
        Some(IconIdentity {
            stable: record.key.clone(),
            aliases: vec![
                format!("notify:{}", record.subkey),
                format!("label:{}", record.label),
                format!("label:{label}"),
            ],
        })
    }
}

fn read_string(root: HKEY, subkey: PCWSTR, value: PCWSTR) -> Option<String> {
    let mut buffer = [0_u16; 1024];
    let mut bytes = std::mem::size_of_val(&buffer) as u32;
    let result = unsafe {
        RegGetValueW(
            root,
            subkey,
            value,
            RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ,
            std::ptr::null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    (result == ERROR_SUCCESS && bytes >= 2 && bytes as usize <= std::mem::size_of_val(&buffer))
        .then(|| String::from_utf16_lossy(&buffer[..bytes as usize / 2 - 1]))
}

fn read_uid(root: HKEY, subkey: PCWSTR) -> Option<u32> {
    let mut value = 0_u32;
    let mut bytes = 4_u32;
    let status = unsafe {
        RegGetValueW(
            root,
            subkey,
            w!("UID"),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&mut value as *mut u32).cast(),
            &mut bytes,
        )
    };
    (status == ERROR_SUCCESS && bytes == 4).then_some(value)
}

fn guid_key(guid: &str) -> Option<String> {
    let guid = guid.trim().trim_matches(['{', '}']);
    (guid.len() == 36
        && guid
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() || byte == b'-'))
    .then(|| format!("guid:{}", guid.to_lowercase()))
}

fn normalize(label: &str) -> String {
    label
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn stable_title(label: &str) -> String {
    let title = label
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or_default();
    let title = title
        .split([':', '：', '|', '｜', '（', '('])
        .next()
        .unwrap_or_default();
    normalize(title)
}

struct RegistryKey(HKEY);
impl Drop for RegistryKey {
    fn drop(&mut self) {
        unsafe { RegCloseKey(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn record(label: &str, key: &str) -> Record {
        Record {
            label: normalize(label),
            title: stable_title(label),
            key: key.into(),
            subkey: "75".into(),
            executable: "sample".into(),
        }
    }

    #[test]
    fn dynamic_caption_resolves_to_the_same_icon_and_keeps_legacy_key() {
        let registry = RegistryIcons(vec![record("Sample\nCPU 8%", "process:sample.exe|3")]);
        let first = registry.identify("Sample\nCPU 42%").unwrap();
        assert_eq!(first.stable, "process:sample.exe|3");
        assert!(first.keys().any(|alias| alias == "notify:75"));
    }

    #[test]
    fn distinct_icons_with_an_ambiguous_caption_are_never_conflated() {
        let registry = RegistryIcons(vec![record("Sample", "uid:3"), record("Sample", "uid:8")]);
        assert!(registry.identify("Sample").is_none());
    }
}
