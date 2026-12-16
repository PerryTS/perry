//! Tree view. UIKit has no outline view, so a `UITableView` draws the open nodes of
//! `perry_ui::tree` as indented rows. A node with children has a button that opens and closes it.

use objc2::rc::{Allocated, Retained};
use objc2::runtime::AnyObject;
use objc2::{class, define_class, msg_send, sel, AnyThread, DefinedClass};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSObject, NSString};
use objc2_ui_kit::UIView;
use perry_ui::js;
use perry_ui::tree::{self, Outline, Row};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use crate::callbacks::HeldCallback;

thread_local! {
    /// The table view holds its source weakly.
    static TREES: RefCell<HashMap<i64, Retained<PerryTreeSource>>> = RefCell::new(HashMap::new());
}

struct Tree {
    outline: RefCell<Outline>,
    rows: RefCell<Vec<Row>>,
    selected: Cell<i64>,
    on_select: HeldCallback,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "PerryTreeSource"]
    #[ivars = Tree]
    struct PerryTreeSource;

    impl PerryTreeSource {
        #[unsafe(method(tableView:numberOfRowsInSection:))]
        fn number_of_rows(&self, _table: &AnyObject, _section: isize) -> isize {
            self.ivars().rows.borrow().len() as isize
        }

        #[unsafe(method(tableView:cellForRowAtIndexPath:))]
        fn cell_for_row(&self, _table: &AnyObject, path: &AnyObject) -> *mut AnyObject {
            Retained::autorelease_ptr(unsafe { self.cell(self.row(path)) })
        }

        #[unsafe(method(tableView:didSelectRowAtIndexPath:))]
        fn did_select_row(&self, _table: &AnyObject, path: &AnyObject) {
            let Some(row) = self.row(path) else { return };
            self.ivars().selected.set(row.node);
            if let Some(id) = tree::id(row.node) {
                let on_select = &self.ivars().on_select;
                on_select.call("tree onSelect", Some(js::string(&id)));
            }
        }

        #[unsafe(method(toggleNode:))]
        fn toggle_node(&self, button: &AnyObject) {
            let node: isize = unsafe { msg_send![button, tag] };
            let table = std::iter::successors(
                unsafe { msg_send![button, superview] },
                |view: &Retained<UIView>| unsafe { msg_send![&**view, superview] },
            )
            .find(|view| unsafe { msg_send![&**view, isKindOfClass: class!(UITableView)] });
            if let Some(table) = table {
                self.change(&table, |outline| outline.toggle(node as i64));
            }
        }
    }
);

impl PerryTreeSource {
    fn row(&self, path: &AnyObject) -> Option<Row> {
        let row: isize = unsafe { msg_send![path, row] };
        self.ivars().rows.borrow().get(row as usize).copied()
    }

    fn change(&self, table: &UIView, change: impl FnOnce(&mut Outline)) {
        let mut outline = self.ivars().outline.borrow_mut();
        change(&mut outline);
        self.ivars().rows.replace(outline.rows());
        drop(outline);
        let _: () = unsafe { msg_send![table, reloadData] };
    }

    unsafe fn cell(&self, row: Option<Row>) -> Retained<AnyObject> {
        unsafe {
            let cell: Allocated<AnyObject> = msg_send![class!(UITableViewCell), alloc];
            // UITableViewCellStyleDefault = 0
            let cell: Retained<AnyObject> =
                msg_send![cell, initWithStyle: 0isize, reuseIdentifier: None::<&NSString>];
            let Some(Row { node, depth }) = row else {
                return cell;
            };
            let _: () = msg_send![&*cell, setIndentationLevel: depth as isize];
            let _: () = msg_send![&*cell, setIndentationWidth: 20.0f64];
            let label: Retained<AnyObject> = msg_send![&*cell, textLabel];
            let text = NSString::from_str(&tree::label(node).unwrap_or_default());
            let _: () = msg_send![&*label, setText: &*text];

            if tree::is_branch(node) {
                // UIButtonTypeSystem = 1
                let button: Retained<AnyObject> =
                    msg_send![class!(UIButton), buttonWithType: 1isize];
                let open = self.ivars().outline.borrow().is_open(node);
                let title = NSString::from_str(if open { "▾" } else { "▸" });
                // UIControlStateNormal = 0
                let _: () = msg_send![&*button, setTitle: &*title, forState: 0usize];
                let frame = CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(28.0, 28.0));
                let _: () = msg_send![&*button, setFrame: frame];
                let _: () = msg_send![&*button, setTag: node as isize];
                // UIControlEventTouchUpInside = 1 << 6
                let _: () = msg_send![
                    &*button, addTarget: self, action: sel!(toggleNode:), forControlEvents: 1usize << 6
                ];
                let _: () = msg_send![&*cell, setAccessoryView: &*button];
            }
            cell
        }
    }
}

pub fn create(root: i64, on_select: f64) -> i64 {
    unsafe {
        let table: Allocated<UIView> = msg_send![class!(UITableView), alloc];
        let frame = CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(240.0, 320.0));
        // UITableViewStylePlain = 0
        let table: Retained<UIView> = msg_send![table, initWithFrame: frame, style: 0isize];
        let _: () = msg_send![&*table, setTranslatesAutoresizingMaskIntoConstraints: false];

        let outline = Outline::new(root);
        let source = PerryTreeSource::alloc().set_ivars(Tree {
            rows: RefCell::new(outline.rows()),
            outline: RefCell::new(outline),
            selected: Cell::new(0),
            on_select: HeldCallback::new(on_select),
        });
        let source: Retained<PerryTreeSource> = msg_send![super(source), init];
        let _: () = msg_send![&*table, setDataSource: &*source];
        let _: () = msg_send![&*table, setDelegate: &*source];
        let _: () = msg_send![&*table, reloadData];

        let handle = super::register_widget(table);
        TREES.with_borrow_mut(|trees| trees.insert(handle, source));
        handle
    }
}

fn source(handle: i64) -> Option<Retained<PerryTreeSource>> {
    TREES.with_borrow(|trees| trees.get(&handle).cloned())
}

fn change(handle: i64, change: impl FnOnce(&mut Outline)) {
    if let (Some(source), Some(table)) = (source(handle), super::get_widget(handle)) {
        source.change(&table, change);
    }
}

pub fn expand_all(handle: i64) {
    change(handle, Outline::expand_all);
}

pub fn collapse_all(handle: i64) {
    change(handle, Outline::collapse_all);
}

/// The id of the last node the user selected, or `undefined` without one.
pub fn get_selected_id(handle: i64) -> f64 {
    let id = source(handle).and_then(|source| tree::id(source.ivars().selected.get()));
    js::optional_string(id.as_deref())
}
