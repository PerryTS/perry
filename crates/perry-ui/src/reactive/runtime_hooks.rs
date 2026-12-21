//! Hands the runtime the functions it calls when a program writes a state or shows a toast.

use std::sync::OnceLock;

use super::{register_ops, text_ids, NativeOps};

/// Shows a message.
pub type ShowToast = fn(message: String);

unsafe extern "C" {
    fn js_register_show_toast_handler(f: extern "C" fn(*const u8, usize));
    fn js_register_set_text_handler(f: extern "C" fn(*const u8, usize, *const u8, usize));
    fn js_register_text_id_handler(f: extern "C" fn(i64, *const u8, usize));
    fn js_register_widget_hidden_handler(f: extern "C" fn(i64, i32));
    fn js_register_foreach_handlers(
        render: extern "C" fn(i64, f64, f64),
        keyed: extern "C" fn(i64, f64, f64, f64),
    );
}

static INSTALLED: OnceLock<(&'static NativeOps, ShowToast)> = OnceLock::new();

fn installed() -> (&'static NativeOps, ShowToast) {
    *INSTALLED
        .get()
        .expect("the runtime calls these only once installed")
}

/// The runtime may call from a thread that has not entered the backend yet.
fn ready() -> &'static NativeOps {
    let (ops, _) = installed();
    register_ops(ops);
    ops
}

/// An app calls this before its run loop starts. The runtime then replays what the program
/// did while it built its widgets, so ids are registered before the texts that use them.
pub fn install_runtime_hooks(ops: &'static NativeOps, show_toast: ShowToast) {
    INSTALLED.get_or_init(|| (ops, show_toast));
    unsafe {
        js_register_show_toast_handler(show);
        js_register_text_id_handler(register_text_id);
        js_register_set_text_handler(set_text);
        js_register_widget_hidden_handler(set_hidden);
        js_register_foreach_handlers(render_rows, render_keyed_rows);
    }
}

/// # Safety
/// `ptr` is null or points to `len` readable bytes.
unsafe fn text(ptr: *const u8, len: usize) -> String {
    if ptr.is_null() {
        return String::new();
    }
    String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(ptr, len) }).into_owned()
}

extern "C" fn show(message: *const u8, len: usize) {
    let (_, show_toast) = installed();
    show_toast(unsafe { text(message, len) });
}

extern "C" fn register_text_id(handle: i64, id: *const u8, id_len: usize) {
    text_ids::register(unsafe { text(id, id_len) }, handle);
}

extern "C" fn set_text(id: *const u8, id_len: usize, value: *const u8, value_len: usize) {
    ready();
    let (id, value) = unsafe { (text(id, id_len), text(value, value_len)) };
    text_ids::set_text(&id, &value);
}

extern "C" fn set_hidden(handle: i64, hidden: i32) {
    (ready().set_hidden)(handle, hidden != 0);
}

extern "C" fn render_rows(container: i64, render: f64, count: f64) {
    ready();
    super::foreach_render_handler(container, render, count);
}

extern "C" fn render_keyed_rows(container: i64, key: f64, render: f64, items: f64) {
    ready();
    super::foreach_keyed_handler(container, key, render, items);
}
