//! The dialogs that choose a file or a folder. They run the event loop, and with it the
//! program, until the user answers.

use crate::wide::to_wide;
use perry_ui::{callback::Callback, dialog::answer_path};
use windows::core::{Result, PCWSTR};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Shell::{
    FileOpenDialog, FileSaveDialog, IFileDialog, FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
};

pub fn open_file(callback: f64) {
    answer(callback, || unsafe {
        CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL)
    });
}

pub fn open_folder(callback: f64) {
    answer(callback, || unsafe {
        let dialog: IFileDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL)?;
        dialog.SetOptions(dialog.GetOptions()? | FOS_PICKFOLDERS)?;
        Ok(dialog)
    });
}

pub fn save_file(callback: f64, name: &str) {
    answer(callback, || unsafe {
        let dialog: IFileDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_ALL)?;
        if !name.is_empty() {
            dialog.SetFileName(PCWSTR(to_wide(name).as_ptr()))?;
        }
        Ok(dialog)
    });
}

fn answer(callback: f64, dialog: impl FnOnce() -> Result<IFileDialog>) {
    let callback = Callback::new(callback);
    let path = unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        dialog().and_then(|dialog| chosen_path(&dialog)).ok()
    };
    answer_path(&callback, path.as_deref());
}

/// An error also when the user cancels.
unsafe fn chosen_path(dialog: &IFileDialog) -> Result<String> {
    dialog.Show(None)?;
    let path = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
    let text = path.to_string();
    CoTaskMemFree(Some(path.as_ptr().cast()));
    Ok(text?)
}
