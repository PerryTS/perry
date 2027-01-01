//! Tests split out of `diagnostics.rs` for the 2,000-line file gate.

use super::*;

#[cfg(test)]
mod tests {
    use super::*;

    fn inactive_state() -> DiagChannelState {
        DiagChannelState {
            name: 0.0,
            obj: std::ptr::null_mut(),
            subscribers: Vec::new(),
            stores: Vec::new(),
        }
    }

    // #1309: crossing the soft cap evicts a batch of the oldest inactive
    // channels so the live-channel map stays bounded.
    #[test]
    fn diag_channels_capped_by_evicting_inactive() {
        DIAG_CHANNELS.with(|m| m.borrow_mut().clear());
        DIAG_CHANNEL_BY_KEY.with(|m| m.borrow_mut().clear());
        for _ in 0..DIAG_CHANNEL_SOFT_CAP + 100 {
            let id = next_diag_id();
            DIAG_CHANNELS.with(|m| {
                m.borrow_mut().insert(id, inactive_state());
            });
        }
        evict_inactive_diag_channels_if_needed();
        let len = DIAG_CHANNELS.with(|m| m.borrow().len());
        assert!(len <= DIAG_CHANNEL_SOFT_CAP, "expected <= cap, got {len}");
        assert!(
            len >= DIAG_CHANNEL_SOFT_CAP - DIAG_CHANNEL_EVICT_BATCH,
            "should evict at most one batch, got {len}"
        );
        DIAG_CHANNELS.with(|m| m.borrow_mut().clear());
    }

    // #1309: a subscribed (active) channel is never evicted, even when the
    // map is over the cap.
    #[test]
    fn active_diag_channel_survives_eviction() {
        DIAG_CHANNELS.with(|m| m.borrow_mut().clear());
        DIAG_CHANNEL_BY_KEY.with(|m| m.borrow_mut().clear());
        let active_id = next_diag_id();
        DIAG_CHANNELS.with(|m| {
            let mut s = inactive_state();
            s.subscribers.push(1.0);
            m.borrow_mut().insert(active_id, s);
        });
        for _ in 0..DIAG_CHANNEL_SOFT_CAP + 100 {
            let id = next_diag_id();
            DIAG_CHANNELS.with(|m| {
                m.borrow_mut().insert(id, inactive_state());
            });
        }
        evict_inactive_diag_channels_if_needed();
        assert!(
            DIAG_CHANNELS.with(|m| m.borrow().contains_key(&active_id)),
            "subscribed channel must not be evicted"
        );
        DIAG_CHANNELS.with(|m| m.borrow_mut().clear());
    }
}

#[cfg(test)]
mod error_prop_order_tests {
    use super::*;

    /// Allocate a REAL error. These tests used synthetic addresses
    /// (`0x4000_1000`) back when the properties lived in a side table keyed by
    /// an arbitrary `usize` — any integer was a valid key. The bag now hangs
    /// off the error's own `ObjectMeta`, so a fake address is dereferenced as a
    /// GC cell and segfaults. Storage on the object means tests need objects.
    unsafe fn fresh_error() -> usize {
        let msg = js_string_from_bytes(b"order".as_ptr(), 5);
        crate::error::js_error_new_with_message(msg) as usize
    }

    fn keys_of(err: usize) -> Vec<String> {
        error_user_props(err).into_iter().map(|(k, _)| k).collect()
    }

    /// Own string keys enumerate in INSERTION order, not hash or alphabetical
    /// order. Observable through `Object.keys`, `for…in`, `{...err}` and
    /// `JSON.stringify`, so a caught fs error must serialize as node's
    /// `{"errno":…,"code":…,"syscall":…,"path":…}`.
    #[test]
    fn user_props_enumerate_in_insertion_order() {
        let _lock = crate::gc::global_side_table_test_lock();
        unsafe {
            let err = fresh_error();
            for k in ["errno", "code", "syscall", "path"] {
                set_error_user_prop(err, k, 1.0);
            }
            assert_eq!(
                keys_of(err),
                vec![
                    "errno".to_string(),
                    "code".to_string(),
                    "syscall".to_string(),
                    "path".to_string()
                ],
                "fs error fields must enumerate in node's insertion order"
            );
        }
    }

    /// A c-ares error stages an `errno` key Node leaves `undefined`; it leads
    /// the staged fields like a numeric one.
    #[test]
    fn staged_undefined_errno_is_an_own_key() {
        let _lock = crate::gc::global_side_table_test_lock();
        let msg = js_string_from_bytes(b"queryA ENOTFOUND x.invalid".as_ptr(), 26);
        register_error_errno_undefined(msg);
        register_error_code_pub(msg, "ENOTFOUND");
        register_error_syscall(msg, "queryA");
        register_error_hostname(msg, "x.invalid".to_string());
        let err = crate::error::js_error_new_with_message(msg) as usize;
        assert_eq!(keys_of(err), ["errno", "code", "syscall", "hostname"]);
        let errno = error_user_prop(err, "errno").expect("errno is an own key");
        assert!(crate::value::JSValue::from_bits(errno.to_bits()).is_undefined());
    }

