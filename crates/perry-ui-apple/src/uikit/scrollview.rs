use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{define_class, msg_send, AnyThread, DefinedClass};
use objc2_core_foundation::CGPoint;
use objc2_foundation::NSObject;
use objc2_ui_kit::{UIScrollView, UIView};
use std::cell::RefCell;
use std::collections::HashMap;

use super::scroll_mutation_gate::ScrollMutationGate;

unsafe extern "C" {
    fn js_closure_call0(closure: *const u8, this: perry_ffi::JsThis) -> f64;
    fn js_nanbox_get_pointer(value: f64) -> i64;
    static _dispatch_main_q: std::ffi::c_void;
    fn dispatch_async_f(
        queue: *const std::ffi::c_void,
        context: *mut std::ffi::c_void,
        work: unsafe extern "C" fn(*mut std::ffi::c_void),
    );
}

/// Queue `deliver` for the next main-queue turn. It gets the scroll view's handle and
/// reads the callback itself: a GC before that turn may move the closure.
fn deliver_later(scroll_handle: i64, deliver: unsafe extern "C" fn(*mut std::ffi::c_void)) {
    unsafe {
        dispatch_async_f(
            &_dispatch_main_q as *const _ as *const std::ffi::c_void,
            scroll_handle as *mut std::ffi::c_void,
            deliver,
        );
    }
}

unsafe extern "C" fn deliver_refresh(scroll_handle: *mut std::ffi::c_void) {
    call(REFRESH_CALLBACKS.with_borrow(|c| c.get(&(scroll_handle as i64)).copied()));
}

unsafe extern "C" fn deliver_scroll_end(scroll_handle: *mut std::ffi::c_void) {
    call(SCROLL_END_STATES.with_borrow(|s| Some(s.get(&(scroll_handle as i64))?.closure)));
}

fn call(callback: Option<f64>) {
    let Some(callback) = callback else {
        return;
    };
    let _ = std::panic::catch_unwind(|| unsafe {
        let closure = js_nanbox_get_pointer(callback) as *const u8;
        js_closure_call0(closure, perry_ffi::JsThis::UNDEFINED);
    });
}

/// Drop the callbacks of a scroll view that goes away. UIKit may not report the end of its
/// scroll, and an open one holds the runtime pump.
pub(super) fn release(scroll_handle: i64) {
    end_touch_scroll(scroll_handle);
    REFRESH_CALLBACKS.with_borrow_mut(|c| c.remove(&scroll_handle));
    SCROLL_END_STATES.with_borrow_mut(|s| s.remove(&scroll_handle));
}

thread_local! {
    static REFRESH_CALLBACKS: RefCell<HashMap<i64, f64>> = RefCell::new(HashMap::new());
}

pub fn scan_scrollview_gc_roots(visitor: &mut perry_ffi::GcRootVisitor<'_>) {
    REFRESH_CALLBACKS.with(|callbacks| {
        for callback in callbacks.borrow_mut().values_mut() {
            visitor.visit_nanbox_f64_slot(callback);
        }
    });
    SCROLL_END_STATES.with(|states| {
        for state in states.borrow_mut().values_mut() {
            visitor.visit_nanbox_f64_slot(&mut state.closure);
        }
    });
}

pub struct PerryRefreshTargetIvars {
    scroll_handle: i64,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "PerryRefreshTarget"]
    #[ivars = PerryRefreshTargetIvars]
    pub struct PerryRefreshTarget;

    impl PerryRefreshTarget {
        #[unsafe(method(handleRefresh:))]
        fn handle_refresh(&self, _sender: &AnyObject) {
            deliver_later(self.ivars().scroll_handle, deliver_refresh);
        }
    }
);

impl PerryRefreshTarget {
    fn new(scroll_handle: i64) -> Retained<Self> {
        let this = Self::alloc().set_ivars(PerryRefreshTargetIvars { scroll_handle });
        unsafe { msg_send![super(this), init] }
    }
}

