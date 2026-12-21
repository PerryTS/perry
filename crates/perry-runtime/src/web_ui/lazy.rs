//! `LazyVStack`: a row is created the first time it can be seen, and kept.
//!
//! Native lists release a row that scrolls out. A page never frees a widget's node or callbacks,
//! so building the row again on each return would grow without bound.
use super::dom::{element, Dom};
use super::{owners, Host, Kind};
use crate::ui_text_registry::{js_ui_owner_pop, js_ui_owner_push};
use crate::web_state::{self, Callback, Control};
use crate::{closure, gc, value};
use perry_ui_model::scroll_end::ScrollEnd;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

#[cfg(test)]
use self::sink::*;

#[cfg(not(test))]
#[link(wasm_import_module = "env")]
unsafe extern "C" {
    /// Reports the part of the node that can be seen, as `"<from> <to>"` in pixels below its top,
    /// when that changes. Asked again, it only reports again.
    fn perry_dom_on_visible(node: i32, listener: i32);
}

const DEFAULT_ROW_HEIGHT: f64 = 44.0;
/// Rows created beyond each edge, ready before a scroll reaches them.
const OVERSCAN: f64 = 10.0;

struct List {
    count: u32,
    row_height: f64,
    render: Option<Callback>,
    /// As tall as every row together; it holds the created ones, in index order.
    body: i64,
    listener: i32,
    /// The owner of the rows on the page.
    owner: u64,
    created: BTreeSet<u32>,
    visible: (f64, f64),
    scroll_end: Option<(ScrollEnd, Callback)>,
}

crate::perry_thread_local! {
    static LISTS: RefCell<BTreeMap<i64, List>> = RefCell::default();
}

/// No borrow is held across `f`, so it must not call into the guest.
fn list<T>(node: i64, f: impl FnOnce(&mut List) -> T) -> Option<T> {
    LISTS.with(|all| all.borrow_mut().get_mut(&node).map(f))
}

/// The rows to have on the page when `from..to` of the body can be seen.
fn rows_in((from, to): (f64, f64), row_height: f64, count: u32) -> Range<u32> {
    if to <= from {
        return 0..0;
    }
    // The casts saturate.
    let first = (from / row_height).floor() - OVERSCAN;
    let last = (to / row_height).ceil() + OVERSCAN;
    (first as u32).min(count)..(last as u32).min(count)
}

fn call(callback: &Callback, argument: Option<f64>) -> f64 {
    let scope = gc::RuntimeHandleScope::new();
    let active = scope.root_nanbox_f64(callback.get());
    let ptr =
        value::js_nanbox_get_pointer(active.get_nanbox_f64()) as *const closure::ClosureHeader;
    let receiver = closure::plain_call_receiver();
    match argument {
        Some(argument) => closure::js_closure_call1(ptr, receiver, argument),
        None => closure::js_closure_call0(ptr, receiver),
    }
}

/// Creates the rows that can be seen and are not on the page yet.
fn fill(node: i64) {
    let Some((rows, Some(render), owner)) = list(node, |l| {
        let rows = rows_in(l.visible, l.row_height, l.count);
        (rows, l.render.clone(), l.owner)
    }) else {
        return;
    };
    js_ui_owner_push(owner);
    for row in rows {
        let Some(Some((body, height, at))) = list(node, |l| {
            let at = l.created.range(..row).count();
            l.created.insert(row).then_some((l.body, l.row_height, at))
        }) else {
            continue;
        };
        let child = call(&render, Some(f64::from(row)));
        if !owners::is_current(node, owner) {
            // The render reloaded the list or ended it.
            owners::dispose(owner);
            break;
        }
        let line = element(
            "div",
            &[
                ("position", "absolute"),
                ("left", "0"),
                ("right", "0"),
                ("top", &format!("{}px", f64::from(row) * height)),
                ("height", &format!("{height}px")),
                ("overflow", "hidden"),
                // One cell, which the row's widget fills.
                ("display", "grid"),
                ("grid-template-columns", "minmax(0, 1fr)"),
            ],
        );
        let child = value::js_nanbox_get_pointer(child);
        if child != 0 {
            Dom::append(line, child);
        }
        Dom::insert(body, line, at as f64);
    }
    js_ui_owner_pop();
}

