//! `LazyVStack` over `UITableView`: the render closure runs for a row when it becomes
//! visible, and what it created is released when the row leaves the screen.

use crate::callbacks::call_later;
use crate::widgets::keep_alive;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Sel};
use objc2::{define_class, msg_send, AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::NSObject;
use objc2_ui_kit::{UITableViewCell, UIView};
use perry_ui::lazy_list::{self, Row, DEFAULT_ROW_HEIGHT};
use std::cell::Cell;
use std::panic::AssertUnwindSafe;

define_class!(
    #[unsafe(super(UITableViewCell))]
    #[thread_kind = MainThreadOnly]
    #[name = "PerryLazyVStackCell"]
    #[ivars = Cell<Option<Row>>]
    pub struct PerryLazyVStackCell;
);

impl PerryLazyVStackCell {
    fn new() -> Retained<Self> {
        let mtm = MainThreadMarker::new().expect("UIKit calls the list on the main thread");
        let this = Self::alloc(mtm).set_ivars(Cell::new(None));
        unsafe {
            let cell: Retained<Self> = msg_send![super(this), init];
            // UITableViewCellSelectionStyleNone = 0
            let _: () = msg_send![&*cell, setSelectionStyle: 0i64];
            let clear: Retained<AnyObject> =
                msg_send![AnyClass::get(c"UIColor").unwrap(), clearColor];
            let _: () = msg_send![&*cell, setBackgroundColor: &*clear];
            cell
        }
    }
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "PerryLazyVStackDelegate"]
    #[ivars = i64]
    pub struct PerryLazyVStackDelegate;

    impl PerryLazyVStackDelegate {
        #[unsafe(method(tableView:numberOfRowsInSection:))]
        fn number_of_rows(&self, _table: &AnyObject, _section: i64) -> i64 {
            lazy_list::count(*self.ivars())
        }

        #[unsafe(method_id(tableView:cellForRowAtIndexPath:))]
        fn cell_for_row(&self, _table: &AnyObject, index_path: &AnyObject) -> Retained<PerryLazyVStackCell> {
            let row: i64 = unsafe { msg_send![index_path, row] };
            let cell = PerryLazyVStackCell::new();
            crate::crash_log::catch_callback_panic(
                "LazyVStack row",
                AssertUnwindSafe(|| render_row(*self.ivars(), row, &cell)),
            );
            cell
        }

        /// A row scrolled out or was reloaded: release what its render created.
        #[unsafe(method(tableView:didEndDisplayingCell:forRowAtIndexPath:))]
        fn did_end_displaying(&self, _: &AnyObject, cell: &PerryLazyVStackCell, _: &AnyObject) {
            cell.ivars().take();
        }

        /// A focusable cell takes the remote's focus from the controls inside it. A row
        /// without controls keeps it, or the remote could not scroll the list.
        #[cfg(target_os = "tvos")]
        #[unsafe(method(tableView:canFocusRowAtIndexPath:))]
        fn can_focus_row(&self, table: &AnyObject, index_path: &AnyObject) -> bool {
            let cell: Option<Retained<UITableViewCell>> =
                unsafe { msg_send![table, cellForRowAtIndexPath: index_path] };
            !cell.is_some_and(|cell| has_focusable(&cell.contentView()))
        }

        #[unsafe(method(scrollViewDidScroll:))]
        fn did_scroll(&self, table: &AnyObject) {
            let (offset, size, bounds, row_height): (CGPoint, CGSize, CGRect, f64) = unsafe {
                (
                    msg_send![table, contentOffset],
                    msg_send![table, contentSize],
                    msg_send![table, bounds],
                    msg_send![table, rowHeight],
                )
            };
            let below = size.height - offset.y - bounds.size.height;
            // UIKit reports the scroll during layout, where the callback must not reload rows.
            if let Some(callback) = lazy_list::scrolled(*self.ivars(), below, row_height) {
                call_later("LazyVStack onScrollEnd", callback.into(), None);
            }
        }
    }
);

