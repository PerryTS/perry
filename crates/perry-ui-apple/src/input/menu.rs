//! The menu bar of iPadOS. On an iPhone its shortcuts work with a hardware keyboard.

use std::cell::Cell;
use std::ptr::null;
use std::sync::atomic::{AtomicU32, Ordering};

use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2::sel;
use objc2_foundation::{NSArray, NSString};
use perry_ui::menu::{self, Action, Item, Shortcut};

pub use perry_ui::menu::{
    add_item, add_item_with_shortcut, add_separator, add_submenu, clear, create, menubar_add_menu,
    menubar_create,
};

/// `UIMenuOptionsDisplayInline`: a group between separators.
const DISPLAY_INLINE: usize = 1;

thread_local! {
    static ATTACHED: Cell<i64> = const { Cell::new(0) };
}

pub fn menubar_attach(bar: i64) {
    ATTACHED.set(bar);
    menu::on_change(rebuild);
    rebuild();
}

/// Ask UIKit to call `build_menubar_for_builder` again.
fn rebuild() {
    if let Some(class) = AnyClass::get(c"UIMenuSystem") {
        unsafe {
            let system: *mut AnyObject = msg_send![class, mainSystem];
            if !system.is_null() {
                let _: () = msg_send![system, setNeedsRebuild];
            }
        }
    }
}

/// Not implemented: it needs a `UIContextMenuInteraction`.
pub fn set_context_menu(_widget: i64, _menu: i64) {}

/// `buildMenuWithBuilder:` of the application delegate. UIKit asks no view controller for the
/// main menu, and only iOS has one.
///
/// # Safety
/// `builder` is the live `UIMenuBuilder` that UIKit passed to the application delegate, and
/// the caller is on the main thread.
pub unsafe fn build_menubar_for_builder(builder: *mut AnyObject) {
    #[link(name = "UIKit", kind = "framework")]
    unsafe extern "C" {
        static UIMenuRoot: &'static NSString;
    }
    for (title, handle) in menu::bar(ATTACHED.get()) {
        if let Some(menu) = ui_menu(&title, handle) {
            let _: () =
                msg_send![builder, insertChildMenu: &*menu, atEndOfMenuForIdentifier: UIMenuRoot];
        }
    }
}

/// `perryMenuAction:` of the root controller.
///
/// # Safety
/// `sender` is the live `UICommand` that UIKit passed to the action, and the caller is on the
/// main thread.
pub unsafe fn dispatch_menu_action(sender: *mut AnyObject) {
    let property: Option<Retained<AnyObject>> = msg_send![sender, propertyList];
    let Some(property) = property.and_then(|property| property.downcast::<NSString>().ok()) else {
        return;
    };
    let property = property.to_string();
    if let Some(id) = property.split('/').next().and_then(|id| id.parse().ok()) {
        menu::run(id);
    }
}

/// `None` for a menu without items.
unsafe fn ui_menu(title: &str, handle: i64) -> Option<Retained<AnyObject>> {
    let mut groups = vec![Vec::new()];
    for item in menu::items(handle) {
        let element = match item {
            Item::Action(action) => Some(command(&action)),
            Item::Submenu { title, menu } => ui_menu(&title, menu),
            Item::Separator => {
                groups.push(Vec::new());
                None
            }
        };
        groups.last_mut()?.extend(element);
    }
    groups.retain(|group| !group.is_empty());
    let children = if groups.len() == 1 {
        groups.pop()?
    } else {
        let inline = |group: &Vec<_>| menu_with_children("", DISPLAY_INLINE, group);
        groups.iter().map(inline).collect()
    };
    (!children.is_empty()).then(|| menu_with_children(title, 0, &children))
}

unsafe fn menu_with_children(
    title: &str,
    options: usize,
    children: &[Retained<AnyObject>],
) -> Retained<AnyObject> {
    msg_send![
        AnyClass::get(c"UIMenu").unwrap(),
        menuWithTitle: &*NSString::from_str(title),
        image: null::<AnyObject>(),
        identifier: null::<AnyObject>(),
        options: options,
        children: &*NSArray::from_retained_slice(children)
    ]
}

unsafe fn command(action: &Action) -> Retained<AnyObject> {
    static BUILT: AtomicU32 = AtomicU32::new(0);
    // UIKit refuses two equal commands, and a menu can be in two places.
    let unique = BUILT.fetch_add(1, Ordering::Relaxed);
    let property = NSString::from_str(&format!("{}/{unique}", action.id));
    let title = NSString::from_str(&action.title);
    let selector = sel!(perryMenuAction:);
    let image = null::<AnyObject>();
    match &action.shortcut {
        Some(shortcut) => msg_send![
            AnyClass::get(c"UIKeyCommand").unwrap(),
            commandWithTitle: &*title,
            image: image,
            action: selector,
            input: &*NSString::from_str(&shortcut.key),
            modifierFlags: modifier_flags(shortcut),
            propertyList: &*property
        ],
        None => msg_send![
            AnyClass::get(c"UICommand").unwrap(),
            commandWithTitle: &*title,
            image: image,
            action: selector,
            propertyList: &*property
        ],
    }
}

/// `UIKeyModifierFlags`.
fn modifier_flags(shortcut: &Shortcut) -> isize {
    [
        (shortcut.shift, 1 << 17),
        (shortcut.control, 1 << 18),
        (shortcut.option, 1 << 19),
        (shortcut.command, 1 << 20),
    ]
    .into_iter()
    .filter_map(|(held, flag)| held.then_some(flag))
    .sum()
}
