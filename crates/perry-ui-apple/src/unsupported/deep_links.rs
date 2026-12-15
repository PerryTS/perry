//! Deep links (issue #583): nothing routes a URL to the running app here, so the
//! handler never fires and the launch URL is empty.

use crate::ffi::runtime_string;

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_app_on_open_url(_callback: f64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_app_get_launch_url() -> i64 {
    runtime_string("")
}
