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

/// Whether `path` is an absolute Windows path, whose separator is `\`.
pub fn is_windows_path(path: &str) -> bool {
    let drive = matches!(path.as_bytes(), [drive, b':', rest @ ..]
        if drive.is_ascii_alphabetic() && matches!(rest.first(), None | Some(b'/' | b'\\')));
    drive || path.starts_with(r"\\")
}

/// The file URL of the absolute path `path`, as Node's `pathToFileURL` spells
/// it: a drive path needs a third slash, and the server of a share is the host.
pub fn file_url(path: &str) -> String {
    if path.starts_with('/') || !is_windows_path(path) {
        let slash = if path.is_empty() || path.starts_with('/') {
            ""
        } else {
            "/"
        };
        return format!("file://{slash}{}", url_path(path));
    }
    let path = plain_path(path);
    let slashes = if path.starts_with("//") { "" } else { "///" };
    format!("file:{slashes}{}", url_path(&path))
}

/// `path`, with `/` between components, as the path of a file URL.
pub fn url_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for byte in path.bytes() {
        if byte.is_ascii_graphic() && !b"\"#%<>?[\\]^`{|}~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{file_url, is_windows_path};

    /// Expected values: `pathToFileURL(path, { windows }).href` of Node 26.
    #[test]
    fn a_file_url_is_the_one_of_node() {
        for (path, url) in [
            ("/a b#c?d%e^f", "file:///a%20b%23c%3Fd%25e%5Ef"),
            ("/g\"h<i>`j{k}|l~", "file:///g%22h%3Ci%3E%60j%7Bk%7D%7Cl%7E"),
            (
                r"/m\n[o]@p(q)'+&=,;:!$*",
                "file:///m%5Cn%5Bo%5D@p(q)'+&=,;:!$*",
            ),
            ("/é中", "file:///%C3%A9%E4%B8%AD"),
            ("/:x/a", "file:///:x/a"),
            (r"C:\a b\c.mjs", "file:///C:/a%20b/c.mjs"),
            (r"\\?\C:\a.mjs", "file:///C:/a.mjs"),
            (r"\\?\UNC\server\share\a b", "file://server/share/a%20b"),
        ] {
            assert_eq!(file_url(path), url);
        }
        assert!(!is_windows_path("/:x") && !is_windows_path("a:b") && is_windows_path("C:"));
    }
}
