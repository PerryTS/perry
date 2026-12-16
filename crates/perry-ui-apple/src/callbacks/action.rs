//! The target of target-action: what a control, a menu item, a gesture or a timer calls.
//!
//! Except for a timer, none of them retains its target, so here the target belongs to the object
//! that calls it and goes away with it.

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, define_class, msg_send, sel, AnyThread, DefinedClass, Message};
use objc2_foundation::NSObject;

use super::HeldCallback;

/// `UIControlEvents` values.
#[cfg(not(target_os = "macos"))]
pub mod event {
    pub const TOUCH_UP_INSIDE: usize = 1 << 6;
    pub const VALUE_CHANGED: usize = 1 << 12;
    pub const EDITING_DID_BEGIN: usize = 1 << 16;
    pub const EDITING_CHANGED: usize = 1 << 17;
    /// Return was pressed.
    pub const EDITING_DID_END_ON_EXIT: usize = 1 << 19;
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "PerryAction"]
    #[ivars = Box<dyn Fn(&AnyObject)>]
    struct Action;

    impl Action {
        #[unsafe(method(perform:))]
        fn perform(&self, sender: &AnyObject) {
            // The callback may end the life of the sender, which owns this target.
            let this = self.retain();
            (this.ivars())(sender);
        }
    }
);

impl Action {
    fn new(run: impl Fn(&AnyObject) + 'static) -> Retained<Self> {
        let this = Self::alloc().set_ivars(Box::new(run));
        unsafe { msg_send![super(this), init] }
    }

    /// Live as long as `owner`, which may have more than one target.
    fn belong_to(&self, owner: &AnyObject) {
        let this: *const Self = self;
        unsafe {
            objc2::ffi::objc_setAssociatedObject(
                (owner as *const AnyObject).cast_mut(),
                this.cast(),
                this.cast_mut().cast(),
                objc2::ffi::OBJC_ASSOCIATION_RETAIN_NONATOMIC,
            );
        }
    }
}

/// Call `run` with the sender each time `sender` acts.
///
/// # Safety
/// `sender` has a target and an action: an `NSControl`, `NSMenuItem`, `NSToolbarItem` or
/// `NSGestureRecognizer`.
#[cfg(target_os = "macos")]
pub unsafe fn on_action(sender: &AnyObject, run: impl Fn(&AnyObject) + 'static) {
    let action = Action::new(run);
    action.belong_to(sender);
    unsafe {
        let _: () = msg_send![sender, setTarget: &*action];
        let _: () = msg_send![sender, setAction: sel!(perform:)];
    }
}

/// Call `run` with the control each time one of `events` happens.
///
/// # Safety
/// `control` is a `UIControl`.
#[cfg(not(target_os = "macos"))]
pub unsafe fn on_event(control: &AnyObject, events: usize, run: impl Fn(&AnyObject) + 'static) {
    let action = Action::new(run);
    action.belong_to(control);
    let _: () = unsafe {
        msg_send![control, addTarget: &*action, action: sel!(perform:), forControlEvents: events]
    };
}

/// Call `run` with the recognizer each time its state changes.
///
/// # Safety
/// `recognizer` is a `UIGestureRecognizer`.
#[cfg(not(target_os = "macos"))]
pub unsafe fn on_gesture(recognizer: &AnyObject, run: impl Fn(&AnyObject) + 'static) {
    let action = Action::new(run);
    action.belong_to(recognizer);
    let _: () = unsafe { msg_send![recognizer, addTarget: &*action, action: sel!(perform:)] };
}

/// Call `run` with the notification each time `sender` posts `name`.
pub fn on_notification(sender: &AnyObject, name: &str, run: impl Fn(&AnyObject) + 'static) {
    let action = Action::new(run);
    action.belong_to(sender);
    let name = objc2_foundation::NSString::from_str(name);
    unsafe {
        let center: Retained<AnyObject> = msg_send![class!(NSNotificationCenter), defaultCenter];
        let _: () = msg_send![
            &*center,
            addObserver: &*action,
            selector: sel!(perform:),
            name: &*name,
            object: sender
        ];
    }
}

/// Call `run` when `owner` goes away.
pub fn when_gone(owner: &AnyObject, run: impl Fn() + 'static) {
    struct Gone<F: Fn()>(F);
    impl<F: Fn()> Drop for Gone<F> {
        fn drop(&mut self) {
            (self.0)();
        }
    }
    let gone = Gone(run);
    Action::new(move |_| {
        let _ = &gone;
    })
    .belong_to(owner);
}

/// The timer of `appSetTimer`: call `callback` every `interval_ms` until the program ends.
pub fn set_timer(interval_ms: f64, callback: f64) {
    let callback = HeldCallback::new(callback);
    every(interval_ms / 1000.0, move || {
        perry_ui::js::pump();
        callback.call("timer callback", None);
    });
}

/// Call `run` on the main thread every `seconds` until the program ends.
pub fn every(seconds: f64, run: impl Fn() + 'static) {
    let action = Action::new(move |_| run());
    let _: Retained<AnyObject> = unsafe {
        msg_send![
            class!(NSTimer),
            scheduledTimerWithTimeInterval: seconds,
            target: &*action,
            selector: sel!(perform:),
            userInfo: std::ptr::null::<AnyObject>(),
            repeats: true
        ]
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    #[test]
    fn the_end_of_an_owner_is_told_once() {
        let ends = Rc::new(Cell::new(0));
        let owner: Retained<NSObject> = NSObject::new();
        let seen = ends.clone();
        when_gone(&owner, move || seen.set(seen.get() + 1));
        assert_eq!(ends.get(), 0);
        drop(owner);
        assert_eq!(ends.get(), 1);
    }

    #[test]
    fn a_target_lives_as_long_as_its_owner_even_while_it_runs() {
        let runs = Rc::new(Cell::new(0));
        let owner: Retained<NSObject> = NSObject::new();
        let first = Action::new({
            let runs = runs.clone();
            move |_| runs.set(runs.get() + 1)
        });
        let slot = Rc::new(Cell::new(Some(owner.clone())));
        let second = Action::new({
            let (runs, slot) = (runs.clone(), slot.clone());
            move |_| {
                slot.take();
                runs.set(runs.get() + 1);
            }
        });
        first.belong_to(&owner);
        second.belong_to(&owner);
        let last: *const Action = &*second;
        let sender = NSObject::new();
        let _: () = unsafe { msg_send![&*first, perform: &*sender] };
        drop((first, second, owner));
        assert_eq!(Rc::strong_count(&runs), 3);

        let _: () = unsafe { msg_send![last, perform: &*sender] };
        assert_eq!(runs.get(), 2);
        assert_eq!(Rc::strong_count(&runs), 1);
    }
}
