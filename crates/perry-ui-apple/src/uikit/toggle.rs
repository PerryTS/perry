use crate::callbacks::action::{event, on_event};
use crate::callbacks::HeldCallback;
use objc2::msg_send;
use objc2::rc::Retained;
use objc2_foundation::NSString;
use objc2_ui_kit::{UILabel, UIStackView, UISwitch, UIView};
use perry_ui::geisterhand::{self, Event, Widget};
use std::cell::RefCell;
use std::collections::HashMap;

thread_local! {
    static TOGGLE_SWITCHES: RefCell<HashMap<i64, Retained<UIView>>> = RefCell::new(HashMap::new());
}

use perry_ffi::copy_string_from_raw as str_from_header;

/// Set the on/off state of an existing toggle widget.
pub fn set_state(handle: i64, on: i64) {
    TOGGLE_SWITCHES.with(|switches| {
        if let Some(switch_view) = switches.borrow().get(&handle) {
            unsafe {
                let is_on = on != 0;
                let _: () = msg_send![&**switch_view, setOn: is_on, animated: true];
            }
        }
    });
}

/// The switch inside a Toggle's container.
pub fn switch(handle: i64) -> Option<Retained<UIView>> {
    TOGGLE_SWITCHES.with(|switches| switches.borrow().get(&handle).cloned())
}

/// Create a UISwitch with a label and onChange callback.
/// Returns a widget handle for an HStack containing the label and switch.
pub fn create(label_ptr: *const u8, on_change: f64) -> i64 {
    let label = unsafe { str_from_header(label_ptr) };

    unsafe {
        // Create label
        let ns_label = NSString::from_str(&label);
        let text_label: Retained<UILabel> =
            msg_send![objc2::runtime::AnyClass::get(c"UILabel").unwrap(), new];
        let _: () = msg_send![&*text_label, setText: &*ns_label];

        // Create UISwitch
        let switch: Retained<UISwitch> =
            msg_send![objc2::runtime::AnyClass::get(c"UISwitch").unwrap(), new];
        let _: () = msg_send![&*switch, setAccessibilityLabel: &*ns_label];

        let changed = HeldCallback::new(on_change);
        on_event(&switch, event::VALUE_CHANGED, move |switch| {
            let on: bool = unsafe { msg_send![switch, isOn] };
            changed.call("toggle onChange", Some(perry_ui::js::boolean(on)));
        });

        // Create horizontal UIStackView container
        let stack: Retained<UIStackView> =
            msg_send![objc2::runtime::AnyClass::get(c"UIStackView").unwrap(), new];
        let _: () = msg_send![&*stack, setAxis: 0i64]; // Horizontal
        let _: () = msg_send![&*stack, setSpacing: 8.0f64];
        let _: () = msg_send![&*stack, setAlignment: 3i64]; // Center
        let _: () = msg_send![&*stack, setTranslatesAutoresizingMaskIntoConstraints: false];

        let text_view: Retained<UIView> = Retained::cast_unchecked(text_label);
        let switch_view: Retained<UIView> = Retained::cast_unchecked(switch);

        stack.addArrangedSubview(&text_view);
        stack.addArrangedSubview(&switch_view);

        let view: Retained<UIView> = Retained::cast_unchecked(stack);
        let handle = super::register_widget(view);

        TOGGLE_SWITCHES.with(|switches| {
            switches.borrow_mut().insert(handle, switch_view.clone());
        });

        geisterhand::register(handle, Widget::Toggle, Event::Change, on_change, label_ptr);

        handle
    }
}