    /// Reassigning an existing key keeps its ORIGINAL position — in node,
    /// `o.a=1; o.b=2; o.a=3` still enumerates `a,b`.
    #[test]
    fn reassignment_keeps_original_position() {
        let _lock = crate::gc::global_side_table_test_lock();
        unsafe {
            let err = fresh_error();
            set_error_user_prop(err, "a", 1.0);
            set_error_user_prop(err, "b", 2.0);
            set_error_user_prop(err, "a", 3.0);
            assert_eq!(keys_of(err), vec!["a".to_string(), "b".to_string()]);
            assert_eq!(
                error_user_prop(err, "a"),
                Some(3.0),
                "reassignment must still update the value"
            );
        }
    }

    /// #6759 phase 1: two errors must not share properties, even if one is
    /// allocated at an address the other previously occupied. Storage on the object
    /// guarantees that by construction.
    #[test]
    fn properties_belong_to_the_error_not_its_address() {
        let _lock = crate::gc::global_side_table_test_lock();
        unsafe {
            let a = fresh_error();
            let b = fresh_error();
            set_error_user_prop(a, "code", 1.0);
            assert_eq!(error_user_prop(a, "code"), Some(1.0));
            assert!(
                error_user_prop(b, "code").is_none(),
                "a distinct error must not see another's properties"
            );
        }
    }
}

/// A publish calls a copy of the subscriber list: raw words on the Rust heap.
/// The first subscriber drops the channel and collects; the later ones must
/// still be there to be called.
///
/// Red control: `PERRY_HELD_WORD_SABOTAGE=skip` (held words are not read).
#[cfg(all(test, not(target_arch = "wasm32")))]
mod held_subscribers_tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    thread_local! {
        static SUBSCRIBERS: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
        static CALLS: Cell<usize> = const { Cell::new(0) };
    }

    /// The first four values of `PinnedValues` are stack words, which this
    /// test does not read; the rest are a held list.
    const ON_THE_STACK: usize = 4;

    extern "C" fn subscriber(
        _closure: *const crate::closure::ClosureHeader,
        _this: crate::closure::JsThis,
        _data: f64,
        _name: f64,
    ) -> f64 {
        CALLS.set(CALLS.get() + 1);
        if CALLS.get() == 1 {
            DIAG_CHANNELS.with(|m| m.borrow_mut().clear());
            crate::gc::js_gc_collect();
            let live = |at: usize| crate::gc::cell_generation(at).is_some();
            SUBSCRIBERS.with(|at| {
                let at = at.borrow();
                assert!(!live(at[0]), "nothing names the control");
                assert!(
                    at[1 + ON_THE_STACK..].iter().all(|&at| live(at)),
                    "a subscriber of the running publish was freed"
                );
            });
        }
        undefined()
    }

    #[test]
    fn a_subscriber_that_drops_the_channel_and_collects_leaves_the_later_ones_alive() {
        let born = || js_closure_alloc(crate::fn_info!(subscriber, 2), 0) as usize;
        let at: Vec<usize> = (0..8).map(|_| born()).collect();
        SUBSCRIBERS.set(at.clone());
        let id = next_diag_id();
        DIAG_CHANNELS.with(|m| {
            m.borrow_mut().insert(
                id,
                DiagChannelState {
                    name: undefined(),
                    obj: std::ptr::null_mut(),
                    subscribers: at[1..]
                        .iter()
                        .map(|&at| crate::value::js_nanbox_pointer(at as i64))
                        .collect(),
                    stores: Vec::new(),
                },
            );
        });
        // The first four are called too: the test keeps them.
        let _called: crate::gc::HeldValues = at[1..=ON_THE_STACK]
            .iter()
            .map(|&at| crate::value::js_nanbox_pointer(at as i64))
            .collect();
        crate::pheap::scan::test_blind_scan();
        publish_channel_local(id, undefined());
        assert_eq!(CALLS.get(), 7);
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn the_arguments_of_a_traced_call_are_held() {
    crate::pheap::scan::test_blind_scan();
    let argument = crate::object::js_object_alloc(0, 0) as usize;
    let scope = crate::gc::RuntimeHandleScope::new();
    let traced = {
        let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
        let value = crate::value::js_nanbox_pointer(argument as i64);
        let all = unsafe { build_arg_array(&[undefined, undefined, undefined, value]) };
        TracedCall::from_rest(&scope, all)
    };
    crate::gc::js_gc_collect();
    assert!(crate::pheap::cell_of(argument).is_some());
    drop(traced);
}
