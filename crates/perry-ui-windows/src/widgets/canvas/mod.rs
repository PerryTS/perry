//! Canvas: a window that replays its recording with GDI in `WM_PAINT`.

mod draw;
mod images;
mod text;
mod window;

pub use images::load as load_image;

use super::{register_widget_with_layout, set_fixed_height, set_fixed_width, WidgetKind};
use perry_ui::canvas::Recording;
use std::cell::RefCell;
use std::collections::HashMap;

thread_local! {
    static RECORDINGS: RefCell<HashMap<i64, Recording>> = RefCell::default();
}

/// Create a Canvas of a fixed size.
pub fn create(width: f64, height: f64) -> i64 {
    let (width, height) = (width as i32, height as i32);
    let window = window::create(width, height);
    let handle = register_widget_with_layout(
        window.unwrap_or_default(),
        WidgetKind::Canvas,
        0.0,
        (0.0, 0.0, 0.0, 0.0),
    );
    // In pixels, as the drawing.
    set_fixed_width(handle, width);
    set_fixed_height(handle, height);
    if window.is_some() {
        RECORDINGS.with(|all| all.borrow_mut().insert(handle, Recording::default()));
    }
    handle
}

/// Run `change` on the recording behind `handle`, and draw again when it asks for it.
pub fn update(handle: i64, change: impl FnOnce(&mut Recording) -> bool) {
    let redraw = RECORDINGS.with(|all| all.borrow_mut().get_mut(&handle).is_some_and(change));
    if redraw {
        window::redraw(handle);
    }
}
