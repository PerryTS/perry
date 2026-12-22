//! `onMouseDown`, `onMouseUp`, `onMouseMove`, `onHover`, the wheel, `onPointerDelta` and pointer
//! lock on macOS. One monitor watches the events of the application and finds the widgets under
//! the pointer, because most widgets are stock controls that cannot receive these events for the
//! program. It consumes nothing.
//!
//! A widget that got a button press keeps getting the moves and the release until the button goes
//! up, also outside it, as a browser captures a drag.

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
const SCROLL_WHEEL: u64 = 22;
/// Points per line of a wheel that scrolls by lines, as Chrome counts them on macOS.
const LINE: f64 = 40.0;

unsafe extern "C" {
    fn CGAssociateMouseAndMouseCursorPosition(connected: i32) -> i32;
    fn CGWarpMouseCursorPosition(point: CGPoint) -> i32;
}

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
        .fold(1u64 << SCROLL_WHEEL, |mask, (number, _)| mask | 1 << number);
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
    if pointer::has_listeners() || pointer::has_delta_listener() {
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
    let (x, y, inside) = place_of(widget, window, place)?;
    inside.then_some((x, y))
}

/// Where `place` is in the widget, from its top left, and whether that is inside it. `None` when
/// the widget is gone or in another window.
unsafe fn place_of(
    widget: i64,
    window: *mut AnyObject,
    place: CGPoint,
) -> Option<(f64, f64, bool)> {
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
    Some((x, y, inside))
}

/// Our window at `screen` (a point on the screen), and the point in it. Off our windows, the
/// window of the widget that has the drag or the lock, as AppKit gives a drag its window.
unsafe fn window_at(screen: CGPoint) -> Option<(*mut AnyObject, CGPoint)> {
    let number: isize = msg_send![class!(NSWindow), windowNumberAtPoint: screen, belowWindowWithWindowNumber: 0isize];
    let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
    let mut window: *mut AnyObject = msg_send![app, windowWithWindowNumber: number];
    if window.is_null() {
        let holder = pointer::captured().or(pointer::locked());
        if let Some(view) = holder.and_then(get_widget) {
            window = msg_send![&*view, window];
        }
    }
    if window.is_null() {
        return None;
    }
    let place: CGPoint = msg_send![window, convertPointFromScreen: screen];
    Some((window, place))
}

/// A wheel scroll, as the web's `deltaX`/`deltaY`: points, positive right and down.
unsafe fn wheel(event: *mut AnyObject, window: *mut AnyObject, place: CGPoint) {
    let precise: bool = msg_send![event, hasPreciseScrollingDeltas];
    let scroll_x: f64 = msg_send![event, scrollingDeltaX];
    let scroll_y: f64 = msg_send![event, scrollingDeltaY];
    let unit = if precise { 1.0 } else { LINE };
    let (dx, dy) = (-scroll_x * unit, -scroll_y * unit);
    if dx == 0.0 && dy == 0.0 {
        return;
    }
    for widget in pointer::widgets(Event::Wheel) {
        // a locked pointer scrolls the widget that holds it
        let place = if pointer::locked() == Some(widget) {
            place_of(widget, window, place).map(|(x, y, _)| (x, y))
        } else {
            place_in(widget, window, place)
        };
        if let Some((x, y)) = place {
            pointer::fire_wheel(widget, dx, dy, x, y);
        }
    }
}

