use objc2::msg_send;
use objc2::rc::Retained;
use objc2_app_kit::{
    NSLayoutAttribute, NSStackView, NSSwitch, NSTextField, NSUserInterfaceLayoutOrientation, NSView,
};
use objc2_foundation::{MainThreadMarker, NSString};
use perry_ui::geisterhand::{self, Event, Widget};
use perry_ui_apple::callbacks::{action::on_action, HeldCallback};
use std::cell::RefCell;
use std::collections::HashMap;

thread_local! {
    /// Map from toggle widget handle -> NSSwitch view for two-way binding
    static TOGGLE_SWITCHES: RefCell<HashMap<i64, Retained<NSView>>> = RefCell::new(HashMap::new());
}

use perry_ffi::copy_string_from_raw as str_from_header;

/// Set the on/off state of an existing toggle widget.
/// `on` is 0 for off, non-zero for on.
pub fn set_state(handle: i64, on: i64) {
    TOGGLE_SWITCHES.with(|switches| {
        if let Some(switch_view) = switches.borrow().get(&handle) {
            unsafe {
                let switch: &NSSwitch = &*(Retained::as_ptr(switch_view) as *const NSSwitch);
                let state: i64 = if on != 0 { 1 } else { 0 };
                let _: () = msg_send![switch, setState: state];
            }
        }
    });
}

/// The switch inside a Toggle's container.
pub(crate) fn switch(handle: i64) -> Option<Retained<NSView>> {
    TOGGLE_SWITCHES.with(|switches| switches.borrow().get(&handle).cloned())
}

/// Create an NSSwitch with a label and onChange callback.
/// Returns a widget handle for an HStack containing the label and switch.
pub fn create(label_ptr: *const u8, on_change: f64) -> i64 {
    let label = unsafe { str_from_header(label_ptr) };

    let mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");

    unsafe {
        // Create label
        let ns_label = NSString::from_str(&label);
        let text_field = NSTextField::labelWithString(&ns_label, mtm);

        // Create NSSwitch
        let switch = NSSwitch::new(mtm);

        let changed = HeldCallback::new(on_change);
        on_action(&switch, move |switch| {
            let state: i64 = unsafe { msg_send![switch, state] };
            changed.call("toggle onChange", Some(perry_ui::js::boolean(state != 0)));
        });

        // Create HStack containing label + switch
        let stack = NSStackView::new(mtm);
        stack.setOrientation(NSUserInterfaceLayoutOrientation::Horizontal);
        stack.setSpacing(8.0);
        stack.setAlignment(NSLayoutAttribute::CenterY);

        let text_view: Retained<NSView> = Retained::cast_unchecked(text_field);
        let switch_view: Retained<NSView> = Retained::cast_unchecked(switch);

        stack.addArrangedSubview(&text_view);
        stack.addArrangedSubview(&switch_view);

        let view: Retained<NSView> = Retained::cast_unchecked(stack);
        let handle = super::register_widget(view);

        // Store the NSSwitch reference for two-way binding (set_state)
        TOGGLE_SWITCHES.with(|switches| {
            switches.borrow_mut().insert(handle, switch_view.clone());
        });

        geisterhand::register(handle, Widget::Toggle, Event::Change, on_change, label_ptr);

        handle
    }
}
