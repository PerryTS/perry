use super::input::{quietly, OnChange};
use gtk4::prelude::*;
use gtk4::{Adjustment, Orientation, Scale};
use perry_ui::geisterhand::{self, Event, Widget};

/// Set the value of an existing slider widget.
pub fn set_value(handle: i64, value: f64) {
    if let Some(widget) = super::get_widget(handle) {
        if let Some(scale) = widget.downcast_ref::<Scale>() {
            quietly(|| scale.set_value(value));
        }
    }
}

/// Create a horizontal GtkScale with min, max, initial values and onChange callback.
pub fn create(min: f64, max: f64, initial: f64, on_change: f64) -> i64 {
    crate::app::ensure_gtk_init();
    let adjustment = Adjustment::new(initial, min, max, 1.0, 10.0, 0.0);
    let scale = Scale::new(Orientation::Horizontal, Some(&adjustment));
    scale.set_draw_value(false);
    scale.set_hexpand(true);

    let on_change_held = OnChange::new(on_change);
    scale.connect_value_changed(move |scale| on_change_held.call(|| scale.value()));

    let handle = super::register_widget(scale.upcast());
    geisterhand::register(
        handle,
        Widget::Slider,
        Event::Change,
        on_change,
        std::ptr::null(),
    );
    handle
}
