//! The images `loadImage` decodes for `drawImage`.

use super::to_wide;
use perry_ui::canvas::images::{promise, Images};
use perry_ui::canvas::Area;
use std::cell::RefCell;
use std::sync::OnceLock;
use windows::core::PCWSTR;
use windows::Win32::Graphics::Gdi::HDC;
use windows::Win32::Graphics::GdiPlus::*;

thread_local! {
    static IMAGES: RefCell<Images<*mut GpImage>> = const { RefCell::new(Images::new()) };
}

pub fn load(path: String) -> i64 {
    let path = crate::widgets::image::resolve_asset_path(&path);
    promise(IMAGES.with(|images| images.borrow_mut().load(path, decode)))
}

/// GDI+ stays started for as long as the images it decoded.
fn start_gdiplus() -> bool {
    static STARTED: OnceLock<bool> = OnceLock::new();
    *STARTED.get_or_init(|| unsafe {
        let mut token = 0;
        let input = GdiplusStartupInput {
            GdiplusVersion: 1,
            ..Default::default()
        };
        GdiplusStartup(&mut token, &input, std::ptr::null_mut()).0 == 0
    })
}

fn decode(path: &str) -> Option<(*mut GpImage, f64, f64)> {
    if !start_gdiplus() {
        return None;
    }
    let path = to_wide(path);
    let mut image = std::ptr::null_mut();
    let (mut width, mut height) = (0, 0);
    unsafe {
        GdipLoadImageFromFile(PCWSTR(path.as_ptr()), &mut image);
        if image.is_null() {
            return None;
        }
        GdipGetImageWidth(image, &mut width);
        GdipGetImageHeight(image, &mut height);
    }
    Some((image, width as f64, height as f64))
}

/// Draws the `source` part of an image over `target`.
pub(super) unsafe fn draw(hdc: HDC, handle: i64, source: Area, target: Area) {
    IMAGES.with(|images| {
        let images = images.borrow();
        let Some(image) = images.get(handle) else {
            return;
        };
        let Some((source, target)) = image.placement(source, target) else {
            return;
        };
        let mut graphics = std::ptr::null_mut();
        GdipCreateFromHDC(hdc, &mut graphics);
        if graphics.is_null() {
            return;
        }
        const HIGH_QUALITY_BICUBIC: InterpolationMode = InterpolationMode(7);
        const PIXELS: Unit = Unit(2);
        GdipSetInterpolationMode(graphics, HIGH_QUALITY_BICUBIC);
        GdipDrawImageRectRectI(
            graphics,
            image.native,
            target.x as i32,
            target.y as i32,
            target.w as i32,
            target.h as i32,
            source.x as i32,
            source.y as i32,
            source.w as i32,
            source.h as i32,
            PIXELS,
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
        );
        GdipDeleteGraphics(graphics);
    });
}
