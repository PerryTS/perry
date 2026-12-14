//! `perry/ui` WebView as a sandboxed iframe. The host owns the navigation
//! policy, the guest owns the callbacks: scripting and guards need a
//! same-origin page, and say so by throwing.
use super::dom::{element, Dom};
use super::Host;
use crate::web_state::{self, Callback, Control};
use crate::{closure, gc, value};
use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};

#[cfg(test)]
use self::sink::*;

#[cfg(not(test))]
#[link(wasm_import_module = "env")]
unsafe extern "C" {
    fn perry_dom_webview_create(node: i32, listener: i32);
    /// One of the `op` codes on a UTF-8 argument. Negative: refused.
    fn perry_dom_webview(node: i32, op: i32, text: *const u8, len: usize) -> i32;
}

mod op {
    pub const OPEN: i32 = 0;
    pub const LOAD: i32 = 1;
    pub const IS_ALLOWED: i32 = 2;
    pub const ALLOW: i32 = 3;
    pub const DOMAINS: i32 = 4;
    pub const GUARD: i32 = 5;
    pub const RELOAD: i32 = 6;
    pub const BACK: i32 = 7;
    pub const FORWARD: i32 = 8;
    pub const CAN_GO_BACK: i32 = 9;
    pub const EVALUATE: i32 = 10;
    pub const CLEAR_COOKIES: i32 = 11;
}

#[derive(Default)]
struct View {
    on_should_navigate: Option<Callback>,
    on_loaded: Option<Callback>,
    on_error: Option<Callback>,
    /// `evaluateJs` callbacks; the host answers in call order.
    evaluations: VecDeque<Option<Callback>>,
}

crate::perry_thread_local! {
    static VIEWS: RefCell<BTreeMap<i64, View>> = RefCell::default();
}

fn view<T>(node: i64, f: impl FnOnce(&mut View) -> T) -> Option<T> {
    VIEWS.with(|views| views.borrow_mut().get_mut(&node).map(f))
}

fn throw(message: &str) -> ! {
    let message = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::error(message))
}

/// Runs `op` on a WebView and throws what the host refuses. 0 for another widget.
fn host(node: i64, op: i32, text: &[u8]) -> i32 {
    if view(node, |_| ()).is_none() {
        return 0;
    }
    match unsafe { perry_dom_webview(node as i32, op, text.as_ptr(), text.len()) } {
        -1 => throw("not supported on the web for cross-origin pages"),
        -2 => throw("onShouldNavigate and allowedDomains need the browser's Navigation API"),
        answer => answer,
    }
}

/// Calls a guest closure with `before` and then a string.
fn call(callback: &Callback, before: Option<f64>, text: &str) -> f64 {
    let scope = gc::RuntimeHandleScope::new();
    let active = scope.root_nanbox_f64(callback.get());
    let string = crate::string::js_string_from_bytes(text.as_ptr(), text.len() as u32);
    let string = value::js_nanbox_string(string as i64);
    let callee =
        value::js_nanbox_get_pointer(active.get_nanbox_f64()) as *const closure::ClosureHeader;
    let receiver = closure::plain_call_receiver();
    match before {
        Some(before) => closure::js_closure_call2(callee, receiver, before, string),
        None => closure::js_closure_call1(callee, receiver, string),
    }
}

/// `allowedDomains` first, then `onShouldNavigate`, as the native delegates do.
fn may_load(node: i64, url: &str) -> bool {
    if host(node, op::IS_ALLOWED, url.as_bytes()) == 0 {
        return false;
    }
    let Some(callback) = view(node, |v| v.on_should_navigate.clone()).flatten() else {
        return true;
    };
    let verdict = call(&callback, None, url);
    value::JSValue::from_bits(verdict.to_bits()).is_undefined() || value::js_is_truthy(verdict) != 0
}

