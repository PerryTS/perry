//! Images from a URL, sheets, toolbars and the tab bar.

use crate::{sheet, toolbar, widgets};

/// #635 — Image(url, alt). Fetches the URL on a background thread via
/// WinHTTP, decodes via GDI+ GdipLoadImageFromStream from a
/// SHCreateMemStream-backed IStream, and repaints once the bytes
/// arrive (PostMessage + InvalidateRect from the worker).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_image_create_url(url_ptr: i64, alt_ptr: i64) -> i64 {
    widgets::image::create_url(url_ptr as *const u8, alt_ptr as *const u8)
}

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

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_tabbar_create(_on_change: f64) -> i64 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_tabbar_add_tab(_handle: i64, _label_ptr: i64, _content: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_tabbar_set_selected(_handle: i64, _index: i64) {}
