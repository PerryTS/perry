//! The styling that AppKit and UIKit share, on real views.

#[cfg(target_os = "macos")]
fn main() {
    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2_app_kit::{NSApplication, NSTextField};
    use objc2_core_foundation::{CGPoint, CGSize};
    use objc2_foundation::{MainThreadMarker, NSArray, NSRange, NSString};
    use perry_runtime as _; // links the runtime symbols
    use perry_ui::style::{Gradient, Shadow, TextRun};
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

    attributed_text::append(
        label,
        string("ab"),
        TextRun {
            bold: true,
            italic: true,
            underline: false,
            font_size: 18.0,
            color: [1.0, 0.0, 0.0, 1.0],
        },
    );
    attributed_text::append(
        label,
        string(""),
        TextRun {
            bold: true,
            italic: false,
            underline: false,
            font_size: 0.0,
            color: [0.0, 0.0, 0.0, 0.0],
        },
    );
    attributed_text::append(
        label,
        string("cd"),
        TextRun {
            bold: false,
            italic: false,
            underline: true,
            font_size: 0.0,
            color: [0.0, 0.0, 0.0, 0.0],
        },
    );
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
    attributed_text::append(
        label,
        string("e"),
        TextRun {
            bold: false,
            italic: false,
            underline: false,
            font_size: 0.0,
            color: [0.0, 0.0, 0.0, 0.0],
        },
    );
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
    let shadow = Shadow {
        color: [0.0, 0.0, 0.0, 0.5],
        blur: 4.0,
        offset_x: 1.0,
        offset_y: 2.0,
    };
    widgets::set_shadow(widget, shadow);
    assert!(!clips(), "a layer that clips also clips its shadow");
    unsafe {
        let width: f64 = msg_send![&*layer, borderWidth];
        let radius: f64 = msg_send![&*layer, cornerRadius];
        let opacity: f32 = msg_send![&*layer, shadowOpacity];
        let offset: CGSize = msg_send![&*layer, shadowOffset];
        assert_eq!((width, radius, opacity), (3.0, 5.0, 0.5));
        assert_eq!(offset, CGSize::new(1.0, 2.0));
    }

    // A stack is not flipped and a label is, so the top is at the other end of the unit square.
    for (widget, top) in [(widgets::vstack::create(0.0), 1.0), (label, 0.0)] {
        for direction in [1.0, 0.0] {
            let gradient = Gradient {
                from: [1.0, 0.0, 0.0, 1.0],
                to: [0.0, 0.0, 1.0, 1.0],
                direction,
            };
            widgets::set_background_gradient(widget, gradient);
        }
        let view = widgets::get_widget(widget).unwrap();
        unsafe {
            let layer: Retained<AnyObject> = msg_send![&*view, layer];
            let sublayers: Retained<NSArray<AnyObject>> = msg_send![&*layer, sublayers];
            let gradients = sublayers
                .iter()
                .filter(|layer| msg_send![&**layer, isKindOfClass: objc2::class!(CAGradientLayer)]);
            let gradients: Vec<_> = gradients.collect();
            assert_eq!(gradients.len(), 1, "a gradient replaces the one before");
            let start: CGPoint = msg_send![&*gradients[0], startPoint];
            let end: CGPoint = msg_send![&*gradients[0], endPoint];
            assert_eq!((start.y, end.y), (top, 1.0 - top), "it starts at the top");
        }
    }

    let toggle = widgets::toggle::create(string("on"), 0.0);
    let row = widgets::get_widget(toggle).unwrap();
    let is_on = |view: &AnyObject| -> bool { unsafe { msg_send![view, isEnabled] } };
    let switch = row.subviews().lastObject().unwrap();
    widgets::set_enabled(toggle, false);
    assert!(!is_on(&switch), "the state goes on the switch");
    widgets::set_enabled(toggle, true);
    assert!(is_on(&switch));
    let area = widgets::textarea::create(string(""), 0.0);
    widgets::set_enabled(area, false);
    let scroll = widgets::get_widget(area).unwrap();
    let text: Retained<AnyObject> = unsafe { msg_send![&*scroll, documentView] };
    let editable: bool = unsafe { msg_send![&*text, isEditable] };
    assert!(!editable, "a text area that is not enabled takes no text");
    widgets::set_enabled(widgets::vstack::create(0.0), false);

    println!("native_view_style: PASS");
}

#[cfg(not(target_os = "macos"))]
fn main() {}
