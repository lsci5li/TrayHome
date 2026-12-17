//! Reversible layout for a SystemTrayFrameGrid with explicit columns.
//! All references stay on the owning XAML thread.
use crate::api::*;
use crate::taskbar::trace_error;
use std::cell::RefCell;
use windows_core::{Error, HRESULT, IInspectable, Interface, Result};

pub(crate) const UNSUPPORTED: HRESULT = HRESULT(0x80070032u32 as i32);
fn reject(reason: &str) -> Error {
    Error::new(UNSUPPORTED, reason)
}

#[derive(Clone, Copy, Debug)]
struct Cell {
    col: i32,
    span: i32,
}
fn offsets(count: u32, cells: &[Cell], target: usize) -> Result<Vec<i32>> {
    let Some(anchor) = cells.get(target) else {
        return Err(reject("图标不在 Grid 中"));
    };
    if count == 0 || count > 256 {
        return Err(reject("Grid 列数无效或没有显式列"));
    }
    if anchor.span != 1 {
        return Err(reject("图标区域占用多列"));
    }
    let c = anchor.col;
    cells
        .iter()
        .enumerate()
        .map(|(i, &Cell { col, span })| {
            if col < 0 || span < 1 || col >= count as i32 || span > count as i32 - col {
                return Err(reject("子元素列范围无效"));
            }
            if i == target {
                return Ok(1);
            }
            if col == c {
                return Err(reject("图标列与其他控件共享"));
            }
            if col < c && col + span > c {
                return Err(reject("其他控件跨入图标列"));
            }
            Ok(if col > c { 2 } else { 0 })
        })
        .collect()
}
struct Shift {
    element: FrameworkElement,
    original: Option<IInspectable>,
    next: i32,
    changed: bool,
}
struct Layout {
    grid: Grid,
    index: u32,
    col: u32,
    row: i32,
    anchor: FrameworkElement,
    original_col: ColumnDefinition,
    shifts: Vec<Shift>,
}
impl Layout {
    fn read(grid: &Grid, index: u32) -> Result<Self> {
        let children = grid.cast::<Panel>()?.Children()?;
        let defs = grid.ColumnDefinitions()?;
        let n = children.Size()?;
        if n > 512 || index >= n {
            return Err(reject("Grid 图标位置无效"));
        }
        let elements = (0..n)
            .map(|i| children.GetAt(i)?.cast::<FrameworkElement>())
            .collect::<Result<Vec<_>>>()?;
        let cells = elements
            .iter()
            .map(|el| {
                Ok(Cell {
                    col: Grid::GetColumn(el)?,
                    span: Grid::GetColumnSpan(el)?,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let deltas = offsets(defs.Size()?, &cells, index as usize)?;
        let anchor = elements[index as usize].clone();
        let col = cells[index as usize].col as u32;
        if Grid::GetRowSpan(&anchor)? != 1 {
            return Err(reject("图标区域跨行"));
        }
        let property = Grid::ColumnProperty()?;
        let unset = DependencyProperty::UnsetValue()?;
        let mut shifts = vec![];
        for ((element, cell), delta) in elements.into_iter().zip(cells).zip(deltas) {
            if delta == 0 {
                continue;
            }
            if element.GetBindingExpression(&property).is_ok() {
                return Err(reject("列位置存在动态绑定"));
            }
            let value = element
                .cast::<DependencyObject>()?
                .ReadLocalValue(&property)?;
            shifts.push(Shift {
                element,
                original: (value != unset).then_some(value),
                next: cell.col + delta,
                changed: false,
            });
        }
        Ok(Self {
            grid: grid.clone(),
            index,
            col,
            row: Grid::GetRow(&anchor)?,
            anchor,
            original_col: defs.GetAt(col)?,
            shifts,
        })
    }
}
pub fn check(grid: &Grid, index: u32) -> Result<()> {
    Layout::read(grid, index).map(drop)
}

#[cfg(all(test, feature = "xaml-smoke"))]
pub static FAIL_AFTER_LEFT: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
struct State {
    layout: Layout,
    columns: [ColumnDefinition; 2],
    strips: [Panel; 2],
}
impl State {
    fn install(&mut self) -> Result<()> {
        let l = &mut self.layout;
        let defs = l.grid.ColumnDefinitions()?;
        let children = l.grid.cast::<Panel>()?.Children()?;
        for i in 0..2 {
            defs.InsertAt(l.col + 2 * i, &self.columns[i as usize])?;
        }
        for shift in &mut l.shifts {
            shift.changed = true;
            Grid::SetColumn(&shift.element, shift.next)?;
        }
        for (i, strip) in self.strips.iter().enumerate() {
            let element = strip.cast::<FrameworkElement>()?;
            Grid::SetRow(&element, l.row)?;
            Grid::SetColumn(&element, l.col as i32 + 2 * i as i32)?;
            children.InsertAt(l.index + 2 * i as u32, strip)?;
            #[cfg(all(test, feature = "xaml-smoke"))]
            if i == 0 && FAIL_AFTER_LEFT.swap(false, std::sync::atomic::Ordering::Relaxed) {
                return Err(reject("模拟右侧挂载失败"));
            }
        }
        Ok(())
    }
    fn intact(&self) -> Result<bool> {
        let l = &self.layout;
        let defs = l.grid.ColumnDefinitions()?;
        let mut index = 0;
        Ok(defs.GetAt(l.col)? == self.columns[0]
            && defs.GetAt(l.col + 1)? == l.original_col
            && defs.GetAt(l.col + 2)? == self.columns[1]
            && Grid::GetColumn(&l.anchor)? == l.col as i32 + 1
            && l.grid
                .cast::<Panel>()?
                .Children()?
                .IndexOf(&l.anchor.cast::<UIElement>()?, &mut index)?)
    }
    // Remove only objects we own. Repeating after a partially completed undo is safe.
    fn undo(&mut self) -> Result<()> {
        let l = &mut self.layout;
        let children = l.grid.cast::<Panel>()?.Children()?;
        let defs = l.grid.ColumnDefinitions()?;
        let property = Grid::ColumnProperty()?;
        let mut index = 0;
        for strip in self.strips.iter().rev() {
            if children.IndexOf(strip, &mut index)? {
                children.RemoveAt(index)?;
            }
        }
        for shift in &mut l.shifts {
            if shift.changed && Grid::GetColumn(&shift.element)? == shift.next {
                let obj = shift.element.cast::<DependencyObject>()?;
                if let Some(value) = &shift.original {
                    obj.SetValue(&property, value)?
                } else {
                    obj.ClearValue(&property)?
                }
            }
            shift.changed = false;
        }
        for col in self.columns.iter().rev() {
            if defs.IndexOf(col, &mut index)? {
                defs.RemoveAt(index)?;
            }
        }
        Ok(())
    }
}
thread_local! {static PENDING:RefCell<Option<State>>=const{RefCell::new(None)};}
pub fn retry_cleanup() -> Result<()> {
    PENDING.with(|slot| {
        let mut state = slot.borrow_mut();
        if let Some(old) = state.as_mut() {
            old.undo()?;
        }
        *state = None;
        Ok(())
    })
}
pub struct Mount(Option<State>);
impl Mount {
    pub fn attach(grid: &Grid, index: u32, left: &Panel, right: &Panel) -> Result<Self> {
        retry_cleanup()?;
        let layout = Layout::read(grid, index)?;
        let children = grid.cast::<Panel>()?.Children()?;
        let mut position = 0;
        if left == right {
            return Err(reject("左右分组条重复"));
        }
        for strip in [left, right] {
            if children.IndexOf(strip, &mut position)? || VisualTreeHelper::GetParent(strip).is_ok()
            {
                return Err(reject("分组条已挂载"));
            }
        }
        let columns = [ColumnDefinition::new()?, ColumnDefinition::new()?];
        for col in &columns {
            col.SetWidth(GridLength {
                Value: 1.,
                GridUnitType: GridUnitType::Auto,
            })?;
        }
        let mut mount = Self(Some(State {
            layout,
            columns,
            strips: [left.clone(), right.clone()],
        }));
        let state = mount.0.as_mut().unwrap();
        state.install()?;
        if !state.intact()? {
            return Err(reject("Grid 挂载后列位置不一致"));
        }
        Ok(mount)
    }
    pub fn intact(&self) -> bool {
        self.0.as_ref().is_some_and(|s| s.intact().unwrap_or(false))
    }
}
impl Drop for Mount {
    fn drop(&mut self) {
        if let Some(mut state) = self.0.take()
            && let Err(error) = state.undo()
        {
            trace_error("Grid 恢复未完成，保留状态等待重试", &error);
            let _ = PENDING.try_with(|slot| slot.replace(Some(state)));
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_columns() {
        for n in 1..=24 {
            let cells = (0..n).map(|col| Cell { col, span: 1 }).collect::<Vec<_>>();
            for c in 0..n as usize {
                let delta = offsets(n as u32, &cells, c).unwrap();
                let mut order = delta
                    .iter()
                    .enumerate()
                    .map(|(i, &v)| i as i32 + v)
                    .collect::<Vec<_>>();
                order.extend([c as i32, c as i32 + 2]);
                order.sort();
                assert_eq!(order, (0..n + 2).collect::<Vec<_>>());
            }
        }
    }
    #[test]
    fn reject_ambiguous() {
        let a = Cell { col: 1, span: 1 };
        assert!(offsets(0, &[a], 0).is_err());
        assert!(offsets(3, &[a, a], 0).is_err());
        assert!(offsets(3, &[a, Cell { col: 0, span: 2 }], 0).is_err());
        assert!(offsets(3, &[Cell { col: 1, span: 2 }], 0).is_err());
        assert!(
            offsets(
                3,
                &[
                    a,
                    Cell {
                        col: 2,
                        span: i32::MAX
                    }
                ],
                0
            )
            .is_err()
        );
    }
}
