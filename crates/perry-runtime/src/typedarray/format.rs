//! Node-style display formatting for typed arrays (`console.log` / `join`).

use super::bigint::bigint_slot_bits;
use super::{
    KIND_BIGINT64, KIND_BIGUINT64, KIND_FLOAT16, KIND_FLOAT32, KIND_FLOAT64, TypedArrayHeader,
    clean_ta_ptr, load_at, name_for_kind,
};

/// Format a typed array Node-style: `Int32Array(N) [ a, b, c ]`. Used by
/// `format_jsvalue` in builtins.rs.
pub fn format_typed_array(ta: *const TypedArrayHeader) -> String {
    format_typed_array_at_depth(ta, 0)
}

pub(crate) fn format_typed_array_at_depth(ta: *const TypedArrayHeader, depth: usize) -> String {
    let ta = clean_ta_ptr(ta);
    if ta.is_null() {
        return "TypedArray(0) []".to_string();
    }
    unsafe {
        let kind = crate::typedarray::element_kind(ta);
        let len = crate::typedarray::element_length(ta) as usize;
        let name = name_for_kind(kind);
        crate::builtins::format_view(ta as usize, name, len, depth, |i| {
            format_typed_value(kind, load_at(ta, i), true)
        })
    }
}

/// Format a single typed-array element: as `console.log` shows it with
/// `inspect` (`5n`, `-0`), else by the plain ToString of `join` (`5`, `0`).
pub(super) fn format_typed_value(kind: u8, v: f64, inspect: bool) -> String {
    match kind {
        KIND_BIGINT64 => {
            let n = bigint_slot_bits(v) as i64;
            if inspect {
                format!("{n}n")
            } else {
                format!("{n}")
            }
        }
        KIND_BIGUINT64 => {
            let n = bigint_slot_bits(v);
            if inspect {
                format!("{n}n")
            } else {
                format!("{n}")
            }
        }
        KIND_FLOAT16 | KIND_FLOAT32 | KIND_FLOAT64 => {
            // Match Node: integer-valued floats render with no decimal,
            // others render via Rust's default Debug for f64.
            if inspect && crate::builtins::is_negative_zero(v) {
                "-0".to_string()
            } else if v.is_nan() {
                "NaN".to_string()
            } else if v.is_infinite() {
                if v > 0.0 {
                    "Infinity".to_string()
                } else {
                    "-Infinity".to_string()
                }
            } else if v == v.trunc() && v.abs() < 1e16 {
                format!("{}", v as i64)
            } else {
                // Use Rust's default short formatting.
                let s = format!("{}", v);
                s
            }
        }
        _ => {
            // Integer types
            format!("{}", v as i64)
        }
    }
}
