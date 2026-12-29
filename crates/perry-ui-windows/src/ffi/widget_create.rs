//! Widget constructors.

use super::shared::perry_ui_text_create;
use crate::{app, widgets};

/// No accessible name is set on Windows, so a Label is only its text.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_label_create(text_ptr: i64, _field: i64) -> i64 {
    perry_ui_text_create(text_ptr)
}

/// No-op: a window's name needs UI Automation, which this backend does not use.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_accessibility_label(_handle: i64, _text_ptr: i64) {}

/// Create a VStack container (spacing DPI-scaled).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_vstack_create(spacing: f64) -> i64 {
    widgets::vstack::create(spacing * app::get_dpi_scale())
}

/// Create an HStack container (spacing DPI-scaled).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_hstack_create(spacing: f64) -> i64 {
    widgets::hstack::create(spacing * app::get_dpi_scale())
}

/// Create a LazyVStack.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_lazyvstack_create(count: f64, render_closure: f64) -> i64 {
    widgets::lazyvstack::create(count, render_closure)
}

/// Update a LazyVStack with a new item count.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_lazyvstack_update(handle: i64, count: i64) {
    widgets::lazyvstack::update(handle, count);
}

/// Advisory on Windows — eager-render path doesn't consult row_height yet.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_lazyvstack_set_row_height(_handle: i64, _height: f64) {}

/// Create a VStack with custom insets (DPI-scaled).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_vstack_create_with_insets(
    spacing: f64,
    top: f64,
    left: f64,
    bottom: f64,
    right: f64,
) -> i64 {
    let s = app::get_dpi_scale();
    widgets::vstack::create_with_insets(spacing * s, top * s, left * s, bottom * s, right * s)
}

/// Create an HStack with custom insets (DPI-scaled).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_hstack_create_with_insets(
    spacing: f64,
    top: f64,
    left: f64,
    bottom: f64,
    right: f64,
) -> i64 {
    let s = app::get_dpi_scale();
    widgets::hstack::create_with_insets(spacing * s, top * s, left * s, bottom * s, right * s)
}
