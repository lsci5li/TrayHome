use crate::protocol::wide;
use crate::settings::{GroupId, IconArt, IconId, Look, NAME_LIMIT, Settings, Store, Theme};
use std::cell::RefCell;
use std::io;

use std::path::PathBuf;
use windows_sys::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::UI::Controls::Dialogs::*;
use windows_sys::Win32::UI::Controls::{
    DRAWITEMSTRUCT, EM_SETCUEBANNER, EM_SETLIMITTEXT, EM_SETSEL, MEASUREITEMSTRUCT,
    ODS_COMBOBOXEDIT, ODS_DISABLED, ODS_FOCUS, ODS_SELECTED, ODT_BUTTON, ODT_COMBOBOX,
};
use windows_sys::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForSystem, GetDpiForWindow};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::{PCWSTR, w};

#[path = "options_appearance.rs"]
mod appearance;
use appearance::{Palette, Typeface};

const CLASS: PCWSTR = w!("TrayHome.Settings.3");
const NEW_GROUP_CLASS: PCWSTR = w!("TrayHome.NewGroup.2");
const RENAME_GROUP_CLASS: PCWSTR = w!("TrayHome.RenameGroup.2");
const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const AUTO: u16 = 101;
const RESTORE: u16 = 102;
const COUNTS: u16 = 103;
const THEME: u16 = 104;
const DEFAULT_ICON: u16 = 105;
const DEFAULT_COLOR: u16 = 106;
const DEFAULT_PICK: u16 = 107;
const LIST: u16 = 108;
const UP: u16 = 109;
const DOWN: u16 = 110;
const GROUP_ICON: u16 = 111;
const GROUP_COLOR: u16 = 112;
const GROUP_PICK: u16 = 113;
const SAVE_GROUP: u16 = 114;
const IMPORT: u16 = 115;
const EXPORT: u16 = 116;
const FEEDBACK: u16 = 117;
const GROUP_NAME: u16 = 118;
const DEFAULT_ICON_COLOR: u16 = 119;
const DEFAULT_ICON_PICK: u16 = 120;
const GROUP_ICON_COLOR: u16 = 121;
const GROUP_ICON_PICK: u16 = 122;
const SAVE_DEFAULT: u16 = 123;
const SYMBOL: u16 = 124;
const ADD_SYMBOL: u16 = 125;
const ADD_PICTURE: u16 = 126;
const DELETE_ICON: u16 = 127;
const SECTION_TITLE: u16 = 128;
const NAV_GENERAL: u16 = 129;
const NAV_CATEGORIES: u16 = 130;
const NAV_CONFIGURATION: u16 = 131;
const SELECT_GROUP: u32 = WM_APP + 1;
const DIALOG_OK: u16 = IDOK as u16;
const DIALOG_CANCEL: u16 = IDCANCEL as u16;
const DM_GETDEFID: u32 = WM_USER;
const DC_HASDEFID: isize = 0x534b;
const BM_GETCHECK: u32 = 0xf0;
const BM_SETCHECK: u32 = 0xf1;
const LBN_SELCHANGE: u16 = 1;
const CBN_SELCHANGE: u16 = 1;
const SCREEN_WIDTH: i32 = 706;
const SCREEN_HEIGHT: i32 = 514;

struct ControlItem {
    window: HWND,
    bounds: [i32; 4],
    tab: Option<Tab>,
    typeface: Typeface,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Tab {
    General,
    Categories,
    Configuration,
}

impl Tab {
    const ALL: [Self; 3] = [Self::General, Self::Categories, Self::Configuration];

