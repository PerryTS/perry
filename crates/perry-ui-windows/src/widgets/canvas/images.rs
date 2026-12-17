//! The images `loadImage` decodes for `drawImage`.

use perry_ui::canvas::images::{promise, Images};
use perry_ui::canvas::Area;
use std::cell::RefCell;
use std::sync::OnceLock;
use windows::Win32::Graphics::Gdi::HDC;
use windows::Win32::Graphics::GdiPlus::*;
use windows::Win32::UI::Shell::SHCreateMemStream;

thread_local! {
    static IMAGES: RefCell<Images<*mut GpImage>> = const { RefCell::new(Images::new()) };
}

pub fn load(path: String) -> i64 {
    let path = perry_ui::assets::resolve(&path)
        .to_string_lossy()
        .into_owned();
    let loaded = IMAGES.with(|images| images.borrow_mut().load(path.clone(), decode));
    promise(&path, loaded)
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
    // GDI+ keeps a file it loads from open, and the program could not write to it again.
    let bytes = std::fs::read(path).ok()?;
    let mut image = std::ptr::null_mut();
    let (mut width, mut height) = (0, 0);
    unsafe {
        GdipLoadImageFromStream(&SHCreateMemStream(Some(&bytes))?, &mut image);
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
        GdipDrawImageRectRect(
            graphics,
            image.native,
            target.x as f32,
            target.y as f32,
            target.w as f32,
            target.h as f32,
            source.x as f32,
            source.y as f32,
            source.w as f32,
            source.h as f32,
            PIXELS,
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
        );
        GdipDeleteGraphics(graphics);
    });
}
