//! `LazyVStack` as a scroll view around a stack. It renders every row.

use perry_ui::lazy_list;

const SPACING: f64 = 4.0;

pub fn create(count: f64, render: f64) -> i64 {
    let scroll = super::scrollview::create();
    let stack = super::vstack::create(SPACING);
    super::scrollview::set_child(scroll, stack);
    lazy_list::open(scroll, count as i64, render);
    fill(scroll);
    scroll
}

pub fn update(handle: i64, count: i64) {
    lazy_list::set_count(handle, count);
    fill(handle);
}

fn fill(scroll: i64) {
    let Some(stack) = super::get_widget_info(scroll).and_then(|w| w.children.first().copied())
    else {
        return;
    };
    super::clear_children(stack);
    lazy_list::render_all(scroll, |widget| {
        if widget > 0 {
            super::add_child(stack, widget);
        }
    });
}
