use crate::ffi::{js_gc_pin_user_ptr, js_string_from_bytes};
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{class, define_class, AnyThread, DefinedClass};
use objc2_app_kit::NSView;
use objc2_foundation::{MainThreadMarker, NSIndexSet, NSObject, NSString};
use perry_ui::callback::Callback;
use std::cell::RefCell;

struct TableEntry {
    table_view: Retained<NSView>,
    handle: i64,
    row_count: i64,
    col_count: i64,
    on_render: Callback,
    on_select: Option<Callback>,
    /// Called with the column index and whether the order is ascending.
    on_sort: Option<Callback>,
    /// The program reads it back and gives the rows that match; the table hides none.
    filter_text: String,
}

thread_local! {
    static TABLES: RefCell<Vec<TableEntry>> = const { RefCell::new(Vec::new()) };
}

/// What `read` gives for a table. `None` when `handle` is not a table.
fn with_table<R>(handle: i64, read: impl FnOnce(&mut TableEntry) -> R) -> Option<R> {
    TABLES.with_borrow_mut(|tables| {
        let entry = tables.iter_mut().find(|entry| entry.handle == handle);
        entry.map(read)
    })
}

/// The `NSTableView` of a table, whose widget is the scroll view around it. AppKit can call the
/// delegate while a message runs, so no borrow of the tables may be alive then.
fn table_view(handle: i64) -> Option<Retained<NSView>> {
    with_table(handle, |entry| entry.table_view.clone())
}

use perry_ffi::copy_string_from_raw as str_from_header;

// =============================================================================
// Delegate
// =============================================================================

