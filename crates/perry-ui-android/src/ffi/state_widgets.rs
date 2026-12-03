//! Widget creation (new): securefield, progressview, form, section, zstack,
//! canvas, lazyvstack, and lazy stacks. Originally `lib.rs` lines
//! 726-790.

use crate::widgets;

// =============================================================================
// Widget Creation (new)
// =============================================================================

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_securefield_create(placeholder_ptr: i64, on_change: f64) -> i64 {
    widgets::securefield::create(placeholder_ptr as *const u8, on_change)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_progressview_create() -> i64 {
    widgets::progressview::create()
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_progressview_set_value(handle: i64, value: f64) {
    widgets::progressview::set_value(handle, value);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_form_create() -> i64 {
    widgets::form::create()
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_section_create(title_ptr: i64) -> i64 {
    widgets::form::section_create(title_ptr as *const u8)
}

/// The collapsible `<details>` exists on the web target only; here a Disclosure is a
/// Section, always expanded.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_disclosure_create(title_ptr: i64) -> i64 {
    perry_ui_section_create(title_ptr)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_zstack_create() -> i64 {
    widgets::zstack::create()
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_canvas_create(width: f64, height: f64) -> i64 {
    widgets::canvas::create(width, height)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_lazyvstack_create(count: f64, render_closure: f64) -> i64 {
    widgets::lazyvstack::create(count, render_closure)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_lazyvstack_update(handle: i64, count: i64) {
    widgets::lazyvstack::update(handle, count);
}
