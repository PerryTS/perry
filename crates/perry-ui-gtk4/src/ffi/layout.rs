//! Sizes, insets and stacks.

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_set_next_key_view(_handle: i64, _next_handle: i64) {
    // GTK4 handles tab navigation automatically via the widget tree
}

/// Set the application icon.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_icon(path_ptr: i64) {
    let path = unsafe { crate::widgets::image::str_from_header(path_ptr as *const u8) };
    if path.is_empty() {
        return;
    }

    let resolved = std::path::PathBuf::from(perry_ui::assets::resolve(&path));
    if !resolved.exists() {
        return;
    }

    // In GTK4, window icons are set via the icon theme.
    // Add the icon's parent directory to the theme search path.
    if let Some(display) = gtk4::gdk::Display::default() {
        let theme = gtk4::IconTheme::for_display(&display);
        if let Some(parent) = resolved.parent() {
            theme.add_search_path(parent);
        }
        if let Some(stem) = resolved.file_stem().and_then(|s| s.to_str()) {
            gtk4::Window::set_default_icon_name(stem);
        }
    }
}
