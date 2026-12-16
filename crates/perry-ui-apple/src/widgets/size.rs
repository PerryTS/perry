//! The fixed width and height of a widget, and its stretch to the height of its parent.

use super::{get_widget, NativeView};
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use std::cell::RefCell;
use std::collections::HashMap;

type Constraints = RefCell<HashMap<i64, Retained<AnyObject>>>;

thread_local! {
    static WIDTHS: Constraints = RefCell::new(HashMap::new());
    static HEIGHTS: Constraints = RefCell::new(HashMap::new());
}

/// Give the widget this width, in place of the one it had.
pub fn set_width(handle: i64, width: f64) {
    let Some(view) = get_widget(handle) else {
        return;
    };
    release_width(handle);
    let anchor: Retained<AnyObject> = unsafe { msg_send![&*view, widthAnchor] };
    let constraint = fix(&anchor, width);
    WIDTHS.with(|widths| widths.borrow_mut().insert(handle, constraint));
}

/// Give the widget this height, in place of the one it had.
pub fn set_height(handle: i64, height: f64) {
    let Some(view) = get_widget(handle) else {
        return;
    };
    release_from(&HEIGHTS, handle);
    let anchor: Retained<AnyObject> = unsafe { msg_send![&*view, heightAnchor] };
    let constraint = fix(&anchor, height);
    HEIGHTS.with(|heights| heights.borrow_mut().insert(handle, constraint));
}

fn fix(anchor: &AnyObject, length: f64) -> Retained<AnyObject> {
    unsafe {
        let constraint: Retained<AnyObject> = msg_send![anchor, constraintEqualToConstant: length];
        let _: () = msg_send![&*constraint, setActive: true];
        constraint
    }
}

pub fn release_width(handle: i64) {
    release_from(&WIDTHS, handle);
}

/// Forget the sizes of a widget that goes away.
pub fn release(handle: i64) {
    release_from(&WIDTHS, handle);
    release_from(&HEIGHTS, handle);
}

fn release_from(constraints: &'static std::thread::LocalKey<Constraints>, handle: i64) {
    let old = constraints.with(|constraints| constraints.borrow_mut().remove(&handle));
    if let Some(old) = old {
        let _: () = unsafe { msg_send![&*old, setActive: false] };
    }
}

/// Pin the top and the bottom of `child` to its superview, so a child of a horizontal stack
/// fills the height instead of staying in the center.
pub fn match_parent_height(child: &NativeView) {
    unsafe {
        let parent: Option<Retained<NativeView>> = msg_send![child, superview];
        let Some(parent) = parent else {
            return;
        };
        let child_top: Retained<AnyObject> = msg_send![child, topAnchor];
        let child_bottom: Retained<AnyObject> = msg_send![child, bottomAnchor];
        let parent_top: Retained<AnyObject> = msg_send![&*parent, topAnchor];
        let parent_bottom: Retained<AnyObject> = msg_send![&*parent, bottomAnchor];
        let constraints: [Retained<AnyObject>; 2] = [
            msg_send![&*child_top, constraintEqualToAnchor: &*parent_top],
            msg_send![&*child_bottom, constraintEqualToAnchor: &*parent_bottom],
        ];
        for constraint in constraints {
            let _: () = msg_send![&*constraint, setActive: true];
        }
    }
}
