//! How Apple backends connect the events of the system with the callbacks of the program.

pub mod action;

use perry_ui::callback::Callback;

use crate::queue::{later_on_main, Carried};

/// Call `callback` in a later turn of the main queue. The system can crash when a callback
/// changes the view tree while it still lays it out or processes the touch that fired it.
///
/// The event is already accepted: the call still runs when its widget goes away or gets
/// another callback before that turn.
pub fn call_later(callback: Callback, arg: Option<f64>) {
    let callback = unsafe { Carried::new(callback) };
    later_on_main(move || match arg {
        Some(arg) => callback.open().call(|| arg),
        None => callback.open().run(),
    });
}
