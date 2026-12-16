//! The rich tooltip of each widget: another widget, shown while the pointer rests on it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Duration;

const DEFAULT_DELAY: Duration = Duration::from_millis(500);
/// Timers of GLib and Windows count milliseconds in 32 bits, and Windows keeps the last value.
const MAX_DELAY: Duration = Duration::from_millis(u32::MAX as u64 - 1);
/// Between a tooltip and its widget, and between a tooltip and the sides of the screen.
const GAP: f64 = 4.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tooltip {
    /// The widget to show.
    pub content: i64,
    /// How long the pointer rests on the widget first.
    pub delay: Duration,
}

thread_local! {
    static TOOLTIPS: RefCell<HashMap<i64, Tooltip>> = RefCell::default();
}

/// Give `widget` a tooltip, in place of an earlier one. Returns whether it is the first, so the
/// backend has to follow the pointer. Without a positive `delay_ms` it takes the default.
pub fn set(widget: i64, content: i64, delay_ms: f64) -> bool {
    let delay = if delay_ms > 0.0 {
        Duration::try_from_secs_f64(delay_ms / 1000.0).map_or(MAX_DELAY, |d| d.min(MAX_DELAY))
    } else {
        DEFAULT_DELAY
    };
    TOOLTIPS
        .with_borrow_mut(|tooltips| tooltips.insert(widget, Tooltip { content, delay }))
        .is_none()
}

pub fn get(widget: i64) -> Option<Tooltip> {
    TOOLTIPS.with_borrow(|tooltips| tooltips.get(&widget).copied())
}

pub(crate) fn release(widget: i64) {
    TOOLTIPS.with_borrow_mut(|tooltips| tooltips.remove(&widget));
}

/// A rectangle whose `y` grows downwards.
#[derive(Clone, Copy)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Where a tooltip of `width` by `height` goes: under `widget`, or over it when `screen` ends
/// before. It stays inside `screen`, from the left and the top when it is larger.
pub fn place(widget: Rect, width: f64, height: f64, screen: Rect) -> (f64, f64) {
    let (last_x, last_y) = (
        screen.x + screen.width - width,
        screen.y + screen.height - height,
    );
    let under = widget.y + widget.height + GAP;
    let y = if under > last_y {
        widget.y - height - GAP
    } else {
        under
    };
    let side = ((screen.width - width) / 2.0).clamp(0.0, GAP);
    (
        widget.x.min(last_x - side).max(screen.x + side),
        y.min(last_y).max(screen.y),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_tooltip_of_a_widget_is_the_one_it_shows() {
        assert!(set(1, 2, 100.0));
        assert!(!set(1, 3, 0.0));
        let last = Tooltip {
            content: 3,
            delay: DEFAULT_DELAY,
        };
        assert_eq!(get(1), Some(last));
        crate::widget::release(1);
        assert_eq!(get(1), None);
    }

    #[test]
    fn only_a_positive_delay_replaces_the_default() {
        let delay = |ms| {
            set(4, 5, ms);
            get(4).unwrap().delay
        };
        assert_eq!(delay(1.0), Duration::from_millis(1));
        for ms in [0.0, -1.0, f64::NAN] {
            assert_eq!(delay(ms), DEFAULT_DELAY);
        }
        for ms in [4_294_967_296.0, f64::INFINITY] {
            assert_eq!(delay(ms), MAX_DELAY);
        }
    }

    #[test]
    fn a_tooltip_stays_on_the_screen() {
        let screen = Rect {
            x: 100.0,
            y: 0.0,
            width: 200.0,
            height: 100.0,
        };
        let sized = |x, y, width, height| {
            let widget = Rect {
                x,
                y,
                width: 20.0,
                height: 10.0,
            };
            place(widget, width, height, screen)
        };
        let at = |x, y| sized(x, y, 50.0, 30.0);
        assert_eq!(at(110.0, 10.0), (110.0, 24.0));
        assert_eq!(at(110.0, 80.0), (110.0, 46.0));
        assert_eq!(at(280.0, 10.0), (246.0, 24.0));
        assert_eq!(at(90.0, 10.0), (104.0, 24.0));
        // Neither under nor over the widget.
        assert_eq!(sized(110.0, 40.0, 50.0, 90.0), (110.0, 0.0));
        // Without room for both gaps, and without room at all.
        assert_eq!(sized(110.0, 10.0, 198.0, 30.0), (101.0, 24.0));
        assert_eq!(sized(110.0, 40.0, 250.0, 150.0), (100.0, 0.0));
    }
}