pub struct PerryTableDelegateIvars {
    pub entry_idx: std::cell::Cell<usize>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "PerryTableDelegate"]
    #[ivars = PerryTableDelegateIvars]
    pub struct PerryTableDelegate;

    impl PerryTableDelegate {
        /// NSTableViewDataSource: return number of rows
        #[unsafe(method(numberOfRowsInTableView:))]
        fn number_of_rows(&self, _table_view: &AnyObject) -> i64 {
            let idx = self.ivars().entry_idx.get();
            TABLES.with(|t| t.borrow().get(idx).map(|e| e.row_count).unwrap_or(0))
        }

        /// NSTableViewDelegate: return cell view for (row, col)
        #[unsafe(method(tableView:viewForTableColumn:row:))]
        fn view_for_column(
            &self,
            table_view: &AnyObject,
            table_column: &AnyObject,
            row: i64,
        ) -> *mut NSView {
            let idx = self.ivars().entry_idx.get();
            let entry = TABLES.with_borrow(|tables| {
                tables.get(idx).map(|entry| (entry.on_render.clone(), entry.col_count))
            });
            let Some((on_render, col_count)) = entry else {
                return std::ptr::null_mut();
            };
            // Issue #556: replace `[table_view indexOfTableColumn:tc]`
            // with manual iteration over `tableColumns`. The direct
            // selector dispatch returns false for `respondsToSelector:`
            // on a real NSTableView in this delivery path (called from
            // `_addRowViewForVisibleRow`) — objc2 / the runtime then
            // routes via `___forwarding___`, which retains the
            // forwarding context object as if it were the receiver
            // and crashes inside `__retain_OA` on an NSCFString. The
            // pre-fix string-concat repro from the issue
            // (`Text("row " + n)`) consistently triggered this; the
            // array-index counter-example masked it via timing /
            // allocator-state interaction. Manual iteration through
            // `tableColumns objectAtIndex:` uses well-known selectors
            // that always dispatch directly.
            let col: i64 = unsafe {
                let columns: *mut AnyObject = msg_send![table_view, tableColumns];
                if columns.is_null() {
                    -1
                } else {
                    let count: i64 = msg_send![columns, count];
                    let mut found: i64 = -1;
                    let mut i: i64 = 0;
                    while i < count {
                        let c: *mut AnyObject = msg_send![columns, objectAtIndex: i as usize];
                        if c == table_column as *const _ as *mut AnyObject {
                            found = i;
                            break;
                        }
                        i += 1;
                    }
                    found
                }
            };
            if col < 0 || col >= col_count {
                return std::ptr::null_mut();
            }
            let Some(child_f64) = on_render.call_with(|| [row as f64, col as f64]) else {
                return std::ptr::null_mut();
            };
            // Issue #556: tag-validate before treating the closure
            // return as a widget handle. The closure SHOULD return a
            // Widget (POINTER_TAG = 0x7FFD), but if user code
            // accidentally returns a string or other non-widget value,
            // `js_nanbox_get_pointer` would happily extract its
            // pointer bits — which `get_widget` would then index into
            // WIDGETS, potentially returning a stale/wrong NSView.
            let bits = child_f64.to_bits();
            let tag = (bits >> 48) & 0xFFFF;
            if tag != 0x7FFD {
                return std::ptr::null_mut();
            }
            let child_handle = perry_ui::js::pointer(child_f64);
            if let Some(view) = super::get_widget(child_handle) {
                Retained::as_ptr(&view) as *mut NSView
            } else {
                std::ptr::null_mut()
            }
        }

        /// NSTableViewDataSource: sort descriptors changed (issue #473).
        /// User clicks a column header; NSTableView toggles the sort
        /// descriptor for that column (asc → desc → asc) and posts this
        /// callback. We forward (col_index, ascending) to the user's
        /// `set_on_sort_change` closure.
        #[unsafe(method(tableView:sortDescriptorsDidChange:))]
        fn sort_descriptors_did_change(
            &self,
            table_view: &AnyObject,
            _old_descriptors: &AnyObject,
        ) {
            let idx = self.ivars().entry_idx.get();
            crate::catch_callback_panic("table sort callback", std::panic::AssertUnwindSafe(|| {
                let on_sort = TABLES.with_borrow(|tables| tables.get(idx)?.on_sort.clone());
                let Some(on_sort) = on_sort else {
                    return;
                };
                unsafe {
                    let descs: *mut AnyObject = msg_send![table_view, sortDescriptors];
                    let count: usize = msg_send![descs, count];
                    if count == 0 {
                        return;
                    }
                    let first: *mut AnyObject = msg_send![descs, objectAtIndex: 0usize];
                    let key_ns: *mut AnyObject = msg_send![first, key];
                    if key_ns.is_null() {
                        return;
                    }
                    // Identifier shape from `create`: "col0", "col1", … —
                    // parse the trailing integer.
                    let utf8: *const i8 = msg_send![key_ns, UTF8String];
                    if utf8.is_null() {
                        return;
                    }
                    let cstr = std::ffi::CStr::from_ptr(utf8);
                    let key = cstr.to_string_lossy();
                    let col_index: i64 = key
                        .strip_prefix("col")
                        .and_then(|s| s.parse::<i64>().ok())
                        .unwrap_or(-1);
                    if col_index < 0 {
                        return;
                    }
                    let ascending: objc2::runtime::Bool = msg_send![first, ascending];
                    let asc_f = if ascending.as_bool() { 1.0 } else { 0.0 };
                    on_sort.call_with(|| [col_index as f64, asc_f]);
                }
            }));
        }

        /// NSTableViewDelegate notification: row selection changed
        #[unsafe(method(tableViewSelectionDidChange:))]
        fn selection_did_change(&self, _notification: &AnyObject) {
            let idx = self.ivars().entry_idx.get();
            crate::catch_callback_panic("table selection callback", std::panic::AssertUnwindSafe(|| {
                let entry = TABLES.with_borrow(|tables| {
                    let entry = tables.get(idx)?;
                    Some((entry.on_select.clone()?, entry.table_view.clone()))
                });
                let Some((on_select, table_view)) = entry else {
                    return;
                };
                let selected_row: i64 = unsafe { msg_send![&*table_view, selectedRow] };
                if selected_row >= 0 {
                    on_select.call(|| selected_row as f64);
                }
            }));
        }
    }
);

