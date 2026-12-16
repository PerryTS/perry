use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2_app_kit::NSView;
use objc2_foundation::MainThreadMarker;
use perry_ui_apple::callbacks::{action::on_notification, HeldCallback};
use perry_ui_apple::widgets::text_input;

use perry_ffi::copy_string_from_raw as str_from_header;

pub use perry_ui_apple::widgets::text_input::{get_string, set_string};

/// Create a multi-line text area (NSScrollView + NSTextView) with onChange callback.
/// Returns a widget handle for the outer NSScrollView.
pub fn create(placeholder_ptr: *const u8, on_change: f64) -> i64 {
    let _placeholder = unsafe { str_from_header(placeholder_ptr) };
    let _mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");

    unsafe {
        // Create NSTextView
        let tv_cls = AnyClass::get(c"NSTextView").unwrap();
        let frame = objc2_core_foundation::CGRect::new(
            objc2_core_foundation::CGPoint::new(0.0, 0.0),
            objc2_core_foundation::CGSize::new(400.0, 200.0),
        );
        let text_view: Retained<AnyObject> =
            msg_send![msg_send![tv_cls, alloc], initWithFrame: frame];

        // Configure text view
        let _: () = msg_send![&*text_view, setEditable: true];
        let _: () = msg_send![&*text_view, setSelectable: true];
        let _: () = msg_send![&*text_view, setRichText: false];
        let _: () = msg_send![&*text_view, setAllowsUndo: true];

        // Auto-resize width with scroll view
        let _: () = msg_send![&*text_view, setHorizontallyResizable: false];
        let _: () = msg_send![&*text_view, setVerticallyResizable: true];
        let max_size = objc2_core_foundation::CGSize::new(f64::MAX, f64::MAX);
        let _: () = msg_send![&*text_view, setMaxSize: max_size];
        let autoresizing: u64 = 1 << 1; // NSViewWidthSizable
        let _: () = msg_send![&*text_view, setAutoresizingMask: autoresizing];

        // System font (matches TextField); apps style the surrounding box.
        let font_cls = AnyClass::get(c"NSFont").unwrap();
        let font: *mut AnyObject = msg_send![font_cls, systemFontOfSize: 14.0f64];
        if !font.is_null() {
            let _: () = msg_send![&*text_view, setFont: font];
        }
        let inset = objc2_core_foundation::CGSize::new(8.0, 10.0);
        let _: () = msg_send![&*text_view, setTextContainerInset: inset];
        let _: () = msg_send![&*text_view, setDrawsBackground: false];

        // Text container should track width
        let container: *mut AnyObject = msg_send![&*text_view, textContainer];
        if !container.is_null() {
            let container_size = objc2_core_foundation::CGSize::new(f64::MAX, f64::MAX);
            let _: () = msg_send![container, setContainerSize: container_size];
            let _: () = msg_send![container, setWidthTracksTextView: true];
        }

        // Create NSScrollView wrapper
        let sv_cls = AnyClass::get(c"NSScrollView").unwrap();
        let scroll: Retained<NSView> = msg_send![msg_send![sv_cls, alloc], initWithFrame: frame];
        let _: () = msg_send![&*scroll, setHasVerticalScroller: true];
        let _: () = msg_send![&*scroll, setHasHorizontalScroller: false];
        // No bezel: a widget background / corner radius styles the box.
        let _: () = msg_send![&*scroll, setBorderType: 0i64]; // NSNoBorder
        let _: () = msg_send![&*scroll, setDrawsBackground: false];
        let _: () = msg_send![&*scroll, setDocumentView: &*text_view];

        // Disable autoresizing mask so Auto Layout works
        let _: () = msg_send![&*scroll, setTranslatesAutoresizingMaskIntoConstraints: false];

        // Register the NSScrollView as the widget
        let handle = super::register_widget(scroll);

        let callback = HeldCallback::new(on_change);
        let name = "NSTextDidChangeNotification";
        on_notification(&text_view, name, move |notification| {
            let view: Retained<AnyObject> = msg_send![notification, object];
            let text = perry_ui::js::string(&text_input::read(&view));
            callback.call("textarea callback", Some(text));
        });
        handle
    }
}
