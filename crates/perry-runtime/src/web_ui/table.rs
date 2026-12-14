//! `perry/ui` Table as an HTML table, selecting and sorting as `NSTableView` does.
use super::dom::{element, Dom};
use super::{with_text, Host};
use crate::web_state::{self, Callback, Control};
use crate::{closure, gc, string, value, StringHeader};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

#[cfg(test)]
use self::sink::*;

#[cfg(not(test))]
#[link(wasm_import_module = "env")]
unsafe extern "C" {
    /// Reports, as `"<key> <modifiers>"`, a click in the nearest
    /// `data-perry-pick` element and an up or down arrow key on the node.
    fn perry_dom_on_pick(node: i32, listener: i32);
}

#[derive(Default)]
struct Table {
    columns: usize,
    rows: usize,
    render: Option<Callback>,
    on_select: Option<Callback>,
    on_sort: Option<Callback>,
    headers: Vec<i64>,
    body: i64,
    lines: Vec<i64>,
    selection: Selection,
    sort: Option<(usize, bool)>,
    filter: Vec<u8>,
    /// Counts reloads: a cell renderer can start one inside another.
    reloads: u64,
}

#[derive(Default)]
struct Selection {
    rows: BTreeSet<usize>,
    /// The row picked last, which `tableGetSelectedRow` answers.
    last: Option<usize>,
    /// Where a shift-click's range starts.
    anchor: usize,
    multiple: bool,
}

impl Selection {
    /// Whether the pick changed the selected rows.
    fn pick(&mut self, row: usize, toggle: bool, extend: bool) -> bool {
        let before = self.rows.clone();
        if extend && self.multiple && !self.rows.is_empty() {
            self.rows = (self.anchor.min(row)..=self.anchor.max(row)).collect();
            self.last = Some(row);
        } else {
            self.anchor = row;
            if toggle && self.rows.remove(&row) {
                self.last = self.rows.last().copied();
            } else {
                if !(toggle && self.multiple) {
                    self.rows.clear();
                }
                self.rows.insert(row);
                self.last = Some(row);
            }
        }
        self.rows != before
    }

    fn truncate(&mut self, rows: usize) {
        self.rows.retain(|&row| row < rows);
        if self.last.is_some_and(|row| row >= rows) {
            self.last = self.rows.last().copied();
        }
        self.anchor = self.anchor.min(rows.saturating_sub(1));
    }
}

crate::perry_thread_local! {
    static TABLES: RefCell<BTreeMap<i64, Table>> = RefCell::default();
}

/// No borrow is held across `f`, so it must not call into the guest.
fn table<T>(node: i64, f: impl FnOnce(&mut Table) -> T) -> Option<T> {
    TABLES.with(|all| all.borrow_mut().get_mut(&node).map(f))
}

fn call2(callback: &Callback, a: f64, b: f64) -> f64 {
    let scope = gc::RuntimeHandleScope::new();
    let active = scope.root_nanbox_f64(callback.get());
    let ptr =
        value::js_nanbox_get_pointer(active.get_nanbox_f64()) as *const closure::ClosureHeader;
    closure::js_closure_call2(ptr, closure::plain_call_receiver(), a, b)
}

fn child_element(parent: i64, tag: &str) -> i64 {
    let node = element(tag, &[]);
    Dom::append(parent, node);
    node
}

fn paint(node: i64) {
    let Some(rows) = table(node, |t| {
        t.lines
            .iter()
            .enumerate()
            .map(|(row, &line)| (line, t.selection.rows.contains(&row)))
            .collect::<Vec<_>>()
    }) else {
        return;
    };
    for (line, selected) in rows {
        let (aria, color): (&[u8], &str) = if selected {
            (b"true", "rgba(0,122,255,0.25)")
        } else {
            (b"false", "")
        };
        Dom::set_attribute(line, "aria-selected", aria);
        Dom::set_style(line, "background-color", color);
    }
}

