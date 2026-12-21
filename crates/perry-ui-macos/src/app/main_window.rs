//! The options of the main window.

use super::{app_window, AppEntry, APPS};
use crate::widgets;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, define_class, msg_send, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy, NSWindow, NSWindowStyleMask};
use objc2_core_foundation::CGSize;
use perry_ui::frame::WindowState;
use perry_ui::main_window::{ActivationPolicy, WindowLevel};
use perry_ui_apple::widgets::size;

define_class!(
    #[unsafe(super(NSWindow))]
    #[thread_kind = MainThreadOnly]
    #[name = "PerryMainWindow"]
    pub(super) struct PerryMainWindow;

    impl PerryMainWindow {
        /// AppKit refuses the keyboard to a window without a frame, and its text fields need it.
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key_window(&self) -> bool {
            true
        }
    }
);

fn change(app: i64, change: impl FnOnce(&mut AppEntry)) {
    APPS.with_borrow_mut(|apps| apps.get_mut(app).map(change));
}

/// AppKit leaves an app without windows running, unless the program asks for it to quit.
pub fn app_set_quit_on_last_window_close(app: i64, value: f64) {
    if app_window(app).is_some() {
        super::QUIT_ON_LAST_WINDOW_CLOSE.set(perry_ui::js::truthy(value));
    }
}

/// Set the root widget (body) of the app.
pub fn app_set_body(app: i64, root: i64) {
    let (Some(window), Some(body)) = (app_window(app), widgets::get_layout_widget(root)) else {
        return;
    };
    let material = window
        .contentView()
        .filter(|view| unsafe { msg_send![&**view, isKindOfClass: class!(NSVisualEffectView)] });
    if let Some(material) = material {
        material.addSubview(&body);
        size::fill(&body, &material);
    } else {
        window.setContentView(Some(&body));
        // The guide ends below the title bar.
        let guide: Option<Retained<AnyObject>> = unsafe { msg_send![&*window, contentLayoutGuide] };
        if let Some(guide) = guide {
            size::fill(&body, &guide);
        }
    }
}

pub fn set_min_size(app: i64, width: f64, height: f64) {
    if let Some(window) = app_window(app) {
        window.setMinSize(CGSize::new(width, height));
    }
}

pub fn set_max_size(app: i64, width: f64, height: f64) {
    if let Some(window) = app_window(app) {
        window.setMaxSize(CGSize::new(width, height));
    }
}

pub fn app_set_size(app: i64, width: f64, height: f64) {
    if let Some(window) = app_window(app) {
        crate::window::resize(&window, width, height, true);
    }
}

/// `app_run` restores the frame.
pub fn set_frame_autosave_name(app: i64, name: Option<String>) {
    let key = name.and_then(|name| perry_ui::frame::autosave_key(&name));
    change(app, |entry| entry.frame_autosave_name = key);
}

pub fn set_window_state(app: i64, state: WindowState) {
    change(app, |entry| entry.window_state = state);
}

/// `app_run` rounds the corners, once the window has its content.
pub fn app_set_frameless(app: i64) {
    let Some(window) = app_window(app) else {
        return;
    };
    window.setStyleMask(NSWindowStyleMask::Borderless);
    window.setMovableByWindowBackground(true);
    clear_background(&window);
    window.setHasShadow(true);
    change(app, |entry| entry.rounded = true);
}

pub fn app_set_level(app: i64, level: WindowLevel) {
    if let Some(window) = app_window(app) {
        window.setLevel(match level {
            WindowLevel::Normal => 0,
            WindowLevel::Floating => 3,
            WindowLevel::Modal => 8,
            WindowLevel::StatusBar => 25,
        });
    }
}

pub fn app_set_transparent(app: i64) {
    if let Some(window) = app_window(app) {
        clear_background(&window);
    }
}

fn clear_background(window: &NSWindow) {
    window.setOpaque(false);
    unsafe {
        let clear: *const AnyObject = msg_send![class!(NSColor), clearColor];
        let _: () = msg_send![window, setBackgroundColor: clear];
    }
}

/// The material becomes the content of the window, and [`app_set_body`] puts the body on it.
pub fn app_set_vibrancy(app: i64, material: &str) {
    const BEHIND_WINDOW: isize = 0;
    const ACTIVE: isize = 1;
    let Some(window) = app_window(app) else {
        return;
    };
    let material: isize = match material {
        "titlebar" => 3,
        "selection" => 4,
        "menu" => 5,
        "popover" => 6,
        "headerView" => 10,
        "sheet" => 11,
        "windowBackground" => 12,
        "hudWindow" => 13,
        "fullScreenUI" => 15,
        "tooltip" => 17,
        "contentBackground" => 18,
        "underWindowBackground" => 21,
        "underPageBackground" => 22,
        _ => 7, // sidebar
    };
    clear_background(&window);
    unsafe {
        let view: Retained<AnyObject> = msg_send![class!(NSVisualEffectView), new];
        let _: () = msg_send![&*view, setMaterial: material];
        let _: () = msg_send![&*view, setBlendingMode: BEHIND_WINDOW];
        let _: () = msg_send![&*view, setState: ACTIVE];
        let _: () = msg_send![&*window, setContentView: &*view];
    }
}

pub fn apply_activation_policy(policy: ActivationPolicy) {
    let mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");
    NSApplication::sharedApplication(mtm).setActivationPolicy(match policy {
        ActivationPolicy::Regular => NSApplicationActivationPolicy::Regular,
        ActivationPolicy::Accessory => NSApplicationActivationPolicy::Accessory,
        ActivationPolicy::Background => NSApplicationActivationPolicy::Prohibited,
    });
}
