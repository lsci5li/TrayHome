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
    path: String,
    key: String,
}

#[derive(Default)]
pub struct RegistryIcons(
    Vec<Record>,
    std::cell::RefCell<std::collections::BTreeMap<String, Vec<String>>>,
);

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
                path,
                key,
            });
        }
        // A missing UID is safe to replace with the path only for a single icon.
        let mut counts = std::collections::BTreeMap::new();
        for r in &records {
            *counts.entry(r.path.clone()).or_insert(0) += 1;
        }
        for r in &mut records {
            if r.key.starts_with("notify:") && !r.path.is_empty() && counts[&r.path] == 1 {
                r.key = format!("path:{}", r.path);
            }
        }
        Self(records, Default::default())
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

    fn by_image(&self, label: &str) -> Option<&Record> {
        let name = self
            .0
            .iter()
            .map(|r| r.executable.as_str())
            .filter(|name| {
                name.chars().count() >= 4
                    && label.strip_prefix(name).is_some_and(|tail| {
                        tail.is_empty() || tail.starts_with([' ', ':', '：', '|', '｜', '(', '（'])
                    })
            })
            .max_by_key(|name| name.len())?;
        let mut cache = self.1.borrow_mut();
        let paths = cache
            .entry(name.to_owned())
            .or_insert_with(|| running_images(name));
        let [path] = paths.as_slice() else {
            return None;
        };
        let mut candidates = self.0.iter().filter(|r| &r.path == path);
        let first = candidates.next()?;
        candidates.all(|r| r.key == first.key).then_some(first)
    }

    pub(crate) fn migrate_labels(
        &self,
        settings: &mut crate::settings::Settings,
        live: &std::collections::BTreeSet<&str>,
    ) -> bool {
        let mut batches = std::collections::BTreeMap::<String, Vec<String>>::new();
        for key in settings.placements.keys().chain(&settings.excluded) {
            let Some(label) = key.strip_prefix("label:") else {
                continue;
            };
            let Some(record) = self.by_image(label) else {
                continue;
            };
            if label != record.executable
                && live.contains(record.key.as_str())
                && self
                    .identify(label)
                    .is_some_and(|id| id.stable == record.key)
            {
                batches
                    .entry(record.key.clone())
                    .or_default()
                    .push(key.clone());
            }
        }
        let mut changed = false;
        for (target, keys) in batches {
            let group = settings.placements.get(&keys[0]).copied();
            if keys.iter().chain(std::iter::once(&target)).any(|k| {
                settings
                    .placements
                    .get(k)
                    .is_some_and(|g| Some(*g) != group)
                    || (settings.excluded.contains(k) && group.is_some())
            }) {
                continue;
            }
            for k in keys {
                settings.placements.remove(&k);
                settings.excluded.remove(&k);
            }
            if let Some(group) = group {
                settings.placements.insert(target, group);
            } else {
                settings.excluded.insert(target);
            }
            changed = true;
        }
        changed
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
        // Old installations can have a better tooltip match than the live image.
        let different_paths = best.is_some_and(|r| {
            r.executable == title
                && self
                    .0
                    .iter()
                    .any(|other| other.executable == title && other.path != r.path)
        });
        if high_score == 0 || different_paths {
            if let Some(active) = self.by_image(&label) {
                best = Some(active);
                ambiguous = false;
            } else if different_paths {
                return None;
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

fn running_images(name: &str) -> Vec<String> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
    use windows_sys::Win32::System::Threading::*;
    let mut paths = Vec::new();
    let file = format!("{name}.exe");
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return paths;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of_val(&entry) as u32;
        let mut ok = Process32FirstW(snapshot, &mut entry);
        while ok != 0 {
            let end = entry
                .szExeFile
                .iter()
                .position(|c| *c == 0)
                .unwrap_or(entry.szExeFile.len());
            if String::from_utf16_lossy(&entry.szExeFile[..end]).to_lowercase() == file {
                let process =
                    OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, entry.th32ProcessID);
                if !process.is_null() {
                    let mut buffer = vec![0u16; 32768];
                    let mut len = buffer.len() as u32;
                    if QueryFullProcessImageNameW(
                        process,
                        PROCESS_NAME_WIN32,
                        buffer.as_mut_ptr(),
                        &mut len,
                    ) != 0
                    {
                        let path = String::from_utf16_lossy(&buffer[..len as usize]).to_lowercase();
                        if !paths.contains(&path) {
                            paths.push(path);
                        }
                    }
                    CloseHandle(process);
                }
            }
            ok = Process32NextW(snapshot, &mut entry);
        }
        CloseHandle(snapshot);
    }
    paths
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
            path: "sample.exe".into(),
        }
    }

    #[test]
    fn dynamic_caption_resolves_to_the_same_icon_and_keeps_legacy_key() {
        let registry = RegistryIcons(
            vec![record("Sample\nCPU 8%", "process:sample.exe|3")],
            Default::default(),
        );
        let first = registry.identify("Sample\nCPU 42%").unwrap();
        assert_eq!(first.stable, "process:sample.exe|3");
        assert!(first.keys().any(|alias| alias == "notify:75"));
    }

    #[test]
    fn distinct_icons_with_an_ambiguous_caption_are_never_conflated() {
        let registry = RegistryIcons(
            vec![record("Sample", "uid:3"), record("Sample", "uid:8")],
            Default::default(),
        );
        assert!(registry.identify("Sample").is_none());
    }

    fn sample_registry() -> RegistryIcons {
        let mut old = record("Sample", "process:old.exe|0");
        old.path = "old/sample.exe".into();
        let current = record("", "process:sample.exe|1");
        RegistryIcons(
            vec![old, current],
            std::cell::RefCell::new(std::collections::BTreeMap::from([(
                "sample".into(),
                vec!["sample.exe".into()],
            )])),
        )
    }

    #[test]
    fn changing_usage_matches_the_running_installation() {
        let registry = sample_registry();
        for label in [
            "Sample 今日 0 token",
            "Sample 今日 12M token",
            "Sample\n今日 19M token",
            "Sample",
        ] {
            assert_eq!(
                registry.identify(label).unwrap().stable,
                "process:sample.exe|1"
            );
        }
        assert_eq!(
            registry.identify("SamplePlus 3").unwrap().stable,
            "label:sampleplus 3"
        );
    }

    #[test]
    fn multiple_images_or_icon_numbers_prevent_prefix_binding() {
        let mut registry = sample_registry();
        registry
            .1
            .borrow_mut()
            .get_mut("sample")
            .unwrap()
            .push("old/sample.exe".into());
        assert!(registry.by_image("sample 今日 0").is_none());
        registry.1.borrow_mut().get_mut("sample").unwrap().pop();
        registry.0.push(record("", "process:sample.exe|2"));
        assert!(registry.by_image("sample 今日 0").is_none());
    }

    #[test]
    fn only_consistent_live_placements_are_migrated() {
        let registry = sample_registry();
        let mut settings = crate::settings::Settings::default();
        let live = std::collections::BTreeSet::from(["process:sample.exe|1"]);
        settings.placements.insert("label:sample 今日 0".into(), 1);
        settings
            .placements
            .insert("label:sample 今日 12m".into(), 2);
        assert!(!registry.migrate_labels(&mut settings, &live));
        settings
            .placements
            .insert("label:sample 今日 12m".into(), 1);
        assert!(!registry.migrate_labels(&mut settings, &Default::default()));
        settings.excluded.insert("process:sample.exe|1".into());
        assert!(!registry.migrate_labels(&mut settings, &live));
        settings.excluded.clear();
        assert!(registry.migrate_labels(&mut settings, &live));
        assert_eq!(settings.placements.len(), 1);
        assert_eq!(settings.placements["process:sample.exe|1"], 1);
        assert!(!registry.migrate_labels(&mut settings, &live));
    }
}
