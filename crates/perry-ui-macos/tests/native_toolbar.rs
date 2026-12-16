//! The buttons that a toolbar shows in the title bar of its window, and what a click runs.

#[cfg(target_os = "macos")]
fn main() {
    use objc2::rc::Retained;
    use objc2_app_kit::{NSApplication, NSButton, NSView, NSWindow};
    use objc2_foundation::MainThreadMarker;
    use perry_ffi::JsThis;
    use perry_runtime::closure::{js_closure_alloc, ClosureHeader};
    use perry_ui_macos::{app, window};
    use std::cell::Cell;

    // As a compiled program calls them.
    unsafe extern "C" {
        fn perry_ui_toolbar_create() -> i64;
        fn perry_ui_toolbar_add_item(toolbar: i64, identifier: i64, label: i64, callback: f64);
        fn perry_ui_toolbar_attach(toolbar: i64, window: i64);
    }

    thread_local! {
        static CLICKS: Cell<u32> = const { Cell::new(0) };
    }
    extern "C" fn clicked(_: *const ClosureHeader, _: JsThis) -> f64 {
        CLICKS.set(CLICKS.get() + 1);
        0.0
    }
    fn string(text: &str) -> *const u8 {
        perry_runtime::string::js_string_from_bytes(text.as_ptr(), text.len() as u32).cast()
    }
    fn add(toolbar: i64, identifier: &str, label: &str) {
        let closure = js_closure_alloc(perry_runtime::fn_info!(clicked, 0), 0);
        let callback =
            f64::from_bits(perry_runtime::value::JSValue::pointer(closure.cast()).bits());
        let (identifier, label) = (string(identifier) as i64, string(label) as i64);
        unsafe { perry_ui_toolbar_add_item(toolbar, identifier, label, callback) };
    }
    fn collect(view: &NSView, found: &mut Vec<Retained<NSButton>>) {
        for child in view.subviews().to_vec() {
            collect(&child, found);
            if let Ok(button) = child.downcast::<NSButton>() {
                // The three of the system have the title `Button`.
                if !["", "Button"].contains(&button.title().to_string().as_str()) {
                    found.push(button);
                }
            }
        }
    }
    /// The buttons with a text in the whole window, from the left.
    fn buttons(window: &NSWindow) -> Vec<Retained<NSButton>> {
        window.layoutIfNeeded();
        let mut found = Vec::new();
        collect(
            &unsafe { window.contentView().unwrap().superview() }.unwrap(),
            &mut found,
        );
        found
            .sort_by_key(|button| button.convertRect_toView(button.bounds(), None).origin.x as i64);
        found
    }
    fn titles(window: &NSWindow) -> Vec<String> {
        let buttons = buttons(window);
        buttons
            .iter()
            .map(|button| button.title().to_string())
            .collect()
    }

    if std::env::args().any(|arg| arg == "--list") {
        println!("native_toolbar: test");
        return;
    }
    let mtm = MainThreadMarker::new().expect("native widget test runs on the main thread");
    let application = NSApplication::sharedApplication(mtm);
    let find = |title: &str| {
        let windows = application.windows().to_vec();
        windows
            .into_iter()
            .find(|window| window.title().to_string() == title)
            .unwrap()
    };

    let tools = unsafe { perry_ui_toolbar_create() };
    add(tools, "new", "New");
    add(tools, "save", "Save");
    add(tools, "save", "Save again");
    let second_handle = window::create(string("Second"), 500.0, 300.0);
    unsafe { perry_ui_toolbar_attach(tools, second_handle) };
    window::show(second_handle);
    let second = find("Second");
    assert_eq!(titles(&second), ["New", "Save"]);

    add(tools, "run", "Run");
    assert_eq!(titles(&second), ["New", "Save", "Run"]);
    for (index, button) in buttons(&second).iter().enumerate() {
        unsafe { button.performClick(None) };
        assert_eq!(CLICKS.get(), index as u32 + 1);
    }

    // A toolbar without items gets them in its window.
    let main = unsafe { perry_ui_toolbar_create() };
    // Only the last window of a toolbar counts, so this one does not wait.
    unsafe { perry_ui_toolbar_attach(tools, 0) };
    unsafe { perry_ui_toolbar_attach(tools, second_handle) };
    app::app_create(string("Main"), 500.0, 300.0);
    let window = find("Main");
    window.makeKeyAndOrderFront(None);
    assert!(window.toolbar().is_none());
    unsafe { perry_ui_toolbar_attach(main, 0) };
    assert!(titles(&window).is_empty());
    add(main, "open", "Open");
    assert_eq!(titles(&window), ["Open"]);
    assert_eq!(titles(&second), ["New", "Save", "Run"]);

    unsafe { perry_ui_toolbar_attach(tools, 0) };
    assert_eq!(titles(&window), ["New", "Save", "Run"]);
    println!("PASS native toolbar");
}

#[cfg(not(target_os = "macos"))]
fn main() {}
