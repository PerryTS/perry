//! `LazyVStack` over `NSTableView`: the render closure runs for a row when it comes near the
//! visible part, and what it created is released when the row leaves it.

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, define_class, msg_send, AnyThread, DefinedClass};
use objc2_app_kit::{NSScrollView, NSView};
use objc2_core_foundation::CGRect;
use objc2_foundation::{MainThreadMarker, NSObject};
use perry_ui::lazy_list::{self, DEFAULT_ROW_HEIGHT};
use perry_ui_apple::callbacks::{action::on_notification, call_later};
use perry_ui_apple::widgets::keep_alive;

/// A row is kept under the address of its view.
fn key(view: *const NSView) -> i64 {
    view as i64
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "PerryLazyVStackDelegate"]
    #[ivars = i64]
    struct Delegate;

    impl Delegate {
        #[unsafe(method(numberOfRowsInTableView:))]
        fn number_of_rows(&self, _table: &AnyObject) -> i64 {
            lazy_list::count(*self.ivars())
        }

        #[unsafe(method(tableView:viewForTableColumn:row:))]
        fn view_for_column(&self, _: &AnyObject, _: &AnyObject, row: i64) -> *mut NSView {
            let list = *self.ivars();
            let Some(row) = lazy_list::render(list, row) else {
                return std::ptr::null_mut();
            };
            let Some(view) = super::get_widget(row.widget) else {
                return std::ptr::null_mut();
            };
            lazy_list::keep(list, key(&*view), row);
            Retained::autorelease_ptr(view)
        }

        #[unsafe(method(tableView:didRemoveRowView:forRow:))]
        fn did_remove_row_view(&self, _table: &AnyObject, row_view: &AnyObject, _row: i64) {
            let view: *const NSView = unsafe { msg_send![row_view, viewAtColumn: 0i64] };
            lazy_list::forget(*self.ivars(), key(view));
        }
    }
);

impl Delegate {
    fn new(list: i64) -> Retained<Self> {
        let this = Self::alloc().set_ivars(list);
        unsafe { msg_send![super(this), init] }
    }
}

pub fn create(count: i64, render: f64) -> i64 {
    let mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");
    let table: Retained<NSView> = unsafe { msg_send![class!(NSTableView), new] };
    unsafe {
        let column: Retained<AnyObject> = msg_send![class!(NSTableColumn), new];
        let _: () = msg_send![&*table, addTableColumn: &*column];
        let _: () = msg_send![&*table, setHeaderView: std::ptr::null::<AnyObject>()];
        // NSTableViewGridNone = 0
        let _: () = msg_send![&*table, setGridStyleMask: 0u64];
        // NSTableViewSelectionHighlightStyleNone = -1
        let _: () = msg_send![&*table, setSelectionHighlightStyle: -1isize];
        let _: () = msg_send![&*table, setRowHeight: DEFAULT_ROW_HEIGHT];
    }
    let scroll = NSScrollView::new(mtm);
    scroll.setHasVerticalScroller(true);
    scroll.setDocumentView(Some(&table));
    let clip = scroll.contentView();

    let list = super::register_widget(unsafe { Retained::cast_unchecked(scroll) });
    lazy_list::open(list, count, render);
    let delegate = Delegate::new(list);
    unsafe {
        let _: () = msg_send![&*table, setDataSource: &*delegate];
        let _: () = msg_send![&*table, setDelegate: &*delegate];
    }
    keep_alive(&table, &delegate);
    clip.setPostsBoundsChangedNotifications(true);
    on_notification(&clip, "NSViewBoundsDidChangeNotification", move |_| {
        check_end(list)
    });
    list
}

fn scroll_view(list: i64) -> Option<Retained<NSScrollView>> {
    let view = super::get_widget(list).filter(|_| lazy_list::is_open(list))?;
    Some(unsafe { Retained::cast_unchecked(view) })
}

/// Ask for more rows when the end is near.
fn check_end(list: i64) {
    let Some(scroll) = scroll_view(list) else {
        return;
    };
    let (Some(table), visible) = (scroll.documentView(), scroll.contentView().bounds()) else {
        return;
    };
    // Every row is near the end of a list that has no size yet.
    if visible.size.height <= 0.0 {
        return;
    }
    // The table itself is never shorter than the visible part.
    let last = lazy_list::count(list) - 1;
    let (last, row_height): (CGRect, f64) = unsafe {
        (
            msg_send![&*table, rectOfRow: last],
            msg_send![&*table, rowHeight],
        )
    };
    let end = last.origin.y + last.size.height;
    let below = end - visible.origin.y - visible.size.height;
    // AppKit reports a scroll during layout, where the callback must not reload rows.
    if let Some(callback) = lazy_list::scrolled(list, below, row_height) {
        call_later("LazyVStack onScrollEnd", callback.into(), None);
    }
}

/// Have the table of `list` ask for its visible rows again, after `change`.
fn reload(list: i64, change: impl FnOnce(&NSView)) {
    let Some(table) = scroll_view(list).and_then(|scroll| scroll.documentView()) else {
        return;
    };
    change(&table);
    let _: () = unsafe { msg_send![&*table, reloadData] };
    // A list that is still shorter than the visible part gets no scroll to ask at.
    check_end(list);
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

pub fn set_scroll_end_callback(list: i64, callback: f64, threshold_rows: i64) {
    lazy_list::on_end(list, callback, threshold_rows);
    check_end(list);
}
