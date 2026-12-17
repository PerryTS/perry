use super::input::OnChange;
use gtk4::prelude::*;
use gtk4::PasswordEntry;
use perry_ffi::copy_string_from_raw as str_from_header;
use perry_ui::geisterhand::{self, Event, Widget};
use perry_ui::js;

/// Create a password entry field.
pub fn create(placeholder_ptr: *const u8, on_change: f64) -> i64 {
    crate::app::ensure_gtk_init();
    let placeholder = unsafe { str_from_header(placeholder_ptr) };
    let entry = PasswordEntry::new();
    entry.set_show_peek_icon(true);
    entry.set_placeholder_text(Some(&placeholder));

    let on_change_held = OnChange::new(on_change);
    entry.connect_changed(move |entry| on_change_held.call(|| js::string(&entry.text())));

    let handle = super::register_widget(entry.upcast());
    geisterhand::register(
        handle,
        Widget::TextField,
        Event::Change,
        on_change,
        placeholder_ptr,
    );
    handle
}
