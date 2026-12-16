//! Files a program ships in its bundle.

use objc2::rc::Retained;
use objc2::{class, msg_send};
use objc2_foundation::NSString;
use std::path::Path;

/// Where a relative `path` is: in the bundle's resources, or else where
/// [`perry_ui::assets::resolve`] finds it.
pub fn resolve(path: &str) -> String {
    let resources: Option<Retained<NSString>> = unsafe {
        let bundle: Retained<objc2::runtime::AnyObject> = msg_send![class!(NSBundle), mainBundle];
        msg_send![&*bundle, resourcePath]
    };
    let resources = resources.map(|dir| dir.to_string());
    perry_ui::assets::resolve_in(resources.as_deref().map(Path::new), path)
        .to_string_lossy()
        .into_owned()
}