    fn navigation(self) -> (u16, &'static str) {
        match self {
            Self::General => (NAV_GENERAL, "通用"),
            Self::Categories => (NAV_CATEGORIES, "分类"),
            Self::Configuration => (NAV_CONFIGURATION, "配置"),
        }
    }
}

#[derive(Clone, Default, Eq, PartialEq)]
enum IconChoice {
    #[default]
    Fallback,
    Arrow,
    Library(IconId),
    Legacy(String),
}

impl IconChoice {
    fn saved(look: &Look, group: bool) -> Self {
        match (&look.glyph, look.icon_id) {
            (_, Some(id)) => Self::Library(id),
            (Some(glyph), _) if !glyph.is_empty() => Self::Legacy(glyph.clone()),
            (Some(_), _) if group => Self::Arrow,
            _ => Self::Fallback,
        }
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Page {
    Settings(Option<GroupId>),
    NewGroup,
    Rename(GroupId),
}

impl Page {
    fn is_name_editor(self) -> bool {
        !matches!(self, Self::Settings(_))
    }
}

struct Window {
    window: HWND,
    page: Page,
    controls: Vec<ControlItem>,
    store: Store,
    data: Settings,
    fonts: [HFONT; 3],
    palette: Palette,
    background: HBRUSH,
    field: HBRUSH,
    dpi: u32,
    tab: Tab,
    building_tab: Option<Tab>,
    default_icons: Vec<IconChoice>,
    group_icons: Vec<IconChoice>,
}

thread_local! {
    static WINDOW: RefCell<Option<Window>> = const { RefCell::new(None) };
}

pub fn run(store: Store, selected: Option<GroupId>) -> io::Result<()> {
    let hr = unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) };
    windows_core::HRESULT(hr).ok()?;
    let result = run_window(store, Page::Settings(selected));
    unsafe { CoUninitialize() };
    result
}

pub fn new_group(store: Store) -> io::Result<()> {
    run_window(store, Page::NewGroup)
}

pub fn rename_group(store: Store, id: GroupId) -> io::Result<()> {
    run_window(store, Page::Rename(id))
}

fn run_window(store: Store, page: Page) -> io::Result<()> {
    let (name, title, width, height) = match page {
        Page::Settings(_) => (CLASS, w!("TrayHome 设置"), SCREEN_WIDTH, SCREEN_HEIGHT),
        Page::NewGroup => (NEW_GROUP_CLASS, w!("新建分组"), 340, 174),
        Page::Rename(_) => (RENAME_GROUP_CLASS, w!("重命名分组"), 340, 174),
    };
    let existing = unsafe { FindWindowW(name, std::ptr::null()) };
    if !existing.is_null() {
        unsafe {
            ShowWindow(existing, SW_RESTORE);
            SetForegroundWindow(existing);
            if let Page::Settings(Some(id)) | Page::Rename(id) = page {
                PostMessageW(existing, SELECT_GROUP, id as WPARAM, 0);
            }
        }
        return Ok(());
    }
    let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
    let class = WNDCLASSW {
        hInstance: instance,
        lpfnWndProc: Some(window_proc),
        lpszClassName: name,
        hIcon: unsafe { LoadIconW(instance, 101 as PCWSTR) },
        hCursor: unsafe { LoadCursorW(std::ptr::null_mut(), IDC_ARROW) },
        ..Default::default()
    };
    if unsafe { RegisterClassW(&class) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let dpi = unsafe { GetDpiForSystem() };
    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
    let (x, y, width, height) = if page.is_name_editor() {
        name_window_bounds(width, height, style, dpi)
    } else {
        (
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            scale(width + 16, dpi),
            scale(height + 39, dpi),
        )
    };
    let window = unsafe {
        CreateWindowExW(
            0,
            name,
            title,
            style,
            x,
            y,
            width,
            height,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            instance,
            std::ptr::null(),
        )
    };
    if window.is_null() {
        return Err(io::Error::last_os_error());
    }
    let read = store.read();
    let error = read.as_ref().err().map(ToString::to_string);
    let mut view = Window {
        window,
        page,
        store,
        controls: Vec::new(),
        data: read.unwrap_or_default(),
        dpi: unsafe { GetDpiForWindow(window) },
        fonts: [std::ptr::null_mut(); 3],
        palette: Palette::new(false),
        background: std::ptr::null_mut(),
        field: std::ptr::null_mut(),
        tab: if matches!(page, Page::Settings(Some(_))) {
            Tab::Categories
        } else {
            Tab::General
        },
        building_tab: None,
        default_icons: Vec::new(),
        group_icons: Vec::new(),
    };
    view.build()?;
    view.layout();
    if let Page::Settings(selected) = page {
        view.refresh(selected);
        view.show_tab(view.tab);
    } else if let Page::Rename(id) = page {
        view.fill_rename(id);
    }
    if let Some(error) = error {
        view.feedback(&error);
    }
    WINDOW.with(|slot| *slot.borrow_mut() = Some(view));
    unsafe {
        ShowWindow(window, SW_SHOW);
        SetForegroundWindow(window);
        if page.is_name_editor() {
            SetFocus(GetDlgItem(window, i32::from(GROUP_NAME)));
        }
    }
    let mut message = MSG::default();
    loop {
        match unsafe { GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) } {
            -1 => return Err(io::Error::last_os_error()),
            0 => {
                WINDOW.with(|slot| *slot.borrow_mut() = None);
                return Ok(());
            }
            _ => unsafe {
                if IsDialogMessageW(window, &message) == 0 {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            },
        }
    }
}

fn name_window_bounds(width: i32, height: i32, style: u32, dpi: u32) -> (i32, i32, i32, i32) {
    let mut frame = RECT {
        left: 0,
        top: 0,
        right: scale(width, dpi),
        bottom: scale(height, dpi),
    };
    unsafe { AdjustWindowRectExForDpi(&mut frame, style, 0, 0, dpi) };
    let (width, height) = (frame.right - frame.left, frame.bottom - frame.top);
    let monitor = unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) };
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if monitor.is_null() || unsafe { GetMonitorInfoW(monitor, &mut info) } == 0 {
        return (CW_USEDEFAULT, CW_USEDEFAULT, width, height);
    }
    let work = info.rcWork;
    let x = (work.right - width - scale(28, dpi)).max(work.left);
    let y = (work.bottom - height - scale(24, dpi)).max(work.top);
    (x, y, width, height)
}