/// Create a UIScrollView. Returns widget handle.
pub fn create() -> i64 {
    unsafe {
        let scroll: Retained<UIScrollView> =
            msg_send![objc2::runtime::AnyClass::get(c"UIScrollView").unwrap(), new];
        let _: () = msg_send![&*scroll, setTranslatesAutoresizingMaskIntoConstraints: false];
        // Disable touch delay to avoid iOS 26 crash in
        // UIGestureRecognizer _delayTouchesForEvent:inPhase:
        let _: () = msg_send![&*scroll, setDelaysContentTouches: false];
        // Dismiss keyboard when user scrolls (UIScrollViewKeyboardDismissModeOnDrag = 1)
        let _: () = msg_send![&*scroll, setKeyboardDismissMode: 1i64];
        // Automatically adjust content inset for safe area (status bar, home indicator)
        // UIScrollViewContentInsetAdjustmentAlways = 2
        let _: () = msg_send![&*scroll, setContentInsetAdjustmentBehavior: 2i64];

        let view: Retained<UIView> = Retained::cast_unchecked(scroll);
        let handle = super::register_widget(view);
        install_scroll_delegate(handle);
        #[cfg(feature = "geisterhand")]
        {
            unsafe extern "C" {
                fn perry_geisterhand_register(h: i64, wt: u8, ck: u8, cb: f64, lbl: *const u8);
            }
            unsafe {
                perry_geisterhand_register(handle, 8, 0, 0.0, std::ptr::null());
            }
        }
        handle
    }
}

/// Set both x and y scroll offsets. Used by geisterhand for programmatic scrolling.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_scroll_set_offset(scroll_handle: i64, x: f64, y: f64) {
    if let Some(scroll_view) = super::get_widget(scroll_handle) {
        unsafe {
            use objc2_core_foundation::CGPoint;
            let point = CGPoint { x, y };
            let _: () = objc2::msg_send![&*scroll_view, setContentOffset: point, animated: false];
        }
    }
}

/// Set the content child of a UIScrollView.
pub fn set_child(scroll_handle: i64, child_handle: i64) {
    if let (Some(scroll_view), Some(child)) = (
        super::get_widget(scroll_handle),
        super::get_widget(child_handle),
    ) {
        unsafe {
            // Add child as subview of the scroll view
            scroll_view.addSubview(&child);

            // Pin child to scroll view's content layout guide
            let content_guide: *const objc2::runtime::AnyObject =
                msg_send![&*scroll_view, contentLayoutGuide];

            let child_leading: *const objc2::runtime::AnyObject = msg_send![&*child, leadingAnchor];
            let child_trailing: *const objc2::runtime::AnyObject =
                msg_send![&*child, trailingAnchor];
            let child_top: *const objc2::runtime::AnyObject = msg_send![&*child, topAnchor];
            let child_bottom: *const objc2::runtime::AnyObject = msg_send![&*child, bottomAnchor];

            let guide_leading: *const objc2::runtime::AnyObject =
                msg_send![content_guide, leadingAnchor];
            let guide_trailing: *const objc2::runtime::AnyObject =
                msg_send![content_guide, trailingAnchor];
            let guide_top: *const objc2::runtime::AnyObject = msg_send![content_guide, topAnchor];
            let guide_bottom: *const objc2::runtime::AnyObject =
                msg_send![content_guide, bottomAnchor];

            let c1: Retained<objc2::runtime::AnyObject> =
                msg_send![child_leading, constraintEqualToAnchor: guide_leading];
            let c2: Retained<objc2::runtime::AnyObject> =
                msg_send![child_trailing, constraintEqualToAnchor: guide_trailing];
            let c3: Retained<objc2::runtime::AnyObject> =
                msg_send![child_top, constraintEqualToAnchor: guide_top];
            let c4: Retained<objc2::runtime::AnyObject> =
                msg_send![child_bottom, constraintEqualToAnchor: guide_bottom];

            let _: () = msg_send![&*c1, setActive: true];
            let _: () = msg_send![&*c2, setActive: true];
            let _: () = msg_send![&*c3, setActive: true];
            let _: () = msg_send![&*c4, setActive: true];

            // Match width to scroll view's frame layout guide
            let frame_guide: *const objc2::runtime::AnyObject =
                msg_send![&*scroll_view, frameLayoutGuide];
            let child_width: *const objc2::runtime::AnyObject = msg_send![&*child, widthAnchor];
            let frame_width: *const objc2::runtime::AnyObject = msg_send![frame_guide, widthAnchor];
            let cw: Retained<objc2::runtime::AnyObject> =
                msg_send![child_width, constraintEqualToAnchor: frame_width];
            let _: () = msg_send![&*cw, setActive: true];
        }
    }
}

