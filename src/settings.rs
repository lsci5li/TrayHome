use crate::protocol::wide;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use windows_sys::Win32::Storage::FileSystem::{
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
};

const VERSION: u32 = 4;
const MAX_BYTES: u64 = 1024 * 1024;
pub const NAME_LIMIT: usize = 16;
pub type GroupId = u32;
pub type IconId = u32;
pub const ICON_SIDE: usize = 32;
const IMAGE_BYTES: usize = ICON_SIDE * ICON_SIDE * 4;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum IconArt {
    Symbol(String),
    // A fixed-size, premultiplied BGRA thumbnail travels with the JSON profile.
    Picture(String),
}

impl IconArt {
    pub fn symbol(text: &str) -> io::Result<Self> {
        let text = text.trim();
        if text.is_empty() || !valid_symbol(text) {
            return Err(invalid_input("请输入 1–4 个非空白字符作为图标"));
        }
        Ok(Self::Symbol(text.into()))
    }

    pub fn picture(pixels: &[u8; IMAGE_BYTES]) -> Self {
        const HEX: &[u8] = b"0123456789abcdef";
        let value = pixels
            .iter()
            .flat_map(|&byte| [HEX[(byte >> 4) as usize], HEX[(byte & 15) as usize]])
            .map(char::from)
            .collect();
        Self::Picture(value)
    }

    pub fn pixels(&self) -> Option<[u8; IMAGE_BYTES]> {
        let Self::Picture(value) = self else {
            return None;
        };
        if value.len() != IMAGE_BYTES * 2 {
            return None;
        }
        fn digit(byte: u8) -> Option<u8> {
            match byte {
                b'0'..=b'9' => Some(byte - b'0'),
                b'a'..=b'f' => Some(byte - b'a' + 10),
                _ => None,
            }
        }
        let mut pixels = [0; IMAGE_BYTES];
        for (pair, pixel) in value.as_bytes().as_chunks::<2>().0.iter().zip(&mut pixels) {
            *pixel = digit(pair[0])? << 4 | digit(pair[1])?;
        }
        Some(pixels)
    }

