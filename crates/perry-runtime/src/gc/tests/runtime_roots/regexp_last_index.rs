//! Moving-GC regressions for regex subject borrows (#8428, #8449).
//!
//! RegExpBuiltinExec step 4 is `ToLength(Get(R, "lastIndex"))`. When
//! `lastIndex` holds an object the ToNumber half runs OrdinaryToPrimitive —
//! user `valueOf`/`toString`, i.e. arbitrary JS, which reaches safepoints and
//! can run a copying minor. `js_regexp_exec` borrowed the subject's inline
//! WTF-8 payload (`string_as_str`) BEFORE that coercion, and rooting rewrites
//! slots, never an already materialized `&str` — so the whole match ran over
//! from-space bytes.
//!
//! The planted `valueOf` runs a copying minor and then refills the just
//! retired Eden with a distinctive pattern, so a pre-fix run matches against
//! the stomped bytes instead of the relocated subject and the match evaporates.
//! Liveness is asserted both ways (a copying minor ran; the subject actually
//! moved), per CLAUDE.md's "a gate must assert its subject was live".
//!
//! The #8449 witnesses plant the same moving minor at the first result-array
//! allocation, after the regex engine has returned captures borrowing the
//! subject. They cover the standard `exec` and fancy `String#match` paths.

use super::super::super::*;
use super::super::support::*;

use crate::array::ArrayHeader;
use crate::object::ObjectHeader;
use crate::regex::RegExpHeader;
use crate::string::StringHeader;

/// Stand-in for `{ valueOf() { …allocating user JS…; return 0 } }`.
extern "C" fn collect_then_zero(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    crate::gc::gc_collect_minor();
    // Recycle the just-retired from-space blocks back out as fresh strings, so
    // a stale borrow reads THESE bytes rather than the subject's old ones.
    let filler = [b'#'; 64];
    for _ in 0..64 {
        let _ = crate::string::js_string_from_bytes(filler.as_ptr(), filler.len() as u32);
    }
    0.0
}

fn register_regex_roots() {
    // Builtin Gets now traverse ordinary realm objects and read-site roots.
    // Restore the production scanners removed by the isolation guard.
    super::perex_public::register_host_roots();
}

fn heap_string(bytes: &[u8]) -> *mut StringHeader {
    crate::string::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32)
}

fn capture_text(element: f64, index: usize) -> String {
    let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let (data, len) = crate::string::str_bytes_from_jsvalue(element, &mut scratch)
        .unwrap_or_else(|| panic!("capture {index} must be a string"));
    let bytes = unsafe { std::slice::from_raw_parts(data, len as usize) };
    String::from_utf8_lossy(bytes).into_owned()
}

fn assert_captures(matched: *mut ArrayHeader, expected: &[&str]) {
    assert!(!matched.is_null(), "regex must match the relocated subject");
    let scope = crate::gc::RuntimeHandleScope::new();
    let matched_handle = scope.root_raw_mut_ptr(matched);
    for (index, expected) in expected.iter().enumerate() {
        let element = matched_handle.with_mut_ptr::<ArrayHeader, _>(|arr| {
            crate::array::js_array_get_f64(arr, index as u32)
        });
        assert_eq!(
            capture_text(element, index),
            *expected,
            "capture {index} read from-space bytes"
        );
    }
}
