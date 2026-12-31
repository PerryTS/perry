//! Bun's names for the module path on `import.meta`: `dir` is
//! `dirname`, `path` is `filename` and `file` is the base name.
//!
//! Node does not have them, so the driver says per program whether they exist
//! ([`set_import_meta_bun_names`]). A module lowered without them records that
//! it could have seen one ([`take_import_meta_bun_names_missed`]), so the
//! driver can lower the program again when a later module turns out to import from Bun.

use std::cell::Cell;

thread_local! {
    static PRESENT: Cell<bool> = const { Cell::new(false) };
    static MISSED: Cell<bool> = const { Cell::new(false) };
}

/// Whether the modules lowered next on this thread have the names.
pub fn set_import_meta_bun_names(present: bool) {
    PRESENT.with(|cell| cell.set(present));
    MISSED.with(|cell| cell.set(false));
}

/// Whether a module lowered since the last [`set_import_meta_bun_names`] on
/// this thread read a name it did not have, or `import.meta` as an object.
pub fn take_import_meta_bun_names_missed() -> bool {
    MISSED.with(|cell| cell.replace(false))
}

/// The names and their values, or none when the program does not have them.
pub(crate) fn entries(dirname: &str, filename: &str) -> Vec<(&'static str, String)> {
    if !PRESENT.with(Cell::get) {
        MISSED.with(|cell| cell.set(true));
        return Vec::new();
    }
    let file = std::path::Path::new(filename)
        .file_name()
        .map_or(filename.into(), |name| name.to_string_lossy());
    vec![
        ("dir", dirname.to_string()),
        ("file", file.to_string()),
        ("path", filename.to_string()),
    ]
}
