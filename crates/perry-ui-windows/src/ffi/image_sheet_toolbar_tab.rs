// FFI: Image, Sheet (#1033), Toolbar, TabBar.
use crate::{sheet, toolbar, widgets};

// =============================================================================
// Image
// =============================================================================

/// Create an image from a file path.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_image_create_file(path_ptr: i64) -> i64 {
    widgets::image::create_file(path_ptr as *const u8)
}

/// Create an image from a named icon/symbol.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_image_create_symbol(name_ptr: i64) -> i64 {
    widgets::image::create_symbol(name_ptr as *const u8)
}

/// #635 — Image(url, alt). Fetches the URL on a background thread via
/// WinHTTP, decodes via GDI+ GdipLoadImageFromStream from a
/// SHCreateMemStream-backed IStream, and repaints once the bytes
/// arrive (PostMessage + InvalidateRect from the worker).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_image_create_url(url_ptr: i64, alt_ptr: i64) -> i64 {
    widgets::image::create_url(url_ptr as *const u8, alt_ptr as *const u8)
}

/// Set the size of an image.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_image_set_size(handle: i64, width: f64, height: f64) {
    widgets::image::set_size(handle, width, height);
}

/// Set the tint color of an image.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_image_set_tint(handle: i64, r: f64, g: f64, b: f64, a: f64) {
    widgets::image::set_tint(handle, r, g, b, a);
}

// =============================================================================
// Sheet
// =============================================================================

/// Create a sheet (modal window). #1033: signature aligned with the
/// perry-dispatch row `[Widget, F64, F64]`.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_sheet_create(body_handle: i64, width: f64, height: f64) -> i64 {
    sheet::create(body_handle, width, height)
}

/// Present (show) a sheet.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_sheet_present(sheet_handle: i64) {
    sheet::present(sheet_handle);
}

/// Dismiss (close) a sheet.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_sheet_dismiss(sheet_handle: i64) {
    sheet::dismiss(sheet_handle);
}

// =============================================================================
// Toolbar
// =============================================================================

/// Create a toolbar.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_toolbar_create() -> i64 {
    toolbar::create()
}

/// Add an item to a toolbar.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_toolbar_add_item(
    toolbar_handle: i64,
    label_ptr: i64,
    icon_ptr: i64,
    callback: f64,
) {
    toolbar::add_item(
        toolbar_handle,
        label_ptr as *const u8,
        icon_ptr as *const u8,
        callback,
    );
}

/// Attach a toolbar to the current window.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_toolbar_attach(toolbar_handle: i64, _window_handle: i64) {
    toolbar::attach(toolbar_handle);
}

// =============================================================================
// TabBar stubs (not yet implemented on Windows)
// =============================================================================

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_tabbar_create(_on_change: f64) -> i64 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_tabbar_add_tab(_handle: i64, _label_ptr: i64, _content: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_tabbar_set_selected(_handle: i64, _index: i64) {}

/// Load an image asset for Canvas.drawImage. Native backends expose the FFI
/// symbol now; platform decoding/drawing support can fill this handle in.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_load_image(url_ptr: i64) -> i64 {
    widgets::canvas::load_image(url_ptr as *const u8)
}
