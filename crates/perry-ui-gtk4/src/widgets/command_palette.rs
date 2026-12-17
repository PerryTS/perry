//! Command palette: a window without decoration that holds a search entry and a list box with the
//! rows of `perry_ui::command_palette`.

use gtk4::glib;
use gtk4::prelude::*;
use perry_ui::command_palette;
use std::cell::RefCell;

thread_local! {
    /// The window and its list, while the palette is open.
    static OPEN: RefCell<Option<(gtk4::Window, gtk4::ListBox)>> = const { RefCell::new(None) };
}

/// Draw the rows again, when the palette is open.
pub fn refresh() {
    let Some(list) = OPEN.with_borrow(|open| open.as_ref().map(|(_, list)| list.clone())) else {
        return;
    };
    while let Some(row) = list.first_child() {
        list.remove(&row);
    }
    for text in command_palette::rows() {
        let label = gtk4::Label::new(Some(&text));
        label.set_halign(gtk4::Align::Start);
        label.set_margin_top(4);
        label.set_margin_bottom(4);
        label.set_margin_start(10);
        label.set_margin_end(10);
        list.append(&label);
    }
}

pub fn show() {
    crate::app::ensure_gtk_init();
    if OPEN.with_borrow(Option::is_some) {
        return;
    }
    command_palette::set_query("");

    let win = gtk4::Window::new();
    win.set_title(Some("Command Palette"));
    win.set_decorated(false);
    win.set_modal(true);
    win.set_default_width(480);
    win.set_default_height(380);

    let outer = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    outer.set_margin_top(12);
    outer.set_margin_bottom(12);
    outer.set_margin_start(12);
    outer.set_margin_end(12);

    let search = gtk4::SearchEntry::new();
    search.set_placeholder_text(Some("Type a command…"));
    outer.append(&search);

    let scroll = gtk4::ScrolledWindow::new();
    scroll.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
    scroll.set_vexpand(true);
    let listbox = gtk4::ListBox::new();
    listbox.set_selection_mode(gtk4::SelectionMode::Single);
    scroll.set_child(Some(&listbox));
    outer.append(&scroll);

    win.set_child(Some(&outer));

    search.connect_search_changed(|entry| {
        command_palette::set_query(&entry.text());
        refresh();
    });

    // Enter in search entry → activate the first filtered row.
    let listbox_for_activate = listbox.clone();
    search.connect_activate(move |_| {
        if let Some(row) = listbox_for_activate.row_at_index(0) {
            listbox_for_activate.emit_by_name::<()>("row-activated", &[&row]);
        }
    });

    listbox.connect_row_activated(|_, row| {
        if let Ok(row) = usize::try_from(row.index()) {
            command_palette::run(row, hide);
        }
    });

    // Esc → dismiss.
    let key = gtk4::EventControllerKey::new();
    key.connect_key_pressed(|_, keyval, _, _| {
        if keyval == gtk4::gdk::Key::Escape {
            hide();
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    win.add_controller(key);

    OPEN.set(Some((win.clone(), listbox)));
    win.present();
    refresh();
}

pub fn hide() {
    if let Some((window, _)) = OPEN.take() {
        window.close();
    }
}
