use crate::api::*;
use crate::settings::{Group, GroupId, GroupPosition, ICON_SIDE, IconArt, Settings, Theme};
use crate::taskbar;
use std::ffi::c_void;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use windows_core::{
    AgileReference, EventRevoker, GUID, HRESULT, HSTRING, IInspectable, IInspectable_Vtbl,
    IUnknownImpl, Interface, Result, RuntimeName, implement,
};

const VISIBLE_ROWS: usize = 2;
const TILE_WIDTH: f64 = 40.0;
const TILE_HEIGHT: f64 = 40.0;
const GROUP_STRIP: &str = r#"<StackPanel
    xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation"
    Orientation="Horizontal" VerticalAlignment="Center" Spacing="1" />"#;

const GROUP_BUTTON: &str = r#"<Button
    xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation"
    MinWidth="40" Height="40" Padding="7,0" BorderThickness="0" CornerRadius="7"
    Background="Transparent" AutomationProperties.AutomationId="TrayHome.Group" />"#;

const GROUP_LABEL: &str = r#"<StackPanel
    xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation"
    xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml"
    Orientation="Horizontal" Spacing="4" VerticalAlignment="Center">
    <TextBlock x:Name="Icon" FontSize="15" VerticalAlignment="Center" />
    <Image x:Name="Picture" Width="18" Height="18" Stretch="Uniform"
           VerticalAlignment="Center" Visibility="Collapsed" />
    <TextBlock x:Name="Count" FontSize="12" VerticalAlignment="Center" Visibility="Collapsed" />
</StackPanel>"#;

const GROUP_CONTENT: &str = r#"<Grid
    xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation"
    xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml"
    AutomationProperties.AutomationId="TrayHome.Popup">
    <Grid.ColumnDefinitions>
        <ColumnDefinition Width="Auto" /><ColumnDefinition Width="24" />
    </Grid.ColumnDefinitions>
    <Grid.RowDefinitions>
        <RowDefinition Height="Auto" /><RowDefinition Height="Auto" /><RowDefinition Height="Auto" />
    </Grid.RowDefinitions>
    <ScrollViewer x:Name="Rows" Width="40" Height="40" HorizontalAlignment="Left"
                  HorizontalScrollBarVisibility="Disabled" VerticalScrollBarVisibility="Auto"
                  AutomationProperties.AutomationId="TrayHome.IconRows">
        <StackPanel x:Name="Icons" />
    </ScrollViewer>
    <TextBlock x:Name="Empty" Text="拖入" AutomationProperties.Name="拖入图标"
               VerticalAlignment="Center" HorizontalAlignment="Center" />
    <Button x:Name="Delete" Grid.Column="1" Content="&#x00D7;" Width="24" Height="24"
            Padding="0" VerticalAlignment="Top" Background="Transparent" BorderThickness="0" CornerRadius="5"
            AutomationProperties.Name="删除分类" AutomationProperties.AutomationId="TrayHome.Delete" />
    <StackPanel x:Name="ConfirmDelete" Grid.Row="1" Grid.ColumnSpan="2" MinWidth="205" Visibility="Collapsed" Spacing="6" Margin="4,8,4,0">
        <TextBlock Text="删除这个分类？其中的图标将返回 Windows 托盘。" TextWrapping="Wrap"
                   AutomationProperties.AutomationId="TrayHome.DeletePrompt" />
        <StackPanel Orientation="Horizontal" Spacing="8">
            <Button x:Name="DeleteYes" Content="确认删除" />
            <Button x:Name="DeleteNo" Content="取消" />
        </StackPanel>
    </StackPanel>
    <TextBlock x:Name="ErrorText" Grid.Row="2" Grid.ColumnSpan="2" Visibility="Collapsed" TextWrapping="Wrap" />
</Grid>"#;

const FLYOUT_STYLE: &str = r#"<Style
    xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation"
    TargetType="FlyoutPresenter">
    <Setter Property="Padding" Value="4" />
    <Setter Property="CornerRadius" Value="12" />
    <Setter Property="MinWidth" Value="0" />
    <Setter Property="MinHeight" Value="0" />
