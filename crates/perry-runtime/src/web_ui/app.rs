//! App lifecycle, the router, file dialogs and a field's value.
use super::dom::element;
use super::events::{self, On};
use super::{copy, Host, Web};
use crate::web_state::{self, Control};
use crate::{gc, string, value};
use std::cell::RefCell;

#[cfg(test)]
use self::sink::*;

// Each `(ptr, len)` is a UTF-8 slice. The calls returning a length lend their
// text through `perry_web_input_reserve`, and -1 means there is none.
#[cfg(not(test))]
#[link(wasm_import_module = "env")]
unsafe extern "C" {
    fn perry_dom_value(node: i32) -> i32;
    fn perry_dom_every(milliseconds: f64, listener: i32);
    fn perry_dom_prompt(
        message: *const u8,
        message_len: usize,
        initial: *const u8,
        initial_len: usize,
    ) -> i32;
    /// `mode` 0 picks a file, 1 a file and its contents, 2 a folder. The
    /// listener gets the name, followed in mode 1 by a NUL and the `data:` URL;
    /// both are empty on cancel.
    fn perry_dom_pick_file(accept: *const u8, accept_len: usize, mode: i32, listener: i32);
    /// `location.pathname + search + hash`.
    fn perry_dom_location() -> i32;
    fn perry_dom_push_url(url: *const u8, url_len: usize);
    /// Calls the listener on back and forward.
    fn perry_dom_on_route(listener: i32);
    /// Makes a plain click on a same-origin link navigate without a reload.
    fn perry_dom_link(node: i32, href: *const u8, href_len: usize, listener: i32);
}

/// The text a host call lent, or nothing for -1.
fn lent(length: i32) -> Vec<u8> {
    if length < 0 {
        Vec::new()
    } else {
        web_state::take_input()
    }
}

fn guest_string(bytes: &[u8]) -> i64 {
    string::js_string_from_builder_bytes(bytes) as i64
}

