//! Node diagnostics and user-assigned properties are the Error's own
//! properties on `ObjectMeta.expando`, and follow ordinary heap tracing.

use super::super::*;
use super::support::*;

fn error_bits(err: usize) -> u64 {
    ptr_bits(err)
}

extern "C" fn moving_code_getter(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let _ = gc_collect_minor();
    let code = crate::string::js_string_from_bytes(b"ERR_TEST_REPORT".as_ptr(), 15);
    f64::from_bits(string_bits(code as usize))
}
