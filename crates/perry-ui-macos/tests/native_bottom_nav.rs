//! What a bottom navigation bar shows for its selection, its tints and its badges.

#[cfg(target_os = "macos")]
fn main() {
    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2_app_kit::{NSApplication, NSColor, NSControl, NSTextField, NSView};
    use objc2_foundation::MainThreadMarker;
    use perry_ffi::JsThis;
    use perry_runtime::closure::{js_closure_alloc, ClosureHeader};
    use perry_ui_macos::widgets::{self, bottom_nav};
    use std::cell::RefCell;

    thread_local! {
        static SELECTED: RefCell<Vec<f64>> = const { RefCell::new(Vec::new()) };
    }
    extern "C" fn selected(_: *const ClosureHeader, _: JsThis, index: f64) -> f64 {
        SELECTED.with_borrow_mut(|seen| seen.push(index));
        0.0
    }
    fn string(text: &str) -> *const u8 {
        perry_runtime::string::js_string_from_bytes(text.as_ptr(), text.len() as u32).cast()
    }

    if std::env::args().any(|arg| arg == "--list") {
        println!("native_bottom_nav: test");
        return;
    }
    let mtm = MainThreadMarker::new().expect("native widget test runs on the main thread");
    let _app = NSApplication::sharedApplication(mtm);
    let closure = js_closure_alloc(perry_runtime::fn_info!(selected, 1), 0);
    let on_select = f64::from_bits(perry_runtime::value::JSValue::pointer(closure.cast()).bits());
    let bar = bottom_nav::create(on_select);
    for label in ["Home", "Search", "Activity"] {
        bottom_nav::add_item(bar, string("house"), string(label));
    }
    let view = widgets::get_widget(bar).unwrap();
    let tabs: Vec<Retained<NSView>> = view.subviews().to_vec();
    assert_eq!(tabs.len(), 3);
    // The icon, the label and the badge.
    let text = |tab: usize, part: usize| -> Retained<NSTextField> {
        tabs[tab].subviews().to_vec()[part]
            .clone()
            .downcast()
            .unwrap()
    };
    let colors = || [0, 1, 2].map(|tab| text(tab, 1).textColor().unwrap());

    let blue = NSColor::systemBlueColor();
    let grey = NSColor::secondaryLabelColor();
    assert_eq!(colors(), [blue.clone(), grey.clone(), grey.clone()]);

    let button: &NSControl = tabs[1].downcast_ref().unwrap();
    let _: () = unsafe { msg_send![button, performClick: None::<&NSView>] };
    assert_eq!(SELECTED.take(), [1.0]);
    assert_eq!(colors(), [grey.clone(), blue, grey]);

    bottom_nav::set_tint_color(bar, 1.0, 0.0, 0.0, 1.0);
    bottom_nav::set_unselected_tint_color(bar, 0.0, 1.0, 0.0, 1.0);
    bottom_nav::set_selected(bar, 2);
    bottom_nav::set_selected(bar, 7);
    let red = NSColor::colorWithSRGBRed_green_blue_alpha(1.0, 0.0, 0.0, 1.0);
    let green = NSColor::colorWithSRGBRed_green_blue_alpha(0.0, 1.0, 0.0, 1.0);
    assert_eq!(colors(), [green.clone(), green, red]);
    assert!(SELECTED.take().is_empty(), "the program selected it");

    assert!(text(2, 2).isHidden());
    bottom_nav::set_badge(bar, 2, string("5"));
    assert!(!text(2, 2).isHidden());
    assert_eq!(text(2, 2).stringValue().to_string(), "5");
    bottom_nav::set_badge(bar, 2, string(""));
    assert!(text(2, 2).isHidden());
    println!("native_bottom_nav: PASS");
}

#[cfg(not(target_os = "macos"))]
fn main() {}