    fn valid(&self) -> bool {
        match self {
            Self::Symbol(text) => Self::symbol(text).is_ok(),
            Self::Picture(_) => self.pixels().is_some_and(|pixels| {
                let (pixels, _) = pixels.as_chunks::<4>();
                pixels
                    .iter()
                    .all(|bgra| bgra[..3].iter().all(|&color| color <= bgra[3]))
                    && pixels.iter().any(|bgra| bgra[3] != 0)
            }),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct CategoryIcon {
    pub id: IconId,
    pub name: String,
    pub art: IconArt,
}

const STARTER: [(&str, &str); 30] = [
    ("文件", "📁"),
    ("音乐", "🎵"),
    ("AI", "🤖"),
    ("游戏", "🎮"),
    ("视频", "🎬"),
    ("聊天", "💬"),
    ("浏览器", "🌐"),
    ("办公", "💼"),
    ("邮件", "📧"),
    ("会议", "🎙️"),
    ("日程", "📅"),
    ("笔记", "📝"),
    ("开发", "💻"),
    ("终端", "🖥️"),
    ("数据库", "🗄️"),
    ("云盘", "☁️"),
    ("下载", "📥"),
    ("同步", "🔄"),
    ("设计", "🎨"),
    ("图片", "🖼️"),
    ("录屏", "📹"),
    ("音频", "🎧"),
    ("阅读", "📚"),
    ("科研", "🔬"),
    ("网络", "📶"),
    ("安全", "🛡️"),
    ("系统", "⚙️"),
    ("监控", "📊"),
    ("设备", "📱"),
    ("常用", "⭐"),
];

fn built_in_icons() -> Vec<CategoryIcon> {
    STARTER
        .iter()
        .enumerate()
        .map(|(i, &(name, glyph))| CategoryIcon {
            id: i as u32 + 1,
            name: name.to_owned(),
            art: IconArt::Symbol(glyph.to_owned()),
        })
        .collect()
}

fn folder() -> Look {
    Look {
        glyph: Some("📁".into()),
        full_color: true,
        ..Look::default()
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct Look {
    // An empty glyph uses the directional chevron. None inherits the default.
    pub glyph: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_id: Option<IconId>,
    // The existing color field is the background tint in older profiles.
    pub color: Option<String>,
    pub icon_color: Option<String>,
    pub full_color: bool,
}

impl Look {
    pub fn validate(&self) -> io::Result<()> {
        if self
            .glyph
            .as_ref()
            .is_some_and(|value| !valid_symbol(value))
        {
            return Err(invalid_input("分类图标最多可输入 4 个字符"));
        }
        if [&self.color, &self.icon_color]
            .into_iter()
            .flatten()
            .any(|value| !valid_color(value))
        {
            return Err(invalid_input("颜色格式应为 #RRGGBB"));
        }
        Ok(())
    }
}

fn valid_symbol(value: &str) -> bool {
    !value.chars().any(char::is_control)
        && (value.chars().count() <= 4
            || (value.chars().count() <= 32
                && (value.contains('\u{200d}') || value.ends_with('\u{e007f}'))
                && value.chars().all(|c| !c.is_ascii())))
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Group {
    pub id: GroupId,
    pub name: String,
    #[serde(default)]
    pub look: Look,
    #[serde(default)]
    pub position: GroupPosition,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupPosition {
    #[default]
    BeforeIcons,
    AfterIcons,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct Panel {
    pub columns: usize,
    pub spacing: u8,
    pub opacity: u8,
    pub size: u8,
    pub background: Option<String>,
}
impl Default for Panel {
    fn default() -> Self {
        Self {
            columns: 5,
            spacing: 0,
            opacity: 100,
            size: 15,
            background: None,
        }
    }
}
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Rule {
    pub keyword: String,
    pub group: GroupId,
}
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct Settings {
    pub panel: Panel,
    pub favorites: Vec<String>,
    pub recent: Vec<String>,
    pub rules: Vec<Rule>,
    pub excluded: BTreeSet<String>,
    pub shortcuts: BTreeMap<GroupId, String>,
    version: u32,
    next_id: GroupId,
    pub groups: Vec<Group>,
    pub placements: BTreeMap<String, GroupId>,
    pub restore_on_start: bool,
    pub auto_start: bool,
    pub theme: Theme,
    pub default_look: Look,
    pub show_counts: bool,
    pub icons: Vec<CategoryIcon>,
    next_icon_id: IconId,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: VERSION,
            panel: Panel::default(),
            favorites: vec![],
            recent: vec![],
            rules: vec![],
            excluded: BTreeSet::new(),
            shortcuts: BTreeMap::new(),
            next_id: 1,
            groups: Vec::new(),
            placements: BTreeMap::new(),
            restore_on_start: true,
            auto_start: false,
            theme: Theme::System,
            default_look: folder(),
            show_counts: false,
            icons: built_in_icons(),
            next_icon_id: STARTER.len() as u32 + 1,
        }
    }
}

impl Settings {
    pub fn from_file(path: &Path) -> io::Result<Self> {
        let mut bytes = Vec::new();
        File::open(path)?
            .take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "配置超过 1 MiB"));
        }
        let mut value: Self = serde_json::from_slice(&bytes)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        value.upgrade()?;
        value.validate()?;
        Ok(value)
    }

    fn upgrade(&mut self) -> io::Result<()> {
        if !(1..=3).contains(&self.version) {
            return Ok(());
        }
        if self.version == 1 {
            self.migrate_v1();
        }
        self.version = VERSION;
        // Preserve the appearance of groups using a retired preset without listing it.
        let retired = ["★", "ϟ", "●", "◆", "■", "▲", "♫", "⚑", "⌖", "✿"];
        let mut personal = Vec::new();
        for icon in std::mem::take(&mut self.icons) {
            if let IconArt::Symbol(glyph) = &icon.art
                && icon.id > 0
                && retired.get(icon.id as usize - 1).copied() == Some(glyph.as_str())
            {
                for l in std::iter::once(&mut self.default_look)
                    .chain(self.groups.iter_mut().map(|g| &mut g.look))
                {
                    if l.icon_id == Some(icon.id) {
                        l.icon_id = None;
                        l.glyph = Some(glyph.clone());
                    }
                }
            } else {
                personal.push(icon);
            }
        }
        self.icons = personal;
        let mut order = Vec::new();
        for (name, glyph) in STARTER {
            let id = self.add_icon(name, IconArt::symbol(glyph)?)?;
            if let Some(i) = self
                .icons
                .iter_mut()
                .find(|i| i.id == id && i.name == glyph)
            {
                i.name = name.to_owned();
            }
            order.push(id);
        }
        self.icons.sort_by_key(|i| {
            order
                .iter()
                .position(|&id| id == i.id)
                .unwrap_or(usize::MAX)
        });
        for list in [&mut self.favorites, &mut self.recent] {
            *list = list
                .iter()
                .filter_map(|s| {
                    self.icons
                        .iter()
                        .find(|i| matches!(&i.art,IconArt::Symbol(g) if g==s))
                        .map(|i| format!("i{}", i.id))
                })
                .collect();
        }
        let l = &mut self.default_look;
        if l.icon_id.is_none() && l.glyph.as_deref().is_none_or(str::is_empty) {
            l.glyph = Some("📁".into());
            l.full_color = l.icon_color.is_none();
        }
        Ok(())
    }

    pub fn export(&self, path: &Path) -> io::Result<()> {
        atomic_write(path, &self.encode()?)
    }

    fn encode(&self) -> io::Result<Vec<u8>> {
        self.validate()?;
        let bytes = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(invalid_input("配置超过 1 MiB"));
        }
        Ok(bytes)
    }

    pub fn icon(&self, id: IconId) -> Option<&CategoryIcon> {
        self.icons.iter().find(|icon| icon.id == id)
    }

    pub fn add_icon(&mut self, name: &str, art: IconArt) -> io::Result<IconId> {
        if !art.valid() {
            return Err(invalid_input("图标内容无效"));
        }
        if let Some(existing) = self.icons.iter().find(|icon| icon.art == art) {
            return Ok(existing.id);
        }
        let id = self.next_icon_id;
        self.next_icon_id = id
            .checked_add(1)
            .ok_or_else(|| invalid_input("图标编号已用完"))?;
        let name: String = name
            .trim()
            .chars()
            .filter(|ch| !ch.is_control())
            .take(48)
            .collect();
        self.icons.push(CategoryIcon { id, name, art });
        Ok(id)
    }

    pub fn remove_icon(&mut self, id: IconId) {
        let key = format!("i{id}");
        self.favorites.retain(|s| s != &key);
        self.recent.retain(|s| s != &key);
        self.icons.retain(|icon| icon.id != id);
        if self.default_look.icon_id == Some(id) {
            self.default_look = Look {
                color: self.default_look.color.take(),
                ..folder()
            };
        }
        for look in std::iter::once(&mut self.default_look)
            .chain(self.groups.iter_mut().map(|group| &mut group.look))
        {
            if look.icon_id == Some(id) {
                look.icon_id = None;
                look.glyph = None;
            }
        }
    }

    pub fn add(&mut self, name: &str) -> io::Result<GroupId> {
        let name = self.unique_name(name, None)?;
        let id = self.next_id;
        self.next_id = id
            .checked_add(1)
            .ok_or_else(|| invalid_input("分类编号已用完"))?;
        let position = GroupPosition::BeforeIcons;
        let insert = self
            .groups
            .iter()
            .position(|group| group.position > position)
            .unwrap_or(self.groups.len());
        self.groups.insert(
            insert,
            Group {
                id,
                name,
                look: Look::default(),
                position,
            },
        );
        Ok(id)
    }

    pub fn rename(&mut self, id: GroupId, name: &str) -> io::Result<()> {
        let name = self.unique_name(name, Some(id))?;
        self.group_mut(id)?.name = name;
        Ok(())
    }

    pub fn group_mut(&mut self, id: GroupId) -> io::Result<&mut Group> {
        self.groups
            .iter_mut()
            .find(|group| group.id == id)
            .ok_or_else(|| invalid_input("分类已不存在"))
    }

    pub fn reorder(&mut self, id: GroupId, offset: isize) -> io::Result<()> {
        let from = self.position(id)?;
        if let Some(to) = from
            .checked_add_signed(offset)
            .filter(|to| *to < self.groups.len())
        {
            self.move_at(from, to);
        }
        Ok(())
    }

    pub fn reorder_to(&mut self, id: GroupId, target: GroupId) -> io::Result<()> {
        let from = self.position(id)?;
        let to = self.position(target)?;
        self.move_at(from, to);
        Ok(())
    }

    pub fn move_to_position(&mut self, id: GroupId, position: GroupPosition) -> io::Result<()> {
        let from = self.position(id)?;
        if self.groups[from].position != position {
            let mut group = self.groups.remove(from);
            group.position = position;
            let insert = self
                .groups
                .iter()
                .position(|group| group.position > position)
                .unwrap_or(self.groups.len());
            self.groups.insert(insert, group);
        }
        Ok(())
    }

    fn position(&self, id: GroupId) -> io::Result<usize> {
        self.groups
            .iter()
            .position(|group| group.id == id)
            .ok_or_else(|| invalid_input("分类已不存在"))
    }

    fn move_at(&mut self, from: usize, to: usize) {
        if from != to {
            let position = self.groups[to].position;
            let mut group = self.groups.remove(from);
            group.position = position;
            self.groups.insert(to, group);
        }
    }

    pub fn remove(&mut self, id: GroupId) {
        self.rules.retain(|r| r.group != id);
        self.shortcuts.remove(&id);
        self.groups.retain(|group| group.id != id);
        self.placements.retain(|_, value| *value != id);
    }

    pub fn move_icon(&mut self, key: String, destination: Option<GroupId>) -> io::Result<()> {
        match destination {
            Some(id) => {
                if !self.groups.iter().any(|group| group.id == id) {
                    return Err(invalid_input("目标分类已不存在"));
                }
                self.excluded.remove(&key);
                self.placements.insert(key, id);
            }
            None => {
                self.placements.remove(&key);
                self.excluded.insert(key);
            }
        }
        Ok(())
    }

    pub fn automatic(&self, key: &str, label: &str) -> Option<GroupId> {
        if self.rules.is_empty() || self.excluded.contains(key) || self.placements.contains_key(key)
        {
            return None;
        }
        let value = format!("{label} {key}").to_lowercase();
        self.rules
            .iter()
            .find(|r| value.contains(&r.keyword.to_lowercase()))
            .map(|r| r.group)
    }
    pub fn validate(&self) -> io::Result<()> {
        if self.version != VERSION {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "配置版本不受当前 TrayHome 支持",
            ));
        }
        let ids: BTreeSet<_> = self.groups.iter().map(|group| group.id).collect();
        let p = &self.panel;
        let mut used = BTreeSet::new();
        if !(1..=10).contains(&p.columns)
            || p.spacing > 16
            || !(30..=100).contains(&p.opacity)
            || !(12..=26).contains(&p.size)
            || p.background.as_deref().is_some_and(|c| !valid_color(c))
            || self.rules.len() > 100
            || self.rules.iter().any(|r| {
                !ids.contains(&r.group) || r.keyword.trim().is_empty() || r.keyword.len() > 200
            })
            || self
                .shortcuts
                .iter()
                .any(|(id, k)| !ids.contains(id) || !used.insert(k) || hotkey(k).is_none())
            || self.favorites.iter().chain(&self.recent).any(|s| {
                s.strip_prefix('i')
                    .and_then(|id| id.parse::<u32>().ok())
                    .is_none_or(|id| self.icon(id).is_none())
            })
        {
            return Err(invalid_input(
                "请检查面板参数、规则和快捷键，快捷键不能重复",
            ));
        }
        let icon_ids: BTreeSet<_> = self.icons.iter().map(|icon| icon.id).collect();
        let valid_look = |look: &Look| {
            look.validate().is_ok()
                && look
                    .icon_id
                    .is_none_or(|id| look.glyph.is_none() && icon_ids.contains(&id))
        };
        if self.next_icon_id == 0
            || icon_ids.len() != self.icons.len()
            || self.icons.iter().any(|icon| {
                icon.id == 0
                    || icon.id >= self.next_icon_id
                    || icon.name.chars().count() > 48
                    || icon.name.chars().any(char::is_control)
                    || !icon.art.valid()
            })
        {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "图标库内容无效"));
        }
        let names: BTreeSet<_> = self
            .groups
            .iter()
            .map(|group| group.name.trim().to_lowercase())
            .collect();
        if self.next_id == 0
            || ids.iter().any(|id| *id == 0 || *id >= self.next_id)
            || ids.len() != self.groups.len()
            || names.len() != self.groups.len()
            || self
                .groups
                .iter()
                .any(|group| clean_name(&group.name).is_err() || !valid_look(&group.look))
            || self
                .placements
                .iter()
                .any(|(key, id)| key.is_empty() || !ids.contains(id))
            || !valid_look(&self.default_look)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "分类配置中的名称、样式或归属无效",
            ));
        }
        Ok(())
    }

    fn unique_name(&self, name: &str, except: Option<GroupId>) -> io::Result<String> {
        let name = clean_name(name)?;
        if self
            .groups
            .iter()
            .any(|g| Some(g.id) != except && g.name.to_lowercase() == name.to_lowercase())
        {
            return Err(invalid_input("该分类名称已存在"));
        }
        Ok(name)
    }

    fn migrate_v1(&mut self) {
        self.version = VERSION;
        self.next_id = self
            .groups
            .iter()
            .map(|group| group.id)
            .max()
            .unwrap_or(0)
            .saturating_add(1);
        let mut used = BTreeSet::new();
        for group in &mut self.groups {
            let base: String = group.name.trim().chars().take(NAME_LIMIT).collect();
            let mut name = base.clone();
            let mut suffix = 2;
            while !used.insert(name.to_lowercase()) {
                let extra = format!(" {suffix}");
                name = base
                    .chars()
                    .take(NAME_LIMIT - extra.len())
                    .collect::<String>()
                    + &extra;
                suffix += 1;
            }
            group.name = name;
        }
    }
}

