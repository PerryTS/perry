//! `onMouseDown`, `onMouseUp` and `onMouseMove` on UIKit: a gesture recognizer that only watches
//! the touches of a widget, so its taps and its scrolling work as without it. UIKit has no hover
//! here.

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_core_foundation::CGPoint;
use objc2_ui_kit::UIGestureRecognizer;
use perry_ui::pointer::{self, Device, Event, Pointer};

use crate::uikit::get_widget;

/// `UIGestureRecognizerStateFailed`: the touch belongs to the others.
const STATE_FAILED: isize = 5;

pub struct Ivars {
    widget: i64,
}

define_class!(
    #[unsafe(super(UIGestureRecognizer))]
    #[name = "PerryPointerRecognizer"]
    #[ivars = Ivars]
    pub struct PerryPointerRecognizer;

    impl PerryPointerRecognizer {
        #[unsafe(method(touchesBegan:withEvent:))]
        fn touches_began(&self, touches: &AnyObject, _event: *const AnyObject) {
            self.fire(Event::Down, touches);
        }

        #[unsafe(method(touchesMoved:withEvent:))]
        fn touches_moved(&self, touches: &AnyObject, _event: *const AnyObject) {
            self.fire(Event::Move, touches);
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
    }
);

impl PerryPointerRecognizer {
    fn new(widget: i64, main: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(main).set_ivars(Ivars { widget });
        unsafe { msg_send![super(this), init] }
    }

    fn fire(&self, event: Event, touches: &AnyObject) {
        let place: CGPoint = unsafe {
            let view: *mut AnyObject = msg_send![self, view];
            let touch: *mut AnyObject = msg_send![touches, anyObject];
            if touch.is_null() {
                return;
            }
            msg_send![touch, locationInView: view]
        };
        let pointer = Pointer {
            x: place.x,
            y: place.y,
            button: 0,
            device: Device::Touch,
        };
        pointer::fire(self.ivars().widget, event, pointer);
    }

    fn finish(&self, touches: &AnyObject) {
        self.fire(Event::Up, touches);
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