fn boxed_string(bytes: &[u8]) -> f64 {
    value::js_nanbox_string(guest_string(bytes))
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_textfield_set_string(field: i64, text: i64) {
    web_state::set_value(field, text);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_textfield_get_string(field: i64) -> i64 {
    let length = unsafe { perry_dom_value(field as i32) };
    guest_string(&lent(length))
}

/// Runs at startup and whenever the page becomes visible again.
#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_app_on_activate(callback: f64) {
    events::on_app(On::Active, callback);
}

/// Runs as the page goes away.
#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_app_on_terminate(callback: f64) {
    events::on_app(On::Terminate, callback);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_app_set_timer(_app: i64, interval_ms: f64, callback: f64) {
    let listener = web_state::retain(callback, Control::Button);
    if listener != 0 {
        unsafe { perry_dom_every(interval_ms, listener) }
    }
}

// The page is the app's window: the browser and its user own its frame.
macro_rules! ignored_window_option {
    ($($name:ident($($argument:ty),*)),*) => {$(
        #[cfg_attr(not(test), unsafe(no_mangle))]
        pub extern "C" fn $name(_app: i64, $(_: $argument),*) {}
    )*};
}

ignored_window_option!(
    perry_ui_app_set_min_size(f64, f64),
    perry_ui_app_set_max_size(f64, f64),
    perry_ui_app_set_window_state(i64),
    perry_ui_app_set_frame_autosave_name(i64),
    perry_ui_app_set_frameless(f64),
    perry_ui_app_set_level(i64),
    perry_ui_app_set_transparent(f64),
    perry_ui_app_set_vibrancy(i64),
    perry_ui_app_set_activation_policy(i64),
    perry_ui_app_set_quit_on_last_window_close(f64)
);

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_app_set_icon(_path: i64) {}

#[derive(Clone, Copy, PartialEq)]
enum Pick {
    Name = 0,
    Data = 1,
    Folder = 2,
}

fn pick_file(accept: &[u8], pick: Pick, callback: f64) {
    let data = pick == Pick::Data;
    let listener = web_state::retain(callback, Control::File { data });
    if listener != 0 {
        unsafe {
            perry_dom_pick_file(accept.as_ptr(), accept.len(), pick as i32, listener);
        }
    }
}

/// A page learns a picked file's name, not its path.
#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_open_file_dialog(callback: f64) {
    pick_file(b"", Pick::Name, callback);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_open_folder_dialog(callback: f64) {
    pick_file(b"", Pick::Folder, callback);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_open_file_dialog_data(accept: i64, callback: f64) {
    pick_file(&copy(accept), Pick::Data, callback);
}

/// The host's answer to a file dialog.
pub(crate) fn on_file(callback: f64, picked: &str, data: bool) {
    let scope = gc::RuntimeHandleScope::new();
    let callback = scope.root_nanbox_f64(callback);
    if !data {
        let name = boxed_string(picked.as_bytes());
        web_state::invoke(callback.get_nanbox_f64(), Some(name));
        return;
    }
    let (name, url) = picked.split_once('\0').unwrap_or((picked, ""));
    let name = scope.root_nanbox_f64(boxed_string(name.as_bytes()));
    let url = scope.root_nanbox_f64(boxed_string(url.as_bytes()));
    web_state::invoke2(
        callback.get_nanbox_f64(),
        name.get_nanbox_f64(),
        url.get_nanbox_f64(),
    );
}

/// The browser's prompt stands in for a save panel: the callback gets the
/// name, or an empty string on cancel.
#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_save_file_dialog(callback: f64, name: i64, extension: i64) {
    let (mut name, extension) = (copy(name), copy(extension));
    if !web_state::is_callback(callback) {
        return;
    }
    if !name.is_empty() && !extension.is_empty() {
        name.push(b'.');
        name.extend_from_slice(&extension);
    }
    let scope = gc::RuntimeHandleScope::new();
    let callback = scope.root_nanbox_f64(callback);
    let message = "Save as:";
    let length =
        unsafe { perry_dom_prompt(message.as_ptr(), message.len(), name.as_ptr(), name.len()) };
    let chosen = boxed_string(&lent(length));
    web_state::invoke(callback.get_nanbox_f64(), Some(chosen));
}

#[derive(Default)]
struct Router {
    /// The listener of the host's route events, once a link or a callback needs it.
    listener: i32,
    /// The `routerOnChange` callbacks' listener IDs.
    callbacks: Vec<i32>,
}

crate::perry_thread_local! {
    static ROUTER: RefCell<Router> = RefCell::default();
}

fn route_listener() -> i32 {
    let listener = ROUTER.with(|router| router.borrow().listener);
    if listener != 0 {
        return listener;
    }
    let listener = web_state::listener(Control::Route);
    ROUTER.with(|router| router.borrow_mut().listener = listener);
    unsafe { perry_dom_on_route(listener) }
    listener
}

fn current_path() -> Vec<u8> {
    lent(unsafe { perry_dom_location() })
}

/// Tells every `routerOnChange` callback the route.
pub(crate) fn on_route() {
    // A copy: a callback registered by one waits for the next change.
    let callbacks = ROUTER.with(|router| router.borrow().callbacks.clone());
    for id in callbacks {
        // Read per call: a callback that navigates moves the route under the rest.
        let path = boxed_string(&current_path());
        if let Some(callback) = web_state::callback(id) {
            web_state::invoke(callback, Some(path));
        }
    }
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_router_current_path() -> i64 {
    guest_string(&current_path())
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_router_navigate(path: i64) {
    let path = copy(path);
    unsafe { perry_dom_push_url(path.as_ptr(), path.len()) }
    on_route();
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_router_on_change(callback: f64) {
    let id = web_state::retain(callback, Control::Button);
    if id != 0 {
        ROUTER.with(|router| router.borrow_mut().callbacks.push(id));
        route_listener();
    }
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_link_create(text: i64, href: i64) -> i64 {
    let (text, href) = (copy(text), copy(href));
    let link = element("a", &[]);
    Web::set_text(link, &text);
    let listener = route_listener();
    unsafe { perry_dom_link(link as i32, href.as_ptr(), href.len(), listener) }
    link
}

#[cfg(test)]
mod sink {
    pub(super) unsafe fn perry_dom_every(_: f64, _: i32) {}
    pub(super) unsafe fn perry_dom_value(_: i32) -> i32 {
        -1
    }
    pub(super) unsafe fn perry_dom_prompt(_: *const u8, _: usize, _: *const u8, _: usize) -> i32 {
        -1
    }
    pub(super) unsafe fn perry_dom_pick_file(_: *const u8, _: usize, _: i32, _: i32) {}
    pub(super) unsafe fn perry_dom_location() -> i32 {
        -1
    }
    pub(super) unsafe fn perry_dom_push_url(_: *const u8, _: usize) {}
    pub(super) unsafe fn perry_dom_on_route(_: i32) {}
    pub(super) unsafe fn perry_dom_link(_: i32, _: *const u8, _: usize, _: i32) {}
}
