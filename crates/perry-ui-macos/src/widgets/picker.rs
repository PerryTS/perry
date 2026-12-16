use objc2::rc::Retained;
use objc2::{msg_send, MainThreadOnly};
use objc2_app_kit::{NSPopUpButton, NSView};
use objc2_foundation::{MainThreadMarker, NSString};
use perry_ui::geisterhand::{self, Event, Widget};
use perry_ui_apple::callbacks::{action::on_action, HeldCallback};

use perry_ffi::copy_string_from_raw as str_from_header;

/// Create an NSPopUpButton (dropdown picker) with an onChange callback.
/// `_label_ptr` is a StringHeader pointer (unused for NSPopUpButton title).
/// `on_change` is a NaN-boxed closure called with the selected index.
/// `_style` is reserved for future segmented control support.
pub fn create(_label_ptr: *const u8, on_change: f64, _style: i64) -> i64 {
    let mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");

    unsafe {
        let popup: Retained<NSPopUpButton> = msg_send![
            NSPopUpButton::alloc(mtm), initWithFrame: objc2_core_foundation::CGRect::new(
                objc2_core_foundation::CGPoint::new(0.0, 0.0),
                objc2_core_foundation::CGSize::new(200.0, 25.0),
            ), pullsDown: false
        ];

        let changed = HeldCallback::new(on_change);
        on_action(&popup, move |popup| {
            let index: i64 = unsafe { msg_send![popup, indexOfSelectedItem] };
            changed.call("picker onChange", Some(index as f64));
        });

        let view: Retained<NSView> = Retained::cast_unchecked(popup);
        let handle = super::register_widget(view);

        geisterhand::register(
            handle,
            Widget::Picker,
            Event::Change,
            on_change,
            std::ptr::null(),
        );

        handle
    }
}

/// Add an item to the popup button's menu.
pub fn add_item(handle: i64, title_ptr: *const u8) {
    let title = unsafe { str_from_header(title_ptr) };
    if let Some(view) = super::get_widget(handle) {
        let ns_title = NSString::from_str(&title);
        unsafe {
            let _: () = msg_send![&*view, addItemWithTitle: &*ns_title];
        }
    }
}

/// Set the selected item by index.
pub fn set_selected(handle: i64, index: i64) {
    if let Some(view) = super::get_widget(handle) {
        unsafe {
            let _: () = msg_send![&*view, selectItemAtIndex: index];
        }
    }
}

/// Get the index of the currently selected item.
pub fn get_selected(handle: i64) -> i64 {
    if let Some(view) = super::get_widget(handle) {
        unsafe { msg_send![&*view, indexOfSelectedItem] }
    } else {
        -1
    }
}
