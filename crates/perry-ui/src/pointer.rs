//! What a program listens to of the pointer, by widget. A backend finds where the pointer is and
//! tells it here.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

use crate::callback::Callback;
use crate::js;

unsafe extern "C" {
    fn js_pointer_event_new(x: f64, y: f64, button: u32, pointer_type: u32) -> f64;
}

#[derive(Clone, Copy)]
pub enum Event {
    Down,
    Up,
    /// Also while a button is held.
    Move,
    /// The pointer enters or leaves. The callback gets a boolean.
    Hover,
    /// A scroll wheel or trackpad scroll. The callback gets `(dx, dy, x, y)`: the scroll in
    /// points as the web's `deltaX`/`deltaY` give it (positive is right and down), and where the
    /// pointer is in the widget.
    Wheel,
}

/// The numbers are those of `POINTER_TYPE_*` in the runtime's `pointer_event`.
#[derive(Clone, Copy)]
#[repr(u32)]
pub enum Device {
    Mouse = 0,
    Touch = 1,
}

/// Where a pointer is, in points from the top left of the widget.
#[derive(Clone, Copy)]
pub struct Pointer {
    pub x: f64,
    pub y: f64,
    /// As on the web: 0 left, 1 middle, 2 right, 3 back, 4 forward.
    pub button: u32,
    pub device: Device,
}

impl Pointer {
    /// The `PointerEvent` of the program.
    pub fn to_js(self) -> f64 {
        unsafe { js_pointer_event_new(self.x, self.y, self.button, self.device as u32) }
    }
}

#[derive(Default)]
struct Listeners {
    callbacks: [Option<Callback>; 5],
    inside: bool,
}

thread_local! {
    static WIDGETS: RefCell<BTreeMap<i64, Listeners>> = const { RefCell::new(BTreeMap::new()) };
    /// The widget a button went down on: moves and the release go to it until the release, even
    /// outside it (as a browser captures a drag).
    static CAPTURED: Cell<Option<i64>> = const { Cell::new(None) };
    /// The widget that holds the pointer locked, if any.
    static LOCKED: Cell<Option<i64>> = const { Cell::new(None) };
    /// The program's `onPointerDelta` and `onPointerLockLost`.
    static ON_DELTA: RefCell<Option<Callback>> = const { RefCell::new(None) };
    static ON_LOCK_LOST: RefCell<Option<Callback>> = const { RefCell::new(None) };
}

/// A button went down on `widget`: it has the pointer until the button goes up.
pub fn capture(widget: i64) {
    CAPTURED.set(Some(widget));
}

/// The widget that has the pointer while a button is held.
pub fn captured() -> Option<i64> {
    CAPTURED.get()
}

/// The button went up.
pub fn end_capture() {
    CAPTURED.set(None);
}

/// Say that `widget` locked the pointer (`None`: nothing does).
pub fn set_locked(widget: Option<i64>) {
    LOCKED.set(widget);
}

/// The widget that holds the pointer locked.
pub fn locked() -> Option<i64> {
    LOCKED.get()
}

/// `onPointerDelta`: replaces the callback before it.
pub fn set_on_delta(callback: f64) {
    ON_DELTA.set(Some(Callback::new(callback)));
}

pub fn has_delta_listener() -> bool {
    ON_DELTA.with_borrow(Option::is_some)
}

/// The pointer moved by `(dx, dy)` points (right and down are positive), locked or not.
pub fn fire_delta(dx: f64, dy: f64) {
    let callback = ON_DELTA.with_borrow(Clone::clone);
    if let Some(callback) = callback {
        callback.call_with(|| [dx, dy]);
    }
}

/// `onPointerLockLost`: replaces the callback before it.
pub fn set_on_lock_lost(callback: f64) {
    ON_LOCK_LOST.set(Some(Callback::new(callback)));
}

/// The lock ended without `unlockPointer` (the window lost the focus): say so once.
pub fn lock_lost() {
    if LOCKED.replace(None).is_none() {
        return;
    }
    let callback = ON_LOCK_LOST.with_borrow(Clone::clone);
    if let Some(callback) = callback {
        callback.run();
    }
}

