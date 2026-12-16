use crate::callbacks::action::{event, on_event};
use crate::callbacks::HeldCallback;
use objc2::msg_send;
use objc2::rc::Retained;
use objc2_ui_kit::{UISlider, UIView};
use perry_ui::geisterhand::{self, Event, Widget};

/// Set the value of an existing UISlider widget.
pub fn set_value(handle: i64, value: f64) {
    if let Some(view) = super::get_widget(handle) {
        unsafe {
            let _: () = msg_send![&*view, setValue: value as f32, animated: true];
        }
    }
}

/// Create a UISlider with min, max, initial values and onChange callback.
pub fn create(min: f64, max: f64, initial: f64, on_change: f64) -> i64 {
    unsafe {
        let slider: Retained<UISlider> =
            msg_send![objc2::runtime::AnyClass::get(c"UISlider").unwrap(), new];
        let _: () = msg_send![&*slider, setMinimumValue: min as f32];
        let _: () = msg_send![&*slider, setMaximumValue: max as f32];
        let _: () = msg_send![&*slider, setValue: initial as f32];
        let _: () = msg_send![&*slider, setContinuous: true];
        let _: () = msg_send![&*slider, setTranslatesAutoresizingMaskIntoConstraints: false];

        let changed = HeldCallback::new(on_change);
        on_event(&slider, event::VALUE_CHANGED, move |slider| {
            let value: f32 = unsafe { msg_send![slider, value] };
            changed.call("slider onChange", Some(value as f64));
        });

        let view: Retained<UIView> = Retained::cast_unchecked(slider);
        let handle = super::register_widget(view);
        geisterhand::register(
            handle,
            Widget::Slider,
            Event::Change,
            on_change,
            std::ptr::null(),
        );
        handle
    }
}
