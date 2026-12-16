//! macOS Combobox widget (issue #475).
//!
//! Wraps `NSComboBox` (an `NSTextField` subclass with a built-in
//! dropdown). Supports as-you-type completion via `setCompletes:YES`,
//! emits the `on_change` callback both when an item is picked from the
//! dropdown (via `controlTextDidChange:` notification observation) and
//! when the user commits free text by pressing Return (target-action).
//!
//! See `picker.rs` for the sibling `NSPopUpButton` widget — combobox is
//! the editable + filterable variant.

use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2_app_kit::NSView;
use objc2_foundation::{MainThreadMarker, NSString};
use perry_ui::js;
use perry_ui_apple::callbacks::{
    action::{on_action, on_notification},
    HeldCallback,
};

/// Create an `NSComboBox` with completion enabled. `initial_ptr` is a
/// StringHeader for the starting text (may be empty). `on_change` is a
/// NaN-boxed closure invoked with the current string value when the
/// user picks from the dropdown or commits free text via Return.
pub fn create(initial_ptr: *const u8, on_change: f64) -> i64 {
    let mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");

    unsafe {
        let cls = AnyClass::get(c"NSComboBox").unwrap();
        let alloc: *mut AnyObject = msg_send![cls, alloc];
        let frame = objc2_core_foundation::CGRect::new(
            objc2_core_foundation::CGPoint::new(0.0, 0.0),
            objc2_core_foundation::CGSize::new(220.0, 25.0),
        );
        let raw: *mut AnyObject = msg_send![alloc, initWithFrame: frame];
        let combobox: Retained<AnyObject> = Retained::from_raw(raw).expect("NSComboBox init nil");

        let _: () = msg_send![&*combobox, setCompletes: true];
        let _: () = msg_send![&*combobox, setUsesDataSource: false];
        let _: () = msg_send![&*combobox, setEditable: true];
        let _: () = msg_send![&*combobox, setNumberOfVisibleItems: 8i64];

        let initial_str = str_from_header(initial_ptr);
        if !initial_str.is_empty() {
            let ns_initial = NSString::from_str(&initial_str);
            let _: () = msg_send![&*combobox, setStringValue: &*ns_initial];
        }

        let changed = HeldCallback::new(on_change);
        // Choosing an item does not run the action, and the field still has its old text then.
        on_notification(&combobox, "NSComboBoxSelectionDidChangeNotification", {
            let changed = changed.clone();
            move |note| {
                let item: Option<Retained<NSString>> = unsafe {
                    let combobox: Retained<AnyObject> = msg_send![note, object];
                    msg_send![&*combobox, objectValueOfSelectedItem]
                };
                if let Some(item) = item {
                    changed.call("combobox onChange", Some(js::string(&item.to_string())));
                }
            }
        });
        // Return.
        on_action(&combobox, move |combobox| {
            let text: Retained<NSString> = unsafe { msg_send![combobox, stringValue] };
            changed.call("combobox onChange", Some(js::string(&text.to_string())));
        });

        let view: Retained<NSView> = Retained::cast_unchecked(combobox);
        let handle = super::register_widget(view);

        let _ = mtm;
        handle
    }
}

/// Append a suggestion item to the combobox dropdown.
pub fn add_item(handle: i64, value_ptr: *const u8) {
    let value = unsafe { str_from_header(value_ptr) };
    if let Some(view) = super::get_widget(handle) {
        let ns_val = NSString::from_str(&value);
        unsafe {
            let _: () = msg_send![&*view, addItemWithObjectValue: &*ns_val];
        }
    }
}

/// Replace the editable text content of the combobox.
pub fn set_value(handle: i64, value_ptr: *const u8) {
    let value = unsafe { str_from_header(value_ptr) };
    if let Some(view) = super::get_widget(handle) {
        let ns_val = NSString::from_str(&value);
        unsafe {
            let _: () = msg_send![&*view, setStringValue: &*ns_val];
        }
    }
}

/// Get the current editable text content as a NaN-boxed string handle
/// (`STRING_TAG`-tagged f64).
pub fn get_value(handle: i64) -> f64 {
    let text = super::get_widget(handle).map(|view| {
        let text: Retained<NSString> = unsafe { msg_send![&*view, stringValue] };
        text.to_string()
    });
    js::optional_string(text.as_deref())
}

use perry_ffi::copy_string_from_raw as str_from_header;
