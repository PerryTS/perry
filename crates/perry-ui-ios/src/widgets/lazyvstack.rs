//! `LazyVStack` over `UITableView`: the render closure runs for a row when it becomes
//! visible, and what it created is released when the row leaves the screen.

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Sel};
use objc2::{define_class, msg_send, AnyThread, DefinedClass};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::NSObject;
use objc2_ui_kit::UIView;
use perry_ui::reactive::owner::{self, OwnerId};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::panic::AssertUnwindSafe;

unsafe extern "C" {
    fn js_closure_call0(closure: *const u8, this: perry_ffi::JsThis) -> f64;
    fn js_closure_call1(closure: *const u8, this: perry_ffi::JsThis, arg: f64) -> f64;
    fn js_nanbox_get_pointer(value: f64) -> i64;
    static _dispatch_main_q: c_void;
    fn dispatch_async_f(
        queue: *const c_void,
        context: *mut c_void,
        work: unsafe extern "C" fn(*mut c_void),
    );
}

const DEFAULT_ROW_HEIGHT: f64 = 44.0;

struct ScrollEnd {
    closure: f64,
    threshold_items: i64,
    /// Cleared when the callback fires, set again once the user scrolls back up.
    armed: bool,
}

struct Entry {
    row_count: i64,
    row_height: f64,
    render_closure: f64,
    scroll_end: Option<ScrollEnd>,
    /// Owner the rows are created under: the one current at `create`.
    parent_owner: Option<OwnerId>,
    /// Live cell to the owner of everything its render created.
    rows: HashMap<usize, OwnerId>,
    /// The table holds its data source and delegate weakly.
    _delegate: Retained<PerryLazyVStackDelegate>,
}

thread_local! {
    static LISTS: RefCell<HashMap<i64, Entry>> = RefCell::new(HashMap::new());
}

pub(crate) fn scan_lazyvstack_gc_roots(visitor: &mut perry_ffi::GcRootVisitor<'_>) {
    LISTS.with_borrow_mut(|lists| {
        for entry in lists.values_mut() {
            visitor.visit_nanbox_f64_slot(&mut entry.render_closure);
            if let Some(scroll_end) = &mut entry.scroll_end {
                visitor.visit_nanbox_f64_slot(&mut scroll_end.closure);
            }
        }
    });
}

pub struct PerryLazyVStackDelegateIvars {
    handle: std::cell::Cell<i64>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "PerryLazyVStackDelegate"]
    #[ivars = PerryLazyVStackDelegateIvars]
    pub struct PerryLazyVStackDelegate;

    impl PerryLazyVStackDelegate {
        #[unsafe(method(tableView:numberOfRowsInSection:))]
        fn number_of_rows(&self, _table: &AnyObject, _section: i64) -> i64 {
            LISTS.with_borrow(|l| l.get(&self.ivars().handle.get()).map_or(0, |e| e.row_count))
        }

        #[unsafe(method_id(tableView:cellForRowAtIndexPath:))]
        fn cell_for_row(&self, _table: &AnyObject, index_path: &AnyObject) -> Retained<AnyObject> {
            let row: i64 = unsafe { msg_send![index_path, row] };
            let cell = new_cell();
            crate::catch_callback_panic(
                "LazyVStack row",
                AssertUnwindSafe(|| render_row(self.ivars().handle.get(), row, &cell)),
            );
            cell
        }

        /// A row scrolled out or was reloaded: release what its render created.
        #[unsafe(method(tableView:didEndDisplayingCell:forRowAtIndexPath:))]
        fn did_end_displaying(&self, _table: &AnyObject, cell: &AnyObject, _path: &AnyObject) {
            let key = cell as *const AnyObject as usize;
            let row_owner = LISTS.with_borrow_mut(|l| {
                l.get_mut(&self.ivars().handle.get())?.rows.remove(&key)
            });
            if let Some(row_owner) = row_owner {
                owner::dispose(row_owner);
            }
        }

        #[unsafe(method(scrollViewDidScroll:))]
        fn did_scroll(&self, table: &AnyObject) {
            let handle = self.ivars().handle.get();
            let (offset, size, bounds): (CGPoint, CGSize, CGRect) = unsafe {
                (
                    msg_send![table, contentOffset],
                    msg_send![table, contentSize],
                    msg_send![table, bounds],
                )
            };
            let fire = LISTS.with_borrow_mut(|l| {
                let entry = l.get_mut(&handle)?;
                let scroll_end = entry.scroll_end.as_mut()?;
                let threshold = scroll_end.threshold_items as f64 * entry.row_height;
                let in_zone = offset.y + bounds.size.height >= size.height - threshold;
                let fire = in_zone && scroll_end.armed;
                scroll_end.armed = !in_zone;
                Some(fire)
            });
            // UIKit reports the scroll during layout, where the callback must not reload rows.
            if fire == Some(true) {
                unsafe {
                    dispatch_async_f(&raw const _dispatch_main_q, handle as *mut c_void, scroll_ended);
                }
            }
        }
    }
);

