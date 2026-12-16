//! Tree view: an `NSOutlineView` in a scroll view, over the nodes of `perry_ui::tree`. The
//! outline view draws what is below the root, and keeps which nodes are open.

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, define_class, msg_send, AnyThread, DefinedClass};
use objc2_app_kit::NSView;
use objc2_foundation::{NSObject, NSString};
use perry_ui::{js, tree};
use perry_ui_apple::callbacks::HeldCallback;
use std::cell::RefCell;
use std::collections::HashMap;

thread_local! {
    static TREES: RefCell<HashMap<i64, Tree>> = RefCell::new(HashMap::new());
    /// `NSOutlineView` knows an item by its address, so a node always has the same one.
    static ITEMS: RefCell<HashMap<i64, Retained<PerryTreeItem>>> = RefCell::new(HashMap::new());
}

struct Tree {
    outline: Retained<AnyObject>,
    /// The outline view holds it weakly.
    _source: Retained<PerryTreeDelegate>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "PerryTreeItem"]
    #[ivars = i64]
    struct PerryTreeItem;
);

fn item_of(node: i64) -> Retained<PerryTreeItem> {
    ITEMS.with_borrow_mut(|items| {
        let item = items.entry(node).or_insert_with(|| {
            let item = PerryTreeItem::alloc().set_ivars(node);
            unsafe { msg_send![super(item), init] }
        });
        item.clone()
    })
}

struct Source {
    root: i64,
    on_select: HeldCallback,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "PerryTreeDelegate"]
    #[ivars = Source]
    struct PerryTreeDelegate;

    impl PerryTreeDelegate {
        #[unsafe(method(outlineView:numberOfChildrenOfItem:))]
        fn number_of_children(&self, _outline: &AnyObject, item: Option<&PerryTreeItem>) -> isize {
            tree::children(self.node(item)).len() as isize
        }

        #[unsafe(method(outlineView:child:ofItem:))]
        fn child(
            &self,
            _outline: &AnyObject,
            index: isize,
            item: Option<&PerryTreeItem>,
        ) -> *mut PerryTreeItem {
            let children = tree::children(self.node(item));
            let child = children.get(index as usize);
            child.map_or(std::ptr::null_mut(), |&child| {
                Retained::autorelease_ptr(item_of(child))
            })
        }

        #[unsafe(method(outlineView:isItemExpandable:))]
        fn is_item_expandable(&self, _outline: &AnyObject, item: Option<&PerryTreeItem>) -> bool {
            tree::is_branch(self.node(item))
        }

        #[unsafe(method(outlineView:objectValueForTableColumn:byItem:))]
        fn object_value(
            &self,
            _outline: &AnyObject,
            _column: Option<&AnyObject>,
            item: Option<&PerryTreeItem>,
        ) -> *mut NSString {
            let label = tree::label(self.node(item)).unwrap_or_default();
            Retained::autorelease_ptr(NSString::from_str(&label))
        }

        #[unsafe(method(outlineViewSelectionDidChange:))]
        fn selection_did_change(&self, notification: &AnyObject) {
            let outline: Retained<AnyObject> = unsafe { msg_send![notification, object] };
            if let Some(id) = selected_id(&outline) {
                let on_select = &self.ivars().on_select;
                on_select.call("tree onSelect", Some(js::string(&id)));
            }
        }
    }
);

impl PerryTreeDelegate {
    /// The outline view asks for the top of the tree without an item.
    fn node(&self, item: Option<&PerryTreeItem>) -> i64 {
        item.map_or(self.ivars().root, |item| *item.ivars())
    }
}

fn selected_id(outline: &AnyObject) -> Option<String> {
    let row: isize = unsafe { msg_send![outline, selectedRow] };
    if row < 0 {
        return None;
    }
    let item: Option<Retained<PerryTreeItem>> = unsafe { msg_send![outline, itemAtRow: row] };
    tree::id(*item?.ivars())
}

/// The handle names the scroll view.
pub fn create(root: i64, on_select: f64) -> i64 {
    unsafe {
        let outline: Retained<AnyObject> = msg_send![class!(NSOutlineView), new];
        let column: Retained<AnyObject> = msg_send![class!(NSTableColumn), new];
        let _: () = msg_send![&*column, setIdentifier: &*NSString::from_str("perry_tree_main")];
        let _: () = msg_send![&*column, setWidth: 240.0f64];
        let _: () = msg_send![&*outline, addTableColumn: &*column];
        let _: () = msg_send![&*outline, setOutlineTableColumn: &*column];
        let _: () = msg_send![&*outline, setHeaderView: None::<&AnyObject>];

        let scroll: Retained<NSView> = msg_send![class!(NSScrollView), new];
        let _: () = msg_send![&*scroll, setHasVerticalScroller: true];
        let _: () = msg_send![&*scroll, setHasHorizontalScroller: false];
        let _: () = msg_send![&*scroll, setDocumentView: &*outline];

        let on_select = HeldCallback::new(on_select);
        let source = PerryTreeDelegate::alloc().set_ivars(Source { root, on_select });
        let source: Retained<PerryTreeDelegate> = msg_send![super(source), init];
        let _: () = msg_send![&*outline, setDataSource: &*source];
        let _: () = msg_send![&*outline, setDelegate: &*source];
        let _: () = msg_send![&*outline, reloadData];

        let handle = super::register_widget(scroll);
        let tree = Tree {
            outline,
            _source: source,
        };
        TREES.with_borrow_mut(|trees| trees.insert(handle, tree));
        handle
    }
}

fn outline(handle: i64) -> Option<Retained<AnyObject>> {
    TREES.with_borrow(|trees| trees.get(&handle).map(|tree| tree.outline.clone()))
}

pub fn expand_all(handle: i64) {
    if let Some(outline) = outline(handle) {
        let _: () =
            unsafe { msg_send![&*outline, expandItem: None::<&AnyObject>, expandChildren: true] };
    }
}

pub fn collapse_all(handle: i64) {
    if let Some(outline) = outline(handle) {
        let _: () = unsafe {
            msg_send![&*outline, collapseItem: None::<&AnyObject>, collapseChildren: true]
        };
    }
}

/// The id of the selected node, or `undefined` without one.
pub fn get_selected_id(handle: i64) -> f64 {
    let id = outline(handle).and_then(|outline| selected_id(&outline));
    js::optional_string(id.as_deref())
}
