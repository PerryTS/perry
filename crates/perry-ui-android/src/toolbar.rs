//! Toolbars: a row of buttons above the content of a window.

use crate::widgets::{self, button, hstack, vstack};
use perry_ui::toolbar::{self, Column};

static COLUMN: Column = Column {
    create: |toolbar, body| {
        let column = vstack::create(0.0);
        for child in [toolbar, body] {
            widgets::leave_parent(child);
            widgets::add_child(column, child);
        }
        widgets::match_parent_height(body);
        column
    },
    remove_child: widgets::remove_child,
    reset_body: |window| match window {
        Some(window) => crate::window::reset_body(window),
        None => crate::app::reset_body(),
    },
};

pub fn create() -> i64 {
    hstack::create_with_insets(4.0, 4.0, 8.0, 4.0, 8.0)
}

pub fn add_item(toolbar: i64, label: *const u8, callback: f64) {
    widgets::add_child(toolbar, button::create(label, callback));
}

pub fn attach(toolbar: i64, window: Option<i64>) {
    toolbar::attach(&COLUMN, toolbar, window);
}

/// The widget that shows `body` in a window, with its toolbar if it has one.
pub(crate) fn body(window: Option<i64>, body: i64) -> i64 {
    toolbar::body(&COLUMN, window, body)
}
