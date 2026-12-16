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

    // Resolve path: try relative to executable, then relative to cwd
    let resolved = resolve_asset_path(&path);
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

/// Resolve an asset path relative to the executable directory.
///
/// `pub(crate)` so `widgets::image` (and any other widget module that
/// loads files bundled next to the executable) can reuse this exact
/// resolution rule without duplicating it. Pre-#1246 the function lived
/// at crate root and was reachable as `crate::resolve_asset_path`;
/// after the file split it moved here and stayed private, so
/// `widgets/image.rs`'s `crate::resolve_asset_path(path)` call broke at
/// link-target time on linux-aarch64-gnu (E0425, surfaced on the
/// v0.5.1020 release-packages run 26249481496).
pub(crate) fn resolve_asset_path(path: &str) -> std::path::PathBuf {
    let p = std::path::Path::new(path);
    if p.is_absolute() && p.exists() {
        return p.to_path_buf();
    }
    // Try relative to executable
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let candidate = dir.join(path);
            if candidate.exists() {
                return candidate;
            }
        }
    }
    // Fallback to the path as-is (relative to cwd)
    p.to_path_buf()
}
