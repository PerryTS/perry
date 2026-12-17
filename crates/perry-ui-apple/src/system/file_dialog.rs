//! The dialogs that choose a file or a folder. No document picker is shown yet, so each one
//! answers as if the user cancelled.

use perry_ui::js;

pub fn open_file(callback: f64) {
    js::call(callback, || js::string(""));
}

pub fn open_folder(callback: f64) {
    open_file(callback);
}

pub fn save_file(callback: f64, _name: &str) {
    open_file(callback);
}
