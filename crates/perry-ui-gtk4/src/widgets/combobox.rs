//! Combobox: `gtk4::Entry` + `EntryCompletion` over a `ListStore` for as-you-type filtering.
//!
//! `GtkDropDown` cannot edit free text, so this keeps `EntryCompletion` despite its GTK 4.10
//! deprecation. Once it is removed, replace it with a `GtkEntry` + `GtkPopover` composition.

#![allow(deprecated)]

use gtk4::glib::Type as GType;
use gtk4::prelude::*;
use perry_ui::callback::Callback;
use perry_ui::js;
use std::cell::RefCell;
use std::collections::HashMap;

thread_local! {
    /// Per-handle backing store so `add_item` can append more rows
    /// after construction.
    static MODELS: RefCell<HashMap<i64, gtk4::ListStore>> = RefCell::new(HashMap::new());
}

use perry_ffi::copy_string_from_raw as str_from_header;

pub fn create(initial_ptr: *const u8, on_change: f64) -> i64 {
    crate::app::ensure_gtk_init();
    let entry = gtk4::Entry::new();
    let initial = unsafe { str_from_header(initial_ptr) };
    if !initial.is_empty() {
        entry.set_text(&initial);
    }

    // Single-column list store of strings — column 0 is the suggestion text.
    let model = gtk4::ListStore::new(&[GType::STRING]);
    let completion = gtk4::EntryCompletion::new();
    completion.set_model(Some(&model));
    completion.set_text_column(0);
    completion.set_inline_completion(true);
    completion.set_popup_completion(true);
    completion.set_minimum_key_length(0);
    entry.set_completion(Some(&completion));

    if on_change != 0.0 {
        let on_change = Callback::new(on_change);
        let on_enter = on_change.clone();
        entry.connect_activate(move |entry| on_enter.call(|| js::string(&entry.text())));
        completion.connect_match_selected(move |c, model, iter| {
            if let Ok(text) = model.get_value(iter, 0).get::<String>() {
                if let Some(entry) = c.entry() {
                    entry.set_text(&text);
                    entry.set_position(-1);
                }
                on_change.call(|| js::string(&text));
            }
            gtk4::glib::Propagation::Stop
        });
    }

    let handle = super::register_widget(entry.upcast());
    MODELS.with(|m| m.borrow_mut().insert(handle, model));
    handle
}

pub fn add_item(handle: i64, value_ptr: *const u8) {
    let value = unsafe { str_from_header(value_ptr) };
    MODELS.with(|m| {
        if let Some(model) = m.borrow().get(&handle) {
            let iter = model.append();
            model.set_value(&iter, 0, &value.to_value());
        }
    });
}

pub fn set_value(handle: i64, value_ptr: *const u8) {
    let value = unsafe { str_from_header(value_ptr) };
    if let Some(widget) = super::get_widget(handle) {
        if let Some(entry) = widget.downcast_ref::<gtk4::Entry>() {
            entry.set_text(&value);
            entry.set_position(-1);
        }
    }
}

/// The text of the field, or `undefined` for a handle that is not a combobox.
pub fn get_value(handle: i64) -> f64 {
    let widget = super::get_widget(handle);
    let entry = widget
        .as_ref()
        .and_then(|widget| widget.downcast_ref::<gtk4::Entry>());
    js::optional_string(entry.map(|entry| entry.text()).as_deref())
}
