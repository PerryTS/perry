//! `TabBar` on UIKit: a `bottom_nav` whose icons come from the labels.

use super::bottom_nav;
use perry_ffi::copy_string_from_raw as str_from_header;

pub use bottom_nav::set_selected;

/// Pick an SF Symbol name based on the tab label.
fn icon_for_label(label: &str) -> &'static str {
    let lower = label.to_ascii_lowercase();
    if lower.contains("dashboard") || lower.contains("home") || lower.contains("performance") {
        "chart.bar.fill"
    } else if lower.contains("profile") || lower.contains("account") {
        "person.fill"
    } else if lower.contains("setting") {
        "gearshape.fill"
    } else if lower.contains("search") {
        "magnifyingglass"
    } else if lower.contains("site") {
        "globe"
    } else if lower.contains("chart") || lower.contains("stat") || lower.contains("analytic") {
        "chart.bar.fill"
    } else {
        "circle.fill"
    }
}

pub fn create(on_change: f64) -> i64 {
    let bar = bottom_nav::create(on_change);
    // Google Blue (#4285f4)
    bottom_nav::set_tint_color(bar, 0.263, 0.522, 0.957, 1.0);
    bar
}

/// Add a tab with a title and the SF Symbol that its label asks for.
pub fn add_tab(bar: i64, label_ptr: *const u8) {
    let label = unsafe { str_from_header(label_ptr) };
    bottom_nav::add(bar, icon_for_label(&label), &label);
}
