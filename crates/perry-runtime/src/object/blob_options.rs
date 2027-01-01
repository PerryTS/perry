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
            let mut inspected = inspect_string_lines(&text);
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

/// `util.inspect` of a string with the default options (node
/// `formatPrimitive`): a string longer than 16 and than 76 UTF-16 units
/// (`breakLength` 80 less 4) is split after each line break, each line
/// quoted on its own, joined by ` +` and a new line indented by two.
fn inspect_string_lines(text: &str) -> String {
    use crate::validators::received::inspect_string_quoted;
    let units = text.encode_utf16().count();
    if units <= 76 {
        return inspect_string_quoted(text);
    }
    text.split_inclusive('\n')
        .map(inspect_string_quoted)
        .collect::<Vec<_>>()
        .join(" +\n  ")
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

/// Is `part` kept as it is by node's `sourcesConverter` (a Blob, an
/// ArrayBuffer or an ArrayBufferView)? Any other part is a DOMString.
fn blob_part_kept(part: f64) -> bool {
    let bits = part.to_bits();
    let jv = crate::value::JSValue::from_bits(bits);
    if jv.is_any_string() || bits >> 48 == crate::value::HANDLE_TAG >> 48 {
        return true;
    }
    // A Blob subclass instance keeps its native handle in its backing.
    if crate::object::js_fetch_unwrap_handle(part).to_bits() != bits {
        return true;
    }
    // A blob of `fs.openAsBlob` is an object of the runtime.
    if crate::node_submodules::blob::is_object_blob(part) {
        return true;
    }
    bits >> 48 == 0x7FFD
        && crate::buffer::is_registered_buffer((bits & 0x0000_FFFF_FFFF_FFFF) as usize)
}

/// The array `parts` names, if it is one (the shapes `js_blob_new` walks).
fn blob_parts_array(parts: f64) -> Option<*const crate::array::ArrayHeader> {
    let bits = parts.to_bits();
    if bits >> 48 != 0x7FFD {
        return None;
    }
    let addr = (bits & 0x0000_FFFF_FFFF_FFFF) as usize;
    if !crate::value::addr_class::is_above_handle_band(addr)
        || crate::buffer::is_registered_buffer(addr)
    {
        return None;
    }
    let arr = addr as *const crate::array::ArrayHeader;
    let obj_type = unsafe { crate::value::addr_class::try_read_gc_header(addr)? }.obj_type;
    (crate::gc_type_is_array!(obj_type) || obj_type == crate::gc::GC_TYPE_LAZY_ARRAY).then_some(arr)
}

/// The WebIDL sequence `parts` is, as an array. Undefined is no parts, and a
/// value that is no iterable object is refused.
#[unsafe(no_mangle)]
pub extern "C" fn js_blob_parts_sequence(parts: f64) -> f64 {
    if parts.to_bits() == TAG_UNDEFINED || blob_parts_array(parts).is_some() {
        return parts;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let parts = scope.root_nanbox_f64(parts);
    if !crate::builtins::arithmetic::js_value_is_object(parts.get_nanbox_f64())
        || !crate::collection_iter::is_iterable(parts.get_nanbox_f64())
    {
        crate::validators::received::throw_type_error_with_code(
            "Value cannot be converted to sequence.",
            "ERR_INVALID_ARG_TYPE",
        );
    }
    crate::value::js_nanbox_pointer(crate::array::js_array_from_value(parts.get_nanbox_f64()) as i64)
}

/// The first steps of the Blob constructor (node `lib/internal/blob.js`),
/// before any option is read: the parts are converted (`sourcesConverter`:
/// a part that is no Blob, ArrayBuffer or view is ToString'd, in order),
/// then `options` must be a dictionary (`validateDictionary`: undefined,
/// null, an object or a function), else TypeError ERR_INVALID_ARG_TYPE.
/// Returns the converted parts: a new array when a part was converted, else
/// `parts` itself.
#[unsafe(no_mangle)]
pub extern "C" fn js_blob_prepare(parts: f64, options: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let options = scope.root_nanbox_f64(options);
    let parts = scope.root_nanbox_f64(js_blob_parts_sequence(parts));
    let mut result = parts.get_nanbox_f64();
    let needs = blob_parts_array(parts.get_nanbox_f64()).is_some_and(|arr| {
        (0..crate::array::js_array_length(arr))
            .any(|i| !blob_part_kept(f64::from_bits(crate::array::js_array_get(arr, i).bits())))
    });
    if needs {
        let out = scope.root_raw_mut_ptr(crate::array::js_array_alloc(0));
        let mut i = 0;
        // The length is read again after each part: a part's toString may
        // change the array, as node's iteration sees it.
        while let Some(arr) = blob_parts_array(parts.get_nanbox_f64()) {
            if i >= crate::array::js_array_length(arr) {
                break;
            }
            let part = f64::from_bits(crate::array::js_array_get(arr, i).bits());
            let step = crate::gc::RuntimeHandleScope::new();
            let part = if blob_part_kept(part) {
                part
            } else {
                crate::value::js_nanbox_string(crate::value::js_jsvalue_to_string(part) as i64)
            };
            let part = step.root_nanbox_f64(part);
            let pushed =
                out.with_mut_ptr(|p| crate::array::js_array_push_f64(p, part.get_nanbox_f64()));
            out.set_raw_mut_ptr(pushed);
            i += 1;
        }
        result = out.with_const_ptr(|p: *const crate::array::ArrayHeader| {
            crate::value::js_nanbox_pointer(p as i64)
        });
    }
    let o = crate::value::JSValue::from_bits(options.get_nanbox_f64().to_bits());
    if !crate::validators::received::is_nullish(o)
        && (o.is_bool()
            || crate::validators::received::is_numeric(o)
            || o.is_any_string()
            || o.is_bigint()
            || unsafe { crate::symbol::js_is_symbol(options.get_nanbox_f64()) != 0 })
    {
        crate::validators::received::throw_received_type_error(
            "The \"options\" argument must be a dictionary. Received ",
            options.get_nanbox_f64(),
        );
    }
    result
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
