//! Network reachability.

use super::{reply, string};
use perry_ffi::JsValue;

/// A system that cannot tell reports a connection of unknown kind.
pub fn assume_connected(callback: f64) {
    reply(callback, || [JsValue::TRUE, string("unknown")]);
}

/// The status is always `(true, "unknown")` and a change is never reported.
#[macro_export]
macro_rules! export_unsupported_network {
    () => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_network_get_status(callback: f64) {
            $crate::unsupported::assume_connected(callback);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_network_on_change(_callback: f64) -> f64 {
            0.0
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_network_stop_on_change(_id: f64) {}
    };
}
