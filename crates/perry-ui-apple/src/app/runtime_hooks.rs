//! Hands the runtime the UI functions it calls back into.

use crate::uikit as widgets;
use perry_ui::geisterhand::Reader;

/// Called before the run loop starts.
pub fn register() {
    perry_ui::geisterhand::install(Some(Reader {
        scroll_to: widgets::scrollview::scroll_to,
        value: widgets::read_value,
        frames: widgets::frames,
    }));
    crate::state::install_runtime_hooks(widgets::toast::show_toast_handler);
}