/// Get the vertical scroll offset (contentOffset.y).
pub fn get_offset(scroll_handle: i64) -> f64 {
    if let Some(scroll_view) = super::get_widget(scroll_handle) {
        unsafe {
            let offset: CGPoint = msg_send![&*scroll_view, contentOffset];
            offset.y
        }
    } else {
        0.0
    }
}

/// Set the scroll offset to (x, y). Used to restore scroll position across
/// rebuilds, so it must not animate.
pub fn set_offset(scroll_handle: i64, x: f64, y: f64) {
    if let Some(scroll_view) = super::get_widget(scroll_handle) {
        unsafe {
            let point = CGPoint::new(x, y);
            let _: () = msg_send![&*scroll_view, setContentOffset: point, animated: false];
        }
    }
}

/// Attach a UIRefreshControl to a UIScrollView. The callback is invoked when the user pulls to refresh.
pub fn set_refresh_control(scroll_handle: i64, callback: f64) {
    if let Some(scroll_view) = super::get_widget(scroll_handle) {
        unsafe {
            let target = PerryRefreshTarget::new(scroll_handle);
            REFRESH_CALLBACKS.with_borrow_mut(|c| c.insert(scroll_handle, callback));

            let sel = Sel::register(c"handleRefresh:");
            let rc_cls = objc2::runtime::AnyClass::get(c"UIRefreshControl").unwrap();
            let rc: Retained<AnyObject> = msg_send![rc_cls, new];
            let _: () =
                msg_send![&*rc, addTarget: &*target, action: sel, forControlEvents: 1u64 << 12]; // UIControlEventValueChanged
            let _: () = msg_send![&*scroll_view, setRefreshControl: &*rc];

            // A control does not retain its targets.
            objc2::ffi::objc_setAssociatedObject(
                Retained::as_ptr(&rc) as *mut AnyObject,
                &REFRESH_TARGET_ASSOCIATION_KEY as *const u8 as *const std::ffi::c_void,
                Retained::as_ptr(&target) as *mut AnyObject,
                objc2::ffi::OBJC_ASSOCIATION_RETAIN_NONATOMIC,
            );
        }
    }
}

/// End the refresh animation on a UIScrollView's UIRefreshControl.
pub fn end_refreshing(scroll_handle: i64) {
    if let Some(scroll_view) = super::get_widget(scroll_handle) {
        unsafe {
            let rc: *const AnyObject = msg_send![&*scroll_view, refreshControl];
            if !rc.is_null() {
                let _: () = msg_send![rc, endRefreshing];
            }
        }
    }
}

// =============================================================================
// UIScrollView delegate state (touch-scroll safety + onScrollEnd callback)
// =============================================================================

// #7763: UIKit can abort from its UIStackView layout pass when Perry mutates an
// arranged subview while a containing UIScrollView is decelerating. NSTimer's
// default run-loop mode already pauses during direct touch tracking, but it
// resumes for deceleration. Keep the JS/UI pump paused through the complete
// touch interaction and two subsequent pump turns so UIKit can commit the
// final scroll/layout transaction before another widget mutation.
struct ScrollEndState {
    closure: f64,
    threshold_px: f64,
    armed: bool,
}

thread_local! {
    static SCROLL_END_STATES: RefCell<HashMap<i64, ScrollEndState>> = RefCell::new(HashMap::new());
    static SCROLL_MUTATION_GATE: RefCell<ScrollMutationGate> = RefCell::new(ScrollMutationGate::default());
}

static SCROLL_DELEGATE_ASSOCIATION_KEY: u8 = 0;
static REFRESH_TARGET_ASSOCIATION_KEY: u8 = 0;

fn begin_touch_scroll(handle: i64) {
    if handle != 0 {
        SCROLL_MUTATION_GATE.with(|gate| gate.borrow_mut().begin(handle));
    }
}

fn end_touch_scroll(handle: i64) {
    if handle != 0 {
        SCROLL_MUTATION_GATE.with(|gate| gate.borrow_mut().end(handle));
    }
}

