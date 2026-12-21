//! Toolbars: the header bar of a window, in place of its title bar.

use gtk4::prelude::*;
use gtk4::HeaderBar;
use perry_ffi::copy_string_from_raw as str_from_header;
use perry_ui::callback::Callback;
use perry_ui::slots::Slots;
use std::cell::RefCell;

thread_local! {
    static TOOLBARS: RefCell<Slots<HeaderBar>> = const { RefCell::new(Slots::new()) };
    /// For the window of the app, which does not exist until the app runs.
    static WAITING: RefCell<Option<HeaderBar>> = const { RefCell::new(None) };
}

fn header(toolbar: i64) -> Option<HeaderBar> {
    TOOLBARS.with_borrow(|toolbars| toolbars.get(toolbar).cloned())
}

pub fn create() -> i64 {
    crate::app::ensure_gtk_init();
    TOOLBARS.with_borrow_mut(|toolbars| toolbars.insert(HeaderBar::new()))
}

pub fn add_item(toolbar: i64, label: *const u8, callback: f64) {
    let Some(header) = header(toolbar) else {
        return;
    };
    let button = gtk4::Button::with_label(&unsafe { str_from_header(label) });
    let pressed = Callback::new(callback);
    button.connect_clicked(move |_| pressed.run());
    header.pack_start(&button);
}

pub fn attach(toolbar: i64, window: Option<i64>) {
    let Some(header) = header(toolbar) else {
        return;
    };
    let window = match window {
        Some(window) => crate::window::get(window),
        None => crate::app::APP_WINDOW
            .with_borrow(|window| window.clone().map(|window| window.upcast())),
    };
    // The last call decides, also when the window of the app does not exist yet.
    WAITING.with_borrow_mut(|waiting| waiting.take_if(|waiting| *waiting == header));
    // A header bar is in one window.
    if let Some(earlier) = header.root().and_downcast::<gtk4::Window>() {
        if Some(&earlier) == window.as_ref() {
            return;
        }
        earlier.set_titlebar(gtk4::Widget::NONE);
    }
    match window {
        Some(window) => window.set_titlebar(Some(&header)),
        None => WAITING.set(Some(header)),
    }
}

/// Give the window of the app the toolbar that waits for it.
pub(crate) fn attach_waiting(window: &gtk4::ApplicationWindow) {
    if let Some(header) = WAITING.take() {
        window.set_titlebar(Some(&header));
    }
}
