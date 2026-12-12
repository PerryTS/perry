//! A JS number cannot preserve the NaN payload of a guest closure.
use crate::{gc, web_state, StringHeader};

#[link(wasm_import_module = "env")]
unsafe extern "C" {
    fn perry_web_button_create(label: i64, callback: i32) -> i64;
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_button_create(label: i64, callback: f64) -> i64 {
    let roots = gc::RuntimeHandleScope::new();
    let text = roots.root_string_ptr(label as *const StringHeader);
    let id = web_state::perry_web_callback_retain(callback);
    text.with_const_ptr::<StringHeader, _>(|ptr| {
        // SAFETY: the DOM import copies the label synchronously and keeps only the ID.
        unsafe { perry_web_button_create(ptr as i64, id) }
    })
}
