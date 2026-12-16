//! System tray icon (issue #490).
//!
//! Wraps `NSStatusItem` from `NSStatusBar.system`. The visible icon is the
//! `.button` on the status item; clicking it either opens the attached
//! `NSMenu` (set via `trayAttachMenu`) or fires the JS click callback
//! (registered via `trayOnClick`).
//!
//! Handle-based dispatch matches `menu.rs` — 1-based indices into a
//! thread-local `Vec<Retained<NSStatusItem>>`.

use objc2::rc::Retained;
use objc2::{msg_send, AnyThread};
use objc2_app_kit::{NSImage, NSStatusBar, NSStatusItem, NSVariableStatusItemLength};
use objc2_foundation::{MainThreadMarker, NSString};
use perry_ui_apple::callbacks::{action::on_action, HeldCallback};
use std::cell::RefCell;

thread_local! {
    static TRAYS: RefCell<Vec<Retained<NSStatusItem>>> = const { RefCell::new(Vec::new()) };
}

use perry_ffi::copy_string_from_raw as str_from_header;

fn get_tray(handle: i64) -> Option<Retained<NSStatusItem>> {
    TRAYS.with(|t| {
        let trays = t.borrow();
        let idx = (handle - 1) as usize;
        trays.get(idx).cloned()
    })
}

/// Create a tray icon. `icon_path_ptr` is a UTF-8 path to a PNG / icns;
/// pass empty string to leave the button label-only (a "●" placeholder).
pub fn create(icon_path_ptr: *const u8) -> i64 {
    let path = unsafe { str_from_header(icon_path_ptr) };
    let mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");
    unsafe {
        let bar = NSStatusBar::systemStatusBar();
        let item = bar.statusItemWithLength(NSVariableStatusItemLength);

        if let Some(button) = item.button(mtm) {
            if !path.is_empty() {
                let ns_path = NSString::from_str(&path);
                let image: Option<Retained<NSImage>> = msg_send![
                    NSImage::alloc(), initWithContentsOfFile: &*ns_path
                ];
                if let Some(image) = image {
                    // Status-bar icons should respect light/dark mode unless the
                    // user supplies a multi-color asset — set template by default.
                    image.setTemplate(true);
                    button.setImage(Some(&image));
                } else {
                    let title = NSString::from_str("●");
                    button.setTitle(&title);
                }
            } else {
                let title = NSString::from_str("●");
                button.setTitle(&title);
            }
        }

        TRAYS.with(|t| {
            let mut trays = t.borrow_mut();
            trays.push(item);
            trays.len() as i64
        })
    }
}

pub fn set_icon(handle: i64, icon_path_ptr: *const u8) {
    let path = unsafe { str_from_header(icon_path_ptr) };
    if path.is_empty() {
        return;
    }
    let mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");
    if let Some(item) = get_tray(handle) {
        unsafe {
            if let Some(button) = item.button(mtm) {
                let ns_path = NSString::from_str(&path);
                let image: Option<Retained<NSImage>> = msg_send![
                    NSImage::alloc(), initWithContentsOfFile: &*ns_path
                ];
                if let Some(image) = image {
                    image.setTemplate(true);
                    button.setImage(Some(&image));
                }
            }
        }
    }
}

pub fn set_tooltip(handle: i64, tooltip_ptr: *const u8) {
    let tooltip = unsafe { str_from_header(tooltip_ptr) };
    let mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");
    if let Some(item) = get_tray(handle) {
        let ns_tooltip = NSString::from_str(&tooltip);
        // NSStatusItem.setToolTip is deprecated since 10.10; the modern
        // surface routes through the button's toolTip property.
        if let Some(button) = item.button(mtm) {
            button.setToolTip(Some(&ns_tooltip));
        }
    }
}

pub fn attach_menu(tray_handle: i64, menu_handle: i64) {
    if let Some(item) = get_tray(tray_handle) {
        // Reuse the menu module's storage. NSStatusItem has a `menu` property
        // that auto-pops on click — no manual click handler needed.
        if let Some(menu) = crate::menu::get_menu_for_tray(menu_handle) {
            item.setMenu(Some(&menu));
        }
    }
}

pub fn on_click(tray_handle: i64, callback: f64) {
    let mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");
    if let Some(item) = get_tray(tray_handle) {
        unsafe {
            if let Some(button) = item.button(mtm) {
                let clicked = HeldCallback::new(callback);
                on_action(&button, move |_| clicked.call("tray onClick", None));
            }
        }
    }
}

pub fn destroy(handle: i64) {
    if let Some(item) = get_tray(handle) {
        let bar = NSStatusBar::systemStatusBar();
        bar.removeStatusItem(&item);
        // We deliberately keep the slot occupied so handle indices remain
        // stable (matches the Vec-based menu/widget pattern). A second call
        // to `setMenu`/`setIcon` on a destroyed handle is a no-op because
        // the item is no longer in the bar.
    }
}
