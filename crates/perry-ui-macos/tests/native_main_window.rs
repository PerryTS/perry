//! The options of `App` on a real `NSWindow`.

#[cfg(target_os = "macos")]
fn main() {
    use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy, NSWindowStyleMask};
    use objc2_foundation::MainThreadMarker;
    use perry_runtime as _; // links the runtime symbols
    use perry_ui_macos::widgets;

    unsafe extern "C" {
        safe fn perry_ui_app_create(title: i64, width: f64, height: f64) -> i64;
        safe fn perry_ui_app_set_body(app: i64, root: i64);
        safe fn perry_ui_app_set_size(app: i64, width: f64, height: f64);
        safe fn perry_ui_app_set_frameless(app: i64, value: f64);
        safe fn perry_ui_app_set_level(app: i64, level: i64);
        safe fn perry_ui_app_set_transparent(app: i64, value: f64);
        safe fn perry_ui_app_set_vibrancy(app: i64, material: i64);
        safe fn perry_ui_app_set_activation_policy(app: i64, policy: i64);
    }

    if std::env::args().any(|arg| arg == "--list") {
        println!("native_main_window: test");
        return;
    }
    let mtm = MainThreadMarker::new().unwrap();
    let native = NSApplication::sharedApplication(mtm);
    let text = |text: &str| perry_ffi::alloc_string(text).as_raw() as i64;
    let boolean = perry_ui::js::boolean;

    perry_ui_app_set_activation_policy(0, text("accessory"));
    assert_eq!(
        native.activationPolicy(),
        NSApplicationActivationPolicy::Accessory,
        "before there is a window"
    );

    let app = perry_ui_app_create(0, 320.0, 200.0);
    let window = native.windows().iter().last().unwrap();

    perry_ui_app_set_level(app, text("statusBar"));
    assert_eq!(window.level(), 25);
    perry_ui_app_set_level(app, text(""));
    assert_eq!(window.level(), 25, "an empty level changes nothing");
    perry_ui_app_set_level(0, text("normal"));
    assert_eq!(window.level(), 25, "there is no app 0");

    let top = || window.frame().origin.y + window.frame().size.height;
    let before = top();
    perry_ui_app_set_size(app, 300.0, 400.0);
    assert_eq!((window.frame().size.height, top()), (400.0, before));

    perry_ui_app_set_transparent(app, boolean(false));
    perry_ui_app_set_frameless(app, boolean(false));
    assert!(window.isOpaque() && window.styleMask().contains(NSWindowStyleMask::Titled));
    perry_ui_app_set_frameless(app, boolean(true));
    assert_eq!(window.styleMask(), NSWindowStyleMask::Borderless);
    assert!(window.canBecomeKeyWindow(), "its fields take the keyboard");
    assert!(!window.isVisible(), "an accessory app shows no window");

    let body = widgets::vstack::create(0.0);
    perry_ui_app_set_vibrancy(app, text("sidebar"));
    let material = window.contentView().unwrap();
    perry_ui_app_set_body(app, body);
    assert_eq!(window.contentView().unwrap(), material);
    window.layoutIfNeeded();
    let body = widgets::get_widget(body).unwrap();
    assert_eq!(body.frame().size, material.bounds().size);

    let app = perry_ui_app_create(0, 320.0, 200.0);
    let window = native.windows().iter().last().unwrap();
    let body = widgets::vstack::create(0.0);
    perry_ui_app_set_body(app, body);
    window.layoutIfNeeded();
    let body = widgets::get_widget(body).unwrap();
    assert_eq!(window.contentView().unwrap(), body);
    assert_eq!(
        (body.frame().size.width, body.frame().size.height),
        (320.0, 200.0)
    );
    println!("native_main_window: PASS");
}

#[cfg(not(target_os = "macos"))]
fn main() {}
