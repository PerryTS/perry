//! `PerryViewController`, the root controller: it fills the menu bar and sends
//! menu commands to their callbacks.

use std::ffi::{c_void, CStr};

use objc2::runtime::AnyObject;

use crate::ffi::{
    class_addMethod, objc_allocateClassPair, objc_getClass, objc_registerClassPair,
    sel_registerName,
};
use crate::input::menu;

/// buildMenuWithBuilder: callback — forwards to menu::build_menubar_for_builder.
unsafe extern "C" fn vc_build_menu(
    _this: *mut AnyObject,
    _sel: *const c_void,
    builder: *mut AnyObject,
) {
    // Call super first so UIKit fills in system menus
    // (we can't easily call [super buildMenuWithBuilder:] from raw FFI,
    //  but UIViewController's default impl is a no-op, so skipping is fine.)
    menu::build_menubar_for_builder(builder);
}

/// perryMenuAction: callback — dispatches to menu::dispatch_menu_action.
unsafe extern "C" fn vc_perry_menu_action(
    _this: *mut AnyObject,
    _sel: *const c_void,
    sender: *mut AnyObject,
) {
    menu::dispatch_menu_action(sender);
}

/// canPerformAction:withSender: — return YES for perryMenuAction: so UIKit routes commands here.
unsafe extern "C" fn vc_can_perform_action(
    _this: *mut AnyObject,
    _sel: *const c_void,
    action: *const c_void,
    _sender: *mut AnyObject,
) -> bool {
    let perry_sel = sel_registerName(c"perryMenuAction:".as_ptr());
    action == perry_sel
}

/// Register the PerryViewController class dynamically at runtime.
pub fn register_view_controller() {
    unsafe {
        let superclass = objc_getClass(c"UIViewController".as_ptr());
        let cls = objc_allocateClassPair(superclass, c"PerryViewController".as_ptr(), 0);
        if cls.is_null() {
            // Already registered
            return;
        }

        // buildMenuWithBuilder: — type encoding: v@:@ (void, self, _cmd, builder)
        let sel_build = sel_registerName(c"buildMenuWithBuilder:".as_ptr());
        class_addMethod(
            cls,
            sel_build,
            vc_build_menu as *const c_void,
            c"v@:@".as_ptr(),
        );

        // perryMenuAction: — type encoding: v@:@ (void, self, _cmd, sender)
        let sel_action = sel_registerName(c"perryMenuAction:".as_ptr());
        class_addMethod(
            cls,
            sel_action,
            vc_perry_menu_action as *const c_void,
            c"v@:@".as_ptr(),
        );

        // canPerformAction:withSender: — type encoding: B@::@ (BOOL, self, _cmd, action, sender)
        let sel_can = sel_registerName(c"canPerformAction:withSender:".as_ptr());
        class_addMethod(
            cls,
            sel_can,
            vc_can_perform_action as *const c_void,
            c"B@::@".as_ptr(),
        );

        objc_registerClassPair(cls);
    }
    #[cfg(not(target_os = "visionos"))]
    crate::input::keyboard::install_view_controller_overrides();
}

/// Add an instance method to a class registered here. It has no effect when the
/// class already defines `selector`.
///
/// # Safety
///
/// `imp` must be a function whose C signature matches the encoding in `types`.
pub unsafe fn add_method(class: &CStr, selector: &CStr, imp: *const c_void, types: &CStr) {
    let cls = objc_getClass(class.as_ptr()) as *mut c_void;
    class_addMethod(
        cls,
        sel_registerName(selector.as_ptr()),
        imp,
        types.as_ptr(),
    );
}
