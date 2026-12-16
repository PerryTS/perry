//! The callback of each widget that the user operates.

use perry_ui::callback::Callback;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;

thread_local! {
    static ACTIONS: RefCell<HashMap<i64, Callback>> = RefCell::default();
    static QUIET: Cell<bool> = const { Cell::new(false) };
}

pub(super) fn set(handle: i64, callback: f64) {
    let callback = Callback::new(callback);
    ACTIONS.with_borrow_mut(|actions| actions.insert(handle, callback));
}

/// Outside the borrow: a callback may create widgets.
fn get(handle: i64) -> Option<Callback> {
    if QUIET.get() {
        return None;
    }
    ACTIONS.with_borrow(|actions| actions.get(&handle).cloned())
}

/// Call the callback of `handle` without arguments.
pub(super) fn run(handle: i64) {
    if let Some(callback) = get(handle) {
        callback.run();
    }
}

/// Call the callback of `handle` with the value `argument` builds.
pub(super) fn call(handle: i64, argument: impl FnOnce() -> f64) {
    if let Some(callback) = get(handle) {
        callback.call(argument);
    }
}

/// Run `change` without calling any callback: an edit control reports a text that the program
/// sets the same way as one from the user, who is the only one that `onChange` is about.
pub(super) fn quietly(change: impl FnOnce()) {
    let before = QUIET.replace(true);
    change();
    QUIET.set(before);
}