impl PerryTableDelegate {
    fn new() -> Retained<Self> {
        let this = Self::alloc().set_ivars(PerryTableDelegateIvars {
            entry_idx: std::cell::Cell::new(0),
        });
        unsafe { msg_send![super(this), init] }
    }
}

// =============================================================================
// Public API
// =============================================================================

/// Create a Table backed by NSScrollView + NSTableView.
/// render_closure is a NaN-boxed closure called as (row: number, col: number) => widget.
pub fn create(row_count: f64, col_count: f64, render_closure: f64) -> i64 {
    let (row_count, col_count) = (row_count as i64, col_count as i64);
    let _mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");

    unsafe {
        // Create NSTableView
        let tv_cls = AnyClass::get(c"NSTableView").unwrap();
        let table_view_obj: Retained<AnyObject> = msg_send![tv_cls, new];

        // Add col_count columns. Use +new (= alloc+init) to avoid the init-family
        // ownership complexity; setIdentifier: assigns an identifier for auto-save.
        let tc_cls = AnyClass::get(c"NSTableColumn").unwrap();
        for i in 0..col_count {
            let col_obj: Retained<AnyObject> = msg_send![tc_cls, new];
            let id_str = NSString::from_str(&format!("col{}", i));
            let _: () = msg_send![&*col_obj, setIdentifier: &*id_str];
            let _: () = msg_send![&*table_view_obj, addTableColumn: &*col_obj];
        }

        // Wrap in NSScrollView
        let scroll_cls = AnyClass::get(c"NSScrollView").unwrap();
        let scroll_obj: Retained<AnyObject> = msg_send![scroll_cls, new];
        let _: () = msg_send![&*scroll_obj, setHasVerticalScroller: true];
        let _: () = msg_send![&*scroll_obj, setHasHorizontalScroller: true];
        let _: () = msg_send![&*scroll_obj, setDocumentView: &*table_view_obj];

        let table_view: Retained<NSView> = Retained::cast_unchecked(table_view_obj);
        let scroll_view: Retained<NSView> = Retained::cast_unchecked(scroll_obj);

        // Register scroll view as the handle
        let handle = super::register_widget(scroll_view);

        // Create delegate and assign to table view
        let entry_idx = TABLES.with(|t| t.borrow().len());
        let delegate = PerryTableDelegate::new();
        delegate.ivars().entry_idx.set(entry_idx);

        let _: () = msg_send![&*table_view, setDataSource: &*delegate];
        let _: () = msg_send![&*table_view, setDelegate: &*delegate];

        // The table view holds it weakly, and a table lives until the program ends.
        std::mem::forget(delegate);

        TABLES.with(|t| {
            t.borrow_mut().push(TableEntry {
                table_view,
                handle,
                row_count,
                col_count,
                on_render: Callback::new(render_closure),
                on_select: None,
                on_sort: None,
                filter_text: String::new(),
            });
        });

        handle
    }
}

/// Set the header title of a column.
/// title_ptr is a StringHeader pointer (length-prefixed UTF-8 bytes).
pub fn set_column_header(handle: i64, col: i64, title_ptr: *const u8) {
    let title = unsafe { str_from_header(title_ptr) };
    let Some(table) = table_view(handle) else {
        return;
    };
    unsafe {
        if let Some(column) = column(&table, col) {
            let cell: Retained<AnyObject> = msg_send![&*column, headerCell];
            let _: () = msg_send![&*cell, setStringValue: &*NSString::from_str(&title)];
        }
        let header: Option<Retained<NSView>> = msg_send![&*table, headerView];
        if let Some(header) = header {
            header.setNeedsDisplay(true);
        }
    }
}

fn column(table: &NSView, index: i64) -> Option<Retained<AnyObject>> {
    unsafe {
        let columns: Retained<AnyObject> = msg_send![table, tableColumns];
        let count: usize = msg_send![&*columns, count];
        let index = usize::try_from(index).ok().filter(|index| *index < count)?;
        Some(msg_send![&*columns, objectAtIndex: index])
    }
}