impl PerryLazyVStackDelegate {
    fn new() -> Retained<Self> {
        let this = Self::alloc().set_ivars(PerryLazyVStackDelegateIvars {
            handle: std::cell::Cell::new(0),
        });
        unsafe { msg_send![super(this), init] }
    }
}

unsafe extern "C" fn scroll_ended(context: *mut c_void) {
    let handle = context as i64;
    let closure = LISTS.with_borrow(|l| Some(l.get(&handle)?.scroll_end.as_ref()?.closure));
    if let Some(closure) = closure {
        crate::catch_callback_panic("LazyVStack scroll end", || unsafe {
            let closure = js_nanbox_get_pointer(closure) as *const u8;
            js_closure_call0(closure, perry_ffi::JsThis::UNDEFINED);
        });
    }
}

fn new_cell() -> Retained<AnyObject> {
    unsafe {
        let cell: Retained<AnyObject> = msg_send![AnyClass::get(c"UITableViewCell").unwrap(), new];
        // UITableViewCellSelectionStyleNone = 0
        let _: () = msg_send![&*cell, setSelectionStyle: 0i64];
        let clear: Retained<AnyObject> = msg_send![AnyClass::get(c"UIColor").unwrap(), clearColor];
        let _: () = msg_send![&*cell, setBackgroundColor: &*clear];
        cell
    }
}

/// Runs the render closure for `row` and fills `cell` with the widget it returns.
fn render_row(handle: i64, row: i64, cell: &AnyObject) {
    let Some((render_closure, parent)) =
        LISTS.with_borrow(|l| l.get(&handle).map(|e| (e.render_closure, e.parent_owner)))
    else {
        return;
    };
    let row_owner = owner::create(parent);
    let key = cell as *const AnyObject as usize;
    LISTS.with_borrow_mut(|l| l.get_mut(&handle).map(|e| e.rows.insert(key, row_owner)));
    let child = owner::with_owner(row_owner, || unsafe {
        let closure = js_nanbox_get_pointer(render_closure) as *const u8;
        js_closure_call1(closure, perry_ffi::JsThis::UNDEFINED, row as f64)
    });
    let Some(child) = super::get_widget(unsafe { js_nanbox_get_pointer(child) }) else {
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

pub fn create(count: i64, render_closure: f64) -> i64 {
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
        let delegate = PerryLazyVStackDelegate::new();
        delegate.ivars().handle.set(handle);
        LISTS.with_borrow_mut(|l| {
            l.insert(
                handle,
                Entry {
                    row_count: count.max(0),
                    row_height: DEFAULT_ROW_HEIGHT,
                    render_closure,
                    scroll_end: None,
                    parent_owner: owner::current(),
                    rows: HashMap::new(),
                    _delegate: delegate.clone(),
                },
            )
        });
        owner::on_cleanup(move || {
            let entry = LISTS.with_borrow_mut(|l| l.remove(&handle));
            drop(entry);
        });
        let _: () = msg_send![&*table, setDataSource: &*delegate];
        let _: () = msg_send![&*table, setDelegate: &*delegate];
        handle
    }
}

/// Changes a list's entry, then has the table ask for its visible rows again.
fn change(handle: i64, f: impl FnOnce(&mut Entry)) {
    let table = super::get_widget(handle);
    if let Some(table) = &table {
        // `reloadData` keeps the position of the last layout, so a jump still waiting for
        // its layout would be undone. UIKit warns about a layout outside a window.
        unsafe {
            let window: Option<Retained<AnyObject>> = msg_send![&**table, window];
            if window.is_some() {
                let _: () = msg_send![&**table, layoutIfNeeded];
            }
        }
    }
    let height = LISTS.with_borrow_mut(|l| {
        let entry = l.get_mut(&handle)?;
        f(entry);
        Some(entry.row_height)
    });
    if let (Some(table), Some(height)) = (table, height) {
        unsafe {
            let _: () = msg_send![&*table, setRowHeight: height];
            let _: () = msg_send![&*table, reloadData];
        }
    }
}

pub fn update_count(handle: i64, count: i64) {
    change(handle, |entry| entry.row_count = count.max(0));
}

/// Set the height of every row; 0 or less restores the default.
pub fn set_row_height(handle: i64, height: f64) {
    change(handle, |entry| {
        entry.row_height = if height > 0.0 {
            height
        } else {
            DEFAULT_ROW_HEIGHT
        };
    });
}

/// Fire `callback` once when the user scrolls within `threshold_items` rows of the end
/// (0 or less: 5). It can fire again after the user scrolls back past the threshold.
pub fn set_scroll_end_callback(handle: i64, callback: f64, threshold_items: i64) {
    LISTS.with_borrow_mut(|l| {
        if let Some(entry) = l.get_mut(&handle) {
            entry.scroll_end = Some(ScrollEnd {
                closure: callback,
                threshold_items: if threshold_items > 0 {
                    threshold_items
                } else {
                    5
                },
                armed: true,
            });
        }
    });
}