unsafe fn handle_event(event: *mut AnyObject) {
    let event_type: u64 = msg_send![event, type];
    let window: *mut AnyObject = msg_send![event, window];
    let place: CGPoint = msg_send![event, locationInWindow];
    // An event can come without a window (a move while the app is not active, or one posted to
    // the process): then its place is on the screen, and the window is ours under it, if any.
    let (window, place) = if window.is_null() {
        match window_at(place) {
            Some(found) => found,
            None => return,
        }
    } else {
        (window, place)
    };
    if event_type == SCROLL_WHEEL {
        wheel(event, window, place);
        return;
    }
    let Some((_, kind)) = EVENT_TYPES.iter().find(|(number, _)| *number == event_type) else {
        return;
    };
    let moved = matches!(kind, Event::Move);
    if moved {
        let dx: f64 = msg_send![event, deltaX];
        let dy: f64 = msg_send![event, deltaY];
        if dx != 0.0 || dy != 0.0 {
            pointer::fire_delta(dx, dy);
        }
    }
    if moved {
        for widget in pointer::widgets(Event::Hover) {
            pointer::hover(widget, place_in(widget, window, place).is_some());
        }
    }
    let button = web_button(event, event_type);
    let dragging = matches!(event_type, LEFT_DRAGGED | RIGHT_DRAGGED | OTHER_DRAGGED);
    let captured = pointer::captured().filter(|_| dragging || matches!(kind, Event::Up));
    let mut pressed = None;
    for widget in pointer::widgets(*kind) {
        let Some((x, y, inside)) = place_of(widget, window, place) else {
            continue;
        };
        // outside, only the widget that has the drag hears it
        if !inside && captured != Some(widget) {
            continue;
        }
        if matches!(kind, Event::Down) && pressed.is_none() {
            pressed = Some(widget);
        }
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
    match kind {
        Event::Down => {
            if let Some(widget) = pressed.or(captured_on_down(window, place)) {
                pointer::capture(widget);
            }
        }
        Event::Up => pointer::end_capture(),
        _ => {}
    }
}

/// The widget a press lands on when none listens to presses but one listens to moves or the
/// release, so that its drag is captured too.
unsafe fn captured_on_down(window: *mut AnyObject, place: CGPoint) -> Option<i64> {
    let listening = pointer::widgets(Event::Move)
        .into_iter()
        .chain(pointer::widgets(Event::Up));
    listening
        .into_iter()
        .find(|widget| place_in(*widget, window, place).is_some())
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

pub fn set_on_wheel(widget: i64, callback: f64) {
    listen(widget, Event::Wheel, callback);
}

pub fn set_on_pointer_delta(callback: f64) {
    pointer::set_on_delta(callback);
    install_monitor_once();
    let app: *mut AnyObject = unsafe { msg_send![class!(NSApplication), sharedApplication] };
    let windows: Retained<objc2_foundation::NSArray<NSWindow>> = unsafe { msg_send![app, windows] };
    for window in windows.iter() {
        follow_moves(&window);
    }
}

thread_local! {
    /// The windows and the application whose loss of focus ends a lock, observed once each.
    static OBSERVED: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
}

fn observe_once(sender: &AnyObject, name: &'static str) {
    let key = sender as *const AnyObject as usize;
    let first = OBSERVED.with_borrow_mut(|seen| {
        let first = !seen.contains(&key);
        if first {
            seen.push(key);
        }
        first
    });
    if first {
        perry_ui_apple::callbacks::action::on_notification(sender, name, |_| {
            if pointer::locked().is_some() {
                release_cursor();
                pointer::lock_lost();
            }
        });
    }
}

/// Hide the cursor and hold it in the middle of the widget, as `requestPointerLock` does. Moves
/// still arrive (through `onPointerDelta`); where the pointer is stays put. `false` when the
/// widget has no window, or its window is not the key window.
pub fn lock_pointer(widget: i64) -> bool {
    if pointer::locked() == Some(widget) {
        return true;
    }
    let Some(view) = get_widget(widget) else {
        return false;
    };
    let Some(window) = view.window() else {
        return false;
    };
    if !window.isKeyWindow() {
        return false;
    }
    unsafe {
        // the middle of the view, in the global display space (origin top left of the main screen)
        let bounds: CGRect = view.bounds();
        let middle = CGPoint::new(
            bounds.origin.x + bounds.size.width / 2.0,
            bounds.origin.y + bounds.size.height / 2.0,
        );
        let in_window: CGPoint =
            msg_send![&*view, convertPoint: middle, toView: std::ptr::null::<AnyObject>()];
        let on_screen: CGPoint = msg_send![&*window, convertPointToScreen: in_window];
        let screens: Retained<objc2_foundation::NSArray<AnyObject>> =
            msg_send![class!(NSScreen), screens];
        let main_height = screens.firstObject().map(|screen| {
            let frame: CGRect = msg_send![&*screen, frame];
            frame.size.height
        });
        if pointer::locked().is_some() {
            release_cursor();
        }
        let _: () = msg_send![class!(NSCursor), hide];
        CGAssociateMouseAndMouseCursorPosition(0);
        if let Some(height) = main_height {
            CGWarpMouseCursorPosition(CGPoint::new(on_screen.x, height - on_screen.y));
        }
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        observe_once(&*app, "NSApplicationDidResignActiveNotification");
    }
    observe_once(&window, "NSWindowDidResignKeyNotification");
    pointer::set_locked(Some(widget));
    true
}

fn release_cursor() {
    unsafe {
        CGAssociateMouseAndMouseCursorPosition(1);
        let _: () = msg_send![class!(NSCursor), unhide];
    }
}

/// End the lock: the cursor shows and moves again.
pub fn unlock_pointer() {
    if pointer::locked().is_some() {
        release_cursor();
        pointer::set_locked(None);
    }
}

/// Tell the program the size `widget` has now, if it is new.
fn report_size(widget: i64) {
    if let Some(view) = get_widget(widget) {
        let frame: CGRect = unsafe { msg_send![&*view, frame] };
        perry_ui::resize::resized(widget, frame.size.width, frame.size.height);
    }
}

/// `callback` gets `(width, height)` in points: once with the size the widget has (after the
/// current event, so the layout has run), then each time its frame changes size.
pub fn set_on_resize(widget: i64, callback: f64) {
    if perry_ui::resize::listen(widget, callback) {
        if let Some(view) = get_widget(widget) {
            let _: () = unsafe { msg_send![&*view, setPostsFrameChangedNotifications: true] };
            perry_ui_apple::callbacks::action::on_notification(
                &view,
                "NSViewFrameDidChangeNotification",
                move |_| report_size(widget),
            );
        }
    }
    perry_ui_apple::queue::later_on_main(move || report_size(widget));
}
