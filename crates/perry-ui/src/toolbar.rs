//! Toolbars: the items of each one, and where it is in the backends without a native toolbar.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

thread_local! {
    static ITEMS: RefCell<HashSet<(i64, String)>> = RefCell::default();
    static PLACES: RefCell<HashMap<Window, Place>> = RefCell::default();
}

/// `None` is the window of the app.
pub type Window = Option<i64>;

/// Whether a toolbar has no item with this identifier yet. It has one from now on.
pub fn claim(toolbar: i64, identifier: String) -> bool {
    ITEMS.with_borrow_mut(|items| items.insert((toolbar, identifier)))
}

/// What a backend does to show a toolbar as a widget above the body of a window. The shared code
/// keeps the body that the program set, so a column never goes inside another.
pub struct Column {
    /// A column of a toolbar and a body, which fills the rest. Both leave their parents.
    pub create: fn(i64, i64) -> i64,
    /// Drop a column that its window no longer shows. What stays is in its new place already.
    pub retire: fn(i64),
    /// Show a widget as the whole content of a window. It leaves its parent.
    pub show: fn(Window, i64),
}

#[derive(Clone, Copy, Default)]
struct Place {
    body: Option<i64>,
    toolbar: Option<i64>,
    /// What the window shows when it has both.
    column: Option<i64>,
}

/// Put a toolbar in a window, in place of the one it had.
pub fn attach(ops: &Column, toolbar: i64, window: Window) {
    let earlier = window_of(toolbar);
    if earlier == Some(window) {
        return;
    }
    PLACES.with_borrow_mut(|places| {
        if let Some(place) = earlier.and_then(|earlier| places.get_mut(&earlier)) {
            place.toolbar = None;
        }
        places.entry(window).or_default().toolbar = Some(toolbar);
    });
    if let Some(earlier) = earlier {
        update(ops, earlier);
    }
    update(ops, window);
}

/// Show a body in a window, under its toolbar if it has one.
pub fn set_body(ops: &Column, window: Window, body: i64) {
    PLACES.with_borrow_mut(|places| places.entry(window).or_default().body = Some(body));
    update(ops, window);
}

/// The window of a toolbar, if it is in one.
pub fn window_of(toolbar: i64) -> Option<Window> {
    PLACES.with_borrow(|places| {
        let mut places = places.iter();
        places.find_map(|(window, place)| (place.toolbar == Some(toolbar)).then_some(*window))
    })
}

/// Whether a widget is the toolbar of a window, or its column.
pub fn holds(widget: i64) -> bool {
    PLACES.with_borrow(|places| {
        let mut places = places.values();
        places.any(|place| [place.toolbar, place.column].contains(&Some(widget)))
    })
}

/// Outside the borrow, because a backend can run the program.
fn update(ops: &Column, window: Window) {
    let place = PLACES.with_borrow(|places| places.get(&window).copied().unwrap_or_default());
    let Some(body) = place.body else {
        return;
    };
    let column = place.toolbar.map(|toolbar| (ops.create)(toolbar, body));
    PLACES.with_borrow_mut(|places| places.entry(window).or_default().column = column);
    (ops.show)(window, column.unwrap_or(body));
    if let Some(column) = place.column {
        (ops.retire)(column);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    thread_local! {
        /// The parent of each widget. The first column is 100.
        static PARENTS: RefCell<HashMap<i64, i64>> = RefCell::default();
        static COLUMNS: RefCell<i64> = const { RefCell::new(99) };
        static SHOWN: RefCell<HashMap<Window, i64>> = RefCell::default();
    }

    static OPS: Column = Column {
        create: |toolbar, body| {
            let column = COLUMNS.with_borrow_mut(|last| {
                *last += 1;
                *last
            });
            PARENTS.with_borrow_mut(|parents| parents.extend([(toolbar, column), (body, column)]));
            column
        },
        retire: |column| {
            PARENTS.with_borrow_mut(|parents| parents.retain(|_, parent| *parent != column));
        },
        show: |window, widget| {
            PARENTS.with_borrow_mut(|parents| parents.remove(&widget));
            SHOWN.with_borrow_mut(|shown| shown.insert(window, widget));
        },
    };

    /// What a window shows: a body alone, or a column and what it has.
    fn shown(window: Window) -> (i64, Vec<i64>) {
        let widget = SHOWN.with_borrow(|shown| shown[&window]);
        let mut children: Vec<i64> = PARENTS.with_borrow(|parents| {
            let children = parents.iter().filter(|(_, parent)| **parent == widget);
            children.map(|(child, _)| *child).collect()
        });
        children.sort();
        (widget, children)
    }

    #[test]
    fn an_identifier_names_one_item_of_a_toolbar() {
        assert!(claim(1, "save".into()));
        assert!(!claim(1, "save".into()));
        assert!(claim(1, "open".into()));
        assert!(claim(2, "save".into()));
    }

    #[test]
    fn a_toolbar_waits_for_the_body_of_its_window() {
        attach(&OPS, 1, None);
        assert_eq!(window_of(1), Some(None));
        set_body(&OPS, Some(5), 8);
        assert_eq!(shown(Some(5)), (8, vec![]));
        set_body(&OPS, None, 7);
        // The same place again changes nothing.
        attach(&OPS, 1, None);
        assert_eq!(shown(None), (100, vec![1, 7]));
        assert!(holds(1) && holds(100) && !holds(7));

        set_body(&OPS, None, 9);
        assert_eq!(shown(None), (101, vec![1, 9]));
        assert!(!holds(100));
    }

    #[test]
    fn a_toolbar_is_in_one_window_and_a_window_has_one_toolbar() {
        set_body(&OPS, None, 7);
        set_body(&OPS, Some(5), 8);
        attach(&OPS, 1, None);
        attach(&OPS, 1, Some(5));
        assert_eq!(shown(None), (7, vec![]));
        assert_eq!(shown(Some(5)).1, [1, 8]);

        attach(&OPS, 2, Some(5));
        assert_eq!(window_of(1), None);
        attach(&OPS, 1, Some(5));
        assert_eq!(shown(Some(5)).1, [1, 8]);
    }
}
