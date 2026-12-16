//! Shadow, tooltips and visibility of a widget.

use crate::{app, widgets};

/// Set hidden state. Triggers a layout pass so newly visible widgets get sized.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_set_widget_hidden(handle: i64, hidden: i64) {
    widgets::set_hidden(handle, hidden != 0);
    app::request_layout();
}
