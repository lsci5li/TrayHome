use crate::settings::ICON_SIDE;
use windows_sys::Win32::Foundation::{COLORREF, RECT};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::core::w;

use super::scale;

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum Typeface {
    Normal,
    Heading,
    Muted,
}

pub(super) struct Palette {
    pub background: COLORREF,
    pub rail: COLORREF,
    pub card: COLORREF,
    pub field: COLORREF,
    pub stroke: COLORREF,
    pub text: COLORREF,
    pub muted: COLORREF,
    pub accent: COLORREF,
    pub selected: COLORREF,
    pub primary: COLORREF,
}

const fn rgb(value: u32) -> COLORREF {
    (value & 0xff) << 16 | value & 0xff00 | (value & 0xff0000) >> 16
}

impl Palette {
    pub fn new(dark: bool) -> Self {
        if dark {
            Self {
                background: rgb(0x171922),
                rail: rgb(0x1c1f2a),
                card: rgb(0x212430),
                field: rgb(0x171922),
                stroke: rgb(0x383d4f),
                text: rgb(0xeff0f7),
                muted: rgb(0xaeb5ca),
                accent: rgb(0xb8b2ff),
                selected: rgb(0x333052),
                primary: rgb(0x5d50bf),
            }
        } else {
            Self {
                background: rgb(0xf4f5fa),
                rail: rgb(0xeceef6),
                card: rgb(0xffffff),
                field: rgb(0xffffff),
                stroke: rgb(0xd8dbe8),
                text: rgb(0x222537),
                muted: rgb(0x545c73),
                accent: rgb(0x4434a7),
                selected: rgb(0xe8e5fc),
                primary: rgb(0x5344b4),
            }
        }
    }
}

pub(super) fn font(dpi: u32, size: i32, weight: i32) -> HFONT {
    unsafe {
        CreateFontW(
            -scale(size, dpi),
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            1,
            0,
            0,
            5,
            0,
            w!("Segoe UI"),
        )
    }
}

pub(super) fn rectangle(dpi: u32, [x, y, width, height]: [i32; 4]) -> RECT {
    RECT {
        left: scale(x, dpi),
        top: scale(y, dpi),
        right: scale(x + width, dpi),
        bottom: scale(y + height, dpi),
    }
}

pub(super) fn fill(dc: HDC, rect: &RECT, color: COLORREF) {
    unsafe {
        let old = SetDCBrushColor(dc, color);
        FillRect(dc, rect, GetStockObject(DC_BRUSH));
        SetDCBrushColor(dc, old);
    }
}

pub(super) fn rounded(dc: HDC, rect: &RECT, radius: i32, fill: COLORREF, edge: COLORREF) {
    unsafe {
        let brush = SelectObject(dc, GetStockObject(DC_BRUSH));
        let pen = SelectObject(dc, GetStockObject(DC_PEN));
        let before_fill = SetDCBrushColor(dc, fill);
        let before_edge = SetDCPenColor(dc, edge);
        RoundRect(
            dc,
            rect.left,
            rect.top,
            rect.right,
            rect.bottom,
            radius * 2,
            radius * 2,
        );
        SetDCBrushColor(dc, before_fill);
        SetDCPenColor(dc, before_edge);
        SelectObject(dc, pen);
        SelectObject(dc, brush);
    }
}

pub(super) fn text(
    dc: HDC,
    mut rect: RECT,
    value: &str,
    font: HFONT,
    color: COLORREF,
    alignment: u32,
) {
    if value.is_empty() {
        return;
    }
    let mut value: Vec<u16> = value.encode_utf16().collect();
    unsafe {
        let old_font = SelectObject(dc, font);
        let old_mode = SetBkMode(dc, TRANSPARENT as i32);
        let old_color = SetTextColor(dc, color);
        DrawTextW(
            dc,
            value.as_mut_ptr(),
            value.len() as i32,
            &mut rect,
            DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS | alignment,
        );
        SetTextColor(dc, old_color);
        SetBkMode(dc, old_mode);
        SelectObject(dc, old_font);
    }
}

pub(super) fn picture(dc: HDC, rect: RECT, pixels: &[u8; ICON_SIDE * ICON_SIDE * 4]) {
    let side = ICON_SIDE as i32;
    let mut info = BITMAPINFO::default();
    info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    info.bmiHeader.biWidth = side;
    info.bmiHeader.biHeight = -side;
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    let mut buffer = std::ptr::null_mut();
    unsafe {
        let bitmap = CreateDIBSection(
            dc,
            &info,
            DIB_RGB_COLORS,
            &mut buffer,
            std::ptr::null_mut(),
            0,
        );
        if bitmap.is_null() {
            return;
        }
        let memory = CreateCompatibleDC(dc);
        if !memory.is_null() {
            std::ptr::copy_nonoverlapping(pixels.as_ptr(), buffer.cast(), pixels.len());
            let old = SelectObject(memory, bitmap);
            AlphaBlend(
                dc,
                rect.left,
                rect.top,
                rect.right - rect.left,
                rect.bottom - rect.top,
                memory,
                0,
                0,
                side,
                side,
                BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                },
            );
            SelectObject(memory, old);
            DeleteDC(memory);
        }
        DeleteObject(bitmap);
    }
}
