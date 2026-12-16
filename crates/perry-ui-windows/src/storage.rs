//! Where a program keeps its files.

use std::path::PathBuf;

/// `%APPDATA%\Perry`, which every program uses, and the folder of this program in it.
pub(crate) fn folders() -> (PathBuf, PathBuf) {
    let shared = base().join("Perry");
    let own = shared.join(perry_ui::storage::app_name());
    (shared, own)
}

fn base() -> PathBuf {
    std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("HOME"))
        .unwrap_or_else(|| ".".into())
        .into()
}