</Style>"#;

pub struct GroupButton {
    pub id: GroupId,
    pub button: Button,
    icon: TextBlock,
    count: TextBlock,
    tooltip: ToolTip,
    glyph: String,
    background: Option<u32>,
    hovered: bool,
    shown: Option<(bool, bool, Option<usize>)>,
    _events: [EventRevoker; 3],
}

impl GroupButton {
    fn new(group: &Group, settings: &Settings) -> Result<Self> {
        let button = load::<Button>(GROUP_BUTTON)?;
        let content = load::<FrameworkElement>(
            &GROUP_LABEL
                .replace("=\"15\"", &format!("=\"{}\"", settings.panel.size))
                .replace("=\"18\"", &format!("=\"{}\"", settings.panel.size + 2)),
        )?;
        let icon: TextBlock = find(&content, "Icon")?;
        let count = find(&content, "Count")?;
        let look = if group.look.icon_id.is_some() || group.look.glyph.is_some() {
            &group.look
        } else {
            &settings.default_look
        };
        let glyph = match look
            .icon_id
            .and_then(|id| settings.icon(id))
            .map(|icon| &icon.art)
        {
            Some(IconArt::Symbol(glyph)) => glyph.clone(),
            Some(art @ IconArt::Picture(_)) => {
                if let Some(pixels) = art.pixels() {
                    let picture: Image = find(&content, "Picture")?;
                    picture.SetSource(&bitmap(&pixels)?)?;
                    set_visible(&picture, true)?;
                    set_visible(&icon, false)?;
                }
                String::new()
            }
            None => look.glyph.clone().unwrap_or_default(),
        };
        if !group.look.full_color
            && let Some(rgb) = parse_color(
                group
                    .look
                    .icon_color
                    .as_deref()
                    .or(settings.default_look.icon_color.as_deref()),
            )
        {
            icon.SetIsColorFontEnabled(false)?;
            icon.SetForeground(&color_brush(rgb, 255)?)?;
        } else {
            icon.SetIsColorFontEnabled(true)?;
        }
        button.cast::<ContentControl>()?.SetContent(&content)?;

        let id = group.id;
        let menu = MenuFlyout::new()?;
        menu.cast::<FlyoutBase>()?
            .SetShouldConstrainToRootBounds(false)?;
        let rename = menu_item(&menu, "重命名", move || taskbar::rename_group(id))?;
        let settings_click = menu_item(&menu, "设置", move || taskbar::open_settings(id))?;
        button.cast::<UIElement>()?.SetContextFlyout(&menu)?;

        let tooltip: ToolTip = load(
            r#"<ToolTip xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation" />"#,
        )?;
        let name = HSTRING::from(group.name.as_str());
        AutomationProperties::SetName(&button, &name)?;
        tooltip
            .cast::<ContentControl>()?
            .SetContent(&PropertyValue::CreateString(&name)?)?;
        tooltip.SetPlacementTarget(&button)?;
        ToolTipService::SetToolTip(&button, &tooltip)?;

        let press = click(&button, move || taskbar::open_group(id))?;
        let mut entry = Self {
            id,
            button,
            icon,
            count,
            tooltip,
            glyph,
            background: parse_color(
                group
                    .look
                    .color
                    .as_deref()
                    .or(settings.default_look.color.as_deref()),
            ),
            hovered: false,
            shown: None,
            _events: [press, rename, settings_click],
        };
        entry.show(false, false, settings.show_counts.then_some(0))?;
        Ok(entry)
    }