/// Renders every row's cells, not only the visible ones.
// shortcut: no virtualization; add it when a table of thousands of rows is slow.
fn reload(node: i64) {
    let Some((body, rows, columns, Some(render), current)) = table(node, |t| {
        t.reloads += 1;
        t.lines.clear();
        (t.body, t.rows, t.columns, t.render.clone(), t.reloads)
    }) else {
        return;
    };
    Dom::clear(body);
    for row in 0..rows {
        let line = child_element(body, "tr");
        Dom::set_attribute(line, "data-perry-pick", format!("{row}").as_bytes());
        table(node, |t| t.lines.push(line));
        for column in 0..columns {
            let cell = child_element(line, "td");
            let child = call2(&render, row as f64, column as f64);
            // A newer reload has already rebuilt and painted the body.
            if table(node, |t| t.reloads) != Some(current) {
                return;
            }
            let child = value::js_nanbox_get_pointer(child);
            if child != 0 {
                Dom::append(cell, child);
            }
        }
    }
    paint(node);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_table_create(rows: f64, columns: f64, render: f64) -> i64 {
    let scope = gc::RuntimeHandleScope::new();
    let render = scope.root_nanbox_f64(render);
    // The wrapper scrolls; it is also what takes the keyboard.
    let node = element("div", &[]);
    for (name, value) in [
        ("overflow", "auto"),
        ("flex", "1 1 0%"),
        ("min-height", "0"),
    ] {
        Dom::set_style(node, name, value);
    }
    Dom::set_attribute(node, "tabindex", b"0");
    let grid = child_element(node, "table");
    Dom::set_style(grid, "border-collapse", "collapse");
    Dom::set_style(grid, "text-align", "left");
    Dom::set_style(grid, "cursor", "default");
    let head = child_element(child_element(grid, "thead"), "tr");
    // The casts saturate, so a negative or NaN count renders nothing.
    let columns = columns as usize;
    let headers = (0..columns)
        .map(|column| {
            let header = child_element(head, "th");
            Dom::set_attribute(header, "data-perry-pick", format!("h{column}").as_bytes());
            header
        })
        .collect();
    let state = Table {
        columns,
        rows: rows as usize,
        render: web_state::slot(render.get_nanbox_f64()),
        headers,
        body: child_element(grid, "tbody"),
        ..Table::default()
    };
    TABLES.with(|all| all.borrow_mut().insert(node, state));
    let listener = web_state::listener(Control::Widget { widget: node });
    unsafe { perry_dom_on_pick(node as i32, listener) };
    reload(node);
    node
}

/// A pick is `"<row>|h<column>|ArrowUp|ArrowDown <modifiers>"`, the modifiers
/// Perry's bits. False when `node` is not a table.
pub(super) fn on_event(node: i64, event: &str) -> bool {
    let Some((key, modifiers)) = event.split_once(' ') else {
        return false;
    };
    let modifiers: u32 = modifiers.parse().unwrap_or(0);
    let Some((current, rows)) = table(node, |t| (t.selection.last, t.rows)) else {
        return false;
    };
    if let Some(column) = key.strip_prefix('h').and_then(|c| c.parse::<usize>().ok()) {
        let Some((Some(callback), ascending)) = table(node, |t| {
            let callback = t.on_sort.clone();
            // A second click on the sorted column reverses it.
            let ascending = !matches!(t.sort, Some((sorted, true)) if sorted == column);
            if callback.is_some() {
                t.sort = Some((column, ascending));
            }
            (callback, ascending)
        }) else {
            return true;
        };
        call2(&callback, column as f64, f64::from(u8::from(ascending)));
        return true;
    }
    let row = match key {
        "ArrowUp" => Some(current.map_or(0, |row| row.saturating_sub(1))),
        "ArrowDown" => Some(current.map_or(0, |row| row + 1)),
        _ => key.parse().ok(),
    };
    let Some(row) = row.filter(|&row| row < rows) else {
        return true;
    };
    let arrow = key.starts_with("Arrow");
    // Cmd on Apple platforms and Ctrl elsewhere toggles; Shift extends.
    let (toggle, extend) = (!arrow && modifiers & 9 != 0, modifiers & 2 != 0);
    let changed = table(node, |t| {
        t.selection
            .pick(row, toggle, extend)
            .then(|| (t.on_select.clone(), t.selection.last))
    })
    .flatten();
    let Some((callback, last)) = changed else {
        return true;
    };
    paint(node);
    if let (Some(callback), Some(row)) = (callback, last) {
        let scope = gc::RuntimeHandleScope::new();
        let active = scope.root_nanbox_f64(callback.get());
        let ptr =
            value::js_nanbox_get_pointer(active.get_nanbox_f64()) as *const closure::ClosureHeader;
        closure::js_closure_call1(ptr, closure::plain_call_receiver(), row as f64);
    }
    true
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_table_set_column_header(node: i64, column: i64, title: i64) {
    let header = table(node, |t| {
        usize::try_from(column)
            .ok()
            .and_then(|c| t.headers.get(c).copied())
    });
    let Some(header) = header.flatten() else {
        return;
    };
    let scope = gc::RuntimeHandleScope::new();
    let title = scope.root_string_ptr(title as *const StringHeader);
    with_text(&title, |title| Dom::set_text(header, title));
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_table_set_column_width(node: i64, column: i64, width: f64) {
    let header = table(node, |t| {
        usize::try_from(column)
            .ok()
            .and_then(|c| t.headers.get(c).copied())
    });
    if let Some(header) = header.flatten() {
        let length = format!("{width}px");
        for property in ["width", "min-width", "max-width"] {
            Dom::set_style(header, property, &length);
        }
        Dom::set_style(header, "box-sizing", "border-box");
    }
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_table_update_row_count(node: i64, count: i64) {
    let rows = usize::try_from(count).unwrap_or(0);
    if table(node, |t| {
        t.rows = rows;
        t.selection.truncate(rows);
    })
    .is_some()
    {
        reload(node);
    }
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_table_set_on_row_select(node: i64, callback: f64) {
    let slot = web_state::slot(callback);
    table(node, |t| t.on_select = slot);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_table_set_on_sort_change(node: i64, callback: f64) {
    let slot = web_state::slot(callback);
    table(node, |t| t.on_sort = slot);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_table_get_selected_row(node: i64) -> i64 {
    let row = table(node, |t| t.selection.last).flatten();
    row.map_or(-1, |row| row as i64)
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_table_set_allows_multiple_selection(node: i64, allow: i64) {
    table(node, |t| t.selection.multiple = allow != 0);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_table_get_selected_rows_count(node: i64) -> i64 {
    table(node, |t| t.selection.rows.len() as i64).unwrap_or(0)
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_table_get_selected_row_at(node: i64, n: i64) -> i64 {
    let row = table(node, |t| {
        usize::try_from(n)
            .ok()
            .and_then(|n| t.selection.rows.iter().nth(n).copied())
    });
    row.flatten().map_or(-1, |row| row as i64)
}

/// Passive, as natively: the program reads it back and sets the row count.
#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_table_set_filter_text(node: i64, text: i64) {
    let scope = gc::RuntimeHandleScope::new();
    let text = scope.root_string_ptr(text as *const StringHeader);
    with_text(&text, |text| {
        table(node, |t| t.filter = text.to_vec());
    });
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_table_get_filter_text(node: i64) -> i64 {
    let text = table(node, |t| t.filter.clone()).unwrap_or_default();
    string::js_string_from_builder_bytes(&text) as i64
}

#[cfg(test)]
mod sink {
    pub(super) unsafe fn perry_dom_on_pick(_: i32, _: i32) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_follows_the_table_view() {
        let mut selection = Selection::default();
        assert!(selection.pick(1, false, false));
        assert!(!selection.pick(1, false, false));
        // Single selection ignores a range and deselects on a toggle.
        assert!(selection.pick(3, false, true));
        assert_eq!(selection.last, Some(3));
        assert!(selection.pick(3, true, false));
        assert_eq!((selection.rows.len(), selection.last), (0, None));

        selection.multiple = true;
        selection.pick(1, false, false);
        selection.pick(3, false, true);
        assert_eq!(selection.rows, BTreeSet::from([1, 2, 3]));
        selection.pick(2, true, false);
        assert_eq!(selection.rows, BTreeSet::from([1, 3]));
        selection.truncate(2);
        assert_eq!(
            (selection.rows.clone(), selection.last),
            (BTreeSet::from([1]), Some(1))
        );
    }
}
