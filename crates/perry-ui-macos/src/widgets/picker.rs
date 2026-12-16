use objc2::rc::Retained;
use objc2::{msg_send, MainThreadOnly};
use objc2_app_kit::{NSPopUpButton, NSView};
use objc2_foundation::MainThreadMarker;
use perry_ui::geisterhand::{self, Event, Widget};
use perry_ui_apple::callbacks::{action::on_action, HeldCallback};
use perry_ui_apple::widgets::picker::selected;
pub use perry_ui_apple::widgets::picker::{add_item, get_selected, set_selected};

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
            changed.call("picker onChange", Some(selected(popup) as f64));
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

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_app_kit::NSApplication;

    #[test]
    fn the_index_follows_the_items_that_were_added() {
        let mtm = MainThreadMarker::new().expect("tests run on the main thread");
        let _app = NSApplication::sharedApplication(mtm);
        let picker = create(std::ptr::null(), 0.0, 0);
        assert_eq!(get_selected(picker), -1);
        set_selected(picker, 2);
        for title in ["a", "b", "a"] {
            add_item(picker, perry_ffi::alloc_string(title).as_raw() as *const u8);
        }
        assert_eq!(get_selected(picker), 0);
        set_selected(picker, 2);
        assert_eq!(get_selected(picker), 2, "a repeated title is one more item");
        let view = super::super::get_widget(picker).unwrap();
        let popup = view.downcast_ref::<NSPopUpButton>().unwrap();
        assert_eq!(popup.numberOfItems(), 3);
        set_selected(picker, 3);
        assert_eq!(get_selected(picker), 2, "there is no such item");
        set_selected(picker, -1);
        assert_eq!((get_selected(picker), get_selected(i64::MAX)), (-1, -1));

        let spacer = crate::widgets::spacer::create();
        add_item(spacer, std::ptr::null());
        set_selected(spacer, -1);
        assert_eq!(get_selected(spacer), -1, "another widget is not a picker");
    }
}
