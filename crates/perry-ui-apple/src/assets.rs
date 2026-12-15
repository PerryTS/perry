//! Files a program ships next to its executable.

use objc2::rc::Retained;
use objc2::{class, msg_send};
use objc2_foundation::NSString;
use std::path::Path;

/// Where a relative `path` is: in the bundle's resources, beside the executable, or else
/// relative to the working directory.
pub fn resolve(path: &str) -> String {
    if Path::new(path).is_absolute() {
        return path.to_string();
    }
    let resources: Option<Retained<NSString>> = unsafe {
        let bundle: Retained<objc2::runtime::AnyObject> = msg_send![class!(NSBundle), mainBundle];
        msg_send![&*bundle, resourcePath]
    };
    let beside_executable = || Some(std::env::current_exe().ok()?.parent()?.join(path));
    resources
        .map(|dir| Path::new(&dir.to_string()).join(path))
        .filter(|file| file.exists())
        .or_else(|| beside_executable().filter(|file| file.exists()))
        .map_or_else(
            || path.to_string(),
            |file| file.to_string_lossy().into_owned(),
        )
}
