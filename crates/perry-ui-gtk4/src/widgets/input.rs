//! What the widgets that the user edits share.

use perry_ui::callback::Callback;
use std::cell::Cell;

thread_local! {
    static QUIET: Cell<bool> = const { Cell::new(false) };
}

/// Run `change` without calling any `onChange`: GTK reports a value that the program sets the
/// same way as one from the user, who is the only one that `onChange` is about.
pub(crate) fn quietly(change: impl FnOnce()) {
    let before = QUIET.replace(true);
    change();
    QUIET.set(before);
}

/// The `onChange` of a widget.
pub(crate) struct OnChange(Callback);

impl OnChange {
    pub(crate) fn new(callback: f64) -> Self {
        Self(Callback::new(callback))
    }

    pub(crate) fn call(&self, value: impl FnOnce() -> f64) {
        if !QUIET.get() {
            self.0.call(value);
        }
    }
}
