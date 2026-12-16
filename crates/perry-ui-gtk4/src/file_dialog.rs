//! The dialogs that choose a file or a folder.

// `FileChooserDialog` is deprecated since GTK 4.10, in favour of `FileDialog`.
#![allow(deprecated)]

use gtk4::prelude::*;
use gtk4::{FileChooserAction, FileChooserDialog, ResponseType, Window};
use perry_ui::{callback::Callback, dialog::answer_path};

pub fn open_file(callback: f64) {
    dialog("Open File", FileChooserAction::Open, "Open", callback).show();
}

pub fn open_folder(callback: f64) {
    dialog(
        "Choose Folder",
        FileChooserAction::SelectFolder,
        "Choose",
        callback,
    )
    .show();
}

pub fn save_file(callback: f64, name: &str) {
    let dialog = dialog("Save File", FileChooserAction::Save, "Save", callback);
    if !name.is_empty() {
        dialog.set_current_name(name);
    }
    dialog.show();
}

fn dialog(
    title: &str,
    action: FileChooserAction,
    accept: &str,
    callback: f64,
) -> FileChooserDialog {
    crate::app::ensure_gtk_init();
    let dialog = FileChooserDialog::new(
        Some(title),
        None::<&Window>,
        action,
        &[
            ("Cancel", ResponseType::Cancel),
            (accept, ResponseType::Accept),
        ],
    );
    dialog.set_modal(true);

    let callback = Callback::new(callback);
    dialog.connect_response(move |dialog, response| {
        let path = (response == ResponseType::Accept)
            .then(|| dialog.file()?.path())
            .flatten()
            .map(|path| path.to_string_lossy().into_owned());
        // `close` would answer again, with the response of a closed dialog.
        dialog.destroy();
        answer_path(&callback, path.as_deref());
    });
    dialog
}