fn reload(node: i64) {
    if list(node, |_| ()).is_none() {
        return;
    }
    let owner = owners::begin_pass(node);
    let Some((body, height)) = list(node, |l| {
        l.owner = owner;
        l.created.clear();
        // shortcut: browsers cap an element near 33 million pixels, about 760,000 default rows;
        // scale the offsets when a list needs more.
        (l.body, l.row_height * f64::from(l.count))
    }) else {
        return;
    };
    Dom::clear(body);
    Dom::set_style(body, "height", &format!("{height}px"));
    fill(node);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_lazyvstack_create(count: f64, render: f64) -> i64 {
    let render = web_state::slot(render);
    let node = Dom::create(Kind::ScrollView);
    let body = element("div", &[("position", "relative")]);
    Dom::append(node, body);
    let listener = web_state::listener(Control::Widget { widget: node });
    let state = List {
        // The cast saturates, so a negative or NaN count renders nothing.
        count: count as u32,
        row_height: DEFAULT_ROW_HEIGHT,
        render,
        body,
        listener,
        owner: 0,
        created: BTreeSet::new(),
        visible: (0.0, 0.0),
        scroll_end: None,
    };
    LISTS.with(|all| all.borrow_mut().insert(node, state));
    reload(node);
    unsafe { perry_dom_on_visible(body as i32, listener) };
    node
}

/// False when `node` is not a list.
pub(super) fn on_event(node: i64, event: &str) -> bool {
    let Some(visible) = event
        .split_once(' ')
        .and_then(|(from, to)| Some((from.parse().ok()?, to.parse().ok()?)))
    else {
        return false;
    };
    if list(node, |l| l.visible = visible).is_none() {
        return false;
    }
    fill(node);
    let at_end = list(node, |l| {
        let below = l.row_height * f64::from(l.count) - l.visible.1;
        let (end, callback) = l.scroll_end.as_mut()?;
        (l.visible.0 < l.visible.1 && end.scrolled(below, l.row_height)).then(|| callback.clone())
    });
    if let Some(callback) = at_end.flatten() {
        call(&callback, None);
    }
    true
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_lazyvstack_update(node: i64, count: i64) {
    let count = count.clamp(0, u32::MAX.into()) as u32;
    list(node, |l| {
        if let Some((end, _)) = l.scroll_end.as_mut().filter(|_| count > l.count) {
            end.grew();
        }
        l.count = count;
    });
    reload(node);
}

/// A height of 0 or less restores the default.
#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_lazyvstack_set_row_height(node: i64, height: f64) {
    list(node, |l| {
        l.row_height = if height.is_finite() && height > 0.0 {
            height
        } else {
            DEFAULT_ROW_HEIGHT
        };
    });
    reload(node);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_lazyvstack_set_scroll_end_callback(
    node: i64,
    callback: f64,
    threshold_rows: i64,
) {
    let end = web_state::slot(callback).map(|callback| (ScrollEnd::new(threshold_rows), callback));
    if let Some((body, listener)) = list(node, |l| {
        l.scroll_end = end;
        (l.body, l.listener)
    }) {
        unsafe { perry_dom_on_visible(body as i32, listener) };
    }
}

#[cfg(test)]
mod sink {
    pub(super) unsafe fn perry_dom_on_visible(_: i32, _: i32) {}
}

#[cfg(test)]
mod tests {
    use super::rows_in;

    #[test]
    fn rows_cover_what_can_be_seen_and_stay_in_range() {
        assert_eq!(rows_in((0.0, 100.0), 10.0, 1000), 0..20);
        assert_eq!(rows_in((505.0, 600.0), 10.0, 1000), 40..70);
        assert_eq!(rows_in((-300.0, 5.0), 10.0, 1000), 0..11);
        // Scrolled past the end of a list that shrank.
        assert_eq!(rows_in((505.0, 600.0), 10.0, 3), 3..3);
        // Hidden, collapsed or scrolled off the window.
        assert_eq!(rows_in((0.0, 0.0), 10.0, 1000), 0..0);
        assert_eq!(rows_in((50.0, -20.0), 10.0, 1000), 0..0);
    }
}
