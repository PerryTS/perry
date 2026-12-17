//! `onMouseDown`, `onMouseUp`, `onMouseMove` and `onHover` on macOS. One monitor watches the
//! events of the application and finds the widgets under the pointer, because most widgets are
//! stock controls that cannot receive these events for the program. It consumes nothing.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_app_kit::{NSView, NSWindow};
use objc2_core_foundation::{CGPoint, CGRect};
use perry_ui::pointer::{self, Device, Event, Pointer};

use crate::widgets::get_widget;

/// The values of `NSEventType`, with the event of each.
const EVENT_TYPES: [(u64, Event); 10] = [
    (LEFT_DOWN, Event::Down),
    (LEFT_UP, Event::Up),
    (RIGHT_DOWN, Event::Down),
    (RIGHT_UP, Event::Up),
    (MOVED, Event::Move),
    (LEFT_DRAGGED, Event::Move),
    (RIGHT_DRAGGED, Event::Move),
    (OTHER_DOWN, Event::Down),
    (OTHER_UP, Event::Up),
    (OTHER_DRAGGED, Event::Move),
];
const LEFT_DOWN: u64 = 1;
const LEFT_UP: u64 = 2;
const RIGHT_DOWN: u64 = 3;
const RIGHT_UP: u64 = 4;
const MOVED: u64 = 5;
const LEFT_DRAGGED: u64 = 6;
const RIGHT_DRAGGED: u64 = 7;
const OTHER_DOWN: u64 = 25;
const OTHER_UP: u64 = 26;
const OTHER_DRAGGED: u64 = 27;

thread_local! {
    static MONITORED: Cell<bool> = const { Cell::new(false) };
    /// Where each widget last saw the pointer: AppKit can send the same place twice.
    static LAST_PLACES: RefCell<HashMap<i64, (f64, f64)>> = RefCell::default();
}

fn install_monitor_once() {
    if MONITORED.replace(true) {
        return;
    }
    let monitor = block2::RcBlock::new(|event: *mut AnyObject| -> *mut AnyObject {
        if !event.is_null() {
            unsafe { handle_event(event) };
        }
        event
    });
    let mask = EVENT_TYPES
        .iter()
        .fold(0u64, |mask, (number, _)| mask | 1 << number);
    unsafe {
        let _: *mut AnyObject = msg_send![
            class!(NSEvent),
            addLocalMonitorForEventsMatchingMask: mask,
            handler: &*monitor
        ];
    }
}

/// A window sends no `mouseMoved` until someone asks for it. Call it for each window that opens.
pub(crate) fn follow_moves(window: &NSWindow) {
    if pointer::has_listeners() {
        window.setAcceptsMouseMovedEvents(true);
    }
}

unsafe fn web_button(event: *mut AnyObject, event_type: u64) -> u32 {
    match event_type {
        RIGHT_DOWN | RIGHT_UP | RIGHT_DRAGGED => 2,
        OTHER_DOWN | OTHER_UP | OTHER_DRAGGED => {
            let number: isize = msg_send![event, buttonNumber];
            match number {
                2 => 1,
                other => other.max(0) as u32,
            }
        }
        _ => 0,
    }
}

/// Where `place`, a point of `window`, is in the widget, from its top left. `None` outside it.
unsafe fn place_in(widget: i64, window: *mut AnyObject, place: CGPoint) -> Option<(f64, f64)> {
    let view: Retained<NSView> = get_widget(widget)?;
    let own_window: *mut AnyObject = msg_send![&*view, window];
    if own_window != window {
        return None;
    }
    let local: CGPoint =
        msg_send![&*view, convertPoint: place, fromView: std::ptr::null::<AnyObject>()];
    let bounds: CGRect = view.bounds();
    let x = local.x - bounds.origin.x;
    let y = local.y - bounds.origin.y;
    let inside = (0.0..=bounds.size.width).contains(&x) && (0.0..=bounds.size.height).contains(&y);
    let y = if view.isFlipped() {
        y
    } else {
        bounds.size.height - y
    };
    inside.then_some((x, y))
}

unsafe fn handle_event(event: *mut AnyObject) {
    let event_type: u64 = msg_send![event, type];
    let window: *mut AnyObject = msg_send![event, window];
    let known = EVENT_TYPES.iter().find(|(number, _)| *number == event_type);
    let Some((_, kind)) = known.filter(|_| !window.is_null()) else {
        return;
    };
    let place: CGPoint = msg_send![event, locationInWindow];
    let moved = matches!(kind, Event::Move);
    if moved {
        for widget in pointer::widgets(Event::Hover) {
            pointer::hover(widget, place_in(widget, window, place).is_some());
        }
    }
    let button = web_button(event, event_type);
    for widget in pointer::widgets(*kind) {
        let Some((x, y)) = place_in(widget, window, place) else {
            continue;
        };
        let last = moved
            .then(|| LAST_PLACES.with_borrow_mut(|places| places.insert(widget, (x, y))))
            .flatten();
        if last != Some((x, y)) {
            let device = Device::Mouse;
            let pointer = Pointer {
                x,
                y,
                button,
                device,
            };
            pointer::fire(widget, *kind, pointer);
        }
    }
}

fn listen(widget: i64, event: Event, callback: f64) {
    pointer::listen(widget, event, callback);
    install_monitor_once();
    if let Some(window) = get_widget(widget).and_then(|view| view.window()) {
        follow_moves(&window);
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

pub fn set_on_hover(widget: i64, callback: f64) {
    listen(widget, Event::Hover, callback);
}
