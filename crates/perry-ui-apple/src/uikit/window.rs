//! The key window and what it presents.

use objc2::msg_send;
use objc2::runtime::{AnyClass, AnyObject};

/// Issue #5203 — true when a modal view controller is presented over the key
/// window's root view controller (StoreKit / ASWebAuthenticationSession / share
/// sheet / Perry alert). Callers gate destructive root-container rebuilds on
/// this and defer them until it returns false.
pub fn system_modal_presented() -> bool {
    unsafe {
        let root_vc = key_window_root_vc();
        if root_vc.is_null() {
            return false;
        }
        let presented: *mut AnyObject = msg_send![root_vc, presentedViewController];
        !presented.is_null()
    }
}

/// The key window's rootViewController via the scene graph (iOS 13+), with a
/// deprecated `keyWindow` fallback. Null when none is found.
pub unsafe fn key_window_root_vc() -> *mut AnyObject {
    let app_cls = match AnyClass::get(c"UIApplication") {
        Some(c) => c,
        None => return std::ptr::null_mut(),
    };
    let app: *mut AnyObject = msg_send![app_cls, sharedApplication];
    if app.is_null() {
        return std::ptr::null_mut();
    }

    let mut root_vc: *mut AnyObject = std::ptr::null_mut();
    let scenes: *mut AnyObject = msg_send![app, connectedScenes];
    if !scenes.is_null() {
        let enumerator: *mut AnyObject = msg_send![scenes, objectEnumerator];
        if !enumerator.is_null() {
            loop {
                let scene: *mut AnyObject = msg_send![enumerator, nextObject];
                if scene.is_null() {
                    break;
                }
                if let Some(ws_cls) = AnyClass::get(c"UIWindowScene") {
                    let is_ws: bool = msg_send![scene, isKindOfClass: ws_cls];
                    if !is_ws {
                        continue;
                    }
                }
                let windows: *mut AnyObject = msg_send![scene, windows];
                if windows.is_null() {
                    continue;
                }
                let count: i64 = msg_send![windows, count];
                for i in 0..count {
                    let w: *mut AnyObject = msg_send![windows, objectAtIndex: i as u64];
                    if w.is_null() {
                        continue;
                    }
                    let is_key: bool = msg_send![w, isKeyWindow];
                    if is_key {
                        root_vc = msg_send![w, rootViewController];
                        break;
                    }
                }
                if !root_vc.is_null() {
                    break;
                }
            }
        }
    }

    if root_vc.is_null() {
        let key_window: *mut AnyObject = msg_send![app, keyWindow];
        if !key_window.is_null() {
            root_vc = msg_send![key_window, rootViewController];
        }
    }
    root_vc
}
