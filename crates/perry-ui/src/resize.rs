//! What a program listens to of a widget's size. A backend tells it here when a widget's size
//! may have changed; only a new size reaches the program.

use std::cell::RefCell;
use std::collections::BTreeMap;

use crate::callback::Callback;

struct Listener {
    callback: Callback,
    /// The size the program was last told, in points.
    size: Option<(f64, f64)>,
}

thread_local! {
    static WIDGETS: RefCell<BTreeMap<i64, Listener>> = const { RefCell::new(BTreeMap::new()) };
}

/// Set the callback of `widget`, replacing the one before it. `true` when the widget had none,
/// so that the backend starts to watch it. The next size is reported even if it is the last
/// one the program was told.
pub fn listen(widget: i64, callback: f64) -> bool {
    let callback = Callback::new(callback);
    WIDGETS.with_borrow_mut(|widgets| {
        widgets
            .insert(
                widget,
                Listener {
                    callback,
                    size: None,
                },
            )
            .is_none()
    })
}

pub fn listens(widget: i64) -> bool {
    WIDGETS.with_borrow(|widgets| widgets.contains_key(&widget))
}

/// `widget` is `width` × `height` points: tell the program if that is new.
pub fn resized(widget: i64, width: f64, height: f64) {
    let callback = WIDGETS.with_borrow_mut(|widgets| {
        let listener = widgets.get_mut(&widget)?;
        let size = Some((width, height));
        (listener.size != size).then(|| {
            listener.size = size;
            listener.callback.clone()
        })
    });
    if let Some(callback) = callback {
        callback.call_with(|| [width, height]);
    }
}

pub(crate) fn release(widget: i64) {
    WIDGETS.with_borrow_mut(|widgets| widgets.remove(&widget));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_widget_listens_until_it_is_released() {
        assert!(!listens(3));
        assert!(listen(3, 0.0));
        assert!(!listen(3, 0.0));
        assert!(listens(3));
        release(3);
        assert!(!listens(3));
    }

    #[test]
    fn only_a_new_size_is_kept() {
        listen(4, 0.0);
        let size = || WIDGETS.with_borrow(|widgets| widgets[&4].size);
        assert_eq!(size(), None);
        WIDGETS.with_borrow_mut(|widgets| widgets.get_mut(&4).unwrap().size = Some((10.0, 20.0)));
        listen(4, 0.0);
        assert_eq!(size(), None, "a new callback hears the size again");
        release(4);
    }
}
