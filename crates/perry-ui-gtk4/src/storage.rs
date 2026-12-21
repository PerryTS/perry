//! Where a program keeps its files.

use std::path::PathBuf;

/// The `perry` folder that every program uses, and the one of this program.
pub(crate) fn folders(base: Option<PathBuf>) -> (PathBuf, PathBuf) {
    let shared = base.unwrap_or_default().join("perry");
    let own = shared.join("apps").join(perry_ui::storage::app_name());
    (shared, own)
}
