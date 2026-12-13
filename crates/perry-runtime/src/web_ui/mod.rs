//! Widget semantics over a small host interface. `dom` is the web host.
use crate::{gc, web_state, StringHeader};

mod dom;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy)]
enum Kind {
    Button,
}

#[derive(Clone, Copy)]
enum Event {
    Click,
}

/// What a widget asks of its platform. No call reenters the guest, and text is
/// UTF-8 that the host copies before returning.
trait Host {
    /// A new detached node. A node handle is never zero.
    fn create(kind: Kind) -> i64;
    fn set_text(node: i64, text: &[u8]);
    /// Listener 0 is a rejected callback, which the host reports as a failure.
    fn add_listener(node: i64, event: Event, listener: i32);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_button_create(label: i64, callback: f64) -> i64 {
    button::<dom::Dom>(label, callback)
}

fn button<H: Host>(label: i64, callback: f64) -> i64 {
    let scope = gc::RuntimeHandleScope::new();
    let text = scope.root_string_ptr(label as *const StringHeader);
    let listener = web_state::retain(callback, web_state::Control::Button);
    if listener == 0 {
        // Not a stray call: the host throws on listener 0, before it looks up node 0.
        H::add_listener(0, Event::Click, 0);
        return 0;
    }
    let node = H::create(Kind::Button);
    if label != 0 {
        // SAFETY: the host copies the bytes and cannot reenter the guest.
        unsafe { text.with_string_bytes(|bytes| H::set_text(node, bytes)) };
    }
    H::add_listener(node, Event::Click, listener);
    node
}
