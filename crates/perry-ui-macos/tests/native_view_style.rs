//! The styling that AppKit and UIKit share, on real views.

#[cfg(target_os = "macos")]
fn main() {
    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2_app_kit::{NSApplication, NSTextField};
    use objc2_core_foundation::CGSize;
    use objc2_foundation::{MainThreadMarker, NSRange, NSString};
    use perry_runtime as _; // links the runtime symbols
    use perry_ui_macos::widgets::{self, attributed_text};

    if std::env::args().any(|arg| arg == "--list") {
        println!("native_view_style: test");
        return;
    }
    let mtm = MainThreadMarker::new().expect("native widget test runs on the main thread");
    let _app = NSApplication::sharedApplication(mtm);
    let string = |text: &str| perry_ffi::alloc_string(text).as_raw() as *const u8;

    let label = attributed_text::create();
    let field = widgets::get_widget(label).unwrap();
    let field = field.downcast_ref::<NSTextField>().unwrap();
    let attribute = |key: &str, at: usize| -> Option<Retained<AnyObject>> {
        let shown: Retained<AnyObject> = unsafe { msg_send![field, attributedStringValue] };
        unsafe {
            msg_send![
                &*shown,
                attribute: &*NSString::from_str(key),
                atIndex: at,
                effectiveRange: std::ptr::null_mut::<NSRange>()
            ]
        }
    };
    let font = |at: usize| -> (usize, f64) {
        let font = attribute("NSFont", at).expect("every run has a font");
        let manager = objc2::class!(NSFontManager);
        unsafe {
            let manager: Retained<AnyObject> = msg_send![manager, sharedFontManager];
            (
                msg_send![&*manager, traitsOfFont: &*font],
                msg_send![&*font, pointSize],
            )
        }
    };
    const ITALIC: usize = 1;
    const BOLD: usize = 2;

    attributed_text::append(label, string("ab"), 1, 1, 0, 18.0, 1.0, 0.0, 0.0, 1.0);
    attributed_text::append(label, string(""), 1, 0, 0, 0.0, 0.0, 0.0, 0.0, 0.0);
    attributed_text::append(label, string("cd"), 0, 0, 1, 0.0, 0.0, 0.0, 0.0, 0.0);
    assert_eq!(field.stringValue().to_string(), "abcd");
    let (traits, size) = font(0);
    assert_eq!((traits & (BOLD | ITALIC), size), (BOLD | ITALIC, 18.0));
    let (traits, size) = font(2);
    let system: f64 = unsafe { msg_send![objc2::class!(NSFont), systemFontSize] };
    assert_eq!((traits & (BOLD | ITALIC), size), (0, system));
    assert!(attribute("NSUnderline", 0).is_none() && attribute("NSUnderline", 2).is_some());
    let red = attribute("NSColor", 0).expect("the first run has a color");
    let red: f64 = unsafe { msg_send![&*red, redComponent] };
    assert_eq!(red, 1.0);
    attributed_text::clear(label);
    assert_eq!(field.stringValue().to_string(), "");
    attributed_text::append(label, string("e"), 0, 0, 0, 0.0, 0.0, 0.0, 0.0, 0.0);
    assert_eq!(field.stringValue().to_string(), "e");
    assert!(attribute("NSUnderline", 0).is_none());

    let widget = widgets::spacer::create();
    let view = widgets::get_widget(widget).unwrap();
    widgets::set_border_color(widget, 0.0, 1.0, 0.0, 1.0);
    widgets::set_border_width(widget, 3.0);
    widgets::set_corner_radius(widget, 5.0);
    let layer: Retained<AnyObject> = unsafe { msg_send![&*view, layer] };
    let clips = || -> bool { unsafe { msg_send![&*layer, masksToBounds] } };
    assert!(clips(), "the corners cut the content");
    widgets::set_shadow(widget, 0.0, 0.0, 0.0, 0.5, 4.0, 1.0, 2.0);
    assert!(!clips(), "a layer that clips also clips its shadow");
    unsafe {
        let width: f64 = msg_send![&*layer, borderWidth];
        let radius: f64 = msg_send![&*layer, cornerRadius];
        let opacity: f32 = msg_send![&*layer, shadowOpacity];
        let offset: CGSize = msg_send![&*layer, shadowOffset];
        assert_eq!((width, radius, opacity), (3.0, 5.0, 0.5));
        assert_eq!(offset, CGSize::new(1.0, 2.0));
    }
    println!("native_view_style: PASS");
}

#[cfg(not(target_os = "macos"))]
fn main() {}
