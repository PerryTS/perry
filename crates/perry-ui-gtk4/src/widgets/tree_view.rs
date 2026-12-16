//! Tree view: a `gtk4::TreeView` over a `gtk4::TreeStore`, filled from `perry_ui::tree`.

// GTK 4.10 deprecates this stack for `GtkColumnView`, which needs far more code for one column.
#![allow(deprecated)]

use gtk4::glib::Type as GType;
use gtk4::prelude::*;
use perry_ui::callback::Callback;
use perry_ui::{js, tree};
use std::cell::RefCell;
use std::collections::HashMap;

const LABEL: u32 = 0;
const ID: u32 = 1;

thread_local! {
    static TREES: RefCell<HashMap<i64, gtk4::TreeView>> = RefCell::new(HashMap::new());
}

fn fill(store: &gtk4::TreeStore, parent: Option<&gtk4::TreeIter>, node: i64) {
    let (Some(id), Some(label)) = (tree::id(node), tree::label(node)) else {
        return;
    };
    let row = store.append(parent);
    store.set_value(&row, LABEL, &label.to_value());
    store.set_value(&row, ID, &id.to_value());
    for child in tree::children(node) {
        fill(store, Some(&row), child);
    }
}

fn selected_id(selection: &gtk4::TreeSelection) -> Option<String> {
    let (model, row) = selection.selected()?;
    model.get_value(&row, ID as i32).get().ok()
}

fn open_root(view: &gtk4::TreeView) {
    view.expand_row(&gtk4::TreePath::new_first(), false);
}

/// The handle names the window that scrolls.
pub fn create(root: i64, on_select: f64) -> i64 {
    crate::app::ensure_gtk_init();
    let store = gtk4::TreeStore::new(&[GType::STRING, GType::STRING]);
    fill(&store, None, root);

    let view = gtk4::TreeView::with_model(&store);
    view.set_headers_visible(false);
    let column = gtk4::TreeViewColumn::new();
    let cell = gtk4::CellRendererText::new();
    column.pack_start(&cell, true);
    column.add_attribute(&cell, "text", LABEL as i32);
    view.append_column(&column);
    open_root(&view);

    let on_select = Callback::new(on_select);
    view.selection().connect_changed(move |selection| {
        if let Some(id) = selected_id(selection) {
            on_select.call(|| js::string(&id));
        }
    });

    let scroll = gtk4::ScrolledWindow::new();
    scroll.set_policy(gtk4::PolicyType::Automatic, gtk4::PolicyType::Automatic);
    scroll.set_child(Some(&view));

    let handle = super::register_widget(scroll.upcast());
    TREES.with_borrow_mut(|trees| trees.insert(handle, view));
    handle
}

fn view(handle: i64) -> Option<gtk4::TreeView> {
    TREES.with_borrow(|trees| trees.get(&handle).cloned())
}

pub fn expand_all(handle: i64) {
    if let Some(view) = view(handle) {
        view.expand_all();
    }
}

/// The root stays open. Closing it too would drop a selection among its children.
pub fn collapse_all(handle: i64) {
    if let Some(view) = view(handle) {
        let children = view.model().and_then(|model| {
            let root = model.iter_first()?;
            Some(model.iter_n_children(Some(&root)))
        });
        for child in 0..children.unwrap_or(0) {
            view.collapse_row(&gtk4::TreePath::from_indices(&[0, child]));
        }
        open_root(&view);
    }
}

/// The id of the selected node, or `undefined` without one.
pub fn get_selected_id(handle: i64) -> f64 {
    let id = view(handle).and_then(|view| selected_id(&view.selection()));
    js::optional_string(id.as_deref())
}
