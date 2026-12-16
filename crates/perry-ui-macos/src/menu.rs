use objc2::rc::Retained;
use objc2::runtime::Sel;
use objc2::{msg_send, MainThreadOnly};
use objc2_app_kit::{NSEventModifierFlags, NSMenu, NSMenuItem};
use objc2_foundation::{MainThreadMarker, NSString};
use perry_ui::menu::Shortcut;
use perry_ui_apple::callbacks::{action::on_action, HeldCallback};
use std::cell::RefCell;

thread_local! {
    static MENUS: RefCell<Vec<Retained<NSMenu>>> = const { RefCell::new(Vec::new()) };
    static MENUBARS: RefCell<Vec<Retained<NSMenu>>> = const { RefCell::new(Vec::new()) };
    /// Pending user menu bar to install during app_run (set by menubar_attach).
    pub(crate) static PENDING_USER_MENUBAR: RefCell<Option<Retained<NSMenu>>> = const { RefCell::new(None) };
}

use perry_ffi::copy_string_from_raw as str_from_header;

/// Create a new context menu. Returns menu handle (1-based).
pub fn create() -> i64 {
    let mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");
    let menu = NSMenu::new(mtm);
    MENUS.with(|m| {
        let mut menus = m.borrow_mut();
        menus.push(menu);
        menus.len() as i64
    })
}

/// Get a menu by handle. Public re-export for the tray module (issue #490)
/// so `trayAttachMenu` can call `NSStatusItem.setMenu:` with a menu the
/// user built via `menuCreate`/`menuAddItem`.
pub fn get_menu_for_tray(handle: i64) -> Option<Retained<NSMenu>> {
    get_menu(handle)
}

/// Get a menu by handle.
fn get_menu(handle: i64) -> Option<Retained<NSMenu>> {
    MENUS.with(|m| {
        let menus = m.borrow();
        let idx = (handle - 1) as usize;
        menus.get(idx).cloned()
    })
}

/// Add an item to a menu with a title and callback.
pub fn add_item(menu_handle: i64, title_ptr: *const u8, callback: f64) {
    append_item(menu_handle, title_ptr, callback, "");
}

/// Add an item to a menu with a title, callback, and keyboard shortcut.
pub fn add_item_with_shortcut(
    menu_handle: i64,
    title_ptr: *const u8,
    callback: f64,
    shortcut_ptr: *const u8,
) {
    let shortcut = unsafe { str_from_header(shortcut_ptr) };
    append_item(menu_handle, title_ptr, callback, &shortcut);
}

fn append_item(menu_handle: i64, title_ptr: *const u8, callback: f64, shortcut: &str) {
    let Some(menu) = get_menu(menu_handle) else {
        return;
    };
    let mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");
    let title = NSString::from_str(&unsafe { str_from_header(title_ptr) });
    let (key, modifiers) = key_equivalent(shortcut);
    let clicked = HeldCallback::new(callback);
    unsafe {
        let item = NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &title,
            None,
            &key,
        );
        item.setKeyEquivalentModifierMask(modifiers);
        on_action(&item, move |_| clicked.call("menu item", None));
        menu.addItem(&item);
    }
    perry_ui::geisterhand::register_menu_item(menu_handle, callback, title_ptr, shortcut);
}

/// Remove all items from a menu.
pub fn clear(menu_handle: i64) {
    if let Some(menu) = get_menu(menu_handle) {
        menu.removeAllItems();
    }
}

/// Add a separator item to a menu.
pub fn add_separator(menu_handle: i64) {
    if let Some(menu) = get_menu(menu_handle) {
        let mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");
        let sep = NSMenuItem::separatorItem(mtm);
        menu.addItem(&sep);
    }
}

/// Add a submenu to a menu.
pub fn add_submenu(menu_handle: i64, title_ptr: *const u8, submenu_handle: i64) {
    let title = unsafe { str_from_header(title_ptr) };
    if let (Some(menu), Some(submenu)) = (get_menu(menu_handle), get_menu(submenu_handle)) {
        let mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");
        let ns_title = NSString::from_str(&title);
        let empty_key = NSString::from_str("");
        unsafe {
            let item = NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &ns_title,
                None,
                &empty_key,
            );
            // Set the submenu's title to match
            submenu.setTitle(&ns_title);
            item.setSubmenu(Some(&submenu));
            menu.addItem(&item);
        }
    }
}