impl Window {
    fn build(&mut self) -> io::Result<()> {
        let label = w!("STATIC");
        let button = w!("BUTTON");
        let edit = w!("EDIT");
        if self.page.is_name_editor() {
            self.add(label, "分组名称", 0, 0, [20, 16, 300, 23])?;
            self.add(
                edit,
                "",
                GROUP_NAME,
                WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL as u32,
                [20, 43, 300, 32],
            )?;
            self.call(GROUP_NAME, EM_SETLIMITTEXT, NAME_LIMIT * 2, 0);
            self.call(
                GROUP_NAME,
                EM_SETCUEBANNER,
                1,
                w!("最多 16 个字符") as LPARAM,
            );
            self.add(label, "", FEEDBACK, 0, [20, 83, 300, 44])?;
            self.add(
                button,
                "保存",
                DIALOG_OK,
                WS_TABSTOP | BS_DEFPUSHBUTTON as u32,
                [140, 132, 86, 32],
            )?;
            self.add(
                button,
                "取消",
                DIALOG_CANCEL,
                WS_TABSTOP,
                [234, 132, 86, 32],
            )?;
            return Ok(());
        }
        self.add_text("TrayHome", 0, Typeface::Heading, [20, 22, 120, 32])?;
        for (index, tab) in Tab::ALL.into_iter().enumerate() {
            let (id, caption) = tab.navigation();
            self.add_button(caption, id, [13, 76 + index as i32 * 47, 121, 38])?;
        }
        self.add_text("", SECTION_TITLE, Typeface::Heading, [165, 20, 500, 41])?;
        self.add_text("", FEEDBACK, Typeface::Muted, [168, 474, 511, 36])?;

        self.building_tab = Some(Tab::General);
        for (id, caption, hint, y) in [
            (AUTO, "开机自启", "登录 Windows 时启动 TrayHome。", 86),
            (COUNTS, "显示数量", "在分组图标旁显示其中的应用数量。", 153),
            (
                RESTORE,
                "恢复上次分类",
                "启动时将托盘应用恢复到之前所在的分组。",
                220,
            ),
        ] {
            self.add(
                button,
                caption,
                id,
                BS_AUTOCHECKBOX as u32 | WS_TABSTOP,
                [182, y, 476, 28],
            )?;
            self.add_text(hint, 0, Typeface::Muted, [203, y + 30, 461, 24])?;
        }
        self.add_text("主题", 0, Typeface::Normal, [182, 300, 130, 24])?;
        self.add_combo(THEME, 497, 295, 167, false)?;
        for theme in ["跟随系统", "浅色", "深色"] {
            self.call(THEME, CB_ADDSTRING, 0, wide(theme).as_ptr() as LPARAM);
        }
        self.add_text("版本号", 0, Typeface::Normal, [182, 364, 160, 24])?;
        self.add_text(
            env!("CARGO_PKG_VERSION"),
            0,
            Typeface::Muted,
            [497, 364, 164, 24],
        )?;

        self.building_tab = Some(Tab::Categories);
        self.add_text("默认分类图标", 0, Typeface::Normal, [181, 82, 260, 22])?;
        self.add_combo(DEFAULT_ICON, 181, 108, 245, true)?;
        self.add_button("删除图标", DELETE_ICON, [435, 108, 92, 30])?;
        self.add(
            edit,
            "",
            SYMBOL,
            WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL as u32,
            [181, 148, 128, 30],
        )?;
        self.call(SYMBOL, EM_SETLIMITTEXT, 8, 0);
        self.call(SYMBOL, EM_SETCUEBANNER, 1, w!("输入符号") as LPARAM);
        self.add_button("添加符号", ADD_SYMBOL, [317, 148, 93, 30])?;
        self.add_button("添加图片…", ADD_PICTURE, [420, 148, 107, 30])?;
        self.add_text(
            "支持 1–4 个字符的符号，或 PNG、JPG、BMP、GIF 图片。",
            0,
            Typeface::Muted,
            [181, 182, 480, 22],
        )?;
        self.add_color("背景颜色", DEFAULT_COLOR, DEFAULT_PICK, 181, 210, false)?;
        self.add_color(
            "图标颜色",
            DEFAULT_ICON_COLOR,
            DEFAULT_ICON_PICK,
            350,
            210,
            false,
        )?;
        self.add_button("保存默认外观", SAVE_DEFAULT, [544, 235, 123, 30])?;

        self.add_text("分类顺序", 0, Typeface::Normal, [181, 300, 150, 22])?;
        self.add(
            w!("LISTBOX"),
            "",
            LIST,
            WS_TABSTOP | WS_BORDER | WS_VSCROLL | LBS_NOTIFY as u32 | LBS_NOINTEGRALHEIGHT as u32,
            [181, 326, 156, 91],
        )?;
        self.add_button("上移", UP, [181, 425, 74, 30])?;
        self.add_button("下移", DOWN, [263, 425, 74, 30])?;
        self.add_text("所选分类图标", 0, Typeface::Normal, [359, 300, 260, 22])?;
        self.add_combo(GROUP_ICON, 359, 326, 308, true)?;
        self.add_color("背景颜色", GROUP_COLOR, GROUP_PICK, 359, 363, true)?;
        self.add_color(
            "图标颜色",
            GROUP_ICON_COLOR,
            GROUP_ICON_PICK,
            517,
            363,
            true,
        )?;
        self.add_button("保存分类外观", SAVE_GROUP, [544, 425, 123, 30])?;

        self.building_tab = Some(Tab::Configuration);
        self.add_text("导出配置", 0, Typeface::Normal, [182, 89, 294, 23])?;
        self.add_text(
            "将分类、图标归属、外观和自定义图标保存为 JSON 文件。",
            0,
            Typeface::Muted,
            [182, 119, 464, 42],
        )?;
        self.add_button("导出 JSON…", EXPORT, [544, 151, 114, 32])?;
        self.add_text("导入配置", 0, Typeface::Normal, [182, 226, 294, 23])?;
        self.add_text(
            "从 JSON 文件导入配置。替换前会保留当前配置的备份。",
            0,
            Typeface::Muted,
            [182, 256, 465, 44],
        )?;
        self.add_button("导入 JSON…", IMPORT, [544, 288, 114, 32])?;
        self.building_tab = None;
        Ok(())
    }

    fn add_text(
        &mut self,
        text: &str,
        id: u16,
        typeface: Typeface,
        bounds: [i32; 4],
    ) -> io::Result<()> {
        self.add(w!("STATIC"), text, id, 0, bounds)?;
        if let Some(item) = self.controls.last_mut() {
            item.typeface = typeface;
        }
        Ok(())
    }

    fn add_button(&mut self, text: &str, id: u16, bounds: [i32; 4]) -> io::Result<()> {
        self.add(
            w!("BUTTON"),
            text,
            id,
            BS_OWNERDRAW as u32 | WS_TABSTOP,
            bounds,
        )
    }

    fn add_combo(&mut self, id: u16, x: i32, y: i32, width: i32, icons: bool) -> io::Result<()> {
        let owner_draw = if icons {
            (CBS_OWNERDRAWFIXED | CBS_HASSTRINGS) as u32
        } else {
            0
        };
        self.add(
            w!("COMBOBOX"),
            "",
            id,
            WS_TABSTOP | CBS_DROPDOWNLIST as u32 | WS_VSCROLL | owner_draw,
            [x, y, width, 285],
        )
    }

    fn show_tab(&mut self, tab: Tab) {
        self.tab = tab;
        self.set_text(SECTION_TITLE, tab.navigation().1);
        for item in &self.controls {
            if let Some(section) = item.tab {
                unsafe {
                    ShowWindow(
                        item.window,
                        if tab == section { SW_SHOWNA } else { SW_HIDE },
                    )
                };
            }
        }
        self.repaint();
    }

    fn add_color(
        &mut self,
        label: &str,
        field: u16,
        picker: u16,
        x: i32,
        y: i32,
        group: bool,
    ) -> io::Result<()> {
        self.add_text(label, 0, Typeface::Muted, [x, y, 150, 22])?;
        self.add(
            w!("EDIT"),
            "",
            field,
            WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL as u32,
            [x, y + 25, 94, 29],
        )?;
        self.call(field, EM_SETLIMITTEXT, 7, 0);
        let hint = if group {
            w!("继承默认")
        } else {
            w!("跟随主题")
        };
        self.call(field, EM_SETCUEBANNER, 1, hint as LPARAM);
        self.add_button("选择…", picker, [x + 99, y + 25, 51, 29])
    }

