//! The window scene of iOS and tvOS. visionOS embeds the root view in a SwiftUI
//! host instead.

use std::cell::RefCell;
use std::ffi::c_void;

use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2_foundation::NSString;
use objc2_ui_kit::{UIView, UIViewController, UIWindow};

use super::{keyboard_avoidance, pump};
use crate::ffi::{
    class_addMethod, objc_allocateClassPair, objc_getClass, objc_registerClassPair,
    sel_registerName,
};

/// `scene:willConnectToSession:options:`.
pub type SceneWillConnect = unsafe extern "C" fn(
    this: *mut AnyObject,
    sel: *const c_void,
    scene: *mut AnyObject,
    session: *mut AnyObject,
    options: *mut AnyObject,
);

thread_local! {
    static WINDOW: RefCell<Option<Retained<UIWindow>>> = const { RefCell::new(None) };
}

unsafe extern "C" {
    fn class_addProtocol(cls: *mut c_void, protocol: *const c_void) -> bool;
    fn objc_getProtocol(name: *const i8) -> *const c_void;
}

/// The app's window, once its scene has connected.
pub fn window() -> Option<Retained<UIWindow>> {
    WINDOW.with(|w| w.borrow().clone())
}

/// Create the window of `scene`, show the root widget in it and start the pump.
///
/// # Safety
/// `scene` is a live `UIWindowScene`, and the caller is on the main thread.
pub unsafe fn connect_scene(scene: *mut AnyObject) {
    // Create UIWindow attached to the scene (UIWindowScene)
    let window_cls = AnyClass::get(c"UIWindow").unwrap();
    let window_alloc: *mut AnyObject = msg_send![window_cls, alloc];
    let window_raw: *mut AnyObject = msg_send![window_alloc, initWithWindowScene: scene];
    let window: Retained<UIWindow> =
        Retained::cast_unchecked(Retained::retain(window_raw).unwrap());

    // Create root PerryViewController (custom subclass with menu bar support).
    // Falls back to UIViewController if PerryViewController isn't registered yet.
    let vc_cls = AnyClass::get(c"PerryViewController")
        .unwrap_or_else(|| AnyClass::get(c"UIViewController").unwrap());
    let vc: Retained<UIViewController> = msg_send![vc_cls, new];

    // Set white background
    let white: Retained<AnyObject> = msg_send![AnyClass::get(c"UIColor").unwrap(), whiteColor];
    let vc_view: Retained<UIView> = msg_send![&*vc, view];
    let _: () = msg_send![&*vc_view, setBackgroundColor: &*white];

    // Attach the root widget if set
    if let Some(root_view) = super::root_view() {
        let _: () = msg_send![&*root_view, setTranslatesAutoresizingMaskIntoConstraints: false];

        vc_view.addSubview(&root_view);

        // Pin root widget to view edges (not safe area) for edge-to-edge layout
        let root_leading: *const AnyObject = msg_send![&*root_view, leadingAnchor];
        let root_trailing: *const AnyObject = msg_send![&*root_view, trailingAnchor];
        let root_top: *const AnyObject = msg_send![&*root_view, topAnchor];
        let root_bottom: *const AnyObject = msg_send![&*root_view, bottomAnchor];

        let view_leading: *const AnyObject = msg_send![&*vc_view, leadingAnchor];
        let view_trailing: *const AnyObject = msg_send![&*vc_view, trailingAnchor];
        let view_top: *const AnyObject = msg_send![&*vc_view, topAnchor];
        let view_bottom: *const AnyObject = msg_send![&*vc_view, bottomAnchor];

        let c1: Retained<AnyObject> =
            msg_send![root_leading, constraintEqualToAnchor: view_leading];
        let c2: Retained<AnyObject> =
            msg_send![root_trailing, constraintEqualToAnchor: view_trailing];
        let c3: Retained<AnyObject> = msg_send![root_top, constraintEqualToAnchor: view_top];
        let c4: Retained<AnyObject> = msg_send![root_bottom, constraintEqualToAnchor: view_bottom];

        let _: () = msg_send![&*c1, setActive: true];
        let _: () = msg_send![&*c2, setActive: true];
        let _: () = msg_send![&*c3, setActive: true];
        let _: () = msg_send![&*c4, setActive: true];

        keyboard_avoidance::set_root_bottom_constraint(c4);
    }

    window.setRootViewController(Some(&vc));
    window.makeKeyAndVisible();
    WINDOW.with(|w| *w.borrow_mut() = Some(window));

    keyboard_avoidance::set_view(vc_view);
    keyboard_avoidance::register_observers();
    pump::start();
    perry_ui::toast::resume();
}

/// Register the PerrySceneDelegate class dynamically at runtime.
///
/// `will_connect` implements `scene:willConnectToSession:options:` and ends in
/// [`connect_scene`]. A backend adds the optional delegate methods it handles
/// to the registered class.
pub fn register_scene_delegate(will_connect: SceneWillConnect) {
    unsafe {
        let superclass = objc_getClass(c"UIResponder".as_ptr());
        let cls = objc_allocateClassPair(superclass, c"PerrySceneDelegate".as_ptr(), 0);
        if cls.is_null() {
            // Class already registered
            return;
        }

        // Declare conformance to UIWindowSceneDelegate (which inherits UISceneDelegate).
        // iOS 26+ requires formal protocol conformance, not just method presence.
        let proto = objc_getProtocol(c"UIWindowSceneDelegate".as_ptr());
        if !proto.is_null() {
            class_addProtocol(cls, proto);
        }
        let proto2 = objc_getProtocol(c"UISceneDelegate".as_ptr());
        if !proto2.is_null() {
            class_addProtocol(cls, proto2);
        }

        // Add scene:willConnectToSession:options: method
        // ObjC type encoding: v@:@@@ (void, self, _cmd, scene, session, options)
        let sel = sel_registerName(c"scene:willConnectToSession:options:".as_ptr());
        class_addMethod(
            cls,
            sel,
            will_connect as *const std::ffi::c_void,
            c"v@:@@@".as_ptr(),
        );

        objc_registerClassPair(cls);
    }
}

/// Enter `UIApplicationMain`, which never returns.
pub fn run_application(delegate_class: &str) {
    unsafe {
        let argc = 0i32;
        let argv: *const *const u8 = std::ptr::null();
        let principal = std::ptr::null::<NSString>();
        let delegate_class_name = NSString::from_str(delegate_class);

        unsafe extern "C" {
            fn UIApplicationMain(
                argc: i32,
                argv: *const *const u8,
                principalClassName: *const NSString,
                delegateClassName: *const NSString,
            ) -> i32;
        }

        UIApplicationMain(argc, argv, principal, &*delegate_class_name);
    }
}