    fn show(&mut self, expanded: bool, hovered: bool, count: Option<usize>) -> Result<()> {
        if self.shown == Some((expanded, hovered, count)) {
            return Ok(());
        }
        let glyph = if self.glyph.is_empty() {
            if expanded { "⌄" } else { "⌃" }
        } else {
            &self.glyph
        };
        self.icon.SetText(&HSTRING::from(glyph))?;
        set_visible(&self.count, count.is_some())?;
        if let Some(count) = count {
            self.count.SetText(&HSTRING::from(count.to_string()))?;
        }

        let alpha = if hovered {
            155
        } else if expanded {
            110
        } else if self.background.is_some() {
            58
        } else {
            0
        };
        let background = color_brush(self.background.unwrap_or(0x7c3aed), alpha)?;
        self.button.cast::<Control>()?.SetBackground(&background)?;
        if hovered != self.hovered {
            let _ = self.tooltip.SetIsOpen(hovered);
        }
        self.hovered = hovered;
        self.shown = Some((expanded, hovered, count));
        Ok(())
    }
}

windows_core::imp::define_interface!(
    IBufferByteAccess,
    IBufferByteAccess_Vtbl,
    0x905a0fef_bc53_11df_8c49_001e4fc686da
);

#[repr(C)]
pub struct IBufferByteAccess_Vtbl {
    base: windows_core::IUnknown_Vtbl,
    buffer: unsafe extern "system" fn(*mut c_void, *mut *mut u8) -> HRESULT,
}

fn bitmap(pixels: &[u8; ICON_SIDE * ICON_SIDE * 4]) -> Result<WriteableBitmap> {
    let bitmap = WriteableBitmap::CreateInstanceWithDimensions(ICON_SIDE as i32, ICON_SIDE as i32)?;
    let pixel_buffer = bitmap.PixelBuffer()?;
    let access = pixel_buffer.cast::<IBufferByteAccess>()?;
    let mut bytes = std::ptr::null_mut();
    unsafe {
        (access.vtable().buffer)(access.as_raw(), &mut bytes).ok()?;
        if bytes.is_null() || (pixel_buffer.Capacity()? as usize) < pixels.len() {
            return Err(HRESULT(0x8000_4005_u32 as i32).into());
        }
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), bytes, pixels.len());
    }
    bitmap.Invalidate()?;
    Ok(bitmap)
}

fn parse_color(value: Option<&str>) -> Option<u32> {
    u32::from_str_radix(value?.strip_prefix('#')?, 16).ok()
}

fn color_brush(rgb: u32, alpha: u8) -> Result<SolidColorBrush> {
    let brush = SolidColorBrush::new()?;
    brush.SetColor(Color {
        A: alpha,
        R: (rgb >> 16) as u8,
        G: (rgb >> 8) as u8,
        B: rgb as u8,
    })?;
    Ok(brush)
}

fn menu_item(
    menu: &MenuFlyout,
    title: &str,
    action: impl Fn() + Send + Sync + 'static,
) -> Result<EventRevoker> {
    let item = MenuFlyoutItem::new()?;
    item.SetText(&HSTRING::from(title))?;
    let click = item.Click(move |_, _| action())?;
    menu.Items()?.Append(&item)?;
    Ok(click)
}

pub struct Strip {
    pub panel: Panel,
    pub after_icons: Panel,
    pub groups: Vec<GroupButton>,
}

impl Strip {
    pub fn new(settings: &Settings) -> Result<Self> {
        let mut strip = Self {
            panel: load::<Panel>(GROUP_STRIP)?,
            after_icons: load::<Panel>(GROUP_STRIP)?,
            groups: Vec::new(),
        };
        strip.set_groups(settings)?;
        Ok(strip)
    }

    pub fn set_groups(&mut self, settings: &Settings) -> Result<()> {
        let groups = settings
            .groups
            .iter()
            .map(|group| GroupButton::new(group, settings))
            .collect::<Result<Vec<_>>>()?;
        apply_theme(&self.panel, settings.theme)?;
        apply_theme(&self.after_icons, settings.theme)?;
        let children = self.panel.Children()?;
        let after = self.after_icons.Children()?;
        children.Clear()?;
        after.Clear()?;
        for (group, saved) in groups.iter().zip(&settings.groups) {
            let target = match saved.position {
                GroupPosition::BeforeIcons => &children,
                GroupPosition::AfterIcons => &after,
            };
            target.Append(&group.button)?;
        }
        self.groups = groups;
        Ok(())
    }

