//! How Apple backends call the callbacks of the program: a panic inside one ends in the crash
//! log, because it cannot unwind through the frames of the system.

pub mod action;

use std::panic::AssertUnwindSafe;

use perry_ui::callback::Callback;

use crate::crash_log::catch_callback_panic;
#[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
use crate::queue::{later_on_main, Carried};

/// A [`Callback`] whose calls are named in the crash log.
#[derive(Clone)]
pub struct HeldCallback(Callback);

impl From<Callback> for HeldCallback {
    fn from(callback: Callback) -> Self {
        Self(callback)
    }
}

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
    let callback = unsafe { Carried::new(callback) };
    later_on_main(move || callback.open().call(label, arg));
}
