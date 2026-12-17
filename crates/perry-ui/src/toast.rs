//! The messages of `showToast`. One is on the screen at a time and the others wait, for it to
//! leave or for a window to show them in.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::time::Duration;

/// How long a toast is on the screen, with both fades.
pub const DURATION: Duration = Duration::from_millis(2500);
pub const FADE: Duration = Duration::from_millis(250);

/// Puts a message on the screen, and calls [`finished`] once, after [`DURATION`]. Returns
/// `false` while it has nowhere to show it, and then does not call it.
pub type Present = fn(message: &str) -> bool;

struct Toasts {
    waiting: VecDeque<(String, Present)>,
    showing: bool,
}

thread_local! {
    /// Of the main thread, the only one that shows toasts.
    static TOASTS: RefCell<Toasts> = const {
        RefCell::new(Toasts { waiting: VecDeque::new(), showing: false })
    };
}

pub fn show(message: String, present: Present) {
    TOASTS.with_borrow_mut(|toasts| toasts.waiting.push_back((message, present)));
    resume();
}

/// Show the next toast if none is on the screen. A backend calls it when a window can show one.
pub fn resume() {
    let next = TOASTS.with_borrow_mut(|toasts| {
        if toasts.showing {
            return None;
        }
        let next = toasts.waiting.pop_front();
        toasts.showing = next.is_some();
        next
    });
    let Some((message, present)) = next else {
        return;
    };
    if !present(&message) {
        TOASTS.with_borrow_mut(|toasts| {
            toasts.showing = false;
            toasts.waiting.push_front((message, present));
        });
    }
}

/// The toast left the screen.
pub fn finished() {
    TOASTS.with_borrow_mut(|toasts| toasts.showing = false);
    resume();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    thread_local! {
        static WINDOW: Cell<bool> = const { Cell::new(false) };
        static SHOWN: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    fn present(message: &str) -> bool {
        if WINDOW.get() {
            SHOWN.with_borrow_mut(|shown| shown.push(message.to_owned()));
        }
        WINDOW.get()
    }

    #[test]
    fn toasts_wait_for_a_window_and_for_each_other() {
        let shown = || SHOWN.with_borrow(Clone::clone);
        show("a".to_owned(), present);
        show("b".to_owned(), present);
        assert!(shown().is_empty());
        WINDOW.set(true);
        resume();
        show("c".to_owned(), present);
        assert_eq!(shown(), ["a"]);
        finished();
        assert_eq!(shown(), ["a", "b"]);
        finished();
        finished();
        assert_eq!(shown(), ["a", "b", "c"]);
        show("d".to_owned(), present);
        assert_eq!(shown(), ["a", "b", "c", "d"]);
    }
}