pub fn hotkey(key: &str) -> Option<(u32, u32)> {
    let (mods, k) = key.rsplit_once('+')?;
    let flags = match mods {
        "Ctrl" => 2,
        "Ctrl+Alt" => 3,
        "Ctrl+Shift" => 6,
        "Alt+Shift" => 5,
        _ => return None,
    };
    let byte = *k.as_bytes().first()?;
    (k.len() == 1 && (byte.is_ascii_uppercase() || byte.is_ascii_digit()))
        .then_some((flags, byte as u32))
}

fn clean_name(name: &str) -> io::Result<String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > NAME_LIMIT || name.chars().any(char::is_control) {
        return Err(invalid_input("分类名称需要 1–16 个可见字符"));
    }
    Ok(name.into())
}

pub fn valid_color(color: &str) -> bool {
    color.len() == 7
        && color.starts_with('#')
        && color[1..].bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn invalid_input(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

/// The Explorer module and the settings process share one profile.
#[derive(Clone)]
pub struct Store {
    pub path: PathBuf,
}

impl Store {
    pub fn local() -> io::Result<Self> {
        let base = std::env::var_os("LOCALAPPDATA")
            .filter(|path| !path.is_empty())
            .ok_or_else(|| io::Error::other("无法定位 Windows 本地应用数据目录"))?;
        Ok(Self {
            path: PathBuf::from(base).join("TrayHome").join("settings.json"),
        })
    }

    pub fn read(&self) -> io::Result<Settings> {
        let _lock = self.lock()?;
        self.read_locked()
    }

    pub fn migrate(&self, legacy: &Path) -> io::Result<()> {
        let _lock = self.lock()?;
        if self.path.exists() || self.backup().exists() || !legacy.is_file() {
            return Ok(());
        }
        let settings = Settings::from_file(legacy)?;
        settings.export(&self.backup())?;
        settings.export(&self.path)
    }

    pub fn update(
        &self,
        edit: impl FnOnce(&mut Settings) -> io::Result<()>,
    ) -> io::Result<Settings> {
        let _lock = self.lock()?;
        let previous = self.read_locked()?;
        let mut next = previous.clone();
        edit(&mut next)?;
        if next != previous {
            let bytes = next.encode()?;
            let backup = if self.path.exists() { &previous } else { &next };
            if self.path.exists() {
                self.archive(&previous)?;
            }
            backup.export(&self.backup())?;
            atomic_write(&self.path, &bytes)?;
        }
        Ok(next)
    }

    pub fn import(&self, next: Settings) -> io::Result<Settings> {
        let bytes = next.encode()?;
        let _lock = self.lock()?;
        match self.read_locked() {
            Ok(previous) => {
                self.archive(&previous)?;
                previous.export(&self.backup())?
            }
            Err(error) if error.kind() == io::ErrorKind::InvalidData => {
                preserve_invalid(&self.path)?;
                preserve_invalid(&self.backup())?;
                next.export(&self.backup())?;
            }
            Err(error) => return Err(error),
        }
        atomic_write(&self.path, &bytes)?;
        Ok(next)
    }

    fn lock(&self) -> io::Result<File> {
        let directory = self
            .path
            .parent()
            .ok_or_else(|| invalid_input("配置目录无效"))?;
        fs::create_dir_all(directory)?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(directory.join("settings.lock"))?;
        lock.lock()?;
        Ok(lock)
    }

    pub fn history(&self) -> io::Result<Vec<PathBuf>> {
        let dir = self.path.with_file_name("history");
        if !dir.exists() {
            return Ok(vec![]);
        }
        let mut files: Vec<_> = fs::read_dir(dir)?
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_stem().and_then(|s| s.to_str()).is_some_and(|s| {
                    s.starts_with("home-")
                        && s.len() == 24
                        && s[5..].bytes().all(|b| b.is_ascii_digit())
                }) && p.extension().is_some_and(|e| e == "json")
            })
            .collect();
        files.sort_by(|a, b| b.cmp(a));
        Ok(files)
    }
    fn archive(&self, previous: &Settings) -> io::Result<()> {
        let dir = self.path.with_file_name("history");
        fs::create_dir_all(&dir)?;
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let snapshot = dir.join(format!("home-{stamp:019}.json"));
        if self.path.exists() {
            atomic_write(&snapshot, &fs::read(&self.path)?)?;
        } else {
            previous.export(&snapshot)?;
        }
        for old in self.history()?.iter().skip(10) {
            let _ = fs::remove_file(old);
        }
        Ok(())
    }
    fn backup(&self) -> PathBuf {
        self.path.with_extension("json.bak")
    }

    fn read_locked(&self) -> io::Result<Settings> {
        let original = match Settings::from_file(&self.path) {
            Ok(settings) => return Ok(settings),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::InvalidData
                ) =>
            {
                error
            }
            Err(error) => return Err(error),
        };
        match Settings::from_file(&self.backup()) {
            Ok(backup) => {
                preserve_invalid(&self.path)?;
                backup.export(&self.path)?;
                Ok(backup)
            }
            Err(error)
                if error.kind() == io::ErrorKind::NotFound
                    && original.kind() == io::ErrorKind::NotFound =>
            {
                Ok(Settings::default())
            }
            Err(error)
                if original.kind() == io::ErrorKind::InvalidData
                    || error.kind() == io::ErrorKind::InvalidData =>
            {
                Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "配置和备份不可读。可在设置中导入配置，原文件会保留。",
                ))
            }
            Err(error) => Err(error),
        }
    }
}