/// Returns true while a touch-driven UIScrollView interaction can still have
/// pending UIKit layout work. Called once at the start of each runtime pump.
pub fn defer_runtime_pump_for_touch_scroll() -> bool {
    SCROLL_MUTATION_GATE.with(|gate| gate.borrow_mut().should_defer_pump())
}

pub struct PerryScrollEndDelegateIvars {
    handle: std::cell::Cell<i64>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "PerryScrollEndDelegate"]
    #[ivars = PerryScrollEndDelegateIvars]
    pub struct PerryScrollEndDelegate;

    impl PerryScrollEndDelegate {
        #[unsafe(method(scrollViewWillBeginDragging:))]
        fn scroll_view_will_begin_dragging(&self, _scroll: &AnyObject) {
            begin_touch_scroll(self.ivars().handle.get());
        }

        #[unsafe(method(scrollViewDidEndDragging:willDecelerate:))]
        fn scroll_view_did_end_dragging(&self, _scroll: &AnyObject, decelerate: bool) {
            if !decelerate {
                end_touch_scroll(self.ivars().handle.get());
            }
        }

        #[unsafe(method(scrollViewDidEndDecelerating:))]
        fn scroll_view_did_end_decelerating(&self, _scroll: &AnyObject) {
            end_touch_scroll(self.ivars().handle.get());
        }

        #[unsafe(method(scrollViewDidScroll:))]
        fn scroll_view_did_scroll(&self, scroll: &AnyObject) {
            let handle = self.ivars().handle.get();
            if handle == 0 { return; }
            unsafe {
                let offset: CGPoint = msg_send![scroll, contentOffset];
                let size: objc2_core_foundation::CGSize = msg_send![scroll, contentSize];
                let frame: objc2_core_foundation::CGRect = msg_send![scroll, bounds];
                let visible_bottom = offset.y + frame.size.height;
                let (closure, threshold_px) = SCROLL_END_STATES.with(|s| {
                    s.borrow().get(&handle)
                        .map(|st| (st.closure, st.threshold_px))
                        .unwrap_or((0.0, 0.0))
                });
                if closure == 0.0 { return; }
                let in_zone = visible_bottom >= size.height - threshold_px;
                let should_fire = SCROLL_END_STATES.with(|s| {
                    let mut states = s.borrow_mut();
                    let Some(state) = states.get_mut(&handle) else { return false };
                    if in_zone && state.armed {
                        state.armed = false;
                        true
                    } else if !in_zone && !state.armed {
                        state.armed = true;
                        false
                    } else {
                        false
                    }
                });
                if should_fire {
                    deliver_later(handle, deliver_scroll_end);
                }
            }
        }
    }
);

impl PerryScrollEndDelegate {
    fn new() -> Retained<Self> {
        let this = Self::alloc().set_ivars(PerryScrollEndDelegateIvars {
            handle: std::cell::Cell::new(0),
        });
        unsafe { msg_send![super(this), init] }
    }
}

fn install_scroll_delegate(scroll_handle: i64) {
    let Some(scroll_view) = super::get_widget(scroll_handle) else {
        return;
    };
    unsafe {
        let delegate = PerryScrollEndDelegate::new();
        delegate.ivars().handle.set(scroll_handle);
        let _: () = msg_send![&*scroll_view, setDelegate: &*delegate];
        // UIScrollView.delegate is weak. Associate the delegate with its view
        // so it lives exactly as long as the scroll view instead of leaking a
        // delegate for every created ScrollView.
        objc2::ffi::objc_setAssociatedObject(
            Retained::as_ptr(&scroll_view) as *mut AnyObject,
            &SCROLL_DELEGATE_ASSOCIATION_KEY as *const u8 as *const std::ffi::c_void,
            Retained::as_ptr(&delegate) as *mut AnyObject,
            objc2::ffi::OBJC_ASSOCIATION_RETAIN_NONATOMIC,
        );
    }
}

pub fn set_scroll_end_callback(scroll_handle: i64, callback: f64, threshold_px: f64) {
    if super::get_widget(scroll_handle).is_none() {
        return;
    }
    SCROLL_END_STATES.with(|s| {
        s.borrow_mut().insert(
            scroll_handle,
            ScrollEndState {
                closure: callback,
                threshold_px: if threshold_px > 0.0 {
                    threshold_px
                } else {
                    200.0
                },
                armed: true,
            },
        );
    });
}
