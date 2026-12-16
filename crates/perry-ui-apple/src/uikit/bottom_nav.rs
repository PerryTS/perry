//! Issue #553 — `BottomNavigation` on UIKit: a UITabBar. `tabbar` is one whose icons come from
//! the labels.

use crate::callbacks::{call_later, HeldCallback};
use crate::widgets::keep_alive;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, define_class, msg_send, AnyThread, DefinedClass};
use objc2_foundation::{MainThreadMarker, NSArray, NSObject, NSString};
use objc2_ui_kit::{UITabBar, UITabBarItem, UIView};
use perry_ffi::copy_string_from_raw as str_from_header;

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "PerryTabBarDelegate"]
    #[ivars = HeldCallback]
    struct PerryTabBarDelegate;

    impl PerryTabBarDelegate {
        #[unsafe(method(tabBar:didSelectItem:))]
        fn did_select_item(&self, _bar: &AnyObject, item: &UITabBarItem) {
            let callback = self.ivars().clone();
            call_later("tab bar onSelect", callback, Some(item.tag() as f64));
        }
    }
);

/// Create a UITabBar. Items are added with `add_item`.
pub fn create(on_select: f64) -> i64 {
    let _mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");
    unsafe {
        let delegate = PerryTabBarDelegate::alloc().set_ivars(HeldCallback::new(on_select));
        let delegate: Retained<PerryTabBarDelegate> = msg_send![super(delegate), init];
        let bar: Retained<UIView> = msg_send![class!(UITabBar), new];
        let _: () = msg_send![&*bar, setDelegate: &*delegate];
        keep_alive(&bar, &delegate);
        super::register_widget(bar)
    }
}

/// The bar of a handle and its items, in order.
fn items(handle: i64) -> Option<(Retained<UITabBar>, Vec<Retained<UITabBarItem>>)> {
    let bar = super::get_widget(handle)?.downcast::<UITabBar>().ok()?;
    let items = bar.items().map_or_else(Vec::new, |items| items.to_vec());
    Some((bar, items))
}

fn item(handle: i64, index: i64) -> Option<(Retained<UITabBar>, Retained<UITabBarItem>)> {
    let (bar, items) = items(handle)?;
    let item = items.into_iter().nth(usize::try_from(index).ok()?)?;
    Some((bar, item))
}

/// Add an item with an SF Symbol icon and a label.
pub fn add_item(handle: i64, icon_ptr: *const u8, label_ptr: *const u8) {
    let icon = unsafe { str_from_header(icon_ptr) };
    let label = unsafe { str_from_header(label_ptr) };
    add(handle, &icon, &label);
}

pub(super) fn add(handle: i64, icon: &str, label: &str) {
    let Some((bar, mut items)) = items(handle) else {
        return;
    };
    let icon = NSString::from_str(icon);
    let label = NSString::from_str(label);
    let item = unsafe {
        let image: Option<Retained<AnyObject>> =
            msg_send![class!(UIImage), systemImageNamed: &*icon];
        msg_send![
            msg_send![class!(UITabBarItem), alloc],
            initWithTitle: &*label,
            image: image.as_deref(),
            tag: items.len() as isize
        ]
    };
    items.push(item);
    bar.setItems_animated(Some(&NSArray::from_retained_slice(&items)), false);
}

/// Set or clear the badge string on an item. Empty string clears.
pub fn set_badge(handle: i64, index: i64, badge_ptr: *const u8) {
    let badge = unsafe { str_from_header(badge_ptr) };
    if let Some((_, item)) = item(handle, index) {
        let badge = (!badge.is_empty()).then(|| NSString::from_str(&badge));
        item.setBadgeValue(badge.as_deref());
    }
}

/// Issue #706 — override the active tab's icon/label tint.
/// Maps to UITabBar.tintColor (RGBA 0.0-1.0).
pub fn set_tint_color(handle: i64, r: f64, g: f64, b: f64, a: f64) {
    let _mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");
    let Some(bar) = super::get_widget(handle) else {
        return;
    };
    unsafe {
        let color: Retained<AnyObject> = msg_send![
            objc2::runtime::AnyClass::get(c"UIColor").unwrap(),
            colorWithRed: r as objc2_core_foundation::CGFloat,
            green: g as objc2_core_foundation::CGFloat,
            blue: b as objc2_core_foundation::CGFloat,
            alpha: a as objc2_core_foundation::CGFloat
        ];
        let _: () = msg_send![&*bar, setTintColor: &*color];
    }
}

/// Issue #706 — override the unselected items' tint.
/// Maps to UITabBar.unselectedItemTintColor (RGBA 0.0-1.0).
pub fn set_unselected_tint_color(handle: i64, r: f64, g: f64, b: f64, a: f64) {
    let _mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");
    let Some(bar) = super::get_widget(handle) else {
        return;
    };
    unsafe {
        let color: Retained<AnyObject> = msg_send![
            objc2::runtime::AnyClass::get(c"UIColor").unwrap(),
            colorWithRed: r as objc2_core_foundation::CGFloat,
            green: g as objc2_core_foundation::CGFloat,
            blue: b as objc2_core_foundation::CGFloat,
            alpha: a as objc2_core_foundation::CGFloat
        ];
        let _: () = msg_send![&*bar, setUnselectedItemTintColor: &*color];
    }
}

/// Programmatically select a tab. Does NOT fire the on-select callback.
pub fn set_selected(handle: i64, index: i64) {
    if let Some((bar, item)) = item(handle, index) {
        bar.setSelectedItem(Some(&item));
    }
}
