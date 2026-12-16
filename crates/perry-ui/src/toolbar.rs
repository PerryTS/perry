//! Toolbars: the items of each one, and the rows of the backends without a native toolbar.

use std::cell::RefCell;
use std::collections::HashSet;

thread_local! {
    static ITEMS: RefCell<HashSet<(i64, String)>> = RefCell::default();
    static ROWS: RefCell<Vec<Row>> = const { RefCell::new(Vec::new()) };
}

/// Whether a toolbar has no item with this identifier yet. It has one from now on.
pub fn claim(toolbar: i64, identifier: String) -> bool {
    ITEMS.with_borrow_mut(|items| items.insert((toolbar, identifier)))
}

/// What a backend does to show a toolbar as a widget above the content of a window.
pub struct Column {
    /// A new column of a toolbar and a body, which fills the rest. Both leave their parents.
    pub create: fn(i64, i64) -> i64,
    pub remove_child: fn(i64, i64),
    /// Set the body of a window again to what it is, through [`body`], if it has one.
    pub reset_body: fn(Option<i64>),
}

struct Row {
    toolbar: i64,
    /// `None` is the window of the app.
    window: Option<i64>,
    /// The column that holds the toolbar and the body, once the window has a body.
    column: Option<i64>,
}

/// Put a toolbar in a window, in place of the one it had.
pub fn attach(ops: &Column, toolbar: i64, window: Option<i64>) {
    let replaced = ROWS.with_borrow_mut(|rows| {
        let here = |row: &Row| (row.toolbar, row.window) == (toolbar, window);
        if rows.iter().any(here) {
            return None;
        }
        let (gone, kept) = std::mem::take(rows)
            .into_iter()
            .partition::<Vec<_>, _>(|row| row.toolbar == toolbar || row.window == window);
        *rows = kept;
        rows.push(Row {
            toolbar,
            window,
            column: None,
        });
        Some(gone)
    });
    let Some(replaced) = replaced else {
        return;
    };
    for row in replaced {
        if let Some(column) = row.column {
            (ops.remove_child)(column, row.toolbar);
        }
    }
    (ops.reset_body)(window);
}

/// The widget that shows `body` in a window: `body`, or a column of its toolbar and `body`.
pub fn body(ops: &Column, window: Option<i64>, body: i64) -> i64 {
    let row = ROWS.with_borrow(|rows| {
        let row = rows.iter().find(|row| row.window == window)?;
        Some((row.toolbar, row.column))
    });
    let Some((toolbar, earlier)) = row else {
        return body;
    };
    if earlier == Some(body) {
        return body;
    }
    if let Some(earlier) = earlier {
        (ops.remove_child)(earlier, toolbar);
    }
    let column = (ops.create)(toolbar, body);
    ROWS.with_borrow_mut(|rows| {
        if let Some(row) = rows.iter_mut().find(|row| row.toolbar == toolbar) {
            row.column = Some(column);
        }
    });
    column
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    thread_local! {
        /// The children of each column. The first column is 100.
        static COLUMNS: RefCell<Vec<Vec<i64>>> = const { RefCell::new(Vec::new()) };
        static BODIES: RefCell<HashMap<Option<i64>, i64>> = RefCell::default();
    }

    static OPS: Column = Column {
        create: |toolbar, body| {
            COLUMNS.with_borrow_mut(|columns| {
                columns.push(vec![toolbar, body]);
                99 + columns.len() as i64
            })
        },
        remove_child: |column, child| {
            COLUMNS.with_borrow_mut(|columns| {
                columns[column as usize - 100].retain(|other| *other != child)
            })
        },
        reset_body: |window| {
            if let Some(body) = BODIES.with_borrow(|bodies| bodies.get(&window).copied()) {
                set_body(window, body);
            }
        },
    };

    /// As a backend does it. Gives what the window shows.
    fn set_body(window: Option<i64>, widget: i64) -> i64 {
        let shown = body(&OPS, window, widget);
        BODIES.with_borrow_mut(|bodies| bodies.insert(window, shown));
        shown
    }

    fn columns() -> Vec<Vec<i64>> {
        COLUMNS.with_borrow(Clone::clone)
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
        assert_eq!(set_body(Some(5), 8), 8);
        assert_eq!(set_body(None, 7), 100);
        // The same place again changes nothing.
        attach(&OPS, 1, None);
        assert_eq!(set_body(None, 100), 100);
        assert_eq!(columns(), [[1, 7]]);
    }

    #[test]
    fn a_toolbar_is_in_one_window_and_a_window_has_one_toolbar() {
        set_body(None, 7);
        attach(&OPS, 1, None);
        assert_eq!(columns(), [[1, 7]]);
        set_body(None, 8);
        assert_eq!(columns(), [vec![7], vec![1, 8]]);

        set_body(Some(5), 9);
        attach(&OPS, 1, Some(5));
        assert_eq!(columns(), [vec![7], vec![8], vec![1, 9]]);

        // The earlier column, which has only the body now, is the body.
        attach(&OPS, 2, Some(5));
        assert_eq!(columns()[2..], [vec![9], vec![2, 102]]);
    }
}
