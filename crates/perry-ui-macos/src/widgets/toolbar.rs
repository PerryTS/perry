use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2_app_kit::NSApplication;
use objc2_foundation::{MainThreadMarker, NSString};
use perry_ui_apple::callbacks::{action::on_action, HeldCallback};
use std::cell::RefCell;

use perry_ffi::copy_string_from_raw as str_from_header;

struct ToolbarEntry {
    toolbar: Retained<AnyObject>,
    items: Vec<ToolbarItem>,
}

struct ToolbarItem {
    identifier: String,
    label: String,
    icon: String,
    callback: HeldCallback,
}

thread_local! {
    static TOOLBARS: RefCell<Vec<ToolbarEntry>> = const { RefCell::new(Vec::new()) };
}

/// Create a toolbar. Returns 1-based handle.
pub fn create() -> i64 {
    let _mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");
    unsafe {
        let toolbar_cls = AnyClass::get(c"NSToolbar").unwrap();
        let ident = NSString::from_str("PerryToolbar");
        let toolbar_ptr: *mut AnyObject = msg_send![toolbar_cls, alloc];
        let toolbar_ptr: *mut AnyObject = msg_send![toolbar_ptr, initWithIdentifier: &*ident];
        let toolbar = Retained::retain(toolbar_ptr).unwrap();
        let _: () = msg_send![&*toolbar, setDisplayMode: 1i64]; // NSToolbarDisplayModeIconAndLabel

        TOOLBARS.with(|t| {
            let mut toolbars = t.borrow_mut();
            toolbars.push(ToolbarEntry {
                toolbar,
                items: Vec::new(),
            });
            toolbars.len() as i64
        })
    }
}

/// Add an item to a toolbar.
pub fn add_item(toolbar_handle: i64, label_ptr: *const u8, icon_ptr: *const u8, callback: f64) {
    let label = unsafe { str_from_header(label_ptr) }.to_string();
    let icon = unsafe { str_from_header(icon_ptr) }.to_string();
    let identifier = format!("perry_toolbar_item_{}", label.replace(' ', "_"));

    TOOLBARS.with(|t| {
        let mut toolbars = t.borrow_mut();
        let idx = (toolbar_handle - 1) as usize;
        if idx < toolbars.len() {
            toolbars[idx].items.push(ToolbarItem {
                identifier,
                label,
                icon,
                callback: HeldCallback::new(callback),
            });
        }
    });
}

/// Attach a toolbar to the key window.
pub fn attach(toolbar_handle: i64) {
    let mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");
    let app = NSApplication::sharedApplication(mtm);

    TOOLBARS.with(|t| {
        let toolbars = t.borrow();
        let idx = (toolbar_handle - 1) as usize;
        if idx < toolbars.len() {
            unsafe {
                let toolbar = &toolbars[idx].toolbar;

                // Create toolbar items and add them
                for item_info in &toolbars[idx].items {
                    let item_id = NSString::from_str(&item_info.identifier);
                    let item_cls = AnyClass::get(c"NSToolbarItem").unwrap();
                    let item_ptr: *mut AnyObject = msg_send![item_cls, alloc];
                    let item_ptr: *mut AnyObject = msg_send![item_ptr, initWithItemIdentifier: &*item_id];
                    let item = Retained::retain(item_ptr).unwrap();

                    let ns_label = NSString::from_str(&item_info.label);
                    let _: () = msg_send![&*item, setLabel: &*ns_label];

                    // Set SF Symbol image if available
                    if !item_info.icon.is_empty() {
                        let ns_icon = NSString::from_str(&item_info.icon);
                        let image_cls = AnyClass::get(c"NSImage").unwrap();
                        let image: *mut AnyObject = msg_send![image_cls, imageWithSystemSymbolName: &*ns_icon, accessibilityDescription: std::ptr::null::<AnyObject>()];
                        if !image.is_null() {
                            let _: () = msg_send![&*item, setImage: image];
                        }
                    }

                    let clicked = item_info.callback.clone();
                    on_action(&item, move |_| clicked.call("toolbar item", None));

                    // Insert item into toolbar
                    let _: () = msg_send![&**toolbar, insertItemWithItemIdentifier: &*item_id, atIndex: 0i64];
                }

                if let Some(key_window) = app.keyWindow() {
                    let _: () = msg_send![&*key_window, setToolbar: &**toolbar];
                }
            }
        }
    });
}
