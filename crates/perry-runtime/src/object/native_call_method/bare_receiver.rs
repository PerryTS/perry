//! A method receiver whose top 16 bits are zero.
//!
//! In value context an object, a string and a BigInt carry their tag, so such a
//! word is the positive subnormal Number its bits spell: `1e-310` is
//! `0x1268_8b70_e62b` and `5e-324` is `0x1`. The dispatch tower's probes are
//! for tagged receivers, so the Number is dispatched before any of them runs.

/// Is `object` a positive subnormal Number?
///
/// `+0.0` is excluded: every probe rejects it.
#[inline]
pub(super) fn is_subnormal_number(object: f64) -> bool {
    let bits = object.to_bits();
    bits != 0 && (bits >> 48) == 0
}

/// Call a method of `Number.prototype` on `object`, as the tower's
/// `primitive_kind` arm does after its pointer-shaped probes.
#[inline]
pub(super) unsafe fn dispatch_subnormal_number(
    object: f64,
    method_name_ptr: *const i8,
    method_name_len: usize,
    args_ptr: *const f64,
    args_len: usize,
) -> f64 {
    let method_name_cow = if method_name_ptr.is_null() || method_name_len == 0 {
        std::borrow::Cow::Borrowed("")
    } else {
        let bytes = std::slice::from_raw_parts(method_name_ptr as *const u8, method_name_len);
        String::from_utf8_lossy(bytes)
    };
    let method_name: &str = &method_name_cow;
    if let Some(result) = super::call_primitive_builtin_prototype_method(
        object,
        b"Number",
        method_name,
        args_ptr,
        args_len,
    ) {
        return result;
    }
    crate::error::js_throw_type_error_not_a_function(
        b"number".as_ptr(),
        b"number".len(),
        method_name.as_ptr(),
        method_name.len(),
    )
}

#[cfg(test)]
mod tests;
