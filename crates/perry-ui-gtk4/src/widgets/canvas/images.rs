//! The images `loadImage` decodes for `drawImage`.

use gtk4::cairo::Context;
use gtk4::gdk_pixbuf::{InterpType, Pixbuf};
use gtk4::prelude::*;
use perry_ui::canvas::images::{promise, Images};
use perry_ui::canvas::Area;
use std::cell::RefCell;

thread_local! {
    static IMAGES: RefCell<Images<Pixbuf>> = const { RefCell::new(Images::new()) };
}

pub fn load(path: String) -> i64 {
    crate::app::ensure_gtk_init();
    // A path ends at a NUL, which GLib rejects.
    let path = path.split('\0').next().unwrap_or_default();
    let path = crate::ffi::layout::resolve_asset_path(path);
    let path = path.to_string_lossy().into_owned();
    let loaded = IMAGES.with(|images| images.borrow_mut().load(path.clone(), decode));
    promise(&path, loaded)
}

fn decode(path: &str) -> Option<(Pixbuf, f64, f64)> {
    let pixbuf = Pixbuf::from_file(path).ok()?;
    let (width, height) = (pixbuf.width() as f64, pixbuf.height() as f64);
    Some((pixbuf, width, height))
}

/// Draws the `source` part of an image over `target`.
pub(super) fn draw(cr: &Context, handle: i64, source: Area, target: Area) {
    IMAGES.with(|images| {
        let images = images.borrow();
        let Some(image) = images.get(handle) else {
            return;
        };
        let Some((source, target)) = image.placement(source, target) else {
            return;
        };
        // GdkPixbuf has whole pixels only, and refuses a size of none.
        let pixels = |length: f64| (length as i32).max(1);
        let part = image.native.new_subpixbuf(
            source.x as i32,
            source.y as i32,
            pixels(source.w),
            pixels(source.h),
        );
        let scaled = part
            .scale_simple(pixels(target.w), pixels(target.h), InterpType::Bilinear)
            .unwrap_or(part);
        cr.set_source_pixbuf(&scaled, target.x, target.y);
        cr.paint().ok();
    });
}
