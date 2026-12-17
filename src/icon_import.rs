use crate::protocol::wide;
use crate::settings::{ICON_SIDE, IconArt};
use std::{io, path::Path, ptr};
use windows_sys::Win32::Graphics::GdiPlus::{
    GdipCreateBitmapFromFile, GdipCreateBitmapFromScan0, GdipDeleteGraphics, GdipDisposeImage,
    GdipDrawImageRectI, GdipGetImageGraphicsContext, GdipGetImageHeight, GdipGetImageWidth,
    GdipSetInterpolationMode, GdipSetPixelOffsetMode, GdiplusShutdown, GdiplusStartup,
    GdiplusStartupInput, GpBitmap, GpGraphics, InterpolationModeHighQualityBicubic,
    PixelOffsetModeHalf, Status,
};

// GDI+ PixelFormat32bppPARGB: 32-bit BGRA with premultiplied alpha.
const PREMULTIPLIED_BGRA: i32 = 0x000e_200b;

struct Session(usize);
impl Drop for Session {
    fn drop(&mut self) {
        unsafe { GdiplusShutdown(self.0) };
    }
}

struct Bitmap(*mut GpBitmap);
impl Drop for Bitmap {
    fn drop(&mut self) {
        unsafe { GdipDisposeImage(self.0.cast()) };
    }
}

struct Graphics(*mut GpGraphics);
impl Drop for Graphics {
    fn drop(&mut self) {
        unsafe { GdipDeleteGraphics(self.0) };
    }
}

fn check(status: Status) -> io::Result<()> {
    if status == 0 {
        Ok(())
    } else {
        Err(io::Error::other(
            "无法读取图片。请选择有效的 PNG、JPG、BMP 或 GIF。",
        ))
    }
}

pub fn load(path: &Path) -> io::Result<IconArt> {
    if std::fs::metadata(path)?.len() > 16 * 1024 * 1024 {
        return Err(io::Error::other("图片需小于或等于 16 MiB"));
    }
    let config = GdiplusStartupInput {
        GdiplusVersion: 1,
        ..Default::default()
    };
    let mut token = 0;
    unsafe { check(GdiplusStartup(&mut token, &config, ptr::null_mut()))? };
    let _session = Session(token);
    let mut source = ptr::null_mut();
    unsafe { check(GdipCreateBitmapFromFile(wide(path).as_ptr(), &mut source))? };
    let source = Bitmap(source);
    let (mut width, mut height) = (0, 0);
    unsafe {
        check(GdipGetImageWidth(source.0.cast(), &mut width))?;
        check(GdipGetImageHeight(source.0.cast(), &mut height))?;
    }
    if width == 0 || height == 0 || width.max(height) > 4096 {
        return Err(io::Error::other("图片最长边需小于或等于 4096 像素"));
    }
    let mut pixels = [0_u8; ICON_SIDE * ICON_SIDE * 4];
    let side = ICON_SIDE as i32;
    let ratio = f64::from(side) / f64::from(width.max(height));
    let width = (f64::from(width) * ratio).round().max(1.0) as i32;
    let height = (f64::from(height) * ratio).round().max(1.0) as i32;
    unsafe {
        let mut target = ptr::null_mut();
        check(GdipCreateBitmapFromScan0(
            side,
            side,
            side * 4,
            PREMULTIPLIED_BGRA,
            pixels.as_mut_ptr(),
            &mut target,
        ))?;
        let target = Bitmap(target);
        let mut canvas = ptr::null_mut();
        check(GdipGetImageGraphicsContext(target.0.cast(), &mut canvas))?;
        let canvas = Graphics(canvas);
        check(GdipSetInterpolationMode(
            canvas.0,
            InterpolationModeHighQualityBicubic,
        ))?;
        check(GdipSetPixelOffsetMode(canvas.0, PixelOffsetModeHalf))?;
        check(GdipDrawImageRectI(
            canvas.0,
            source.0.cast(),
            (side - width) / 2,
            (side - height) / 2,
            width,
            height,
        ))?;
    }
    if !pixels.as_chunks::<4>().0.iter().any(|bgra| bgra[3] != 0) {
        return Err(io::Error::other("图片完全透明，无法作为图标"));
    }
    Ok(IconArt::picture(&pixels))
}
