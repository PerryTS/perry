//! Alerts.

use crate::wide::to_wide;
use perry_ui::callback::Callback;
use windows::core::PCWSTR;
use windows::Win32::UI::WindowsAndMessaging::{
    MessageBoxW, IDCANCEL, IDNO, MB_OK, MB_OKCANCEL, MB_YESNOCANCEL,
};

/// A message box writes its own labels: the program chooses how many there are, up to three.
pub fn alert(title: &str, message: &str, buttons: &[String], callback: f64) {
    // The message box runs the event loop, and with it the program.
    let callback = Callback::new(callback);
    let title = to_wide(title);
    let message = to_wide(message);
    let style = match buttons.len() {
        2 => MB_OKCANCEL,
        3 => MB_YESNOCANCEL,
        _ => MB_OK,
    };
    let answer = unsafe {
        MessageBoxW(
            None,
            PCWSTR(message.as_ptr()),
            PCWSTR(title.as_ptr()),
            style,
        )
    };
    let index = match answer {
        IDCANCEL => buttons.len().saturating_sub(1).min(2),
        IDNO => 1,
        _ => 0,
    };
    callback.call(|| index as f64);
}