    fn add(
        &mut self,
        class: PCWSTR,
        text: &str,
        id: u16,
        style: u32,
        bounds: [i32; 4],
    ) -> io::Result<()> {
        let window = unsafe {
            CreateWindowExW(
                0,
                class,
                wide(text).as_ptr(),
                WS_CHILD
                    | if self.building_tab.is_none() {
                        WS_VISIBLE
                    } else {
                        0
                    }
                    | style,
                0,
                0,
                0,
                0,
                self.window,
                usize::from(id) as HMENU,
                GetModuleHandleW(std::ptr::null()),
                std::ptr::null(),
            )
        };
        if window.is_null() {
            return Err(io::Error::last_os_error());
        }
        self.controls.push(ControlItem {
            window,
            bounds,
            tab: self.building_tab,
            typeface: Typeface::Normal,
        });
        Ok(())
    }

    fn layout(&mut self) {
        let fonts = [
            appearance::font(self.dpi, 15, 400),
            appearance::font(self.dpi, 24, 600),
            appearance::font(self.dpi, 13, 400),
        ];
        for control in &self.controls {
            let [x, y, w, h] = control.bounds.map(|value| scale(value, self.dpi));
            unsafe {
                MoveWindow(control.window, x, y, w, h, 1);
                SendMessageW(
                    control.window,
                    WM_SETFONT,
                    fonts[control.typeface as usize] as WPARAM,
                    1,
                );
            }
        }
        for font in self.fonts.into_iter().filter(|font| !font.is_null()) {
            unsafe { DeleteObject(font) };
        }
        self.fonts = fonts;
        if !self.page.is_name_editor() {
            for id in [THEME, DEFAULT_ICON, GROUP_ICON] {
                self.call(
                    id,
                    CB_SETITEMHEIGHT,
                    usize::MAX,
                    scale(24, self.dpi) as LPARAM,
                );
                self.call(id, CB_SETITEMHEIGHT, 0, scale(28, self.dpi) as LPARAM);
            }
        }
        self.apply_theme();
    }

    fn apply_theme(&mut self) {
        let dark = dark_mode(self.data.theme);
        self.palette = Palette::new(dark);
        let background = unsafe { CreateSolidBrush(self.palette.background) };
        let field = unsafe { CreateSolidBrush(self.palette.field) };
        if !self.background.is_null() {
            unsafe { DeleteObject(self.background) };
        }
        if !self.field.is_null() {
            unsafe { DeleteObject(self.field) };
        }
        self.background = background;
        self.field = field;
        let use_dark = i32::from(dark);
        unsafe {
            DwmSetWindowAttribute(
                self.window,
                DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
                (&use_dark as *const i32).cast(),
                std::mem::size_of::<i32>() as u32,
            );
        }
        self.repaint();
    }

    fn repaint(&self) {
        unsafe {
            RedrawWindow(
                self.window,
                std::ptr::null(),
                std::ptr::null_mut(),
                RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN,
            );
        }
    }

    fn paint_background(&self, dc: HDC) {
        let mut rect = RECT::default();
        unsafe { GetClientRect(self.window, &mut rect) };
        appearance::fill(dc, &rect, self.palette.background);
        if self.page.is_name_editor() {
            return;
        }
        rect.right = scale(147, self.dpi);
        appearance::fill(dc, &rect, self.palette.rail);
        let cards: &[[i32; 4]] = match self.tab {
            Tab::General => &[[164, 72, 522, 340]],
            Tab::Categories => &[[164, 70, 522, 207], [164, 288, 522, 178]],
            Tab::Configuration => &[[164, 72, 522, 124], [164, 209, 522, 124]],
        };
        for bounds in cards {
            appearance::rounded(
                dc,
                &appearance::rectangle(self.dpi, *bounds),
                scale(12, self.dpi),
                self.palette.card,
                self.palette.stroke,
            );
        }
        if self.tab == Tab::General {
            for y in [143, 210, 277, 345] {
                let divider = appearance::rectangle(self.dpi, [182, y, 483, 1]);
                appearance::fill(dc, &divider, self.palette.stroke);
            }
        }
    }

    fn draw_item(&self, item: &DRAWITEMSTRUCT) -> bool {
        let id = item.CtlID as u16;
        let mut rect = item.rcItem;
        let dc = item.hDC;
        let palette = &self.palette;
        let font = self.fonts[Typeface::Normal as usize];
        if item.CtlType == ODT_BUTTON {
            let tab = Tab::ALL.into_iter().find(|tab| tab.navigation().0 == id);
            let disabled = item.itemState & ODS_DISABLED != 0;
            let pressed = item.itemState & ODS_SELECTED != 0;
            let primary = matches!(id, SAVE_DEFAULT | SAVE_GROUP | IMPORT | EXPORT) && !disabled;
            let parent = if tab.is_some() {
                palette.rail
            } else {
                palette.card
            };
            let active = tab == Some(self.tab);
            let (fill, border, color) = if primary {
                (palette.primary, palette.primary, 0xffffff)
            } else if active || pressed {
                (palette.selected, palette.selected, palette.accent)
            } else if tab.is_some() || disabled {
                (
                    parent,
                    parent,
                    if disabled {
                        palette.muted
                    } else {
                        palette.text
                    },
                )
            } else {
                (palette.field, palette.stroke, palette.text)
            };
            appearance::fill(dc, &rect, parent);
            appearance::rounded(dc, &rect, scale(7, self.dpi), fill, border);
            if active {
                let marker = RECT {
                    left: rect.left + scale(6, self.dpi),
                    top: rect.top + scale(11, self.dpi),
                    right: rect.left + scale(9, self.dpi),
                    bottom: rect.bottom - scale(11, self.dpi),
                };
                appearance::rounded(
                    dc,
                    &marker,
                    scale(2, self.dpi),
                    palette.accent,
                    palette.accent,
                );
            }
            let value = self.text(id);
            if tab.is_some() {
                rect.left += scale(18, self.dpi);
            }
            appearance::text(
                dc,
                rect,
                &value,
                font,
                color,
                if tab.is_some() { DT_LEFT } else { DT_CENTER },
            );
        } else if item.CtlType == ODT_COMBOBOX && matches!(id, DEFAULT_ICON | GROUP_ICON) {
            let active =
                item.itemState & ODS_SELECTED != 0 && item.itemState & ODS_COMBOBOXEDIT == 0;
            appearance::fill(
                dc,
                &rect,
                if active {
                    palette.selected
                } else {
                    palette.field
                },
            );
            let group = id == GROUP_ICON;
            let choices = if group {
                &self.group_icons
            } else {
                &self.default_icons
            };
            if let Some(choice) = choices.get(item.itemID as usize) {
                let (label, art) = self.icon_label(choice, group);
                let color = if item.itemState & ODS_DISABLED != 0 {
                    palette.muted
                } else {
                    palette.text
                };
                let side = scale(18, self.dpi);
                let top = (rect.top + rect.bottom - side) / 2;
                let left = rect.left + scale(6, self.dpi);
                let preview = RECT {
                    left,
                    top,
                    right: left + side,
                    bottom: top + side,
                };
                let glyph = match (choice, art) {
                    (_, Some(art @ IconArt::Picture(_))) => {
                        if let Some(pixels) = art.pixels() {
                            appearance::picture(dc, preview, &pixels);
                        }
                        ""
                    }
                    (_, Some(IconArt::Symbol(glyph))) | (IconChoice::Legacy(glyph), _) => glyph,
                    (IconChoice::Fallback, _) if group => "↳",
                    _ => "⌃",
                };
                appearance::text(dc, preview, glyph, font, color, DT_CENTER);
                rect.left += scale(32, self.dpi);
                rect.right -= scale(6, self.dpi);
                appearance::text(dc, rect, label, font, color, DT_LEFT);
            }
        } else {
            return false;
        }
        if item.itemState & ODS_FOCUS != 0 {
            let mut focus = item.rcItem;
            let inset = scale(3, self.dpi);
            focus.left += inset;
            focus.top += inset;
            focus.right -= inset;
            focus.bottom -= inset;
            unsafe { DrawFocusRect(dc, &focus) };
        }
        true
    }

