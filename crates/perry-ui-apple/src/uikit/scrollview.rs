use crate::callbacks::action::{event, on_event};
use crate::callbacks::{call_later, HeldCallback};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, define_class, msg_send, AnyThread, DefinedClass};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::NSObject;
use objc2_ui_kit::{UIScrollView, UIView};
use perry_ui::geisterhand::{self, Event, Widget};
use perry_ui::scroll_view;
use std::cell::RefCell;

use super::scroll_mutation_gate::ScrollMutationGate;

/// End the touch scroll of a scroll view that goes away. UIKit may not report the end of its
/// scroll, and an open one holds the runtime pump.
pub(super) fn release(scroll_handle: i64) {
    end_touch_scroll(scroll_handle);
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
        geisterhand::register(
            handle,
            Widget::ScrollView,
            Event::Click,
            0.0,
            std::ptr::null(),
        );
        handle
    }
}

pub fn scroll_to(scroll_handle: i64, x: f64, y: f64) {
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
            let refresh: Retained<AnyObject> = msg_send![class!(UIRefreshControl), new];
            let callback = HeldCallback::new(callback);
            on_event(&refresh, event::VALUE_CHANGED, move |_| {
                call_later("onRefresh", callback.clone(), None);
            });
            let _: () = msg_send![&*scroll_view, setRefreshControl: &*refresh];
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
thread_local! {
    static SCROLL_MUTATION_GATE: RefCell<ScrollMutationGate> = RefCell::new(ScrollMutationGate::default());
}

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
            let (offset, size, bounds): (CGPoint, CGSize, CGRect) = unsafe {
                (
                    msg_send![scroll, contentOffset],
                    msg_send![scroll, contentSize],
                    msg_send![scroll, bounds],
                )
            };
            let below = size.height - offset.y - bounds.size.height;
            if let Some(callback) = scroll_view::scrolled(self.ivars().handle.get(), below) {
                call_later("onScrollEnd", callback.into(), None);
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
        crate::widgets::keep_alive(&scroll_view, &delegate);
    }
}

pub fn set_scroll_end_callback(scroll_handle: i64, callback: f64, threshold_px: f64) {
    if super::get_widget(scroll_handle).is_some() {
        scroll_view::on_end(scroll_handle, callback, threshold_px);
    }
}