impl PerryLazyVStackDelegate {
    fn new(list: i64) -> Retained<Self> {
        let this = Self::alloc().set_ivars(list);
        unsafe { msg_send![super(this), init] }
    }
}

#[cfg(target_os = "tvos")]
fn has_focusable(view: &UIView) -> bool {
    view.subviews()
        .iter()
        .any(|v| unsafe { msg_send![&*v, canBecomeFocused] } || has_focusable(&v))
}

/// Renders `row` into `cell`.
fn render_row(list: i64, row: i64, cell: &PerryLazyVStackCell) {
    let Some(row) = lazy_list::render(list, row) else {
        return;
    };
    let child = super::get_widget(row.widget);
    cell.ivars().set(Some(row));
    let Some(child) = child else {
        return;
    };
    unsafe {
        let content: Retained<UIView> = msg_send![cell, contentView];
        let _: () = msg_send![&*child, setTranslatesAutoresizingMaskIntoConstraints: false];
        content.addSubview(&child);
        for anchor in [
            c"leadingAnchor",
            c"trailingAnchor",
            c"topAnchor",
            c"bottomAnchor",
        ] {
            let anchor = Sel::register(anchor);
            let from: Retained<AnyObject> = msg_send![&*child, performSelector: anchor];
            let to: Retained<AnyObject> = msg_send![&*content, performSelector: anchor];
            let constraint: Retained<AnyObject> = msg_send![&*from, constraintEqualToAnchor: &*to];
            let _: () = msg_send![&*constraint, setActive: true];
        }
    }
}

pub fn create(count: i64, render: f64) -> i64 {
    unsafe {
        let table: Retained<UIView> = msg_send![AnyClass::get(c"UITableView").unwrap(), new];
        let _: () = msg_send![&*table, setTranslatesAutoresizingMaskIntoConstraints: false];
        let _: () = msg_send![&*table, setRowHeight: DEFAULT_ROW_HEIGHT];
        // Exact content size from the start: rows are uniform.
        let _: () = msg_send![&*table, setEstimatedRowHeight: 0.0f64];
        let clear: Retained<AnyObject> = msg_send![AnyClass::get(c"UIColor").unwrap(), clearColor];
        let _: () = msg_send![&*table, setBackgroundColor: &*clear];
        // UITableViewCellSeparatorStyleNone = 0
        #[cfg(not(target_os = "tvos"))]
        let _: () = msg_send![&*table, setSeparatorStyle: 0i64];

        let handle = super::register_widget(table.clone());
        lazy_list::open(handle, count, render);
        let delegate = PerryLazyVStackDelegate::new(handle);
        let _: () = msg_send![&*table, setDataSource: &*delegate];
        let _: () = msg_send![&*table, setDelegate: &*delegate];
        keep_alive(&table, &delegate);
        handle
    }
}

/// Have the table of `list` ask for its visible rows again, after `change`.
fn reload(list: i64, change: impl FnOnce(&UIView)) {
    let Some(table) = super::get_widget(list).filter(|_| lazy_list::is_open(list)) else {
        return;
    };
    // `reloadData` keeps the position of the last layout, so a jump still waiting
    // for its layout would be undone. UIKit warns about a layout outside a window.
    if table.window().is_some() {
        table.layoutIfNeeded();
    }
    change(&table);
    let _: () = unsafe { msg_send![&*table, reloadData] };
}

pub fn update_count(list: i64, count: i64) {
    lazy_list::set_count(list, count);
    reload(list, |_| ());
}

/// Set the height of every row; 0 or less restores the default.
pub fn set_row_height(list: i64, height: f64) {
    let height = if height > 0.0 {
        height
    } else {
        DEFAULT_ROW_HEIGHT
    };
    reload(list, |table| unsafe {
        msg_send![table, setRowHeight: height]
    });
}

pub use lazy_list::on_end as set_scroll_end_callback;
