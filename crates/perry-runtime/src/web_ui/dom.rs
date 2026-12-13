//! The web host: DOM elements behind write-only `env` imports.
use super::{Event, Host, Kind};
use std::sync::atomic::{AtomicI32, Ordering};

#[cfg(test)]
use super::tests::sink::{perry_dom_create, perry_dom_listen, perry_dom_set_text};

// Each `(ptr, len)` is a UTF-8 slice.
#[cfg(not(test))]
#[link(wasm_import_module = "env")]
unsafe extern "C" {
    fn perry_dom_create(node: i32, tag: *const u8, tag_len: usize);
    fn perry_dom_set_text(node: i32, text: *const u8, text_len: usize);
    fn perry_dom_listen(node: i32, kind: i32, listener: i32);
}

// The host keeps these nodes in the `ui_dom.js` handle table, which counts from 1,
// so IDs from here up stay disjoint while the page holds fewer widgets than this.
pub(super) const FIRST_NODE: i32 = 1 << 30;
static NEXT_NODE: AtomicI32 = AtomicI32::new(FIRST_NODE);

pub(super) struct Dom;

impl Host for Dom {
    fn create(kind: Kind) -> i64 {
        let tag = match kind {
            Kind::Button => "button",
        };
        let node = NEXT_NODE.fetch_add(1, Ordering::Relaxed);
        unsafe { perry_dom_create(node, tag.as_ptr(), tag.len()) };
        i64::from(node)
    }

    fn set_text(node: i64, text: &[u8]) {
        unsafe { perry_dom_set_text(node as i32, text.as_ptr(), text.len()) }
    }

    fn add_listener(node: i64, event: Event, listener: i32) {
        // The kind tells the host which payload to read: a click has none.
        let kind = match event {
            Event::Click => 0,
        };
        unsafe { perry_dom_listen(node as i32, kind, listener) }
    }
}
