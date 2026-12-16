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
    retire: |column| {
        widgets::clear_children(column);
        widgets::release_widget(column);
    },
    show: |window, widget| match window {
        Some(window) => crate::window::show_body(window, widget),
        None => crate::app::show_body(widget),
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

/// Show a body in a window, under its toolbar if it has one.
pub(crate) fn set_body(window: Option<i64>, body: i64) {
    toolbar::set_body(&COLUMN, window, body);
}
