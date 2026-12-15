//! JS callbacks that native code holds past the event that registered them.

use std::cell::RefCell;
use std::collections::HashMap;
#[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
use std::ffi::c_void;
use std::panic::AssertUnwindSafe;
use std::rc::Rc;

use perry_ffi::JsThis;

use crate::crash_log::catch_callback_panic;
use crate::ffi::js_nanbox_get_pointer;

unsafe extern "C" {
    fn js_closure_call0(closure: *const u8, this: JsThis) -> f64;
    fn js_closure_call1(closure: *const u8, this: JsThis, arg: f64) -> f64;
}

thread_local! {
    static HELD: RefCell<(u64, HashMap<u64, f64>)> = RefCell::default();
}

pub(crate) fn scan_gc_roots(visitor: &mut perry_ffi::GcRootVisitor<'_>) {
    HELD.with_borrow_mut(|(_, held)| {
        for callback in held.values_mut() {
            visitor.visit_nanbox_f64_slot(callback);
        }
    });
}

/// A callback that stays alive, and follows its closure when the GC moves it, until
/// its last clone drops. A queued block or a completion handler owns one instead of
/// the bits of the closure.
#[derive(Clone)]
pub(crate) struct HeldCallback(Rc<Slot>);

struct Slot(u64);

impl HeldCallback {
    pub(crate) fn new(callback: f64) -> Self {
        HELD.with_borrow_mut(|(last, held)| {
            *last += 1;
            held.insert(*last, callback);
            Self(Rc::new(Slot(*last)))
        })
    }

    /// Call it with one argument or none. `label` names the call in the crash log.
    pub(crate) fn call(&self, label: &str, arg: Option<f64>) {
        let callback = HELD.with_borrow(|(_, held)| held.get(&self.0 .0).copied());
        let callback = callback.unwrap_or_default();
        if callback == 0.0 {
            return;
        }
        catch_callback_panic(
            label,
            AssertUnwindSafe(|| unsafe {
                let closure = js_nanbox_get_pointer(callback) as *const u8;
                if closure.is_null() {
                    return;
                }
                match arg {
                    Some(arg) => js_closure_call1(closure, JsThis::UNDEFINED, arg),
                    None => js_closure_call0(closure, JsThis::UNDEFINED),
                };
            }),
        );
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let _ = HELD.try_with(|held| held.borrow_mut().1.remove(&self.0));
    }
}

/// Call `callback` in a later turn of the main queue. UIKit can crash when a callback
/// changes the view tree while it still processes the touch that fired it.
///
/// The event is already accepted: the call still runs when its widget goes away or gets
/// another callback before that turn.
#[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
pub(crate) fn call_later(label: &'static str, callback: HeldCallback, arg: Option<f64>) {
    unsafe extern "C" {
        static _dispatch_main_q: c_void;
        fn dispatch_async_f(
            queue: *const c_void,
            context: *mut c_void,
            work: unsafe extern "C" fn(*mut c_void),
        );
    }
    type Queued = (&'static str, HeldCallback, Option<f64>);

    unsafe extern "C" fn deliver(queued: *mut c_void) {
        let (label, callback, arg) = *unsafe { Box::from_raw(queued as *mut Queued) };
        callback.call(label, arg);
    }

    let queued: Box<Queued> = Box::new((label, callback, arg));
    unsafe {
        dispatch_async_f(
            &raw const _dispatch_main_q,
            Box::into_raw(queued) as *mut c_void,
            deliver,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_callback_is_held_until_its_value_drops() {
        let held = || HELD.with_borrow(|(_, held)| held.values().copied().collect::<Vec<_>>());
        let first = HeldCallback::new(1.0);
        let second = HeldCallback::new(2.0);
        drop(first.clone());
        assert_eq!(held().len(), 2);
        drop(first);
        assert_eq!(held(), [2.0]);
        drop(second);
        assert!(held().is_empty());
    }
}
