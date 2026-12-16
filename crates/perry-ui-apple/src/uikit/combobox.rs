//! iOS Combobox widget (issue #475).
//!
//! UIKit has no `NSComboBox` analogue, so we build one from primitives:
//! a `UITextField` whose `inputView` is a `UIPickerView` driven by a
//! per-handle suggestion list. Free-text typing stays in the field;
//! tapping the field shows the picker (the iOS keyboard slot displays
//! the wheel); selecting an item populates the field. `on_change` fires
//! on every text edit and on picker selection — same semantics as the
//! macOS `NSComboBox` `controlTextDidChange:` notification.
//!
//! FFI surface mirrors the macOS impl in `perry-ui-macos`:
//!   - `create(initial, on_change)`
//!   - `add_item(handle, value)`
//!   - `set_value(handle, value)`
//!   - `get_value(handle) -> f64` (NaN-boxed string)

use crate::callbacks::action::{event, on_event};
use crate::callbacks::HeldCallback;
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{define_class, AnyThread, DefinedClass};
use objc2_foundation::{MainThreadMarker, NSObject, NSString};
use objc2_ui_kit::UIView;
use perry_ui::js;
use std::cell::RefCell;

use perry_ffi::copy_string_from_raw as str_from_header;

/// Both the data source and the delegate of the wheel. The text field owns it, through the
/// action of its edits.
pub struct PerryComboboxDelegateIvars {
    handle: i64,
    /// The rows of the wheel.
    items: RefCell<Vec<String>>,
    on_change: HeldCallback,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "PerryComboboxDelegateIOS"]
    #[ivars = PerryComboboxDelegateIvars]
    pub struct PerryComboboxDelegate;

    impl PerryComboboxDelegate {
        // UIPickerViewDataSource: number of wheel columns (always 1).
        #[unsafe(method(numberOfComponentsInPickerView:))]
        fn number_of_components(&self, _picker: &AnyObject) -> i64 {
            1
        }

        // UIPickerViewDataSource: row count for the single column.
        #[unsafe(method(pickerView:numberOfRowsInComponent:))]
        fn number_of_rows(&self, _picker: &AnyObject, _component: i64) -> i64 {
            self.ivars().items.borrow().len() as i64
        }

        // UIPickerViewDelegate: title text for a given row.
        #[unsafe(method(pickerView:titleForRow:forComponent:))]
        fn title_for_row(
            &self,
            _picker: &AnyObject,
            row: i64,
            _component: i64,
        ) -> *mut AnyObject {
            let Some(title) = self.item(row) else {
                return std::ptr::null_mut();
            };
            let ns: Retained<NSString> = NSString::from_str(&title);
            Retained::autorelease_ptr(ns).cast()
        }

        // UIPickerViewDelegate: user picked a row — copy into the field and fire.
        #[unsafe(method(pickerView:didSelectRow:inComponent:))]
        fn did_select_row(&self, _picker: &AnyObject, row: i64, _component: i64) {
            let Some(value) = self.item(row) else { return };
            if let Some(view) = super::get_widget(self.ivars().handle) {
                let ns = NSString::from_str(&value);
                unsafe {
                    let _: () = msg_send![&*view, setText: &*ns];
                }
            }
            self.changed(&value);
        }
    }
);

impl PerryComboboxDelegate {
    fn new(handle: i64, on_change: f64) -> Retained<Self> {
        let this = Self::alloc().set_ivars(PerryComboboxDelegateIvars {
            handle,
            items: RefCell::default(),
            on_change: HeldCallback::new(on_change),
        });
        unsafe { msg_send![super(this), init] }
    }

    fn item(&self, row: i64) -> Option<String> {
        self.ivars().items.borrow().get(row as usize).cloned()
    }

    fn changed(&self, value: &str) {
        // The callback may end the life of the field, which owns this delegate.
        let on_change = self.ivars().on_change.clone();
        on_change.call("combobox onChange", Some(js::string(value)));
    }
}

// ===========================================================================
// Public API
// ===========================================================================

/// Create a combobox: a `UITextField` with a `UIPickerView` as its
/// `inputView`. Returns a 1-based widget handle.
pub fn create(initial_ptr: *const u8, on_change: f64) -> i64 {
    let _mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");
    unsafe {
        let text_field = super::padding::new_text_field();
        // Match macOS combobox default chrome: rounded rect, 220×25 hint.
        let _: () = msg_send![&*text_field, setBorderStyle: 3i64]; // RoundedRect
        let _: () = msg_send![&*text_field, setTranslatesAutoresizingMaskIntoConstraints: false];

        let initial = unsafe { str_from_header(initial_ptr) };
        if !initial.is_empty() {
            let ns = NSString::from_str(&initial);
            let _: () = msg_send![&*text_field, setText: &*ns];
        }

        let view: Retained<UIView> = Retained::cast_unchecked(text_field);
        let handle = super::register_widget(view);

        // UIPickerView as inputView — when the field becomes first
        // responder, iOS shows the wheel in place of the keyboard.
        let picker_cls = AnyClass::get(c"UIPickerView").unwrap();
        let picker_alloc: *mut AnyObject = msg_send![picker_cls, alloc];
        let picker_raw: *mut AnyObject = msg_send![picker_alloc, init];
        let picker: Retained<AnyObject> =
            Retained::from_raw(picker_raw).expect("UIPickerView init nil");

        let delegate = PerryComboboxDelegate::new(handle, on_change);
        let _: () = msg_send![&*picker, setDataSource: &*delegate];
        let _: () = msg_send![&*picker, setDelegate: &*delegate];

        // Attach the picker as the keyboard replacement.
        let field_view = super::get_widget(handle).unwrap();
        let _: () = msg_send![&*field_view, setInputView: &*picker];

        on_event(&field_view, event::EDITING_CHANGED, move |field| {
            let text: Retained<NSString> = unsafe { msg_send![field, text] };
            delegate.changed(&text.to_string());
        });

        handle
    }
}

/// Append a suggestion to the dropdown. Triggers a picker reload so the
/// new row appears immediately if the wheel is currently visible.
pub fn add_item(handle: i64, value_ptr: *const u8) {
    let value = unsafe { str_from_header(value_ptr) }.to_string();
    let Some(view) = super::get_widget(handle) else {
        return;
    };
    unsafe {
        let picker: Option<Retained<AnyObject>> = msg_send![&*view, inputView];
        let Some(picker) = picker else { return };
        let delegate: Option<Retained<AnyObject>> = msg_send![&*picker, delegate];
        let Some(delegate) = delegate.and_then(|d| d.downcast::<PerryComboboxDelegate>().ok())
        else {
            return;
        };
        delegate.ivars().items.borrow_mut().push(value);
        // Safe also while the picker is offscreen.
        let _: () = msg_send![&*picker, reloadAllComponents];
    }
}

/// Replace the editable text content of the combobox. Does not fire
/// `on_change` — matches macOS `setStringValue:` semantics.
pub fn set_value(handle: i64, value_ptr: *const u8) {
    let value = unsafe { str_from_header(value_ptr) };
    if let Some(view) = super::get_widget(handle) {
        let ns = NSString::from_str(&value);
        unsafe {
            let _: () = msg_send![&*view, setText: &*ns];
        }
    }
}

/// Get the current editable text content as a NaN-boxed string.
pub fn get_value(handle: i64) -> f64 {
    let text = super::get_widget(handle).map(|view| {
        let text: Retained<NSString> = unsafe { msg_send![&*view, text] };
        text.to_string()
    });
    js::optional_string(text.as_deref())
}