    fn call(&self, id: u16, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        unsafe {
            SendMessageW(
                GetDlgItem(self.window, i32::from(id)),
                message,
                wparam,
                lparam,
            )
        }
    }

    fn text(&self, id: u16) -> String {
        let mut buffer = [0u16; 96];
        let length = unsafe {
            GetDlgItemTextW(
                self.window,
                i32::from(id),
                buffer.as_mut_ptr(),
                buffer.len() as i32,
            )
        };
        String::from_utf16_lossy(&buffer[..length as usize])
    }

    fn set_text(&self, id: u16, value: &str) {
        unsafe { SetDlgItemTextW(self.window, i32::from(id), wide(value).as_ptr()) };
    }

    fn feedback(&self, message: &str) {
        self.set_text(FEEDBACK, message);
    }

    fn fill_rename(&self, id: GroupId) {
        if let Some(group) = self.data.groups.iter().find(|group| group.id == id) {
            self.set_text(GROUP_NAME, &group.name);
            self.feedback("");
            self.call(GROUP_NAME, EM_SETSEL, 0, -1);
        } else {
            self.set_text(GROUP_NAME, "");
            self.feedback("这个分组已被删除。");
        }
    }

    fn selected(&self) -> Option<GroupId> {
        let index = self.call(LIST, LB_GETCURSEL, 0, 0);
        self.data.groups.get(index as usize).map(|group| group.id)
    }

    fn refresh(&mut self, group: Option<GroupId>) {
        if self.page.is_name_editor() {
            self.apply_theme();
            return;
        }
        for (id, enabled) in [
            (AUTO, self.data.auto_start),
            (RESTORE, self.data.restore_on_start),
            (COUNTS, self.data.show_counts),
        ] {
            self.call(id, BM_SETCHECK, usize::from(enabled), 0);
        }
        self.call(THEME, CB_SETCURSEL, self.data.theme as usize, 0);
        self.default_icons = self.fill_icons(DEFAULT_ICON, &self.data.default_look);
        self.update_delete_button();
        self.set_text(
            DEFAULT_COLOR,
            self.data.default_look.color.as_deref().unwrap_or_default(),
        );
        self.set_text(
            DEFAULT_ICON_COLOR,
            self.data
                .default_look
                .icon_color
                .as_deref()
                .unwrap_or_default(),
        );
        self.call(LIST, LB_RESETCONTENT, 0, 0);
        for entry in &self.data.groups {
            self.call(LIST, LB_ADDSTRING, 0, wide(&entry.name).as_ptr() as LPARAM);
        }
        if let Some(index) = self
            .data
            .groups
            .iter()
            .position(|entry| Some(entry.id) == group)
            .or_else(|| (!self.data.groups.is_empty()).then_some(0))
        {
            self.call(LIST, LB_SETCURSEL, index, 0);
        }
        self.show_group();
        self.apply_theme();
    }

    fn show_group(&mut self) {
        let look = self
            .selected()
            .and_then(|id| self.data.groups.iter().find(|group| group.id == id))
            .map(|group| &group.look);
        self.group_icons = self.fill_icons(GROUP_ICON, look.unwrap_or(&Look::default()));
        self.set_text(
            GROUP_COLOR,
            look.and_then(|look| look.color.as_deref())
                .unwrap_or_default(),
        );
        self.set_text(
            GROUP_ICON_COLOR,
            look.and_then(|look| look.icon_color.as_deref())
                .unwrap_or_default(),
        );
        for id in [
            GROUP_ICON,
            GROUP_COLOR,
            GROUP_PICK,
            GROUP_ICON_COLOR,
            GROUP_ICON_PICK,
            SAVE_GROUP,
        ] {
            unsafe {
                EnableWindow(
                    GetDlgItem(self.window, i32::from(id)),
                    i32::from(look.is_some()),
                )
            };
        }
        let index = self.call(LIST, LB_GETCURSEL, 0, 0);
        self.enable(UP, index > 0);
        self.enable(
            DOWN,
            index >= 0 && (index as usize + 1) < self.data.groups.len(),
        );
    }

    fn enable(&self, id: u16, enabled: bool) {
        unsafe { EnableWindow(GetDlgItem(self.window, i32::from(id)), i32::from(enabled)) };
    }

    fn fill_icons(&self, control: u16, look: &Look) -> Vec<IconChoice> {
        let group = control == GROUP_ICON;
        let selected = IconChoice::saved(look, group);
        let mut choices = vec![IconChoice::Fallback];
        if group {
            choices.push(IconChoice::Arrow);
        }
        choices.extend(
            self.data
                .icons
                .iter()
                .map(|icon| IconChoice::Library(icon.id)),
        );
        if matches!(selected, IconChoice::Legacy(_)) {
            choices.push(selected.clone());
        }
        self.call(control, CB_RESETCONTENT, 0, 0);
        for choice in &choices {
            let (label, art) = self.icon_label(choice, group);
            let accessible = match art {
                Some(IconArt::Symbol(glyph)) if label != glyph => format!("{label}  {glyph}"),
                _ => label.into(),
            };
            self.call(
                control,
                CB_ADDSTRING,
                0,
                wide(accessible).as_ptr() as LPARAM,
            );
        }
        let index = choices
            .iter()
            .position(|entry| entry == &selected)
            .unwrap_or(0);
        self.call(control, CB_SETCURSEL, index, 0);
        choices
    }

