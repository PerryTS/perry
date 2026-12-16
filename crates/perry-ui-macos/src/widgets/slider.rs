use objc2::msg_send;
use objc2::rc::Retained;
use objc2_app_kit::{NSSlider, NSView};
use objc2_foundation::MainThreadMarker;
use perry_ui::geisterhand::{self, Event, Widget};
use perry_ui_apple::callbacks::{action::on_action, HeldCallback};

/// Set the value of an existing slider widget.
pub fn set_value(handle: i64, value: f64) {
    if let Some(view) = super::get_widget(handle) {
        unsafe {
            let slider: &NSSlider = &*(Retained::as_ptr(&view) as *const NSSlider);
            slider.setDoubleValue(value);
        }
    }
}

/// Create a horizontal NSSlider with min, max, initial values and onChange callback.
/// `on_change` is a NaN-boxed closure pointer, called with the slider's f64 value.
pub fn create(min: f64, max: f64, initial: f64, on_change: f64) -> i64 {
    let mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");

    unsafe {
        let slider = NSSlider::new(mtm);
        slider.setMinValue(min);
        slider.setMaxValue(max);
        slider.setDoubleValue(initial);

        // Continuous mode: fire callback while dragging
        slider.setContinuous(true);

        let changed = HeldCallback::new(on_change);
        on_action(&slider, move |slider| {
            let value: f64 = unsafe { msg_send![slider, doubleValue] };
            changed.call("slider onChange", Some(value));
        });

        let view: Retained<NSView> = Retained::cast_unchecked(slider);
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
