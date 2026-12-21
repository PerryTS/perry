//! `NSFont` and `UIFont`.

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{class, msg_send};

pub(super) fn font_class() -> &'static AnyClass {
    #[cfg(target_os = "macos")]
    return class!(NSFont);
    #[cfg(not(target_os = "macos"))]
    return class!(UIFont);
}

/// `base` with the bold and italic traits, where its family has them.
#[cfg(target_os = "macos")]
pub(super) unsafe fn styled(
    mut base: Retained<AnyObject>,
    _size: f64,
    bold: bool,
    italic: bool,
) -> Retained<AnyObject> {
    const ITALIC: usize = 1;
    const BOLD: usize = 2;
    let manager: Retained<AnyObject> = msg_send![class!(NSFontManager), sharedFontManager];
    for (wanted, mask) in [(bold, BOLD), (italic, ITALIC)] {
        if wanted {
            base = msg_send![&*manager, convertFont: &*base, toHaveTrait: mask];
        }
    }
    base
}

/// `base` with the bold and italic traits, where its family has them.
#[cfg(not(target_os = "macos"))]
pub(super) unsafe fn styled(
    base: Retained<AnyObject>,
    size: f64,
    bold: bool,
    italic: bool,
) -> Retained<AnyObject> {
    const ITALIC: u32 = 1;
    const BOLD: u32 = 2;
    let wanted = if bold { BOLD } else { 0 } | if italic { ITALIC } else { 0 };
    let descriptor: Retained<AnyObject> = msg_send![&*base, fontDescriptor];
    let current: u32 = msg_send![&*descriptor, symbolicTraits];
    let styled: Option<Retained<AnyObject>> =
        msg_send![&*descriptor, fontDescriptorWithSymbolicTraits: current | wanted];
    styled
        .and_then(|styled| msg_send![class!(UIFont), fontWithDescriptor: &*styled, size: size])
        .unwrap_or(base)
}
