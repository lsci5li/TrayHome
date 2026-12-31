use crate::api::*;
use std::collections::BTreeMap;
use windows_core::{Interface, Result};

// WrapGrid reserves cells for collapsed presenters. Move only the visible
// presenters, leaving Explorer's item collection and templates intact.
pub struct Layout {
    pub panel: Panel,
    _updates: windows_core::EventRevoker,
    shifts: BTreeMap<usize, Shift>,
    trimmed: Option<(Thickness, f64)>,
}

struct Shift {
    element: UIElement,
    transform: TranslateTransform,
}

impl Drop for Shift {
    fn drop(&mut self) {
        let _ = self.restore();
    }
}

impl Shift {
    fn restore(&self) -> Result<()> {
        if self.element.RenderTransform()? == self.transform.cast::<Transform>()? {
            self.element
                .cast::<DependencyObject>()?
                .ClearValue(&UIElement::RenderTransformProperty()?)?;
        }
        Ok(())
    }
}

impl Drop for Layout {
    fn drop(&mut self) {
        let _ = self.trim_rows(0.0);
    }
}

impl Layout {
    // Keep all native slots arranged so translated icons remain clickable.
    // Only subtract complete empty rows from the popup's measured height.
    fn trim_rows(&mut self, height: f64) -> Result<()> {
        if height == 0.0 && self.trimmed.is_none() {
            return Ok(());
        }
        let panel = self.panel.cast::<FrameworkElement>()?;
        let object = self.panel.cast::<DependencyObject>()?;
        let property = FrameworkElement::MarginProperty()?;
        let mut margin = panel.Margin()?;
        if let Some((previous, old_height)) = self.trimmed {
            if margin != previous {
                self.trimmed = None;
                return Ok(());
            }
            if height == old_height {
                return Ok(());
            }
            if height == 0.0 {
                object.ClearValue(&property)?;
                self.trimmed = None;
                return Ok(());
            }
            margin.Bottom += old_height;
        } else if object.ReadLocalValue(&property)? != DependencyProperty::UnsetValue()? {
            return Ok(());
        }
        margin.Bottom -= height;
        panel.SetMargin(margin)?;
        self.trimmed = Some((margin, height));
        Ok(())
    }

    pub fn new(panel: Panel) -> Result<Self> {
        let updates = panel
            .cast::<FrameworkElement>()?
            .LayoutUpdated(|_, _| crate::taskbar::overflow_updated())?;
        Ok(Self {
            panel,
            _updates: updates,
            shifts: BTreeMap::new(),
            trimmed: None,
        })
    }

    pub fn compact(&mut self) -> Result<()> {
        let width = self.panel.cast::<FrameworkElement>()?.ActualWidth()? as f32;
        if width <= 0.0 {
            return Ok(());
        }
        let children = self.panel.Children()?;
        let mut visible = 0;
        let mut cell = None;
        let mut can_trim = true;
        let mut next = BTreeMap::new();
        for i in 0..children.Size()? {
            let element = children.GetAt(i)?;
            if element.Visibility()? == Visibility::Collapsed {
                continue;
            }
            let index = visible;
            visible += 1;
            if index == i && cell.is_some() {
                continue;
            }
            let slot = LayoutInformation::GetLayoutSlot(&element.cast::<FrameworkElement>()?)?;
            if slot.Width <= 0.0 || slot.Height <= 0.0 {
                can_trim = false;
                continue;
            }
            let columns = (width / slot.Width).round().max(1.0) as u32;
            cell = Some((columns, slot.Height));
            if index == i {
                continue;
            }
            let x = (index % columns) as f32 * slot.Width - slot.X;
            let y = (index / columns) as f32 * slot.Height - slot.Y;
            if x.abs() < 0.01 && y.abs() < 0.01 {
                continue;
            }
            let id = element.as_raw() as usize;
            let shift = if let Some(existing) = self.shifts.remove(&id) {
                existing
            } else {
                let property = UIElement::RenderTransformProperty()?;
                if element
                    .cast::<DependencyObject>()?
                    .ReadLocalValue(&property)?
                    != DependencyProperty::UnsetValue()?
                {
                    can_trim = false;
                    continue;
                }
                let transform = TranslateTransform::new()?;
                element.SetRenderTransform(&transform)?;
                Shift { element, transform }
            };
            if shift.transform.X()? != x as f64 {
                shift.transform.SetX(x as f64)?;
            }
            if shift.transform.Y()? != y as f64 {
                shift.transform.SetY(y as f64)?;
            }
            next.insert(id, shift);
        }
        self.shifts = next;
        let trim = if let Some((columns, height)) = cell.filter(|_| can_trim) {
            let rows = children.Size()?.div_ceil(columns) - visible.div_ceil(columns);
            rows as f64 * height as f64
        } else {
            0.0
        };
        self.trim_rows(trim)
    }
}

