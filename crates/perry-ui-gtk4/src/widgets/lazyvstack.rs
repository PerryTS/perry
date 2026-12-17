//! `LazyVStack` as a scrolled box. It renders every row.

use gtk4::prelude::*;
use gtk4::{Orientation, PolicyType, ScrolledWindow};
use perry_ui::lazy_list;

pub fn create(count: f64, render: f64) -> i64 {
    crate::app::ensure_gtk_init();
    let scrolled = ScrolledWindow::new();
    scrolled.set_policy(PolicyType::Never, PolicyType::Automatic);
    scrolled.set_vexpand(true);
    scrolled.set_hexpand(true);
    scrolled.set_propagate_natural_height(true);
    scrolled.set_child(Some(&gtk4::Box::new(Orientation::Vertical, 0)));

    let handle = super::register_widget(scrolled.upcast());
    lazy_list::open(handle, count as i64, render);
    fill(handle);
    handle
}

pub fn update(handle: i64, count: i64) {
    lazy_list::set_count(handle, count);
    fill(handle);
}

/// Render the rows into the same box, so the list keeps its scroll position.
fn fill(handle: i64) {
    // The scrolled window puts a viewport around a box.
    let Some(rows) = super::get_widget(handle)
        .and_downcast::<ScrolledWindow>()
        .and_then(|scrolled| scrolled.child())
        .and_then(|viewport| viewport.first_child())
        .and_downcast::<gtk4::Box>()
    else {
        return;
    };
    while let Some(child) = rows.first_child() {
        rows.remove(&child);
    }
    lazy_list::render_all(handle, |widget| {
        if let Some(child) = super::get_widget(widget) {
            if child.parent().is_some() {
                child.unparent();
            }
            rows.append(&child);
        }
    });
}
