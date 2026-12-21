//! A drop on a real view reaches the callback that the program gave last.

#[cfg(target_os = "macos")]
fn main() {
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, NSObject};
    use objc2::{define_class, msg_send, AnyThread, DefinedClass};
    use objc2_app_kit::{NSApplication, NSPasteboard};
    use objc2_foundation::{MainThreadMarker, NSString};
    use perry_ffi::JsThis;
    use perry_runtime::closure::{js_closure_alloc, ClosureHeader};
    use perry_ui_macos::{drag_drop, widgets};
    use std::cell::RefCell;

    thread_local! {
        static SEEN: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }
    extern "C" fn dropped(_: *const ClosureHeader, _: JsThis, value: f64) -> f64 {
        let object = (value.to_bits() & 0xFFFF_FFFF_FFFF) as *mut _;
        let text = perry_runtime::object::js_object_get_field(object, 0).bits();
        let text = perry_runtime::value::js_jsvalue_to_string(f64::from_bits(text));
        let text = unsafe { perry_ffi::copy_string_from_raw(text.cast::<u8>()) };
        SEEN.with_borrow_mut(|seen| seen.push(text));
        0.0
    }
    extern "C" fn replaced(_: *const ClosureHeader, _: JsThis, _: f64) -> f64 {
        panic!("the last callback replaces the others");
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[name = "PerryTestDraggingInfo"]
        #[ivars = Retained<NSPasteboard>]
        struct DraggingInfo;

        impl DraggingInfo {
            #[unsafe(method(draggingPasteboard))]
            fn pasteboard(&self) -> *const NSPasteboard {
                Retained::as_ptr(self.ivars())
            }
        }
    );

    if std::env::args().any(|arg| arg == "--list") {
        println!("native_drag_drop: test");
        return;
    }
    let mtm = MainThreadMarker::new().expect("native widget test runs on the main thread");
    let _app = NSApplication::sharedApplication(mtm);
    let closure = |info| {
        let closure = js_closure_alloc(info, 0);
        f64::from_bits(perry_runtime::value::JSValue::pointer(closure.cast()).bits())
    };

    let pasteboard = NSPasteboard::pasteboardWithUniqueName();
    pasteboard.clearContents();
    let uti = NSString::from_str("public.utf8-plain-text");
    assert!(pasteboard.setString_forType(&NSString::from_str("olé"), &uti));
    let info: Retained<DraggingInfo> = unsafe {
        msg_send![
            super(DraggingInfo::alloc().set_ivars(pasteboard.clone())),
            init
        ]
    };

    let widget = widgets::spacer::create();
    let view = widgets::get_widget(widget).unwrap();
    drag_drop::on_drop(widget, closure(perry_runtime::fn_info!(replaced, 1)));
    drag_drop::on_drop(widget, closure(perry_runtime::fn_info!(dropped, 1)));
    let info: &AnyObject = &info;
    let operation: usize = unsafe { msg_send![&*view, draggingEntered: info] };
    assert_eq!(operation, 1, "the view accepts a copy");
    let accepted: bool = unsafe { msg_send![&*view, performDragOperation: info] };
    assert!(accepted);
    assert_eq!(SEEN.take(), ["olé"]);
    let _: () = unsafe { msg_send![&*pasteboard, releaseGlobally] };
    println!("PASS native drop");
}

#[cfg(not(target_os = "macos"))]
fn main() {}