/// Set the width of a column.
pub fn set_column_width(handle: i64, col: i64, width: f64) {
    if let Some(column) = table_view(handle).and_then(|table| column(&table, col)) {
        let _: () = unsafe { msg_send![&*column, setWidth: width] };
    }
}

/// Update the total number of rows and reload the table view.
pub fn update_row_count(handle: i64, count: i64) {
    with_table(handle, |entry| entry.row_count = count);
    if let Some(table) = table_view(handle) {
        let _: () = unsafe { msg_send![&*table, reloadData] };
    }
}

/// Register a closure to call when the selected row changes.
/// callback is a NaN-boxed closure called as (row: number) => void.
pub fn set_on_row_select(handle: i64, callback: f64) {
    with_table(handle, |entry| {
        entry.on_select = Some(Callback::new(callback))
    });
}

/// Return the index of the currently selected row, or -1 if none.
pub fn get_selected_row(handle: i64) -> i64 {
    table_view(handle).map_or(-1, |table| unsafe { msg_send![&*table, selectedRow] })
}

/// Register a closure to call when the user clicks a column header to
/// re-sort. Invoked as `(colIndex: number, ascending: number) => void`.
/// Installing the callback also turns on per-column sort descriptor
/// prototypes so NSTableView shows the asc/desc indicator.
pub fn set_on_sort_change(handle: i64, callback: f64) {
    with_table(handle, |entry| {
        entry.on_sort = Some(Callback::new(callback))
    });
    let Some(table) = table_view(handle) else {
        return;
    };
    for (i, column) in (0..).map_while(|i| Some((i, column(&table, i)?))) {
        let key = NSString::from_str(&format!("col{i}"));
        unsafe {
            let prototype: Retained<AnyObject> = msg_send![
                msg_send![class!(NSSortDescriptor), alloc], initWithKey: &*key, ascending: true
            ];
            let _: () = msg_send![&*column, setSortDescriptorPrototype: &*prototype];
        }
    }
}

/// Allow multi-row selection on the table.
pub fn set_allows_multiple_selection(handle: i64, allow: bool) {
    if let Some(table) = table_view(handle) {
        let _: () = unsafe { msg_send![&*table, setAllowsMultipleSelection: allow] };
    }
}

fn selected_rows(handle: i64) -> Option<Retained<NSIndexSet>> {
    let table = table_view(handle)?;
    unsafe { msg_send![&*table, selectedRowIndexes] }
}

/// Return how many rows are currently selected.
pub fn get_selected_rows_count(handle: i64) -> i64 {
    selected_rows(handle).map_or(0, |rows| rows.count() as i64)
}

/// Return the n-th selected row index (0-based n), or -1 when out of
/// bounds. Iterate from 0 to `get_selected_rows_count(handle) - 1`.
pub fn get_selected_row_at(handle: i64, n: i64) -> i64 {
    let (Some(rows), Ok(n)) = (selected_rows(handle), usize::try_from(n)) else {
        return -1;
    };
    if n >= rows.count() {
        return -1;
    }
    let first = rows.firstIndex();
    (0..n).fold(first, |row, _| rows.indexGreaterThanIndex(row)) as i64
}

/// Set the table's filter text, which the program reads back with `tableGetFilterText`.
pub fn set_filter_text(handle: i64, text_ptr: *const u8) {
    let text = unsafe { str_from_header(text_ptr) }.to_string();
    with_table(handle, |entry| entry.filter_text = text);
}

/// Get the table's filter text, as a pointer to a `StringHeader` that the caller boxes.
pub fn get_filter_text(handle: i64) -> *const u8 {
    let text = with_table(handle, |entry| entry.filter_text.clone()).unwrap_or_default();
    unsafe {
        let ptr = js_string_from_bytes(text.as_ptr(), text.len() as u32);
        // It survives a collection until the caller consumes it.
        js_gc_pin_user_ptr(ptr as *mut u8);
        ptr as *const u8
    }
}
