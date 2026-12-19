//! The members of a Blob / File options bag that are converted before the
//! object is built (File API §3.1 `BlobPropertyBag`, §4.1 `FilePropertyBag`;
//! node `lib/internal/blob.js`, `lib/internal/file.js`). A caller reads the
//! members by [[Get]] in dictionary order (`endings`, `type`, then for File
//! `lastModified`) and converts them here, in node's order: `endings` right
//! after the two reads, `type` before File reads `lastModified`.

use crate::value::{TAG_FALSE, TAG_TRUE, TAG_UNDEFINED};

/// `endings`: undefined is "transparent"; any other value is ToString'd and
/// must be "transparent" or "native", else TypeError ERR_INVALID_ARG_VALUE
/// with node's message. True for "native" (the string parts' line endings
/// become the platform's), false for "transparent".
#[unsafe(no_mangle)]
pub extern "C" fn js_blob_options_endings(endings: f64) -> f64 {
    if endings.to_bits() == TAG_UNDEFINED {
        return f64::from_bits(TAG_FALSE);
    }
    let text = crate::validators::received::string_header_to_string(
        crate::value::js_jsvalue_to_string(endings),
    );
    match text.as_str() {
        "transparent" => f64::from_bits(TAG_FALSE),
        "native" => f64::from_bits(TAG_TRUE),
        _ => {
            let mut inspected = crate::validators::received::inspect_string_quoted(&text);
            // node cuts an inspected value past 128 UTF-16 units.
            let units: Vec<u16> = inspected.encode_utf16().collect();
            if units.len() > 128 {
                inspected = String::from_utf16_lossy(&units[..128]) + "...";
            }
            crate::validators::received::throw_type_error_with_code(
                &format!("The property 'options.endings' is invalid. Received {inspected}"),
                "ERR_INVALID_ARG_VALUE",
            )
        }
    }
}

/// `type`: ToString, undefined is "". File converts it before it reads
/// `lastModified`.
#[unsafe(no_mangle)]
pub extern "C" fn js_blob_options_type(ty: f64) -> f64 {
    let ptr = if ty.to_bits() == TAG_UNDEFINED {
        crate::string::js_string_from_bytes(b"".as_ptr(), 0)
    } else {
        crate::value::js_jsvalue_to_string(ty)
    };
    crate::value::js_nanbox_string(ptr as i64)
}

/// The line break "native" endings write (node `os.EOL`).
pub const BLOB_NATIVE_EOL: &str = if cfg!(windows) { "\r\n" } else { "\n" };

/// "native" endings of one string part: each `\r\n`, `\r` or `\n` becomes
/// [`BLOB_NATIVE_EOL`].
pub fn blob_native_line_endings(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' if chars.peek() == Some(&'\n') => {
                chars.next();
                out.push_str(BLOB_NATIVE_EOL);
            }
            '\r' | '\n' => out.push_str(BLOB_NATIVE_EOL),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_line_endings_cover_crlf_cr_lf() {
        let eol = BLOB_NATIVE_EOL;
        assert_eq!(
            blob_native_line_endings("a\r\nb\rc\nd"),
            format!("a{eol}b{eol}c{eol}d")
        );
        assert_eq!(
            blob_native_line_endings("\r\r\n\n"),
            format!("{eol}{eol}{eol}")
        );
        assert_eq!(blob_native_line_endings("plain"), "plain");
    }
}
