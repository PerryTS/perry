use crate::callbacks::action::{event, on_event};
use crate::callbacks::{call_later, HeldCallback};
use crate::widgets::picker::selected;
pub use crate::widgets::picker::{add_item, get_selected, set_selected};
use objc2::rc::Retained;
use objc2::{class, msg_send};
use objc2_foundation::MainThreadMarker;
use objc2_ui_kit::UIView;
use perry_ui::geisterhand::{self, Event, Widget};

pub fn create(_label_ptr: *const u8, _on_change: f64, _style: i64) -> i64 {
    let _mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");
    unsafe {
        let view: Retained<UIView> = msg_send![class!(UISegmentedControl), new];
        let handle = super::register_widget(view.clone());

        let changed = HeldCallback::new(_on_change);
        on_event(&view, event::VALUE_CHANGED, move |segments| {
            let index = selected(segments) as f64;
            call_later("picker onChange", changed.clone(), Some(index));
        });

        geisterhand::register(
            handle,
            Widget::Picker,
            Event::Change,
            _on_change,
            _label_ptr,
        );
        handle
    }
}