    pub fn show(
        &mut self,
        expanded: Option<GroupId>,
        hover: Option<GroupId>,
        count: impl Fn(GroupId) -> Option<usize>,
    ) -> Result<()> {
        for group in &mut self.groups {
            group.show(
                expanded == Some(group.id),
                hover == Some(group.id),
                count(group.id),
            )?;
        }
        Ok(())
    }
}

pub struct GroupPopup {
    pub id: GroupId,
    pub pane: FrameworkElement,
    flyout: Flyout,
    confirm: FrameworkElement,
    message: TextBlock,
    icons: Panel,
    rows: FrameworkElement,
    empty: TextBlock,
    close_requested: Arc<AtomicBool>,
    _press: DragBinding,
    _events: [EventRevoker; 5],
    rendered: Vec<usize>,
    layout: crate::settings::Panel,
}

impl GroupPopup {
    pub fn new(id: GroupId, settings: &Settings) -> Result<Self> {
        let theme = settings.theme;
        let pane = load::<FrameworkElement>(GROUP_CONTENT)?;
        apply_theme(&pane, theme)?;
        let delete = click(&find(&pane, "Delete")?, || taskbar::confirm_delete(true))?;
        let yes = click(&find(&pane, "DeleteYes")?, move || {
            taskbar::delete_group(id)
        })?;
        let no = click(&find(&pane, "DeleteNo")?, || taskbar::confirm_delete(false))?;
        let press = DragBinding::new(pane.cast()?)?;
        let (flyout, closed) = flyout(&pane, &settings.panel, theme)?;
        let close_requested = Arc::new(AtomicBool::new(false));
        let allow = close_requested.clone();
        let closing = flyout.cast::<FlyoutBase>()?.Closing(move |_, args| {
            if !allow.load(Ordering::Relaxed)
                && let Some(args) = args.as_ref()
            {
                let _ = args.SetCancel(true);
            }
        })?;
        Ok(Self {
            id,
            flyout,
            confirm: find(&pane, "ConfirmDelete")?,
            message: find(&pane, "ErrorText")?,
            icons: find(&pane, "Icons")?,
            rows: find(&pane, "Rows")?,
            empty: find(&pane, "Empty")?,
            pane,
            _press: press,
            close_requested,
            _events: [delete, yes, no, closing, closed],
            rendered: Vec::new(),
            layout: settings.panel.clone(),
        })
    }

    pub fn confirm(&self, show: bool) -> Result<()> {
        set_visible(&self.confirm, show)
    }

    pub fn error(&self, message: &str) -> Result<()> {
        self.message.SetText(&HSTRING::from(message))?;
        set_visible(&self.message, !message.is_empty())
    }

    pub fn populate(&mut self, icons: &[&crate::taskbar::NativeIcon]) -> Result<()> {
        let current: Vec<_> = icons.iter().map(|icon| icon.object_id).collect();
        let rows = self.icons.Children()?;
        if current != self.rendered {
            let mut panels = Vec::new();
            for icons in icons.chunks(self.layout.columns) {
                let row = StackPanel::new()?;
                row.SetOrientation(Orientation::Horizontal)?;
                let cells = row.cast::<Panel>()?.Children()?;
                for icon in icons {
                    let presenter = ContentPresenter::new()?;
                    let framework = presenter.cast::<FrameworkElement>()?;
                    framework.SetWidth(TILE_WIDTH + self.layout.spacing as f64)?;
                    framework.SetHeight(TILE_HEIGHT + self.layout.spacing as f64)?;
                    presenter.SetContentTemplate(&icon.template)?;
                    presenter.SetContent(&icon.model)?;
                    cells.Append(&presenter)?;
                }
                panels.push(row);
            }
            rows.Clear()?;
            for panel in panels {
                rows.Append(&panel)?;
            }
            let (width, height) = extent(
                current.len(),
                self.layout.columns,
                self.layout.spacing as f64,
            );
            self.rows.SetWidth(width)?;
            self.rows.SetHeight(height)?;
            set_visible(&self.empty, current.is_empty())?;
            self.rendered = current;
        }
        for index in 0..rows.Size()? {
            let cells = rows.GetAt(index)?.cast::<Panel>()?.Children()?;
            for index in 0..cells.Size()? {
                let element = cells.GetAt(index)?.cast::<DependencyObject>()?;
                if let Ok(child) = VisualTreeHelper::GetChild(&element, 0)
                    && taskbar::runtime_name(&child) == "SystemTray.NotifyIconView"
                    && let Ok(native) = child.cast::<FrameworkElement>()
                {
                    if native.Width().unwrap_or(0.0) != TILE_WIDTH {
                        let _ = native.SetWidth(TILE_WIDTH);
                    }
                    if native.Height().unwrap_or(0.0) != TILE_HEIGHT {
                        let _ = native.SetHeight(TILE_HEIGHT);
                    }
                }
            }
        }
        Ok(())
    }

