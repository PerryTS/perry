//! A JS number cannot preserve the NaN payload of a guest closure.
use crate::{gc, web_state, StringHeader};

#[link(wasm_import_module = "env")]
unsafe extern "C" {
    fn perry_web_button_create(label: i64, callback: i32) -> i64;
    fn perry_web_toggle_create(label: i64, callback: i32) -> i64;
    fn perry_web_slider_create(min: f64, max: f64, callback: i32) -> i64;
    fn perry_web_textfield_create(placeholder: i64, callback: i32) -> i64;
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_button_create(label: i64, callback: f64) -> i64 {
    labeled(
        label,
        callback,
        web_state::Control::Button,
        perry_web_button_create,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_toggle_create(label: i64, callback: f64) -> i64 {
    labeled(
        label,
        callback,
        web_state::Control::Toggle,
        perry_web_toggle_create,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_create(placeholder: i64, callback: f64) -> i64 {
    labeled(
        placeholder,
        callback,
        web_state::Control::Text { widget: 0 },
        perry_web_textfield_create,
    )
}

fn labeled(
    label: i64,
    callback: f64,
    kind: web_state::Control,
    create: unsafe extern "C" fn(i64, i32) -> i64,
) -> i64 {
    let roots = gc::RuntimeHandleScope::new();
    let text = roots.root_string_ptr(label as *const StringHeader);
    let id = web_state::retain(callback, kind);
    let widget = text.with_const_ptr::<StringHeader, _>(|ptr| {
        // SAFETY: the DOM import copies the label synchronously and keeps only the ID.
        unsafe { create(ptr as i64, id) }
    });
    web_state::attach(id, widget);
    widget
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_slider_create(min: f64, max: f64, callback: f64) -> i64 {
    if !min.is_finite() || !max.is_finite() || min > max {
        return 0;
    }
    let id = web_state::retain(callback, web_state::Control::Slider { min, max });
    unsafe { perry_web_slider_create(min, max, id) }
}
