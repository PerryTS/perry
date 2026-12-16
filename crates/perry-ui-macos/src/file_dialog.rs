//! The dialogs that choose a file or a folder. They run the event loop, and with it the
//! program, until the user answers.

use objc2::rc::Retained;
use objc2_app_kit::{NSModalResponseOK, NSOpenPanel, NSSavePanel};
use objc2_foundation::{MainThreadMarker, NSString};
use perry_ui::{callback::Callback, dialog::answer_path};

pub fn open_file(callback: f64) {
    open(callback, false);
}

pub fn open_folder(callback: f64) {
    open(callback, true);
}

fn open(callback: f64, folders: bool) {
    let mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");
    let panel = NSOpenPanel::openPanel(mtm);
    panel.setCanChooseFiles(!folders);
    panel.setCanChooseDirectories(folders);
    panel.setAllowsMultipleSelection(false);
    answer(&panel, callback);
}

pub fn save_file(callback: f64, name: &str) {
    let mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");
    let panel = NSSavePanel::savePanel(mtm);
    if !name.is_empty() {
        panel.setNameFieldStringValue(&NSString::from_str(name));
    }
    answer(&panel, callback);
}

fn answer(panel: &NSSavePanel, callback: f64) {
    let callback = Callback::new(callback);
    let path: Option<Retained<NSString>> = (panel.runModal() == NSModalResponseOK)
        .then(|| panel.URL()?.path())
        .flatten();
    answer_path(&callback, path.map(|path| path.to_string()).as_deref());
}