    pub fn show(&self, button: &Button, strip: &Panel) -> Result<()> {
        let base = self.flyout.cast::<FlyoutBase>()?;
        base.SetOverlayInputPassThroughElement(strip)?;
        base.ShowAt(button)
    }

    pub fn is_open(&self) -> bool {
        self.flyout
            .cast::<FlyoutBase>()
            .and_then(|base| base.IsOpen())
            .unwrap_or(false)
    }

    pub fn close(&self) {
        self.close_requested.store(true, Ordering::Relaxed);
        let _ = self
            .flyout
            .cast::<FlyoutBase>()
            .and_then(|base| base.Hide());
        if let Ok(children) = self.icons.Children() {
            let _ = children.Clear();
        }
    }
}

#[cfg(test)]
fn popup_extent(count: usize) -> (f64, f64) {
    extent(count, 5, 0.)
}
fn extent(count: usize, columns: usize, gap: f64) -> (f64, f64) {
    let width = (TILE_WIDTH + gap) * count.clamp(1, columns) as f64;
    let rows = count.div_ceil(columns);
    // Reserve the scrollbar gutter on all five-column layouts to keep their width stable.
    let gutter = if count >= columns { 8.0 } else { 0.0 };
    (
        width + gutter,
        (TILE_HEIGHT + gap) * rows.clamp(1, VISIBLE_ROWS) as f64,
    )
}

fn apply_theme(element: &impl Interface, theme: Theme) -> Result<()> {
    let theme = match theme {
        Theme::System => ElementTheme::Default,
        Theme::Light => ElementTheme::Light,
        Theme::Dark => ElementTheme::Dark,
    };
    element.cast::<FrameworkElement>()?.SetRequestedTheme(theme)
}

fn set_visible(element: &impl Interface, visible: bool) -> Result<()> {
    element.cast::<UIElement>()?.SetVisibility(if visible {
        Visibility::Visible
    } else {
        Visibility::Collapsed
    })
}

pub struct DragBinding {
    element: UIElement,
    handler: IInspectable,
}

// WinRT's parameterized IReference<PointerEventHandler>, using the WinRT delegate signature.
windows_core::imp::define_interface!(
    IPointerHandlerReference,
    IPointerHandlerReference_Vtbl,
    0xe33644c8_e0e0_5645_8722_60066c85873c,
    inspectable
);

#[repr(C)]
pub struct IPointerHandlerReference_Vtbl {
    base: IInspectable_Vtbl,
    value: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
}

impl IPointerHandlerReference_Vtbl {
    const fn new<Identity: IPointerHandlerReferenceImpl, const OFFSET: isize>() -> Self {
        unsafe extern "system" fn value<
            Identity: IPointerHandlerReferenceImpl,
            const OFFSET: isize,
        >(
            this: *mut c_void,
            output: *mut *mut c_void,
        ) -> HRESULT {
            if output.is_null() {
                return HRESULT(0x8000_4003_u32 as i32);
            }
            unsafe { *output = std::ptr::null_mut() };
            let owner = unsafe { &*this.cast::<*mut c_void>().offset(OFFSET).cast::<Identity>() };
            match owner.handler() {
                Ok(handler) => {
                    unsafe { *output = handler.into_raw() };
                    HRESULT(0)
                }
                Err(error) => error.code(),
            }
        }
        Self {
            base: IInspectable_Vtbl::new::<Identity, OFFSET>(),
            value: value::<Identity, OFFSET>,
        }
    }

