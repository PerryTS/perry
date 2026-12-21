//! The version of the system, for bug reports.

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_foundation::NSString;

/// With the build, such as `Version 14.5 (Build 23F79)`.
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_get_os_version() -> i64 {
    let version: Retained<NSString> = unsafe {
        let process: Retained<AnyObject> = msg_send![class!(NSProcessInfo), processInfo];
        msg_send![&*process, operatingSystemVersionString]
    };
    perry_ui::js::raw_string(&version.to_string())
}