/// What the host reports for a view, as `"<kind> <text>"`.
pub(super) fn on_event(node: i64, event: &str) -> bool {
    if view(node, |_| ()).is_none() {
        return false;
    }
    let Some((kind, text)) = event.split_once(' ') else {
        return true;
    };
    match kind {
        // A load the program asked for.
        ">" => {
            if may_load(node, text) {
                host(node, op::LOAD, text.as_bytes());
            }
        }
        // A navigation the page started, which the host is holding.
        "?" => {
            if may_load(node, text) {
                host(node, op::ALLOW, &[]);
            }
        }
        "=" => {
            if let Some(callback) = view(node, |v| v.evaluations.pop_front())
                .flatten()
                .flatten()
            {
                call(&callback, None, text);
            }
        }
        "+" => {
            if let Some(callback) = view(node, |v| v.on_loaded.clone()).flatten() {
                call(&callback, None, text);
            }
        }
        "!" => {
            if let Some(callback) = view(node, |v| v.on_error.clone()).flatten() {
                call(&callback, Some(-1.0), text);
            }
        }
        _ => {}
    }
    true
}

/// `ephemeral` has no effect: a frame shares the page's storage.
#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C-unwind" fn perry_ui_webview_create(
    url: i64,
    width: f64,
    height: f64,
    _ephemeral: f64,
) -> i64 {
    let url = super::copy(url);
    let node = element("iframe", &[("border", "0"), ("flex", "0 0 auto")]);
    // No popups or top navigation: either would leave the guarded frame.
    Dom::set_attribute(
        node,
        "sandbox",
        b"allow-scripts allow-same-origin allow-forms",
    );
    for (name, points, default) in [("width", width, 600.0), ("height", height, 400.0)] {
        let points = if points > 0.0 { points } else { default };
        Dom::set_style(node, name, &format!("{points}px"));
    }
    VIEWS.with(|views| views.borrow_mut().insert(node, View::default()));
    let listener = web_state::listener(Control::Widget { widget: node });
    unsafe { perry_dom_webview_create(node as i32, listener) }
    host(node, op::OPEN, &url);
    node
}

/// The browser owns the User-Agent.
#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_webview_set_user_agent(_node: i64, _user_agent: i64) {}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_webview_set_ephemeral(_node: i64, _ephemeral: i64) {}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C-unwind" fn perry_ui_webview_set_allowed_domains(node: i64, domains: i64) {
    let length = crate::array::js_array_length(domains as *const crate::array::ArrayHeader);
    let mut lines = Vec::new();
    for index in 0..length {
        let domain = crate::array::js_array_get_element_f64(domains, i64::from(index));
        lines.push(crate::ui_text_registry::decode_jsvalue_string(domain));
    }
    if !lines.is_empty() {
        host(node, op::DOMAINS, lines.join("\n").as_bytes());
    }
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C-unwind" fn perry_ui_webview_set_on_should_navigate(node: i64, callback: f64) {
    if let Some(slot) = web_state::slot(callback) {
        view(node, |v| v.on_should_navigate = Some(slot));
        host(node, op::GUARD, &[]);
    }
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_webview_set_on_loaded(node: i64, callback: f64) {
    let slot = web_state::slot(callback);
    view(node, |v| v.on_loaded = slot);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_webview_set_on_error(node: i64, callback: f64) {
    let slot = web_state::slot(callback);
    view(node, |v| v.on_error = slot);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C-unwind" fn perry_ui_webview_load_url(node: i64, url: i64) {
    let url = super::copy(url);
    if !url.is_empty() {
        host(node, op::OPEN, &url);
    }
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C-unwind" fn perry_ui_webview_reload(node: i64) {
    host(node, op::RELOAD, &[]);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C-unwind" fn perry_ui_webview_go_back(node: i64) {
    host(node, op::BACK, &[]);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C-unwind" fn perry_ui_webview_go_forward(node: i64) {
    host(node, op::FORWARD, &[]);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C-unwind" fn perry_ui_webview_can_go_back(node: i64) -> i64 {
    i64::from(host(node, op::CAN_GO_BACK, &[]))
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C-unwind" fn perry_ui_webview_evaluate_js(node: i64, js: i64, callback: f64) {
    let js = super::copy(js);
    let slot = web_state::slot(callback);
    host(node, op::EVALUATE, &js);
    view(node, |v| v.evaluations.push_back(slot));
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C-unwind" fn perry_ui_webview_clear_cookies(node: i64) {
    host(node, op::CLEAR_COOKIES, &[]);
}

#[cfg(test)]
mod sink {
    pub(super) unsafe fn perry_dom_webview_create(_: i32, _: i32) {}
    pub(super) unsafe fn perry_dom_webview(_: i32, _: i32, _: *const u8, _: usize) -> i32 {
        0
    }
}
