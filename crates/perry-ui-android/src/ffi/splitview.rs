//! Shared zero-argument SplitView constructor and two-handle child ABI.
use crate::widgets;

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_splitview_create() -> i64 {
    widgets::splitview::create()
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_splitview_add_child(parent: i64, child: i64) {
    widgets::splitview::add_child(parent, child);
}
