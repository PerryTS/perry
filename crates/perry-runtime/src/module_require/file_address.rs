//! Which compiled file a run-time `import()` address names.

use super::{dynamic_import_specifier_string, file_url_text::path_to_file_url_string};

/// Codegen entry: `1` when `spec` is the absolute path `file` or a `file:` URL
/// of it. `file` is where the module stood when the program was compiled, the
/// place `process.argv[1]` and `import.meta.url` also speak of, so the folder
/// the executable stands in plays no part.
#[unsafe(no_mangle)]
pub extern "C" fn js_module_dynamic_import_names_file(spec: f64, file: f64) -> i32 {
    // Both are owned text before the ToString of `spec` can collect.
    let file = dynamic_import_specifier_string(file);
    let spec = dynamic_import_specifier_string(spec);
    i32::from(names_file(&spec, &file))
}

/// Keepalive anchor (same pattern as the dynamic-import fallback anchors).
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_MODULE_DYNAMIC_IMPORT_NAMES_FILE: extern "C" fn(f64, f64) -> i32 =
    js_module_dynamic_import_names_file;

fn names_file(spec: &str, file: &str) -> bool {
    if spec == file {
        return true;
    }
    let file_url = path_to_file_url_string(file, cfg!(windows));
    match (url_path(spec), url_path(&file_url)) {
        (Some(named), Some(path)) => named == path,
        _ => false,
    }
}

/// The decoded path of a `file:` URL without host. `None` for any other
/// address, for one with a query or a fragment (another module instance in
/// Node), and for an encoded separator (no file URL in Node).
fn url_path(url: &str) -> Option<Vec<u8>> {
    let path = url.strip_prefix("file://")?;
    if !path.starts_with('/') || path.contains(['?', '#']) {
        return None;
    }
    let mut decoded = Vec::with_capacity(path.len());
    let mut bytes = path.bytes();
    while let Some(byte) = bytes.next() {
        if byte != b'%' {
            decoded.push(byte);
            continue;
        }
        let mut digit = || char::from(bytes.next()?).to_digit(16);
        let byte = (digit()? * 16 + digit()?) as u8;
        if byte == b'/' || (cfg!(windows) && byte == b'\\') {
            return None;
        }
        decoded.push(byte);
    }
    Some(decoded)
}

#[cfg(all(test, unix))]
mod tests {
    use super::names_file;

    #[test]
    fn only_the_path_and_its_file_url_name_a_file() {
        let file = "/srv/my app/ñ%.mjs";
        for same in [
            file,
            "file:///srv/my%20app/%C3%B1%25.mjs",
            "file:///srv/my app/%c3%b1%25.mjs",
            "file:///%73rv/my%20app/%C3%B1%25.mjs",
        ] {
            assert!(names_file(same, file), "{same}");
        }
        for other in [
            "",
            "./ñ%.mjs",
            "file:///srv/%C3%B1%25.mjs",
            "file:///srv/my%20app/%C3%B1%25.mjs?v=1",
            "file:///srv/my%20app/%C3%B1%25.mjs#top",
            "file:///srv%2Fmy%20app/%C3%B1%25.mjs",
            "file:///srv/my%20app/%C3%B1%.mjs",
            "file://host/srv/my%20app/%C3%B1%25.mjs",
            "https://host/srv/my%20app/%C3%B1%25.mjs",
        ] {
            assert!(!names_file(other, file), "{other}");
        }
    }
}
