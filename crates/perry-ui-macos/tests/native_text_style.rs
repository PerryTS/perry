//! The styles of a `Text` that AppKit and UIKit share, on a real label.

#[cfg(target_os = "macos")]
fn main() {
    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2_app_kit::{NSApplication, NSControl, NSTextAlignment, NSTextField};
    use objc2_foundation::{MainThreadMarker, NSRange, NSString};
    use perry_runtime as _; // links the runtime symbols
    use perry_ui_macos::widgets::{self, text};

    if std::env::args().any(|arg| arg == "--list") {
        println!("native_text_style: test");
        return;
    }
    let mtm = MainThreadMarker::new().expect("native widget test runs on the main thread");
    let _app = NSApplication::sharedApplication(mtm);
    let string = |text: &str| perry_ffi::alloc_string(text).as_raw() as *const u8;

    let handle = text::create(string("several words"));
    let view = widgets::get_widget(handle).unwrap();
    let label = view.downcast_ref::<NSTextField>().unwrap();
    let attribute = |key: &str| -> Option<Retained<AnyObject>> {
        let shown: Retained<AnyObject> = unsafe { msg_send![label, attributedStringValue] };
        unsafe {
            msg_send![
                &*shown,
                attribute: &*NSString::from_str(key),
                atIndex: 0usize,
                effectiveRange: std::ptr::null_mut::<NSRange>()
            ]
        }
    };
    let drawn_size = || -> f64 {
        let font = attribute("NSFont").expect("the text has a font");
        unsafe { msg_send![&*font, pointSize] }
    };
    let line_break = || -> usize { unsafe { msg_send![label, lineBreakMode] } };
    let line_limit = || -> isize { unsafe { msg_send![label, maximumNumberOfLines] } };

    text::set_font_size(handle, 21.0);
    assert_eq!(drawn_size(), 21.0);
    text::set_font_family(handle, "Menlo");
    let font = label.font().unwrap();
    assert!(font.fontName().to_string().starts_with("Menlo"));
    assert_eq!(font.pointSize(), 21.0);
    text::set_font_family(handle, "No Such Font");
    assert_eq!(label.font().unwrap().pointSize(), 21.0);

    text::set_color(handle, 1.0, 0.0, 0.0, 1.0);
    text::set_decoration(handle, 1);
    assert!(attribute("NSUnderline").is_some() && attribute("NSStrikethrough").is_none());
    assert_eq!(drawn_size(), 21.0, "a decoration keeps the font");
    let color = attribute("NSColor").expect("a decoration keeps the color");
    let red: f64 = unsafe { msg_send![&*color, redComponent] };
    assert_eq!(red, 1.0);
    text::set_font_weight(handle, 30.0, 0.4);
    assert_eq!(drawn_size(), 30.0, "decorated text takes a new font");
    assert!(attribute("NSUnderline").is_some());
    text::set_string(handle, string("other words"));
    assert!(attribute("NSUnderline").is_some(), "new text keeps it");
    text::set_string(handle, string("several words"));
    text::set_decoration(handle, 2);
    assert!(attribute("NSUnderline").is_none() && attribute("NSStrikethrough").is_some());
    text::set_decoration(handle, 0);
    assert!(attribute("NSUnderline").is_none() && attribute("NSStrikethrough").is_none());
    assert_eq!(label.stringValue().to_string(), "several words");

    const WORD_WRAP: usize = 0;
    const HEAD: usize = 3;
    const TAIL: usize = 4;
    const MIDDLE: usize = 5;
    text::set_wraps(handle, 120.0);
    let width: f64 = unsafe { msg_send![label, preferredMaxLayoutWidth] };
    assert_eq!((line_limit(), line_break(), width), (0, WORD_WRAP, 120.0));
    let height = || label.intrinsicContentSize().height;
    text::set_string(
        handle,
        string("a text of many words that needs more than three lines"),
    );
    let all = height();
    text::set_number_of_lines(handle, 1);
    let line = height();
    assert_eq!((line_limit(), line_break()), (1, TAIL));
    assert!(all > 3.0 * line);
    text::set_number_of_lines(handle, 2);
    let cuts_last = || -> bool {
        let cell = label.cell().unwrap();
        unsafe { msg_send![&*cell, truncatesLastVisibleLine] }
    };
    assert_eq!((line_limit(), cuts_last()), (2, true));
    assert!(height() > 1.5 * line && height() < 2.5 * line);
    text::set_decoration(handle, 1);
    assert!(height() > 1.5 * line && height() < 2.5 * line);
    text::set_decoration(handle, 0);
    for (mode, native) in [(1, HEAD), (2, MIDDLE)] {
        text::set_truncation_mode(handle, mode);
        assert_eq!((line_break(), cuts_last()), (native, false));
    }
    text::set_number_of_lines(handle, 3);
    assert_eq!((line_limit(), line_break()), (3, MIDDLE), "the mode stays");
    text::set_truncation_mode(handle, 3);
    assert!(cuts_last() && height() > 2.5 * line);
    text::set_number_of_lines(handle, 0);
    assert!(!cuts_last());
    assert_eq!(height(), all);

    for (alignment, native) in [
        (1, NSTextAlignment::Right),
        (2, NSTextAlignment::Center),
        (3, NSTextAlignment::Justified),
        (4, NSTextAlignment::Natural),
        (0, NSTextAlignment::Left),
        (9, NSTextAlignment::Left),
    ] {
        text::set_text_alignment(handle, alignment);
        assert_eq!(label.alignment(), native);
    }

    text::set_decoration(handle, 1);
    text::set_text_alignment(handle, 2);
    text::set_truncation_mode(handle, 2);
    let paragraph = attribute("NSParagraphStyle").expect("decorated text has a paragraph style");
    let (alignment, mode): (NSTextAlignment, usize) = unsafe {
        (
            msg_send![&*paragraph, alignment],
            msg_send![&*paragraph, lineBreakMode],
        )
    };
    assert_eq!((alignment, mode), (NSTextAlignment::Center, MIDDLE));

    let button = widgets::button::create(string("Go"), 0.0);
    text::set_font_size(button, 17.0);
    let view = widgets::get_widget(button).unwrap();
    let font = view.downcast_ref::<NSControl>().unwrap().font().unwrap();
    assert_eq!(font.pointSize(), 17.0);
    for other in [button, widgets::spacer::create(), 0] {
        text::set_decoration(other, 1);
        text::set_wraps(other, 10.0);
        text::set_number_of_lines(other, 1);
        text::set_truncation_mode(other, 1);
        text::set_text_alignment(other, 1);
    }
    text::set_font_size(widgets::spacer::create(), 17.0);
    println!("native_text_style: PASS");
}

#[cfg(not(target_os = "macos"))]
fn main() {}