/// Set the callback of an event. `true` when the widget had none of any event, so that the
/// backend starts to watch it.
pub fn listen(widget: i64, event: Event, callback: f64) -> bool {
    let callback = Callback::new(callback);
    WIDGETS.with_borrow_mut(|widgets| {
        let first = !widgets.contains_key(&widget);
        let listeners = widgets.entry(widget).or_default();
        listeners.callbacks[event as usize] = Some(callback);
        first
    })
}

pub(crate) fn release(widget: i64) {
    WIDGETS.with_borrow_mut(|widgets| widgets.remove(&widget));
    if CAPTURED.get() == Some(widget) {
        CAPTURED.set(None);
    }
}

pub fn has_listeners() -> bool {
    WIDGETS.with_borrow(|widgets| !widgets.is_empty())
}

/// The widgets that listen to `event`.
pub fn widgets(event: Event) -> Vec<i64> {
    WIDGETS.with_borrow(|widgets| {
        let listens = |listeners: &Listeners| listeners.callbacks[event as usize].is_some();
        let widgets = widgets.iter().filter(|(_, listeners)| listens(listeners));
        widgets.map(|(widget, _)| *widget).collect()
    })
}

/// A copy, because the callback can listen to more.
fn callback(widget: i64, event: Event) -> Option<Callback> {
    WIDGETS.with_borrow(|widgets| widgets.get(&widget)?.callbacks[event as usize].clone())
}

pub fn fire(widget: i64, event: Event, pointer: Pointer) {
    if let Some(callback) = callback(widget, event) {
        callback.call(|| pointer.to_js());
    }
}

/// A wheel scroll over `widget`: `(dx, dy)` as the web's `deltaX`/`deltaY`, at `(x, y)` in it.
pub fn fire_wheel(widget: i64, dx: f64, dy: f64, x: f64, y: f64) {
    if let Some(callback) = callback(widget, Event::Wheel) {
        callback.call_with(|| [dx, dy, x, y]);
    }
}

/// Say whether the pointer is inside the widget. Only a change reaches the program.
pub fn hover(widget: i64, inside: bool) {
    let changed = WIDGETS.with_borrow_mut(|widgets| {
        widgets
            .get_mut(&widget)
            .is_some_and(|listeners| std::mem::replace(&mut listeners.inside, inside) != inside)
    });
    if changed {
        if let Some(callback) = callback(widget, Event::Hover) {
            callback.call(|| js::boolean(inside));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_widget_is_listed_for_the_events_it_listens_to() {
        assert!(!has_listeners());
        assert!(listen(7, Event::Hover, 0.0));
        assert!(!listen(7, Event::Down, 0.0));
        assert!(listen(3, Event::Down, 0.0));
        assert_eq!(widgets(Event::Down), [3, 7]);
        assert_eq!(widgets(Event::Hover), [7]);
        assert!(widgets(Event::Move).is_empty());
        assert!(widgets(Event::Wheel).is_empty());
        assert!(listen(9, Event::Wheel, 0.0));
        assert_eq!(widgets(Event::Wheel), [9]);
        assert!(has_listeners());
    }

    #[test]
    fn a_released_widget_loses_the_capture() {
        listen(4, Event::Down, 0.0);
        capture(4);
        assert_eq!(captured(), Some(4));
        crate::widget::release(4);
        assert_eq!(captured(), None);
        capture(5);
        end_capture();
        assert_eq!(captured(), None);
    }

    #[test]
    fn a_lost_lock_is_said_once() {
        set_locked(Some(3));
        lock_lost();
        assert_eq!(locked(), None);
        // nothing is locked now: no second call
        lock_lost();
        assert_eq!(locked(), None);
    }

    #[test]
    fn a_new_callback_keeps_where_the_pointer_is() {
        let inside = || WIDGETS.with_borrow(|widgets| widgets[&1].inside);
        listen(1, Event::Hover, 0.0);
        hover(1, true);
        listen(1, Event::Hover, 0.0);
        assert!(inside());
        hover(1, false);
        assert!(!inside());
        hover(2, true);
        crate::widget::release(1);
        assert!(!has_listeners());
    }
}