/// Create a new menu bar. Returns bar handle (1-based).
pub fn menubar_create() -> i64 {
    let mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");
    let menu = NSMenu::new(mtm);
    MENUBARS.with(|m| {
        let mut bars = m.borrow_mut();
        bars.push(menu);
        bars.len() as i64
    })
}

/// Get a menu bar by handle.
fn get_menubar(handle: i64) -> Option<Retained<NSMenu>> {
    MENUBARS.with(|m| {
        let bars = m.borrow();
        let idx = (handle - 1) as usize;
        bars.get(idx).cloned()
    })
}

/// Add a menu to the menu bar with a title.
pub fn menubar_add_menu(bar_handle: i64, title_ptr: *const u8, menu_handle: i64) {
    let title = unsafe { str_from_header(title_ptr) };
    if let (Some(bar), Some(menu)) = (get_menubar(bar_handle), get_menu(menu_handle)) {
        let mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");
        let ns_title = NSString::from_str(&title);
        let empty_key = NSString::from_str("");
        unsafe {
            let item = NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &ns_title,
                None,
                &empty_key,
            );
            // Set the menu's title so it displays correctly in the bar
            menu.setTitle(&ns_title);
            item.setSubmenu(Some(&menu));
            bar.addItem(&item);
        }
    }
}

/// Attach a menu bar to the application, replacing the default menu bar.
/// Stores bar as pending so app_run() can install it instead of the default.
pub fn menubar_attach(bar_handle: i64) {
    if let Some(bar) = get_menubar(bar_handle) {
        PENDING_USER_MENUBAR.with(|p| {
            *p.borrow_mut() = Some(bar);
        });
    }
}

/// Add a menu item with a standard action selector and nil target.
/// Used for Edit menu items (Copy, Paste, Cut, Undo, Redo, Select All) so that
/// macOS routes them through the responder chain to the first responder.
pub fn add_standard_action(
    menu_handle: i64,
    title_ptr: *const u8,
    selector_ptr: *const u8,
    shortcut_ptr: *const u8,
) {
    let title = unsafe { str_from_header(title_ptr) };
    let selector_name = unsafe { str_from_header(selector_ptr) };
    let shortcut_str = unsafe { str_from_header(shortcut_ptr) };
    let (key, flags) = key_equivalent(&shortcut_str);

    if let Some(menu) = get_menu(menu_handle) {
        let mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");
        let ns_title = NSString::from_str(&title);
        // Create a CString for the selector name
        let sel_cstr = std::ffi::CString::new(selector_name).expect("invalid selector");
        unsafe {
            let item = NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &ns_title,
                Some(Sel::register(&sel_cstr)),
                &key,
            );
            item.setKeyEquivalentModifierMask(flags);
            // target = nil → macOS sends action to first responder
            menu.addItem(&item);
        }
    }
}

/// Set a context menu on a widget. Right-click will show this menu.
pub fn set_context_menu(widget_handle: i64, menu_handle: i64) {
    if let (Some(view), Some(menu)) = (
        crate::widgets::get_widget(widget_handle),
        get_menu(menu_handle),
    ) {
        unsafe {
            let _: () = msg_send![&*view, setMenu: &*menu];
        }
    }
}

/// The key and the modifiers of a shortcut, both empty when there is none.
fn key_equivalent(shortcut: &str) -> (Retained<NSString>, NSEventModifierFlags) {
    let shortcut = Shortcut::parse(shortcut).unwrap_or_default();
    let flags = [
        (shortcut.command, NSEventModifierFlags::Command),
        (shortcut.shift, NSEventModifierFlags::Shift),
        (shortcut.option, NSEventModifierFlags::Option),
        (shortcut.control, NSEventModifierFlags::Control),
    ];
    let held = flags
        .into_iter()
        .filter_map(|(held, flag)| held.then_some(flag));
    (NSString::from_str(&shortcut.key), held.collect())
}
