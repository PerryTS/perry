//! Issue #553 — `BottomNavigation` on iOS using UITabBar.
//!
//! Distinct from the existing `tabbar.rs` (legacy, simpler API) — this
//! widget exposes the BottomNavigation surface from the issue: items
//! described as `{icon, label, badge?}` with a reactive selectedIndex
//! and an onSelect callback. Both can coexist.

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, AnyThread, DefinedClass};
use objc2_foundation::{MainThreadMarker, NSObject, NSString};
use objc2_ui_kit::UIView;
use std::cell::RefCell;
use std::collections::HashMap;

unsafe extern "C" {
    fn js_closure_call1(closure: *const u8, this: perry_ffi::JsThis, arg: f64) -> f64;
    fn js_nanbox_get_pointer(value: f64) -> i64;
    static _dispatch_main_q: std::ffi::c_void;
    fn dispatch_async_f(
        queue: *const std::ffi::c_void,
        context: *mut std::ffi::c_void,
        work: unsafe extern "C" fn(*mut std::ffi::c_void),
    );
}

use perry_ffi::copy_string_from_raw as str_from_header;

struct BottomNavState {
    items: Vec<*mut AnyObject>,
    on_select: f64,
}

thread_local! {
    static STATES: RefCell<HashMap<i64, BottomNavState>> = RefCell::new(HashMap::new());
    static DELEGATE_TO_HANDLE: RefCell<HashMap<usize, i64>> = RefCell::new(HashMap::new());
}

pub(crate) fn scan_visionos_bottom_nav_gc_roots(visitor: &mut perry_ffi::GcRootVisitor<'_>) {
    STATES.with(|states| {
        for state in states.borrow_mut().values_mut() {
            visitor.visit_nanbox_f64_slot(&mut state.on_select);
        }
    });
}

pub struct PerryBottomNavDelegateIvars {
    key: std::cell::Cell<usize>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "PerryBottomNavDelegate"]
    #[ivars = PerryBottomNavDelegateIvars]
    pub struct PerryBottomNavDelegate;

    impl PerryBottomNavDelegate {
        #[unsafe(method(tabBar:didSelectItem:))]
        fn tab_bar_did_select_item(&self, _tab_bar: &AnyObject, item: &AnyObject) {
            let tag: i64 = unsafe { msg_send![item, tag] };
            let key = self.ivars().key.get();
            let handle = DELEGATE_TO_HANDLE.with(|m| m.borrow().get(&key).copied().unwrap_or(0));
            if handle == 0 { return; }
            let on_select = STATES.with(|s| {
                s.borrow().get(&handle).map(|st| st.on_select).unwrap_or(0.0)
            });
            if on_select != 0.0 {
                let pkg = Box::new((on_select, tag));
                unsafe {
                    dispatch_async_f(
                        &_dispatch_main_q as *const _ as *const std::ffi::c_void,
                        Box::into_raw(pkg) as *mut std::ffi::c_void,
                        trampoline,
                    );
                }
            }
        }
    }
);

impl PerryBottomNavDelegate {
    fn new() -> Retained<Self> {
        let this = Self::alloc().set_ivars(PerryBottomNavDelegateIvars {
            key: std::cell::Cell::new(0),
        });
        unsafe { msg_send![super(this), init] }
    }
}

unsafe extern "C" fn trampoline(ctx: *mut std::ffi::c_void) {
    let _ = std::panic::catch_unwind(|| {
        let pkg = Box::from_raw(ctx as *mut (f64, i64));
        let (closure, idx) = *pkg;
        let ptr = js_nanbox_get_pointer(closure) as *const u8;
        js_closure_call1(ptr, perry_ffi::JsThis::UNDEFINED, idx as f64);
    });
}

/// Create a BottomNavigation bar (UITabBar). Items added via `add_item`.
pub fn create(on_select: f64) -> i64 {
    let _mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");
    unsafe {
        let cls = objc2::runtime::AnyClass::get(c"UITabBar").unwrap();
        let bar: *mut AnyObject = msg_send![cls, alloc];
        let bar: *mut AnyObject = msg_send![bar, init];

        let delegate = PerryBottomNavDelegate::new();
        let key = Retained::as_ptr(&delegate) as usize;
        delegate.ivars().key.set(key);
        let _: () = msg_send![bar, setDelegate: &*delegate];
        std::mem::forget(delegate);

        let view: Retained<UIView> = Retained::retain(bar as *mut UIView).unwrap();
        let handle = super::register_widget(view);

        DELEGATE_TO_HANDLE.with(|m| {
            m.borrow_mut().insert(key, handle);
        });
        STATES.with(|s| {
            s.borrow_mut().insert(
                handle,
                BottomNavState {
                    items: Vec::new(),
                    on_select,
                },
            );
        });
        handle
    }
}

/// Add an item with an SF Symbol icon and a label.
pub fn add_item(handle: i64, icon_ptr: *const u8, label_ptr: *const u8) {
    let icon = unsafe { str_from_header(icon_ptr) };
    let label = unsafe { str_from_header(label_ptr) };
    let _mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");

    let tab_index = STATES.with(|s| {
        s.borrow()
            .get(&handle)
            .map(|st| st.items.len() as i64)
            .unwrap_or(0)
    });

    unsafe {
        let img_cls = objc2::runtime::AnyClass::get(c"UIImage").unwrap();
        let ns_icon = NSString::from_str(&icon);
        let image: *mut AnyObject = msg_send![img_cls, systemImageNamed: &*ns_icon];

        let item_cls = objc2::runtime::AnyClass::get(c"UITabBarItem").unwrap();
        let item: *mut AnyObject = msg_send![item_cls, alloc];
        let ns_title = NSString::from_str(&label);
        let item: *mut AnyObject = msg_send![
            item,
            initWithTitle: &*ns_title,
            image: image,
            tag: tab_index
        ];

        STATES.with(|s| {
            if let Some(state) = s.borrow_mut().get_mut(&handle) {
                state.items.push(item);
                if let Some(bar) = super::get_widget(handle) {
                    let arr_cls = objc2::runtime::AnyClass::get(c"NSMutableArray").unwrap();
                    let arr: *mut AnyObject =
                        msg_send![arr_cls, arrayWithCapacity: state.items.len()];
                    for &it in &state.items {
                        let _: () = msg_send![arr, addObject: it];
                    }
                    let _: () = msg_send![&*bar, setItems: arr, animated: false];
                }
            }
        });
    }
}

/// Set or clear the badge string on an item. Empty string clears.
pub fn set_badge(handle: i64, index: i64, badge_ptr: *const u8) {
    let badge = unsafe { str_from_header(badge_ptr) };
    let _mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");
    STATES.with(|s| {
        let state_ref = s.borrow();
        let Some(state) = state_ref.get(&handle) else {
            return;
        };
        let Some(&item) = state.items.get(index as usize) else {
            return;
        };
        unsafe {
            let badge_value: *const AnyObject = if badge.is_empty() {
                std::ptr::null()
            } else {
                let ns_badge = NSString::from_str(&badge);
                Retained::into_raw(ns_badge) as *const AnyObject
            };
            let _: () = msg_send![item, setBadgeValue: badge_value];
        }
    });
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
    STATES.with(|s| {
        let state_ref = s.borrow();
        let Some(state) = state_ref.get(&handle) else {
            return;
        };
        let Some(&item) = state.items.get(index as usize) else {
            return;
        };
        if let Some(bar) = super::get_widget(handle) {
            unsafe {
                let _: () = msg_send![&*bar, setSelectedItem: item];
            }
        }
    });
}