#[cfg(all(test, feature = "xaml-smoke"))]
pub fn exercise() -> Result<()> {
    let host: UIElement = crate::view::load(&format!(
        r#"<ItemsControl xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation"><ItemsControl.Template><ControlTemplate TargetType="ItemsControl"><ItemsPresenter/></ControlTemplate></ItemsControl.Template><ItemsControl.ItemsPanel><ItemsPanelTemplate><WrapGrid Orientation="Horizontal" ItemWidth="40" ItemHeight="40" MaximumRowsOrColumns="5"/></ItemsPanelTemplate></ItemsControl.ItemsPanel>{}</ItemsControl>"#,
        "<Border Width=\"40\" Height=\"40\"/>".repeat(17)
    ))?;

    let arrange = || -> Result<()> {
        host.Measure(Size {
            Width: 200.0,
            Height: 160.0,
        })?;
        host.Arrange(Rect {
            X: 0.0,
            Y: 0.0,
            Width: 200.0,
            Height: host.DesiredSize()?.Height,
        })
    };
    arrange()?;
    let node = crate::taskbar::find(&host.cast::<DependencyObject>()?, |node| {
        node.cast::<Panel>().is_ok()
    })
    .expect("overflow panel");
    let panel = node.cast::<Panel>()?;
    let ui = panel.cast::<UIElement>()?;
    let children = panel.Children()?;
    assert_eq!(children.Size()?, 17);
    let mut layout = Layout::new(panel)?;
    for hidden in [
        vec![11],
        vec![0, 4, 11, 12],
        (0..8).collect(),
        vec![15, 16],
        vec![3],
        vec![],
    ] {
        for i in 0..17 {
            children.GetAt(i)?.SetVisibility(if hidden.contains(&i) {
                Visibility::Collapsed
            } else {
                Visibility::Visible
            })?;
        }
        arrange()?;
        layout.compact()?;
        arrange()?;
        layout.compact()?;
        assert_eq!(
            host.DesiredSize()?.Height,
            (17 - hidden.len()).div_ceil(5) as f32 * 40.,
            "hidden {hidden:?}"
        );
        if hidden == [11] {
            assert_eq!(layout.shifts.len(), 5);
        }
        let mut index = 0;
        for i in 0..17 {
            if hidden.contains(&i) {
                continue;
            }
            let p = children
                .GetAt(i)?
                .TransformToVisual(&ui)?
                .TransformPoint(Point { X: 0., Y: 0. })?;
            assert_eq!(
                (p.X, p.Y),
                (((index % 5) * 40) as f32, ((index / 5) * 40) as f32),
                "item {i} hidden {hidden:?}"
            );
            index += 1;
        }
    }
    children.GetAt(10)?.SetVisibility(Visibility::Collapsed)?;
    children.GetAt(11)?.SetVisibility(Visibility::Collapsed)?;
    arrange()?;
    layout.compact()?;
    arrange()?;
    assert_eq!(host.DesiredSize()?.Height, 120.);
    drop(layout);
    children.GetAt(10)?.SetVisibility(Visibility::Visible)?;
    children.GetAt(11)?.SetVisibility(Visibility::Visible)?;
    arrange()?;
    assert_eq!(host.DesiredSize()?.Height, 160.);
    let last = children
        .GetAt(16)?
        .TransformToVisual(&ui)?
        .TransformPoint(Point { X: 0., Y: 0. })?;
    assert_eq!((last.X, last.Y), (40., 120.));
    Ok(())
}
