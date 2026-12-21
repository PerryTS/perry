use super::input::{quietly, OnChange};
use gtk4::prelude::*;
use gtk4::{CheckButton, Label, Orientation};
use perry_ui::geisterhand::{self, Event, Widget};
use perry_ui::js;
use std::cell::RefCell;
use std::collections::HashMap;

thread_local! {
    /// Map from toggle widget handle -> CheckButton for two-way binding
    static TOGGLE_CHECKS: RefCell<HashMap<i64, CheckButton>> = RefCell::new(HashMap::new());
}

/// Extract a &str from a *const StringHeader pointer.
use perry_ffi::copy_string_from_raw as str_from_header;

/// Set the on/off state of an existing toggle widget.
pub fn set_state(handle: i64, on: i64) {
    if let Some(check) = check_button(handle) {
        quietly(|| check.set_active(on != 0));
    }
}

/// The CheckButton inside a Toggle's container.
pub(crate) fn check_button(handle: i64) -> Option<CheckButton> {
    TOGGLE_CHECKS.with(|checks| checks.borrow().get(&handle).cloned())
}

/// Create a CheckButton with a label and onChange callback.
/// Returns a widget handle for an HStack containing the label and checkbox.
pub fn create(label_ptr: *const u8, on_change: f64) -> i64 {
    crate::app::ensure_gtk_init();
    let label_text = unsafe { str_from_header(label_ptr) };

    let check = CheckButton::new();
    let label = Label::new(Some(&label_text));

    let on_change_held = OnChange::new(on_change);
    check.connect_toggled(move |check| on_change_held.call(|| js::boolean(check.is_active())));

    // Create HStack containing label + checkbox
    let hbox = gtk4::Box::new(Orientation::Horizontal, 8);
    hbox.append(&label);
    hbox.append(&check);

    let handle = super::register_widget(hbox.upcast());
    geisterhand::register(handle, Widget::Toggle, Event::Change, on_change, label_ptr);

    // Store the CheckButton reference for two-way binding (set_state)
    TOGGLE_CHECKS.with(|checks| {
        checks.borrow_mut().insert(handle, check);
    });

    handle
}
