//! The handlers the program registers for background tasks. They belong to the main thread, so
//! a system that starts a task on another one must come back before it runs its handler.

use std::cell::RefCell;
use std::collections::HashMap;

use perry_ui::callback::Callback;

unsafe extern "C" {
    fn js_run_stdlib_pump();
    fn js_promise_run_microtasks() -> i32;
}

thread_local! {
    static HANDLERS: RefCell<HashMap<String, Callback>> = RefCell::default();
}

pub fn register(identifier: String, handler: f64) {
    let handler = Callback::new(handler);
    HANDLERS.with_borrow_mut(|handlers| handlers.insert(identifier, handler));
}

pub fn remove(identifier: &str) {
    HANDLERS.with_borrow_mut(|handlers| handlers.remove(identifier));
}

pub fn identifiers() -> Vec<String> {
    HANDLERS.with_borrow(|handlers| handlers.keys().cloned().collect())
}

/// Run the handler of `identifier` and say whether it has one. Work the handler awaits beyond
/// the microtasks that are ready can still be pending when this returns.
pub fn run(identifier: &str) -> bool {
    let Some(handler) = HANDLERS.with_borrow(|handlers| handlers.get(identifier).cloned()) else {
        return false;
    };
    unsafe {
        js_run_stdlib_pump();
        js_promise_run_microtasks();
    }
    handler.run();
    unsafe { js_promise_run_microtasks() };
    true
}
