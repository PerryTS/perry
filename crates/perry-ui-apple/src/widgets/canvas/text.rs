//! Text at its alphabetic baseline.

use crate::widgets::font::{font_class, styled};
use crate::widgets::graphics::{self, Color};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::NSString;
use perry_ui::canvas::centered_start;
use perry_ui::canvas::font::CanvasFont;

/// Draws `text` into the current graphics context. Its baseline starts at `origin`, or has its
/// middle there when it is centered.
pub(super) unsafe fn draw(
    text: &str,
    font: &CanvasFont,
    fill: Color,
    mut origin: CGPoint,
    centered: bool,
) {
    let attributes: Retained<AnyObject> = msg_send![class!(NSMutableDictionary), new];
    for (key, value) in [
        ("NSFont", native_font(font)),
        ("NSColor", graphics::color(fill)),
    ] {
        let _: () = msg_send![&*attributes, setObject: &*value, forKey: &*NSString::from_str(key)];
    }
    let text = NSString::from_str(text);
    if centered {
        let size: CGSize = msg_send![&*text, sizeWithAttributes: &*attributes];
        origin.x = centered_start(origin.x, size.width);
    }
    // Without NSStringDrawingUsesLineFragmentOrigin the rect's origin is the baseline.
    let _: () = msg_send![
        &*text,
        drawWithRect: CGRect::new(origin, CGSize::new(0.0, 0.0)),
        options: 0isize,
        attributes: &*attributes,
        context: std::ptr::null_mut::<AnyObject>()
    ];
}

/// The first available family, generics mapped to system faces, with the bold
/// and italic traits applied where the family has them.
unsafe fn native_font(font: &CanvasFont) -> Retained<AnyObject> {
    let class = font_class();
    let size = font.size;
    let system = || -> Retained<AnyObject> { msg_send![class, systemFontOfSize: size] };
    let base = font
        .families
        .iter()
        .find_map(|family| {
            let name = match family.to_ascii_lowercase().as_str() {
                "sans-serif" | "system-ui" => return Some(system()),
                "serif" => "Times New Roman",
                "monospace" => "Menlo",
                _ => family,
            };
            let name = NSString::from_str(name);
            family_font(&name, size).or_else(|| msg_send![class, fontWithName: &*name, size: size])
        })
        .unwrap_or_else(system);
    if font.bold || font.italic {
        styled(base, size, font.bold, font.italic)
    } else {
        base
    }
}

/// The regular face of a family.
#[cfg(target_os = "macos")]
unsafe fn family_font(name: &NSString, size: f64) -> Option<Retained<AnyObject>> {
    const REGULAR: isize = 5;
    let manager: Retained<AnyObject> = msg_send![class!(NSFontManager), sharedFontManager];
    msg_send![&*manager, fontWithFamily: name, traits: 0usize, weight: REGULAR, size: size]
}

/// The family's face of its own name, or else its first one.
#[cfg(not(target_os = "macos"))]
unsafe fn family_font(name: &NSString, size: f64) -> Option<Retained<AnyObject>> {
    let class = font_class();
    let named: Option<Retained<AnyObject>> = msg_send![class, fontWithName: name, size: size];
    named.or_else(|| {
        let faces: Retained<AnyObject> = msg_send![class, fontNamesForFamilyName: name];
        let face: Option<Retained<AnyObject>> = msg_send![&*faces, firstObject];
        face.and_then(|face| msg_send![class, fontWithName: &*face, size: size])
    })
}
