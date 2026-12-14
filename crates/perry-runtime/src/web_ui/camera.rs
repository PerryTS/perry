//! `perry/ui` camera preview over `getUserMedia`; the browser asks permission.
use super::dom::{element, Dom};
use super::Host;
use crate::web_state::{self, Callback, Control};
use crate::{closure, gc, value};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

#[cfg(test)]
use self::sink::*;

#[cfg(not(test))]
#[link(wasm_import_module = "env")]
unsafe extern "C" {
    /// 0 stops, 1 starts, 2 pauses and 3 resumes the video node's stream.
    fn perry_dom_camera(node: i32, action: i32);
    /// The 0xRRGGBB pixel at normalized view coordinates, or -1 without a frame.
    fn perry_dom_camera_sample(node: i32, x: f64, y: f64) -> f64;
    /// Reports a click on the node as `"<x> <y>"`, normalized to its box.
    fn perry_dom_on_tap(node: i32, listener: i32);
}

#[derive(Default)]
struct Cameras {
    /// Tap handlers by camera; an unset one is `None`.
    taps: BTreeMap<i64, Option<Callback>>,
    /// Cameras the host already reports taps for.
    listening: BTreeSet<i64>,
    /// Started and not stopped, in order. `cameraSampleColor` reads the last,
    /// so stopping a second camera returns it to the first.
    live: Vec<i64>,
}

crate::perry_thread_local! {
    static CAMERAS: RefCell<Cameras> = RefCell::default();
}

fn cameras<T>(f: impl FnOnce(&mut Cameras) -> T) -> T {
    CAMERAS.with(|c| f(&mut c.borrow_mut()))
}

fn action(node: i64, action: i32) {
    if cameras(|c| c.taps.contains_key(&node)) {
        unsafe { perry_dom_camera(node as i32, action) }
    }
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_camera_create() -> i64 {
    let node = element("video", &[]);
    for attribute in ["autoplay", "muted", "playsinline"] {
        Dom::set_attribute(node, attribute, b"");
    }
    Dom::set_property(node, "muted", 1.0);
    for (name, value) in [
        ("object-fit", "cover"),
        ("width", "100%"),
        ("flex", "1 1 0%"),
        ("min-height", "0"),
    ] {
        Dom::set_style(node, name, value);
    }
    cameras(|c| c.taps.insert(node, None));
    node
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_camera_start(node: i64) {
    cameras(|c| {
        if c.taps.contains_key(&node) {
            c.live.retain(|&live| live != node);
            c.live.push(node);
        }
    });
    action(node, 1);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_camera_stop(node: i64) {
    cameras(|c| c.live.retain(|&live| live != node));
    action(node, 0);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_camera_freeze(node: i64) {
    action(node, 2);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_camera_unfreeze(node: i64) {
    action(node, 3);
}

/// Packed `r*65536 + g*256 + b`, or -1 while there is no frame.
#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_camera_sample_color(x: f64, y: f64) -> f64 {
    match cameras(|c| c.live.last().copied()) {
        None => -1.0,
        Some(node) => unsafe { perry_dom_camera_sample(node as i32, x, y) },
    }
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_camera_set_on_tap(node: i64, callback: f64) {
    let slot = web_state::slot(callback);
    let listen = cameras(|c| {
        let tap = c.taps.get_mut(&node)?;
        *tap = slot;
        Some(tap.is_some() && c.listening.insert(node))
    });
    if listen == Some(true) {
        let listener = web_state::listener(Control::Widget { widget: node });
        unsafe { perry_dom_on_tap(node as i32, listener) }
    }
}

pub(super) fn on_tap(node: i64, event: &str) {
    let Some((Ok(x), Ok(y))) = event
        .split_once(' ')
        .map(|(x, y)| (x.parse::<f64>(), y.parse::<f64>()))
    else {
        return;
    };
    let Some(callback) = cameras(|c| c.taps.get(&node).cloned().flatten()) else {
        return;
    };
    let scope = gc::RuntimeHandleScope::new();
    let active = scope.root_nanbox_f64(callback.get());
    let ptr =
        value::js_nanbox_get_pointer(active.get_nanbox_f64()) as *const closure::ClosureHeader;
    closure::js_closure_call2(ptr, closure::plain_call_receiver(), x, y);
}

#[cfg(test)]
mod sink {
    pub(super) unsafe fn perry_dom_camera(_: i32, _: i32) {}
    pub(super) unsafe fn perry_dom_camera_sample(_: i32, _: f64, _: f64) -> f64 {
        -1.0
    }
    pub(super) unsafe fn perry_dom_on_tap(_: i32, _: i32) {}
}
