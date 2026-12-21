//! Alerts.

// `MessageDialog` is deprecated since GTK 4.10, in favour of `AlertDialog`.
#![allow(deprecated)]

use gtk4::prelude::*;
use gtk4::{ButtonsType, DialogFlags, MessageDialog, MessageType, ResponseType, Window};
use perry_ui::callback::Callback;

/// Closing the dialog another way counts as its last button.
pub fn alert(title: &str, message: &str, buttons: &[String], callback: f64) {
    crate::app::ensure_gtk_init();
    let dialog = MessageDialog::new(
        None::<&Window>,
        DialogFlags::MODAL,
        MessageType::Info,
        ButtonsType::None,
        title,
    );
    dialog.set_secondary_text(Some(message));
    for (index, label) in buttons.iter().enumerate() {
        dialog.add_button(label, ResponseType::Other(index as u16));
    }

    let last = buttons.len().saturating_sub(1);
    let callback = Callback::new(callback);
    dialog.connect_response(move |dialog, response| {
        let index = match response {
            ResponseType::Other(index) => index as usize,
            _ => last,
        };
        // `close` would answer again, with the response of a closed dialog.
        dialog.destroy();
        callback.call(|| index as f64);
    });
    dialog.show();
}