fn preserve_invalid(path: &Path) -> io::Result<()> {
    if path.is_file() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        fs::copy(path, path.with_extension(format!("invalid-{stamp}")))?;
    }
    Ok(())
}

fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let temporary = path.with_extension(format!("{}-{stamp}.tmp", std::process::id()));
    let result = (|| {
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&temporary)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        let moved = unsafe {
            MoveFileExW(
                wide(&temporary).as_ptr(),
                wide(path).as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        };
        if moved == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

/// Restricts which of the durable entries are displayed during this launch.
#[derive(Clone)]
pub struct RestorePolicy(Option<BTreeSet<String>>);

impl RestorePolicy {
    pub fn new(restore: bool) -> Self {
        Self((!restore).then(BTreeSet::new))
    }

    pub fn includes(&self, key: &str) -> bool {
        self.0.as_ref().is_none_or(|allowed| allowed.contains(key))
    }

    pub fn allow(&mut self, key: &str) {
        if let Some(allowed) = &mut self.0 {
            allowed.insert(key.into());
        }
    }

    pub fn apply(&mut self, restore: bool) {
        if restore {
            self.0 = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_library_carries_pictures_and_clears_removed_references() {
        let mut settings = Settings::default();
        assert_eq!(settings.icons.len(), 30);
        let group = settings.add("图片分类").unwrap();
        settings.move_icon("notify:42".into(), Some(group)).unwrap();
        let mut pixels = [0; IMAGE_BYTES];
        pixels[..4].copy_from_slice(&[40, 60, 100, 128]);
        let icon = settings
            .add_icon("样例", IconArt::picture(&pixels))
            .unwrap();
        assert_eq!(
            settings
                .add_icon("副本", IconArt::picture(&pixels))
                .unwrap(),
            icon
        );
        settings.default_look.glyph = None;
        settings.default_look.icon_id = Some(icon);
        settings.group_mut(group).unwrap().look.icon_id = Some(icon);
        settings.group_mut(group).unwrap().look.color = Some("#222222".into());

        let mut imported: Settings = serde_json::from_slice(&settings.encode().unwrap()).unwrap();
        assert_eq!(imported.icon(icon).unwrap().art.pixels(), Some(pixels));
        imported.remove_icon(icon);
        assert!(imported.default_look.icon_id.is_none());
        assert!(imported.groups[0].look.icon_id.is_none());
        assert_eq!(imported.groups[0].look.color.as_deref(), Some("#222222"));
        assert_eq!(imported.placements["notify:42"], group);
        imported.validate().unwrap();
    }

    #[test]
    fn dragging_reorders_without_swapping_intermediate_groups() {
        let mut settings = Settings::default();
        let a = settings.add("A").unwrap();
        let b = settings.add("B").unwrap();
        let c = settings.add("C").unwrap();
        settings.move_icon("uid:3".into(), Some(a)).unwrap();
        settings.reorder_to(a, c).unwrap();
        assert_eq!(
            settings
                .groups
                .iter()
                .map(|group| group.id)
                .collect::<Vec<_>>(),
            [b, c, a]
        );
        assert_eq!(settings.placements["uid:3"], a);
    }

    #[test]
    fn legacy_background_and_new_icon_color_are_independent() {
        let legacy: Look = serde_json::from_str(r##"{"color":"#334455"}"##).unwrap();
        assert_eq!(legacy.color.as_deref(), Some("#334455"));
        assert!(legacy.icon_color.is_none());
        let look = Look {
            icon_color: Some("#FA0033".into()),
            ..legacy
        };
        look.validate().unwrap();
        let saved: Look = serde_json::from_str(&serde_json::to_string(&look).unwrap()).unwrap();
        assert_eq!(saved, look);
    }

    #[test]
    fn one_group_can_move_to_the_other_side_of_the_native_icons() {
        let mut settings = Settings::default();
        let id = settings.add("分组").unwrap();
        settings
            .move_to_position(id, GroupPosition::AfterIcons)
            .unwrap();
        let before = settings.add("New").unwrap();
        assert_eq!(settings.groups[0].id, before);
        assert_eq!(settings.groups[1].position, GroupPosition::AfterIcons);
        settings.reorder_to(id, before).unwrap();
        assert_eq!(settings.groups[0].id, id);
        assert_eq!(settings.groups[0].position, GroupPosition::BeforeIcons);
    }

    #[test]
    fn reordering_renaming_and_deleting_keep_other_placements() {
        let mut settings = Settings::default();
        let work = settings.add("工作").unwrap();
        let tools = settings.add("工具").unwrap();
        settings.move_icon("chat".into(), Some(work)).unwrap();
        settings
            .move_icon("system-monitor".into(), Some(tools))
            .unwrap();
        settings.reorder(tools, -1).unwrap();
        settings.rename(work, "通讯").unwrap();
        assert_eq!(settings.groups[0].id, tools);
        assert_eq!(settings.placements["chat"], work);
        settings.remove(tools);
        assert_eq!(settings.placements.len(), 1);
        assert_eq!(settings.groups[0].name, "通讯");
        assert!(settings.add(&"文".repeat(17)).is_err());
    }

    #[test]
    fn restore_switch_only_suppresses_saved_placements() {
        let mut settings = Settings::default();
        let work = settings.add("Work").unwrap();
        let tools = settings.add("Tools").unwrap();
        settings.move_icon("chat".into(), Some(work)).unwrap();
        let mut session = RestorePolicy::new(false);
        assert!(!session.includes("chat"));
        assert_eq!(settings.placements["chat"], work);
        settings.move_icon("chat".into(), Some(tools)).unwrap();
        session.allow("chat");
        assert!(session.includes("chat"));
        settings.move_icon("chat".into(), None).unwrap();
        assert!(settings.placements.is_empty());
        session.apply(true);
        assert!(session.includes("other"));
    }

    #[test]
    fn migration_preserves_ids_for_old_long_names() {
        let long = "旧配置里较长的文件分类名称一二三四五六";
        let groups = vec![
            Group {
                id: 3,
                name: format!("{long} A"),
                look: Look::default(),
                position: GroupPosition::default(),
            },
            Group {
                id: 7,
                name: format!("{long} B"),
                look: Look::default(),
                position: GroupPosition::default(),
            },
        ];
        let mut old = Settings {
            version: 1,
            groups,
            placements: BTreeMap::from([("notify:42".into(), 7)]),
            ..Settings::default()
        };
        old.migrate_v1();
        old.validate().unwrap();
        assert_eq!(old.placements["notify:42"], 7);
        assert_ne!(old.groups[0].name, old.groups[1].name);
        assert_eq!(old.add("新分类").unwrap(), 8);
    }

    #[test]
    fn starter_library_and_defaults() {
        let mut s = Settings::default();
        assert_eq!(s.icons.len(), 30);
        assert_eq!(
            STARTER.iter().map(|i| i.1).collect::<BTreeSet<_>>().len(),
            30
        );
        assert_eq!(s.default_look, folder());
        assert_eq!(hotkey("Ctrl+1"), Some((2, 49)));
        assert!(s.add_icon("家庭", IconArt::symbol("👨‍👩‍👧‍👦").unwrap()).is_ok());
        s.validate().unwrap();
    }
    #[test]
    fn migrate_library_without_replacing_custom_looks() {
        let mut s = Settings {
            version: 3,
            default_look: Look::default(),
            icons: vec![],
            next_icon_id: 1,
            ..Settings::default()
        };
        let star = s.add_icon("星标", IconArt::symbol("★").unwrap()).unwrap();
        let id = s.add("工作").unwrap();
        s.group_mut(id).unwrap().look.icon_id = Some(star);
        let personal = s.add_icon("火箭", IconArt::symbol("🚀").unwrap()).unwrap();
        s.favorites = vec!["🎵".into(), "👓".into()];
        s.upgrade().unwrap();
        assert_eq!(s.default_look, folder());
        assert_eq!(s.groups[0].look.glyph.as_deref(), Some("★"));
        assert_eq!(s.icon(personal).unwrap().name, "火箭");
        assert_eq!(s.icons.len(), 31);
        assert_eq!(s.favorites.len(), 1);
        s.validate().unwrap();
        s.icons.clear();
        s.favorites.clear();
        s.upgrade().unwrap();
        assert!(s.icons.is_empty());
    }
    #[test]
    fn rolling_backups_preserve_ten_versions() {
        let dir = std::env::temp_dir().join(format!("TrayHome-snapshots-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let store = Store {
            path: dir.join("settings.json"),
        };
        for n in 0..13 {
            store
                .update(|s| s.add(&format!("分组{n}")).map(|_| ()))
                .unwrap();
        }
        let files = store.history().unwrap();
        assert_eq!(files.len(), 10);
        assert_eq!(Settings::from_file(&files[0]).unwrap().groups.len(), 12);
        let restore = Settings::from_file(&files[9]).unwrap();
        assert_eq!(restore.groups.len(), 3);
        store.import(restore.clone()).unwrap();
        assert_eq!(store.read().unwrap(), restore);
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn manual_choices_override_rules() {
        let mut s = Settings::default();
        let a = s.add("音乐").unwrap();
        let b = s.add("工作").unwrap();
        s.rules.push(Rule {
            group: a,
            keyword: "Music".into(),
        });
        assert_eq!(s.automatic("app", "music player"), Some(a));
        s.move_icon("app".into(), Some(b)).unwrap();
        assert_eq!(s.automatic("app", "music player"), None);
        s.move_icon("app".into(), None).unwrap();
        assert_eq!(s.automatic("app", "music player"), None);
        s.remove(a);
        assert!(s.rules.is_empty());
    }
    #[test]
    fn reject_invalid_layout_and_duplicate_keys() {
        let mut s = Settings::default();
        let a = s.add("A").unwrap();
        let b = s.add("B").unwrap();
        s.shortcuts.insert(a, "Ctrl+Alt+1".into());
        assert!(s.validate().is_ok());
        s.shortcuts.insert(b, "Ctrl+Alt+1".into());
        assert!(s.validate().is_err());
        s.remove(b);
        s.panel.columns = 0;
        assert!(s.validate().is_err());
        assert!(hotkey("Alt+F4").is_none());
    }
    #[test]
    fn keeps_last_valid_profile_when_primary_is_corrupt() {
        let name = format!("TrayHome-backup-test-{}", std::process::id());
        let directory = std::env::temp_dir().join(name);
        fs::create_dir(&directory).unwrap();
        let store = Store {
            path: directory.join("settings.json"),
        };
        store
            .update(|settings| settings.add("原分类").map(|_| ()))
            .unwrap();
        store
            .update(|settings| settings.rename(1, "新分类"))
            .unwrap();
        fs::write(&store.path, b"{ damaged").unwrap();
        let recovered = store.read().unwrap();
        assert_eq!(recovered.groups[0].name, "原分类");
        assert_eq!(Settings::from_file(&store.path).unwrap(), recovered);
        let owned: Vec<_> = fs::read_dir(&directory)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        assert!(owned.iter().any(|path| {
            path.extension()
                .is_some_and(|suffix| suffix.to_string_lossy().starts_with("invalid-"))
        }));
        assert_eq!(store.history().unwrap().len(), 1);
        for path in store.history().unwrap() {
            fs::remove_file(path).unwrap();
        }
        fs::remove_dir(directory.join("history")).unwrap();
        for path in owned.into_iter().filter(|p| p.is_file()) {
            fs::remove_file(path).unwrap();
        }
        fs::remove_dir(directory).unwrap();
    }
}