    fn matches(iid: &GUID) -> bool {
        *iid == IPointerHandlerReference::IID
    }
}

impl RuntimeName for IPointerHandlerReference {}

#[implement(IPointerHandlerReference)]
struct PointerHandlerBox(AgileReference<PointerEventHandler>);

trait IPointerHandlerReferenceImpl: IUnknownImpl {
    fn handler(&self) -> Result<PointerEventHandler>;
}

impl IPointerHandlerReferenceImpl for PointerHandlerBox_Impl {
    fn handler(&self) -> Result<PointerEventHandler> {
        self.0.resolve()
    }
}

impl DragBinding {
    pub fn new(element: UIElement) -> Result<Self> {
        let handler = PointerEventHandler::new(|_, args| {
            if let Some(args) = args.as_ref() {
                taskbar::pointer_pressed(args);
            }
            Ok(())
        });
        let boxed: IPointerHandlerReference =
            PointerHandlerBox(AgileReference::new(&handler)?).into();
        let handler = boxed.cast::<IInspectable>()?;
        element.AddHandler(&UIElement::PointerPressedEvent()?, &handler, true)?;
        Ok(Self { element, handler })
    }
}

impl Drop for DragBinding {
    fn drop(&mut self) {
        if let Ok(event) = UIElement::PointerPressedEvent() {
            let _ = self.element.RemoveHandler(&event, &self.handler);
        }
    }
}

pub fn load<T: Interface>(markup: &str) -> Result<T> {
    XamlReader::Load(&HSTRING::from(markup))?.cast()
}

fn find<T: Interface>(pane: &FrameworkElement, name: &str) -> Result<T> {
    pane.FindName(&HSTRING::from(name))?.cast()
}

fn click(button: &Button, action: impl Fn() + Send + Sync + 'static) -> Result<EventRevoker> {
    button.cast::<ButtonBase>()?.Click(move |_, _| action())
}

fn flyout(
    pane: &FrameworkElement,
    p: &crate::settings::Panel,
    theme: Theme,
) -> Result<(Flyout, EventRevoker)> {
    let flyout = Flyout::new()?;
    let mut style = FLYOUT_STYLE.to_string();
    if p.opacity < 100 || p.background.is_some() {
        let color = p.background.as_deref().unwrap_or(match theme {
            Theme::Light => "#FAFAFA",
            Theme::Dark => "#252525",
            Theme::System => "#777777",
        });
        let alpha = (p.opacity as u16 * 255 / 100) as u8;
        style = style.replace(
            "</Style>",
            &format!(
                r##"<Setter Property="Background" Value="#{alpha:02X}{}" /></Style>"##,
                &color[1..]
            ),
        );
    }
    flyout.SetFlyoutPresenterStyle(&load::<Style>(&style)?)?;
    flyout.SetContent(pane)?;
    let base = flyout.cast::<FlyoutBase>()?;
    base.SetShouldConstrainToRootBounds(false)?;
    base.SetPlacement(FlyoutPlacementMode::Top)?;
    let closed = base.Closed(|_, _| taskbar::schedule_refresh())?;
    Ok((flyout, closed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_popup_grows_in_width_then_wraps_after_five() {
        assert_eq!(extent(7, 3, 4.), (140., 88.));
        for count in 0..5 {
            assert_eq!(popup_extent(count), (40.0 * count.max(1) as f64, 40.0));
        }
        assert_eq!(popup_extent(5), (208.0, 40.0));
        assert_eq!(popup_extent(6), (208.0, 80.0));
        assert_eq!(popup_extent(18), (208.0, 80.0));
    }
}
