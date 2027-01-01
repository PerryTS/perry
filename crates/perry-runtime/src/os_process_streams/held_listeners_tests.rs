//! An emit calls a copy of the listener list. The copy lies on the Rust heap,
//! so its values live through a held list, not through the stack: the first
//! listener empties the registry and collects, and the later ones must still
//! be there to be called.
//!
//! Red control: `PERRY_HELD_WORD_SABOTAGE=skip` (held words are not read).

use super::{StdinListener, StdinListeners, emit_stdin_listeners};

static LISTENERS: StdinListeners = std::sync::Mutex::new(Vec::new());

extern "C" fn listener(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    0.0
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_listener_that_empties_the_list_and_collects_leaves_the_later_ones_alive() {
    let born = || crate::closure::js_closure_alloc(crate::fn_info!(listener, 0), 0) as i64;
    // Only a root that is not a local keeps an object.
    crate::pheap::scan::test_blind_scan();
    let dead = born() as usize;
    *LISTENERS.lock().unwrap() = (0..3)
        .map(|n| StdinListener {
            cb: born(),
            once: n == 1,
        })
        .collect();
    let expected: Vec<i64> = LISTENERS.lock().unwrap().iter().map(|l| l.cb).collect();
    let mut called = Vec::new();
    emit_stdin_listeners(&LISTENERS, |closure, _this| {
        called.push(closure as i64);
        if called.len() == 1 {
            LISTENERS.lock().unwrap().clear();
            crate::gc::js_gc_collect();
        }
        let live = |at: usize| crate::gc::cell_generation(at).is_some();
        assert!(!live(dead), "the collection frees what nothing names");
        assert!(
            expected.iter().all(|&cb| live(cb as usize)),
            "a listener of the running emit was freed"
        );
    });
    assert_eq!(called, expected);
}
