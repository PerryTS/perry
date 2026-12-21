// A field, a text area and a combobox take and give their text, color and font the same way. The
// widget of a text area is the scroll view around the one that has the text.
//
// AppKit must run on the process main thread, so this test has no Rust harness.

#[cfg(target_os = "macos")]
use perry_runtime as _;

#[cfg(target_os = "macos")]
fn main() {
    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2_app_kit::{NSApplication, NSColor};
    use objc2_foundation::MainThreadMarker;
    use perry_ui::js;
    use perry_ui_apple::widgets::text_input;
    use perry_ui_macos::widgets::{self, combobox, securefield, textarea, textfield};

    if std::env::args().any(|arg| arg == "--list") {
        println!("native_text_input: test");
        return;
    }
    let mtm = MainThreadMarker::new().expect("this test runs on the main thread");
    let _app = NSApplication::sharedApplication(mtm);

    let string = |text: &str| js::raw_string(text) as *const u8;
    let read = |text: *const u8| unsafe { perry_ffi::copy_string_from_raw(text) };
    let no_callback = js::optional_string(None);

    for (kind, widget) in [
        ("TextField", textfield::create(string(""), no_callback)),
        ("SecureField", securefield::create(string(""), no_callback)),
        ("TextArea", textarea::create(string(""), no_callback)),
        ("Combobox", combobox::create(string(""), no_callback)),
    ] {
        assert_eq!(read(text_input::get_string(widget)), "", "{kind}");
        text_input::set_string(widget, string("año 🎉"));
        assert_eq!(read(text_input::get_string(widget)), "año 🎉", "{kind}");
        let value = js::pointer(text_input::get_value(widget)) as *const u8;
        assert_eq!(read(value), "año 🎉", "{kind}");

        text_input::set_text_color(widget, 1.0, 0.0, 0.0, 1.0);
        text_input::set_font_size(widget, 31.0);
        let editor = text_input::editor(widgets::get_widget(widget).unwrap());
        unsafe {
            let color: Retained<NSColor> = msg_send![&*editor, textColor];
            assert_eq!((color.redComponent(), color.blueComponent()), (1.0, 0.0));
            let font: Retained<AnyObject> = msg_send![&*editor, font];
            let size: f64 = msg_send![&*font, pointSize];
            assert_eq!(size, 31.0, "{kind}");
        }
    }

    let spacer = widgets::spacer::create();
    text_input::set_string(spacer, string("ignored"));
    text_input::set_text_color(spacer, 1.0, 0.0, 0.0, 1.0);
    assert_eq!(read(text_input::get_string(spacer)), "");
    assert_eq!(
        text_input::get_value(spacer).to_bits(),
        js::optional_string(None).to_bits()
    );
    println!("PASS native text inputs");
}

#[cfg(not(target_os = "macos"))]
fn main() {}
