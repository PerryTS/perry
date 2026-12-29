//! How `import.meta`, `__dirname` and their kin spell a file's path. The compiler
//! bakes these texts and the runtime builds them for a relocated program.

use alloc::{
    borrow::Cow,
    format,
    string::{String, ToString},
};

/// `path` without the verbatim prefix (`\\?\`) of a canonical Windows path.
/// Module keys match only while the compiler and the runtime both use this.
pub fn without_verbatim_prefix(path: &str) -> Cow<'_, str> {
    match path.strip_prefix(r"\\?\UNC\") {
        Some(share) => Cow::Owned(format!(r"\\{share}")),
        None => Cow::Borrowed(path.strip_prefix(r"\\?\").unwrap_or(path)),
    }
}

/// `path` with `/` between components and without the verbatim prefix (`\\?\`)
/// of a canonical Windows path, which Node never shows.
pub fn plain_path(path: &str) -> String {
    let path = path.replace('\\', "/");
    match path.strip_prefix("//?/UNC/") {
        Some(share) => format!("//{share}"),
        None => path.strip_prefix("//?/").unwrap_or(&path).to_string(),
    }
}

/// The file URL of a [`plain_path`]: a drive path needs a third slash, and the
/// server of a share is the host.
pub fn file_url(path: &str) -> String {
    if path.starts_with("//") {
        format!("file:{path}")
    } else if path.as_bytes().get(1) == Some(&b':') {
        format!("file:///{path}")
    } else {
        format!("file://{path}")
    }
}
