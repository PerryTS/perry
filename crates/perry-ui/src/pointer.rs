//! What a program listens to of the pointer, by widget. A backend finds where the pointer is and
//! tells it here.

use std::cell::RefCell;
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
    callbacks: [Option<Callback>; 4],
    inside: bool,
}

thread_local! {
    static WIDGETS: RefCell<BTreeMap<i64, Listeners>> = const { RefCell::new(BTreeMap::new()) };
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
        assert!(has_listeners());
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
