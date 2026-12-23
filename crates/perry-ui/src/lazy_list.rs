//! The rows of each `LazyVStack`.

use crate::callback::Callback;
use crate::js;
use crate::reactive::owner::{self, OwnerId};
use crate::scroll_end::ScrollEnd;
use std::cell::RefCell;
use std::collections::HashMap;
use std::mem::ManuallyDrop;

/// Height of a row until the program gives another.
pub const DEFAULT_ROW_HEIGHT: f64 = 44.0;

struct List {
    count: i64,
    render: Callback,
    end: Option<(ScrollEnd, Callback)>,
    /// Owner the rows are created under: the one current when the list was.
    owner: Option<OwnerId>,
    rows: HashMap<i64, Row>,
    /// Counts the calls of [`render_all`].
    pass: u64,
}

/// A rendered row. What its render created is released when this drops.
pub struct Row {
    /// The widget that the render returned, or 0.
    pub widget: i64,
    owner: OwnerId,
}

impl Drop for Row {
    fn drop(&mut self) {
        owner::dispose(self.owner);
    }
}

thread_local! {
    /// Never dropped: at the end of its thread a row has no runtime to clean up with.
    static LISTS: ManuallyDrop<RefCell<HashMap<i64, List>>> = ManuallyDrop::default();
}

fn lists<R>(change: impl FnOnce(&mut HashMap<i64, List>) -> R) -> R {
    LISTS.with(|lists| change(&mut lists.borrow_mut()))
}

fn with<R>(list: i64, change: impl FnOnce(&mut List) -> R) -> Option<R> {
    lists(|lists| lists.get_mut(&list).map(change))
}

/// Start the list of the widget `list`, which ends with the owner of that widget.
pub fn open(list: i64, count: i64, render: f64) {
    let new = List {
        count: count.max(0),
        render: Callback::new(render),
        end: None,
        owner: owner::current(),
        rows: HashMap::new(),
        pass: 0,
    };
    lists(|lists| lists.insert(list, new));
    owner::on_cleanup(move || {
        // The rows run cleanups of the program, which can use another list.
        let closed = lists(|lists| lists.remove(&list));
        drop(closed);
    });
}

/// Whether the widget `list` is a `LazyVStack`.
pub fn is_open(list: i64) -> bool {
    with(list, |_| ()).is_some()
}

pub fn count(list: i64) -> i64 {
    with(list, |list| list.count).unwrap_or(0)
}

pub fn set_count(list: i64, count: i64) {
    with(list, |list| {
        let count = count.max(0);
        if let Some((end, _)) = list.end.as_mut().filter(|_| count > list.count) {
            end.grew();
        }
        list.count = count;
    });
}

/// Render the row `index`. `None` when the list has no such row: a layout that precedes a reload
/// can still ask for one past the new end.
pub fn render(list: i64, index: i64) -> Option<Row> {
    let (render, parent) = with(list, |list| {
        (0..list.count)
            .contains(&index)
            .then(|| (list.render.clone(), list.owner))
    })??;
    let mut row = Row {
        widget: 0,
        owner: owner::create(parent),
    };
    let widget = owner::with_owner(row.owner, || render.call_with(|| [index as f64]));
    row.widget = widget.map_or(0, js::pointer);
    Some(row)
}

/// Hold `row` until [`forget`] gets the same `key` or the list ends.
pub fn keep(list: i64, key: i64, row: Row) {
    let mut row = Some(row);
    // Either row is released here, where its cleanups can use a list.
    let replaced = with(list, |list| list.rows.insert(key, row.take()?));
    drop((replaced, row));
}

/// The row under `key` left the screen or is about to be rendered again.
pub fn forget(list: i64, key: i64) {
    let gone = with(list, |list| list.rows.remove(&key));
    drop(gone);
}

/// Render every row, for a backend that does not follow what is visible. `place` gets the widget
/// of each, in order. A render can update its own list: the rows of that update are then the ones
/// that stay, and this call ends.
pub fn render_all(list: i64, mut place: impl FnMut(i64)) {
    let Some((old, pass)) = with(list, |list| {
        list.pass += 1;
        (std::mem::take(&mut list.rows), list.pass)
    }) else {
        return;
    };
    drop(old);
    for index in 0..count(list) {
        let row = render(list, index);
        if with(list, |list| list.pass) != Some(pass) {
            return;
        }
        if let Some(row) = row {
            let widget = row.widget;
            keep(list, index, row);
            place(widget);
        }
    }
}

/// Call `callback` when the user is `threshold_rows` from the end or closer, in place of an
/// earlier one.
pub fn on_end(list: i64, callback: f64, threshold_rows: i64) {
    let end = (ScrollEnd::new(threshold_rows), Callback::new(callback));
    with(list, |list| list.end.replace(end));
}

/// The callback to call now that `list` has rows of `below` in total height under its visible
/// part.
#[must_use]
pub fn scrolled(list: i64, below: f64, row_height: f64) -> Option<Callback> {
    with(list, |list| {
        let (end, callback) = list.end.as_mut()?;
        end.scrolled(below, row_height).then(|| callback.clone())
    })?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    /// A row whose release adds one to the count.
    fn row(released: &Rc<Cell<u32>>) -> Row {
        let owner = owner::create(None);
        let released = released.clone();
        owner::with_owner(owner, || {
            owner::on_cleanup(move || released.set(released.get() + 1));
        });
        Row { widget: 0, owner }
    }

    #[test]
    fn a_row_is_released_once_it_is_replaced_or_forgotten_or_its_list_ends() {
        let released = Rc::default();
        let scope = owner::create(None);
        owner::with_owner(scope, || open(1, 3, 0.0));
        keep(1, 10, row(&released));
        keep(1, 11, row(&released));
        keep(1, 10, row(&released));
        assert_eq!(released.get(), 1);
        forget(1, 10);
        forget(1, 10);
        assert_eq!(released.get(), 2);
        owner::dispose(scope);
        assert_eq!(released.get(), 3);
        assert_eq!(count(1), 0);
        keep(1, 12, row(&released));
        assert_eq!(released.get(), 4);
    }

    #[test]
    fn only_the_rows_of_the_list_render() {
        open(2, 2, 0.0);
        assert!(render(2, 1).is_some());
        assert!(render(2, 2).is_none());
        assert!(render(2, -1).is_none());
        set_count(2, -5);
        assert_eq!(count(2), 0);
        let mut placed = 0;
        set_count(2, 3);
        render_all(2, |_| placed += 1);
        assert_eq!(placed, 3);
    }

    #[test]
    fn only_the_last_of_two_nested_passes_places_rows() {
        open(4, 3, 0.0);
        let (mut outer, mut inner) = (0, 0);
        render_all(4, |_| {
            outer += 1;
            render_all(4, |_| inner += 1);
        });
        assert_eq!((outer, inner), (1, 3));
        assert_eq!(with(4, |list| list.rows.len()), Some(3));
    }

    #[test]
    fn the_end_fires_again_once_rows_are_added() {
        open(3, 5, 0.0);
        assert!(scrolled(3, 0.0, 10.0).is_none());
        on_end(3, 0.0, 2);
        assert!(scrolled(3, 21.0, 10.0).is_none());
        assert!(scrolled(3, 20.0, 10.0).is_some());
        assert!(scrolled(3, 20.0, 10.0).is_none());
        set_count(3, 4);
        assert!(scrolled(3, 20.0, 10.0).is_none());
        set_count(3, 6);
        assert!(scrolled(3, 20.0, 10.0).is_some());
    }
}
