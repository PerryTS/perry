//! Text fields, buttons and other controls.

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_set_on_focus(handle: i64, on_focus: f64) {
    // TODO: implement iOS textfield focus observer
    let _ = (handle, on_focus);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_blur_all() {
    // TODO: implement iOS blur
}

perry_ui::export_inputs!(crate::uikit);
