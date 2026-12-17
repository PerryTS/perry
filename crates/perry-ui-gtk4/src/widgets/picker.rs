use super::input::{quietly, OnChange};
use gtk4::prelude::*;
use gtk4::StringList;
use perry_ui::geisterhand::{self, Event, Widget};
use std::cell::RefCell;
use std::collections::HashMap;

thread_local! {
    /// Store DropDown references for add_item/set_selected/get_selected
    static PICKER_DROPDOWNS: RefCell<HashMap<i64, gtk4::DropDown>> = RefCell::new(HashMap::new());
    /// Store string lists per picker handle for adding items
    static PICKER_MODELS: RefCell<HashMap<i64, StringList>> = RefCell::new(HashMap::new());
}

use perry_ffi::copy_string_from_raw as str_from_header;

/// Create a Picker (dropdown). A DropDown has no label.
/// style is ignored (GTK4 always uses dropdown style).
pub fn create(label_ptr: *const u8, on_change: f64, _style: i64) -> i64 {
    crate::app::ensure_gtk_init();
    let model = StringList::new(&[]);
    let dropdown = gtk4::DropDown::new(Some(model.clone()), None::<gtk4::Expression>);

    let on_change_held = OnChange::new(on_change);
    dropdown.connect_selected_notify(move |dd| on_change_held.call(|| dd.selected().into()));

    let handle = super::register_widget(dropdown.clone().upcast());
    geisterhand::register(handle, Widget::Picker, Event::Change, on_change, label_ptr);
    PICKER_DROPDOWNS.with(|p| p.borrow_mut().insert(handle, dropdown));
    PICKER_MODELS.with(|m| m.borrow_mut().insert(handle, model));
    handle
}

/// Add an item to a picker.
pub fn add_item(handle: i64, title_ptr: *const u8) {
    let title = unsafe { str_from_header(title_ptr) };
    if let Some(model) = PICKER_MODELS.with_borrow(|models| models.get(&handle).cloned()) {
        // The first item selects itself.
        quietly(|| model.append(&title));
    }
}

fn dropdown(handle: i64) -> Option<gtk4::DropDown> {
    PICKER_DROPDOWNS.with_borrow(|dropdowns| dropdowns.get(&handle).cloned())
}

/// Set the selected item index.
pub fn set_selected(handle: i64, index: i64) {
    if let Some(dropdown) = dropdown(handle) {
        quietly(|| dropdown.set_selected(index as u32));
    }
}

/// Get the selected item index.
pub fn get_selected(handle: i64) -> i64 {
    dropdown(handle).map_or(0, |dropdown| dropdown.selected().into())
}
