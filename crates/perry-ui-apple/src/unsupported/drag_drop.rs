//! Drag and drop (issue #4773): the setters do nothing.

/// Register `widget` as a drop destination. `callback` (a NaN-boxed closure)
/// is invoked with a `{ text?, files?, urls? }` object describing the payload
/// when text, files, or URLs are dropped onto the widget.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_on_drop(_widget: i64, _callback: f64) {}

/// Register `widget` as a drag source offering plain text. `provider` (a
/// NaN-boxed closure) returns the text payload when a drag begins.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_drag_text(_widget: i64, _provider: f64) {}

/// Register `widget` as a drag source offering a file. `provider` returns the
/// absolute path of the file to carry.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_drag_file(_widget: i64, _provider: f64) {}

/// Register `widget` as a drag source offering a web URL. `provider` returns
/// the URL string to carry.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_drag_url(_widget: i64, _provider: f64) {}
