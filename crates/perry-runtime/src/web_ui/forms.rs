//! Choice, date and text widgets, and the widgets that follow a `State`.
use super::dom::element;
use super::{app, control, copy, Host, Kind, Web};
use crate::web_state::{self, Control};
use crate::{builtins, value};

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_image_create_url(url: i64, alt: i64) -> i64 {
    let (url, alt) = (copy(url), copy(alt));
    let image = Web::create(Kind::Image);
    if !url.is_empty() {
        Web::set_attribute(image, "src", &url);
    }
    // Set even when empty: without `alt` a screen reader announces the file name.
    Web::set_attribute(image, "alt", &alt);
    image
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_label_create(text: i64, field: i64) -> i64 {
    let text = copy(text);
    Web::set_attribute(field, "aria-label", &text);
    let node = Web::create(Kind::Text);
    Web::set_text(node, &text);
    node
}

/// A titled section, as on the native backends.
#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_disclosure_create(title: i64) -> i64 {
    super::perry_ui_section_create(title)
}

/// A surface of the given size; a side below one point is left to the layout.
#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_bloomview_create(width: f64, height: f64) -> i64 {
    let view = element("canvas", &[]);
    for (axis, points) in [(super::Axis::Width, width), (super::Axis::Height, height)] {
        if points.is_finite() && points >= 1.0 {
            Web::set_size(view, axis, points);
        }
    }
    view
}

// WheelPicker and RadioGroup are pickers, as on the native backends.

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_picker_get_selected(picker: i64) -> i64 {
    Web::property(picker, "selectedIndex") as i64
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_picker_set_selected(picker: i64, index: i64) {
    Web::set_property(picker, "selectedIndex", index as f64);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_wheel_picker_create(callback: f64) -> i64 {
    super::perry_ui_picker_create(callback)
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_wheel_picker_add_item(picker: i64, title: i64) {
    super::perry_ui_picker_add_item(picker, title);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_wheel_picker_get_selected(picker: i64) -> i64 {
    perry_ui_picker_get_selected(picker)
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_wheel_picker_set_selected(picker: i64, index: i64) {
    perry_ui_picker_set_selected(picker, index);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_radio_group_create(callback: f64) -> i64 {
    super::perry_ui_picker_create(callback)
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_radio_group_add_item(group: i64, title: i64) {
    super::perry_ui_picker_add_item(group, title);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_radio_group_get_selected(group: i64) -> i64 {
    perry_ui_picker_get_selected(group)
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_radio_group_set_selected(group: i64, index: i64) {
    perry_ui_picker_set_selected(group, index);
}

/// The change callback gets the date as `yyyy-MM-dd`.
#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_date_picker_create(year: i64, month: i64, callback: f64) -> i64 {
    let picker = control(
        Kind::DateField,
        super::Event::Text,
        Control::Text { widget: 0 },
        0,
        Web::set_text,
        callback,
    );
    let year = if year > 0 { year } else { 2026 };
    let month = if (1..=12).contains(&month) { month } else { 1 };
    perry_ui_date_picker_set_date(picker, year, month, 1);
    picker
}

/// A month or day outside its range rolls over, as on the native backends.
#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_date_picker_set_date(picker: i64, year: i64, month: i64, day: i64) {
    // `Date.UTC` reads years 0..=99 as 19xx; step over them by one 400-year cycle.
    let cycle = if (0..=99).contains(&year) { 400 } else { 0 };
    let parts = [(year + cycle) as f64, (month - 1) as f64, day as f64];
    let mut time = crate::date::js_date_utc(parts.as_ptr(), 3);
    if cycle != 0 {
        time -= 146_097.0 * 86_400_000.0;
    }
    Web::set_property(picker, "valueAsNumber", time);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_date_picker_get_selected_date(picker: i64) -> f64 {
    let date = app::perry_ui_textfield_get_string(picker);
    if copy(date).is_empty() {
        f64::from_bits(value::TAG_UNDEFINED)
    } else {
        value::js_nanbox_string(date)
    }
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_textarea_set_string(area: i64, text: i64) {
    web_state::set_value(area, text);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_textarea_get_string(area: i64) -> i64 {
    app::perry_ui_textfield_get_string(area)
}

/// No native backend changes the input type either.
#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_textfield_set_input_type(_field: i64, _input_type: i64) {}

/// `value` is the fraction done; setting it ends the indeterminate animation.
#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_progressview_set_value(view: i64, value: f64) {
    // The DOM throws on a non-finite value.
    if value.is_finite() {
        Web::set_property(view, "value", value.clamp(0.0, 1.0));
    }
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_toggle_set_state(toggle: i64, on: i64) {
    Web::set_property(toggle, "checked", f64::from(u8::from(on != 0)));
}

fn set_slider(slider: i64, state: f64) {
    let value = builtins::js_number_coerce(state);
    if value.is_finite() {
        Web::set_property(slider, "value", value);
    }
}

fn set_toggle(toggle: i64, state: f64) {
    perry_ui_toggle_set_state(toggle, i64::from(value::js_is_truthy(state)));
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_state_bind_slider(state: i64, slider: i64) {
    web_state::bind_widget(state, slider, set_slider);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_state_bind_toggle(state: i64, toggle: i64) {
    web_state::bind_widget(state, toggle, set_toggle);
}
