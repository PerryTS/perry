use gtk4::prelude::*;
use gtk4::{CheckButton, Label, Orientation};
use std::cell::RefCell;
use std::collections::HashMap;

thread_local! {
    /// Map from toggle ID to closure pointer (f64 NaN-boxed)
    static TOGGLE_CALLBACKS: RefCell<HashMap<usize, f64>> = RefCell::new(HashMap::new());
    /// Map from toggle widget handle -> CheckButton for two-way binding
    static TOGGLE_CHECKS: RefCell<HashMap<i64, CheckButton>> = RefCell::new(HashMap::new());
    static NEXT_TOGGLE_ID: RefCell<usize> = RefCell::new(1);
}

pub(crate) fn scan_gtk4_toggle_gc_roots(visitor: &mut perry_ffi::GcRootVisitor<'_>) {
    TOGGLE_CALLBACKS.with(|callbacks| {
        for callback in callbacks.borrow_mut().values_mut() {
            visitor.visit_nanbox_f64_slot(callback);
        }
    });
}

// TAG_TRUE and TAG_FALSE from perry-runtime NaN-boxing
const TAG_TRUE: u64 = 0x7FFC_0000_0000_0004;
const TAG_FALSE: u64 = 0x7FFC_0000_0000_0003;

unsafe extern "C" {
    fn js_closure_call1(closure: *const u8, this: perry_ffi::JsThis, arg: f64) -> f64;
    fn js_nanbox_get_pointer(value: f64) -> i64;
}

/// Extract a &str from a *const StringHeader pointer.
use perry_ffi::copy_string_from_raw as str_from_header;

/// Set the on/off state of an existing toggle widget.
pub fn set_state(handle: i64, on: i64) {
    // `set_active` runs the change callback, which can reach `TOGGLE_CHECKS` again.
    if let Some(check) = check_button(handle) {
        check.set_active(on != 0);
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

    let callback_id = NEXT_TOGGLE_ID.with(|id| {
        let mut id = id.borrow_mut();
        let current = *id;
        *id += 1;
        current
    });

    TOGGLE_CALLBACKS.with(|cbs| {
        cbs.borrow_mut().insert(callback_id, on_change);
    });

    check.connect_toggled(move |check| {
        let closure_f64 = TOGGLE_CALLBACKS.with(|cbs| cbs.borrow().get(&callback_id).copied());
        if let Some(closure_f64) = closure_f64 {
            let value = if check.is_active() {
                f64::from_bits(TAG_TRUE)
            } else {
                f64::from_bits(TAG_FALSE)
            };

            let closure_ptr = unsafe { js_nanbox_get_pointer(closure_f64) };
            unsafe {
                js_closure_call1(
                    closure_ptr as *const u8,
                    perry_ffi::JsThis::UNDEFINED,
                    value,
                );
            }
        }
    });

    // Create HStack containing label + checkbox
    let hbox = gtk4::Box::new(Orientation::Horizontal, 8);
    hbox.append(&label);
    hbox.append(&check);

    let handle = super::register_widget(hbox.upcast());

    // Store the CheckButton reference for two-way binding (set_state)
    TOGGLE_CHECKS.with(|checks| {
        checks.borrow_mut().insert(handle, check);
    });

    handle
}
