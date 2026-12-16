//! How Apple backends call the callbacks of the program: a panic inside one ends in the crash
//! log, because it cannot unwind through the frames of the system.

pub mod action;

#[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
use std::ffi::c_void;
use std::panic::AssertUnwindSafe;

use perry_ui::callback::Callback;

use crate::crash_log::catch_callback_panic;

/// A [`Callback`] whose calls are named in the crash log.
#[derive(Clone)]
pub struct HeldCallback(Callback);

impl HeldCallback {
    pub fn new(callback: f64) -> Self {
        Self(Callback::new(callback))
    }

    /// Call it with one argument or none. `label` names the call in the crash log.
    pub fn call(&self, label: &str, arg: Option<f64>) {
        catch_callback_panic(
            label,
            AssertUnwindSafe(|| match arg {
                Some(arg) => self.0.call(|| arg),
                None => self.0.run(),
            }),
        );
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