    fn icon_label<'a>(
        &'a self,
        choice: &'a IconChoice,
        group: bool,
    ) -> (&'a str, Option<&'a IconArt>) {
        match choice {
            IconChoice::Fallback if group => ("继承默认图标", None),
            IconChoice::Fallback | IconChoice::Arrow => ("方向箭头", None),
            IconChoice::Library(id) => self.data.icon(*id).map_or(("方向箭头", None), |icon| {
                (
                    if icon.name.is_empty() {
                        "自定义图片"
                    } else {
                        &icon.name
                    },
                    Some(&icon.art),
                )
            }),
            IconChoice::Legacy(_) => ("原有符号", None),
        }
    }

    fn icon_choice(&self, control: u16) -> IconChoice {
        let choices = if control == GROUP_ICON {
            &self.group_icons
        } else {
            &self.default_icons
        };
        choices
            .get(self.call(control, CB_GETCURSEL, 0, 0) as usize)
            .cloned()
            .unwrap_or_default()
    }

    fn update_delete_button(&self) {
        self.enable(
            DELETE_ICON,
            matches!(self.icon_choice(DEFAULT_ICON), IconChoice::Library(_)),
        );
    }

    fn add_library_icon(&mut self, name: &str, art: IconArt) -> io::Result<()> {
        let mut id = 0;
        let background = self.text(DEFAULT_COLOR);
        let tint = self.text(DEFAULT_ICON_COLOR);
        self.commit(|settings| {
            id = settings.add_icon(name, art)?;
            Ok(())
        })?;
        if let Some(index) = self
            .default_icons
            .iter()
            .position(|choice| *choice == IconChoice::Library(id))
        {
            self.call(DEFAULT_ICON, CB_SETCURSEL, index, 0);
        }
        self.set_text(DEFAULT_COLOR, &background);
        self.set_text(DEFAULT_ICON_COLOR, &tint);
        self.update_delete_button();
        self.feedback("图标已加入图标库。点击「保存默认外观」可将它用于新建及继承默认外观的分类。");
        Ok(())
    }

    fn delete_library_icon(&mut self) -> io::Result<()> {
        let IconChoice::Library(id) = self.icon_choice(DEFAULT_ICON) else {
            return Ok(());
        };
        let confirm = unsafe {
            MessageBoxW(
                self.window,
                w!("从图标库移除选中的图标？使用它的分类将回到默认图标。"),
                w!("删除分类图标"),
                MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2,
            )
        };
        if confirm == IDYES {
            self.commit(|settings| {
                settings.remove_icon(id);
                Ok(())
            })?;
            self.feedback("图标已从图标库删除");
        }
        Ok(())
    }

    fn commit(&mut self, change: impl FnOnce(&mut Settings) -> io::Result<()>) -> io::Result<()> {
        let selected = self.selected();
        self.data = self.store.update(change)?;
        self.refresh(selected);
        self.feedback("已保存");
        crate::reload_profile();
        Ok(())
    }

    fn command(&mut self, id: u16, event: u16) -> io::Result<()> {
        if self.page.is_name_editor() {
            if event == 0 {
                if id == DIALOG_OK {
                    let name = self.text(GROUP_NAME);
                    self.store.update(|settings| match self.page {
                        Page::Rename(id) => settings.rename(id, &name),
                        _ => settings.add(&name).map(|_| ()),
                    })?;
                    crate::reload_profile();
                }
                if matches!(id, DIALOG_OK | DIALOG_CANCEL) {
                    unsafe { PostMessageW(self.window, WM_CLOSE, 0, 0) };
                }
            }
            return Ok(());
        }
        if id == LIST && event == LBN_SELCHANGE {
            self.show_group();
            return Ok(());
        }
        if id == DEFAULT_ICON && event == CBN_SELCHANGE {
            self.update_delete_button();
            return Ok(());
        }
        if id == THEME && event == CBN_SELCHANGE {
            let theme = match self.call(THEME, CB_GETCURSEL, 0, 0) {
                1 => Theme::Light,
                2 => Theme::Dark,
                _ => Theme::System,
            };
            return self.commit(|settings| {
                settings.theme = theme;
                Ok(())
            });
        }
        if event != 0 {
            return Ok(());
        }
        if let Some(tab) = Tab::ALL.into_iter().find(|tab| tab.navigation().0 == id) {
            self.show_tab(tab);
            return Ok(());
        }
        match id {
            AUTO => {
                let enable = self.call(AUTO, BM_GETCHECK, 0, 0) == 1;
                autostart(enable)?;
                let old = self.data.auto_start;
                if let Err(error) = self.commit(|settings| {
                    settings.auto_start = enable;
                    Ok(())
                }) {
                    let _ = autostart(old);
                    self.call(AUTO, BM_SETCHECK, usize::from(old), 0);
                    return Err(error);
                }
            }
            RESTORE => {
                let restore = self.call(RESTORE, BM_GETCHECK, 0, 0) == 1;
                self.commit(|settings| {
                    settings.restore_on_start = restore;
                    Ok(())
                })?;
            }
            COUNTS => {
                let counts = self.call(COUNTS, BM_GETCHECK, 0, 0) == 1;
                self.commit(|settings| {
                    settings.show_counts = counts;
                    Ok(())
                })?;
            }
            UP | DOWN => {
                if let Some(group) = self.selected() {
                    let offset = if id == UP { -1 } else { 1 };
                    self.commit(|settings| settings.reorder(group, offset))?;
                }
            }
            DEFAULT_PICK | GROUP_PICK | DEFAULT_ICON_PICK | GROUP_ICON_PICK => {
                let field = match id {
                    DEFAULT_PICK => DEFAULT_COLOR,
                    DEFAULT_ICON_PICK => DEFAULT_ICON_COLOR,
                    GROUP_ICON_PICK => GROUP_ICON_COLOR,
                    _ => GROUP_COLOR,
                };
                if let Some(color) = choose_color(self.window, &self.text(field)) {
                    self.set_text(field, &color);
                }
            }
            SAVE_DEFAULT => {
                let look = self.look(DEFAULT_ICON, DEFAULT_COLOR, DEFAULT_ICON_COLOR);
                look.validate()?;
                self.commit(|settings| {
                    settings.default_look = look;
                    Ok(())
                })?;
            }
            SAVE_GROUP => {
                if let Some(group) = self.selected() {
                    let look = self.look(GROUP_ICON, GROUP_COLOR, GROUP_ICON_COLOR);
                    look.validate()?;
                    self.commit(|settings| {
                        settings.group_mut(group)?.look = look;
                        Ok(())
                    })?;
                }
            }
            ADD_SYMBOL => {
                let symbol = self.text(SYMBOL);
                self.add_library_icon("自定义符号", IconArt::symbol(&symbol)?)?;
                self.set_text(SYMBOL, "");
            }
            ADD_PICTURE => {
                if let Some(path) = file_dialog(self.window, FileKind::Picture)? {
                    let name = path.file_stem().unwrap_or_default().to_string_lossy();
                    self.add_library_icon(&name, crate::icon_import::load(&path)?)?;
                }
            }
            DELETE_ICON => self.delete_library_icon()?,
            IMPORT => self.import()?,
            EXPORT => {
                if let Some(file) = file_dialog(self.window, FileKind::Export)? {
                    self.store.read()?.export(&file)?;
                    self.feedback("已导出配置");
                }
            }
            _ => (),
        }
        Ok(())
    }

    fn look(&self, choice: u16, color: u16, icon: u16) -> Look {
        let (glyph, icon_id) = match self.icon_choice(choice) {
            IconChoice::Fallback => (None, None),
            IconChoice::Arrow => (Some(String::new()), None),
            IconChoice::Legacy(glyph) => (Some(glyph), None),
            IconChoice::Library(id) => (None, Some(id)),
        };
        let color = self.text(color).trim().to_uppercase();
        let icon_color = self.text(icon).trim().to_uppercase();
        Look {
            full_color: false,
            glyph,
            icon_id,
            color: (!color.is_empty()).then_some(color),
            icon_color: (!icon_color.is_empty()).then_some(icon_color),
        }
    }

    fn import(&mut self) -> io::Result<()> {
        let Some(file) = file_dialog(self.window, FileKind::Import)? else {
            return Ok(());
        };
        let incoming = Settings::from_file(&file)?;
        let confirmed = unsafe {
            MessageBoxW(
                self.window,
                w!("导入会替换当前分类、归属和设置。当前配置将保留为备份。"),
                w!("导入 TrayHome 配置"),
                MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2,
            )
        };
        if confirmed != IDYES {
            return Ok(());
        }
        let old = self.data.auto_start;
        autostart(incoming.auto_start)?;
        match self.store.import(incoming) {
            Ok(settings) => self.data = settings,
            Err(error) => {
                let _ = autostart(old);
                return Err(error);
            }
        }
        self.refresh(None);
        self.feedback("已导入配置");
        crate::reload_profile();
        Ok(())
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        for handle in self.fonts.into_iter().chain([self.background, self.field]) {
            if !handle.is_null() {
                unsafe { DeleteObject(handle) };
            }
        }
    }
}

unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        DM_GETDEFID => {
            WINDOW.with(|slot| {
                if slot.try_borrow().ok().is_some_and(|slot| {
                    slot.as_ref().is_some_and(|view| view.page.is_name_editor())
                }) {
                    (DC_HASDEFID << 16) | DIALOG_OK as isize
                } else {
                    0
                }
            })
        }
        SELECT_GROUP => {
            WINDOW.with(|slot| {
                if let Ok(mut slot) = slot.try_borrow_mut()
                    && let Some(view) = slot.as_mut()
                {
                    match view.store.read() {
                        Ok(settings) => {
                            view.data = settings;
                            let id = wparam as GroupId;
                            match view.page {
                                Page::Settings(_) => {
                                    view.refresh(Some(id));
                                    view.show_tab(Tab::Categories);
                                }
                                Page::Rename(_) => {
                                    view.page = Page::Rename(id);
                                    view.fill_rename(id);
                                }
                                Page::NewGroup => (),
                            }
                        }
                        Err(error) => view.feedback(&error.to_string()),
                    }
                }
            });
            0
        }
        WM_COMMAND => {
            WINDOW.with(|slot| {
                if let Ok(mut slot) = slot.try_borrow_mut()
                    && let Some(view) = slot.as_mut()
                    && let Err(error) = view.command(wparam as u16, (wparam >> 16) as u16)
                {
                    view.feedback(&error.to_string());
                }
            });
            0
        }
        WM_DPICHANGED => {
            let bounds = unsafe { &*(lparam as *const RECT) };
            unsafe {
                SetWindowPos(
                    window,
                    std::ptr::null_mut(),
                    bounds.left,
                    bounds.top,
                    bounds.right - bounds.left,
                    bounds.bottom - bounds.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                )
            };
            WINDOW.with(|slot| {
                if let Ok(mut slot) = slot.try_borrow_mut()
                    && let Some(view) = slot.as_mut()
                {
                    view.dpi = (wparam & 0xffff) as u32;
                    view.layout();
                }
            });
            0
        }
        WM_SETTINGCHANGE => {
            WINDOW.with(|slot| {
                if let Ok(mut slot) = slot.try_borrow_mut()
                    && let Some(view) = slot.as_mut()
                {
                    view.apply_theme();
                }
            });
            0
        }
        WM_MEASUREITEM if matches!(wparam as u16, DEFAULT_ICON | GROUP_ICON) => {
            let measure = unsafe { &mut *(lparam as *mut MEASUREITEMSTRUCT) };
            measure.itemHeight = scale(28, unsafe { GetDpiForWindow(window) }) as u32;
            1
        }
        WM_DRAWITEM => WINDOW.with(|slot| {
            let Ok(slot) = slot.try_borrow() else {
                return 0;
            };
            let item = unsafe { &*(lparam as *const DRAWITEMSTRUCT) };
            slot.as_ref().is_some_and(|view| view.draw_item(item)) as LRESULT
        }),
        WM_ACTIVATE if wparam as u16 != 0 => {
            WINDOW.with(|slot| {
                if let Ok(mut slot) = slot.try_borrow_mut()
                    && let Some(view) = slot.as_mut()
                    && let Ok(settings) = view.store.read()
                    && settings != view.data
                {
                    let selected = view.selected();
                    view.data = settings;
                    view.refresh(selected);
                }
            });
            unsafe { DefWindowProcW(window, message, wparam, lparam) }
        }
        WM_ERASEBKGND | WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX
        | WM_CTLCOLORBTN => WINDOW.with(|slot| {
            let Ok(slot) = slot.try_borrow() else {
                return unsafe { DefWindowProcW(window, message, wparam, lparam) };
            };
            let Some(view) = slot.as_ref() else {
                return unsafe { DefWindowProcW(window, message, wparam, lparam) };
            };
            let dc = wparam as HDC;
            if message == WM_ERASEBKGND {
                view.paint_background(dc);
                return 1;
            }
            let editing = matches!(message, WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX)
                || view.controls.iter().any(|item| {
                    item.window == lparam as HWND
                        && matches!(
                            unsafe { GetDlgCtrlID(item.window) } as u16,
                            SYMBOL
                                | DEFAULT_COLOR
                                | DEFAULT_ICON_COLOR
                                | GROUP_COLOR
                                | GROUP_ICON_COLOR
                        )
                });
            let muted = view.controls.iter().any(|control| {
                control.window == lparam as HWND && control.typeface == Typeface::Muted
            });
            unsafe {
                SetTextColor(
                    dc,
                    if muted {
                        view.palette.muted
                    } else {
                        view.palette.text
                    },
                );
                SetBkColor(
                    dc,
                    if editing {
                        view.palette.field
                    } else {
                        view.palette.card
                    },
                );
                SetBkMode(dc, if editing { OPAQUE } else { TRANSPARENT } as i32);
            }
            if editing {
                view.field as LRESULT
            } else {
                unsafe { GetStockObject(HOLLOW_BRUSH) as LRESULT }
            }
        }),
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            0
        }
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

