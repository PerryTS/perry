//! Toolbars: a row of buttons above the content of a window.

use crate::widgets::{self, button, hstack, vstack};
use perry_ui::toolbar::{self, Column};

/// Any but 0, where the last button fills the row, and 1, where all get the same width.
const NATURAL_WIDTHS: i64 = 3;

static COLUMN: Column = Column {
    create: |toolbar, body| {
        let column = vstack::create(0.0);
        widgets::add_child(column, toolbar);
        widgets::add_child(column, body);
        column
    },
    retire: widgets::park,
    show: |window, widget| match window {
        Some(window) => crate::window::show_body(window, widget),
        None => crate::app::show_body(widget),
    },
};

pub fn create() -> i64 {
    let row = hstack::create_with_insets(4.0, 4.0, 8.0, 4.0, 8.0);
    widgets::set_distribution(row, NATURAL_WIDTHS);
    row
}

pub fn add_item(toolbar: i64, label: *const u8, callback: f64) {
    widgets::add_child(toolbar, button::create(label, callback));
    if let Some(Some(window)) = toolbar::window_of(toolbar) {
        crate::window::relayout(window);
    }
}

pub fn attach(toolbar: i64, window: Option<i64>) {
    toolbar::attach(&COLUMN, toolbar, window);
}

/// Show a body in a window, under its toolbar if it has one.
pub(crate) fn set_body(window: Option<i64>, body: i64) {
    toolbar::set_body(&COLUMN, window, body);
}
