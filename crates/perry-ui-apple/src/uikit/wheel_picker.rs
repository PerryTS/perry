//! Native iOS wheel picker backed by `UIPickerView` (issue #5873).

use crate::callbacks::{call_later, HeldCallback};
use crate::widgets::keep_alive;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, define_class, msg_send, AnyThread, DefinedClass};
use objc2_foundation::{MainThreadMarker, NSObject, NSString};
use objc2_ui_kit::{UIPickerView, UIView};
use perry_ffi::copy_string_from_raw as str_from_header;
use std::cell::{Cell, RefCell};

struct Picker {
    items: RefCell<Vec<Retained<NSString>>>,
    selected: Cell<i64>,
    on_change: HeldCallback,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "PerryWheelPickerDelegateIOS"]
    #[ivars = Picker]
    struct PerryWheelPickerDelegate;

    impl PerryWheelPickerDelegate {
        #[unsafe(method(numberOfComponentsInPickerView:))]
        fn number_of_components(&self, _picker: &AnyObject) -> i64 {
            1
        }

        #[unsafe(method(pickerView:numberOfRowsInComponent:))]
        fn number_of_rows(&self, _picker: &AnyObject, _component: i64) -> i64 {
            self.ivars().items.borrow().len() as i64
        }

        #[unsafe(method_id(pickerView:titleForRow:forComponent:))]
        fn title_for_row(
            &self,
            _picker: &AnyObject,
            row: i64,
            _component: i64,
        ) -> Option<Retained<NSString>> {
            self.ivars().items.borrow().get(row as usize).cloned()
        }

        #[unsafe(method(pickerView:didSelectRow:inComponent:))]
        fn did_select_row(&self, _picker: &AnyObject, row: i64, _component: i64) {
            let picker = self.ivars();
            picker.selected.set(row);
            let callback = picker.on_change.clone();
            call_later("wheel picker onChange", callback, Some(row as f64));
        }
    }
);

fn picker(handle: i64) -> Option<(Retained<UIView>, Retained<PerryWheelPickerDelegate>)> {
    let view = super::get_widget(handle)?.downcast::<UIPickerView>().ok()?;
    let delegate: Option<Retained<AnyObject>> = unsafe { msg_send![&*view, delegate] };
    Some((view.into_super(), delegate?.downcast().ok()?))
}

fn select_row(view: &UIView, row: i64) {
    let _: () = unsafe { msg_send![view, selectRow: row, inComponent: 0i64, animated: false] };
}

pub fn create(on_change: f64) -> i64 {
    let _mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");
    unsafe {
        let delegate = PerryWheelPickerDelegate::alloc().set_ivars(Picker {
            items: RefCell::default(),
            selected: Cell::new(-1),
            on_change: HeldCallback::new(on_change),
        });
        let delegate: Retained<PerryWheelPickerDelegate> = msg_send![super(delegate), init];
        let view: Retained<UIView> = msg_send![class!(UIPickerView), new];
        let _: () = msg_send![&*view, setDataSource: &*delegate];
        let _: () = msg_send![&*view, setDelegate: &*delegate];
        keep_alive(&view, &delegate);
        super::register_widget(view)
    }
}

pub fn add_item(handle: i64, title_ptr: *const u8) {
    let title = NSString::from_str(&unsafe { str_from_header(title_ptr) });
    let Some((view, delegate)) = picker(handle) else {
        return;
    };
    let picker = delegate.ivars();
    picker.items.borrow_mut().push(title);
    let _: () = unsafe { msg_send![&*view, reloadAllComponents] };
    if picker.items.borrow().len() == 1 {
        picker.selected.set(0);
        select_row(&view, 0);
    }
}

pub fn set_selected(handle: i64, index: i64) {
    let Some((view, delegate)) = picker(handle) else {
        return;
    };
    let picker = delegate.ivars();
    if (0..picker.items.borrow().len() as i64).contains(&index) {
        picker.selected.set(index);
        select_row(&view, index);
    }
}

pub fn get_selected(handle: i64) -> i64 {
    picker(handle).map_or(-1, |(_, delegate)| delegate.ivars().selected.get())
}
