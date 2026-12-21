//! `onMouseDown`, `onMouseUp` and `onMouseMove` on UIKit: a gesture recognizer that only watches
//! the touches of a widget, so its taps and its scrolling work as without it. UIKit has no hover
//! here.

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_core_foundation::CGPoint;
use objc2_ui_kit::UIGestureRecognizer;
use perry_ui::pointer::{self, Device, Event, Pointer};
use std::cell::Cell;

use crate::uikit::get_widget;

/// `UIGestureRecognizerStateFailed`: the touch belongs to the others.
const STATE_FAILED: isize = 5;

pub struct Ivars {
    widget: i64,
    /// Where the touch was last, until its end reaches the program.
    pressed: Cell<Option<CGPoint>>,
}

define_class!(
    #[unsafe(super(UIGestureRecognizer))]
    #[name = "PerryPointerRecognizer"]
    #[ivars = Ivars]
    pub struct PerryPointerRecognizer;

    impl PerryPointerRecognizer {
        #[unsafe(method(touchesBegan:withEvent:))]
        fn touches_began(&self, touches: &AnyObject, _event: *const AnyObject) {
            self.follow(Event::Down, touches);
        }

        #[unsafe(method(touchesMoved:withEvent:))]
        fn touches_moved(&self, touches: &AnyObject, _event: *const AnyObject) {
            self.follow(Event::Move, touches);
        }

        #[unsafe(method(touchesEnded:withEvent:))]
        fn touches_ended(&self, touches: &AnyObject, _event: *const AnyObject) {
            self.finish(touches);
        }

        /// The system can take a touch over. The program still sees its end.
        #[unsafe(method(touchesCancelled:withEvent:))]
        fn touches_cancelled(&self, touches: &AnyObject, _event: *const AnyObject) {
            self.finish(touches);
        }

        /// A scroll that takes the touch over fails this recognizer without a word. UIKit still
        /// resets it.
        #[unsafe(method(reset))]
        fn reset(&self) {
            let _: () = unsafe { msg_send![super(self), reset] };
            if let Some(place) = self.ivars().pressed.take() {
                self.fire(Event::Up, place);
            }
        }
    }
);

impl PerryPointerRecognizer {
    fn new(widget: i64, main: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(main).set_ivars(Ivars {
            widget,
            pressed: Cell::new(None),
        });
        unsafe { msg_send![super(this), init] }
    }

    fn place(&self, touches: &AnyObject) -> Option<CGPoint> {
        unsafe {
            let view: *mut AnyObject = msg_send![self, view];
            let touch: Option<Retained<AnyObject>> = msg_send![touches, anyObject];
            Some(msg_send![&*touch?, locationInView: view])
        }
    }

    fn follow(&self, event: Event, touches: &AnyObject) {
        if let Some(place) = self.place(touches) {
            self.ivars().pressed.set(Some(place));
            self.fire(event, place);
        }
    }

    fn fire(&self, event: Event, place: CGPoint) {
        let pointer = Pointer {
            x: place.x,
            y: place.y,
            button: 0,
            device: Device::Touch,
        };
        pointer::fire(self.ivars().widget, event, pointer);
    }

    fn finish(&self, touches: &AnyObject) {
        let last = self.ivars().pressed.take();
        if let Some(place) = self.place(touches).or(last) {
            self.fire(Event::Up, place);
        }
        unsafe {
            let _: () = msg_send![self, setState: STATE_FAILED];
        }
    }
}

fn listen(widget: i64, event: Event, callback: f64) {
    let (Some(view), Some(main)) = (get_widget(widget), MainThreadMarker::new()) else {
        return;
    };
    if pointer::listen(widget, event, callback) {
        let recognizer = PerryPointerRecognizer::new(widget, main);
        unsafe {
            let _: () = msg_send![&*recognizer, setCancelsTouchesInView: false];
            let _: () = msg_send![&*recognizer, setDelaysTouchesBegan: false];
            let _: () = msg_send![&*recognizer, setDelaysTouchesEnded: false];
            let _: () = msg_send![&*view, addGestureRecognizer: &*recognizer];
            // Labels and images ignore touches by default.
            let _: () = msg_send![&*view, setUserInteractionEnabled: true];
        }
    }
}

pub fn set_on_mouse_down(widget: i64, callback: f64) {
    listen(widget, Event::Down, callback);
}

pub fn set_on_mouse_up(widget: i64, callback: f64) {
    listen(widget, Event::Up, callback);
}

pub fn set_on_mouse_move(widget: i64, callback: f64) {
    listen(widget, Event::Move, callback);
}

// Wheel and pointer lock are not wired on this platform yet: the callbacks are kept but never
// called, and the pointer cannot be locked (`lock_pointer` gives false).

pub fn set_on_wheel(handle: i64, callback: f64) {
    perry_ui::pointer::listen(handle, perry_ui::pointer::Event::Wheel, callback);
}

pub fn lock_pointer(_handle: i64) -> bool {
    false
}

pub fn unlock_pointer() {}

pub fn set_on_pointer_delta(callback: f64) {
    perry_ui::pointer::set_on_delta(callback);
}

/// Not wired on this platform yet: the callback is kept but never called.
pub fn set_on_resize(handle: i64, callback: f64) {
    perry_ui::resize::listen(handle, callback);
}