fn scale(value: i32, dpi: u32) -> i32 {
    (value * dpi as i32 + 48) / 96
}

pub fn autostart(enable: bool) -> io::Result<()> {
    let result = if enable {
        let exe = std::env::current_exe()?;
        let command = wide(format!("\"{}\" --autostart", exe.display()));
        if command.len() > 261 {
            return Err(io::Error::other("程序路径过长，无法注册为开机启动项"));
        }
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN,
                w!("TrayHome"),
                REG_SZ,
                command.as_ptr().cast(),
                (command.len() * 2) as u32,
            )
        }
    } else {
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, w!("TrayHome")) }
    };
    match result {
        0 => Ok(()),
        2 if !enable => Ok(()),
        code => Err(io::Error::from_raw_os_error(code as i32)),
    }
}

pub(crate) fn dark_mode(theme: Theme) -> bool {
    match theme {
        Theme::Dark => true,
        Theme::Light => false,
        Theme::System => {
            let mut mode = 1_u32;
            let mut bytes = 4_u32;
            unsafe {
                RegGetValueW(
                    HKEY_CURRENT_USER,
                    w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
                    w!("AppsUseLightTheme"),
                    RRF_RT_REG_DWORD,
                    std::ptr::null_mut(),
                    (&mut mode as *mut u32).cast(),
                    &mut bytes,
                );
            }
            mode == 0
        }
    }
}

fn choose_color(owner: HWND, current: &str) -> Option<String> {
    let mut custom = [0x00ffffff_u32; 16];
    let rgb = u32::from_str_radix(current.trim_start_matches('#'), 16).unwrap_or(0x7c3aed);
    let mut choose = CHOOSECOLORW {
        lStructSize: std::mem::size_of::<CHOOSECOLORW>() as u32,
        hwndOwner: owner,
        rgbResult: rgb_to_bgr(rgb),
        lpCustColors: custom.as_mut_ptr(),
        Flags: CC_FULLOPEN | CC_RGBINIT,
        ..Default::default()
    };
    (unsafe { ChooseColorW(&mut choose) } != 0)
        .then(|| format!("#{:06X}", rgb_to_bgr(choose.rgbResult)))
}

fn rgb_to_bgr(rgb: COLORREF) -> COLORREF {
    (rgb & 0xff) << 16 | rgb & 0xff00 | (rgb & 0xff0000) >> 16
}

pub(crate) enum FileKind {
    Export,
    Import,
    Picture,
}

pub(crate) fn file_dialog(owner: HWND, kind: FileKind) -> io::Result<Option<PathBuf>> {
    let save = matches!(kind, FileKind::Export);
    let picture = matches!(kind, FileKind::Picture);
    let mut file = [0u16; 4096];
    if save {
        for (target, source) in file.iter_mut().zip("TrayHome.json".encode_utf16()) {
            *target = source;
        }
    }
    let mut dialog = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: if picture {
            w!("图片 (*.png;*.jpg;*.jpeg;*.bmp;*.gif)\0*.png;*.jpg;*.jpeg;*.bmp;*.gif\0")
        } else {
            w!("TrayHome 配置 (*.json)\0*.json\0")
        },
        lpstrFile: file.as_mut_ptr(),
        nMaxFile: file.len() as u32,
        lpstrDefExt: if picture {
            std::ptr::null()
        } else {
            w!("json")
        },
        Flags: OFN_EXPLORER
            | OFN_NOCHANGEDIR
            | OFN_PATHMUSTEXIST
            | if save {
                OFN_OVERWRITEPROMPT
            } else {
                OFN_FILEMUSTEXIST
            },
        ..Default::default()
    };
    let ok = unsafe {
        if save {
            GetSaveFileNameW(&mut dialog)
        } else {
            GetOpenFileNameW(&mut dialog)
        }
    };
    if ok == 0 {
        let error = unsafe { CommDlgExtendedError() };
        return if error == 0 {
            Ok(None)
        } else {
            Err(io::Error::other(format!("文件对话框错误 0x{error:08X}")))
        };
    }
    use std::os::windows::ffi::OsStringExt;
    let name = file.split(|ch| *ch == 0).next().unwrap_or_default();
    Ok(Some(std::ffi::OsString::from_wide(name).into()))
}
