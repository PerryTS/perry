//! Which scroll views call the program when the end of their content is near.

use crate::callback::Callback;
use crate::scroll_end::ScrollEnd;
use std::cell::RefCell;
use std::collections::HashMap;

thread_local! {
    static ENDS: RefCell<HashMap<i64, (ScrollEnd, Callback)>> = RefCell::default();
}

/// Call `callback` near the end of `scroll`, in place of an earlier one. Returns whether it is
/// the first, so the backend has to follow the scroll view.
pub fn on_end(scroll: i64, callback: f64, threshold_px: f64) -> bool {
    let end = (ScrollEnd::pixels(threshold_px), Callback::new(callback));
    ENDS.with_borrow_mut(|ends| ends.insert(scroll, end))
        .is_none()
}

/// The callback to call now that `scroll` has `below` pixels of content under its visible part.
#[must_use]
pub fn scrolled(scroll: i64, below: f64) -> Option<Callback> {
    ENDS.with_borrow_mut(|ends| {
        let (end, callback) = ends.get_mut(&scroll)?;
        end.scrolled(below, 1.0).then(|| callback.clone())
    })
}

pub(crate) fn release(scroll: i64) {
    ENDS.with_borrow_mut(|ends| ends.remove(&scroll));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_callback_follows_the_scroll_view() {
        assert!(on_end(1, 0.0, 10.0));
        assert!(!on_end(1, 0.0, 50.0));
        assert!(scrolled(1, 51.0).is_none());
        assert!(scrolled(1, 50.0).is_some());
        assert!(scrolled(1, 0.0).is_none());
        crate::widget::release(1);
        assert!(scrolled(1, 0.0).is_none());
    }
}
