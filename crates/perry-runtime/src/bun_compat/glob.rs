//! `Bun.Glob` backed by Perry's native `node:fs` glob walker.

use super::*;

extern "C" fn bun_glob_scan(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    options: f64,
) -> f64 {
    crate::fs::js_bun_glob_async_iterator(captured(closure), options)
}

extern "C" fn bun_glob_scan_sync(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    options: f64,
) -> f64 {
    crate::fs::js_bun_glob_sync_iterator(captured(closure), options)
}

extern "C" fn bun_glob_match(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    path: f64,
) -> f64 {
    match crate::fs::bun_glob_matches(captured(closure), path) {
        Ok(matches) => bool_value(matches),
        // Native validation/regex errors and caught glob callback failures share this channel.
        Err(error) => crate::exception::throw_open(error),
    }
}

/// `new Bun.Glob(pattern)`. The returned object owns the pattern through each
/// method closure, so it remains valid across arbitrary intervening GC.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn js_bun_glob_new(pattern: f64) -> f64 {
    if !is_string_value(pattern) {
        let message = b"Bun.Glob constructor requires a string pattern";
        let message = js_string_from_bytes(message.as_ptr(), message.len() as u32);
        crate::exception::throw_core(crate::error::CoreError::error(message));
    }

    let scope = crate::gc::RuntimeHandleScope::new();
    let pattern = scope.root_nanbox_f64(pattern);
    let obj = js_object_alloc(0, 4);
    set_field(
        obj,
        b"scan",
        bound_method(
            crate::fn_info!(bun_glob_scan, 1; with_declared(1)),
            pattern.get_nanbox_f64(),
        ),
    );
    set_field(
        obj,
        b"scanSync",
        bound_method(
            crate::fn_info!(bun_glob_scan_sync, 1; with_declared(1)),
            pattern.get_nanbox_f64(),
        ),
    );
    set_field(
        obj,
        b"match",
        bound_method(
            crate::fn_info!(bun_glob_match, 1; with_declared(1)),
            pattern.get_nanbox_f64(),
        ),
    );
    f64::from_bits(JSValue::pointer(obj as *const u8).bits())
}
