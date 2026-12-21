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
pub(super) fn quietly<R>(change: impl FnOnce() -> R) -> R {
    let before = QUIET.replace(true);
    let result = change();
    QUIET.set(before);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quiet_changes_nest_and_end() {
        set(1, 1.0);
        assert!(get(1).is_some());
        quietly(|| {
            quietly(|| assert!(get(1).is_none()));
            assert!(get(1).is_none());
        });
        assert!(get(1).is_some());
        assert!(get(2).is_none());
    }

    #[test]
    fn an_action_can_be_set_while_another_is_called() {
        set(1, 1.0);
        let called = get(1).unwrap();
        set(1, 2.0);
        set(3, 3.0);
        drop(called);
        assert!(get(1).is_some() && get(3).is_some());
    }
}
