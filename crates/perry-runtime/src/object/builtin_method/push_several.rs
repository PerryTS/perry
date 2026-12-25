//! `push` of two to five values on a plain array.
use super::*;

/// [`super::array_push`] of several values: a push can collect, so the values still
/// to come are read back from roots.
#[inline(never)]
unsafe fn array_push_several<const N: usize>(recv: f64, values: [f64; N]) -> f64 {
    let mut a = raw(recv) as *mut crate::array::ArrayHeader;
    crate::array::push_guard(a, N as u32);
    let scope = crate::gc::RuntimeHandleScope::new();
    let roots = values.map(|v| scope.root_nanbox_f64(v));
    for v in &roots {
        a = crate::array::js_array_push_f64_spec(a, v.get_nanbox_f64());
    }
    crate::array::js_array_length(a) as f64
}

/// The append for a plain array, else the universal dispatcher.
#[inline(always)]
unsafe fn push_several<const N: usize>(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    values: [f64; N],
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if let Some(recv) = array_recv(recv, key) {
        return array_push_several(recv, values);
    }
    slow(site, recv, key, method_id, &values, callee_text)
}

crate::cteval!(dispatch);
/// `recv.push(a0, a1)` (families A).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_push2(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    a1: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    push_several(site, recv, key, method_id, [a0, a1], callee_text)
}

crate::cteval!(dispatch);
/// `recv.push(a0, a1, a2)` (families A).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_push3(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    a1: f64,
    a2: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    push_several(site, recv, key, method_id, [a0, a1, a2], callee_text)
}

crate::cteval!(dispatch);
/// `recv.push(a0, a1, a2, a3)` (families A).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_push4(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    a1: f64,
    a2: f64,
    a3: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    push_several(site, recv, key, method_id, [a0, a1, a2, a3], callee_text)
}

crate::cteval!(dispatch);
/// `recv.push(a0, a1, a2, a3, a4)` (families A).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_push5(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    a1: f64,
    a2: f64,
    a3: f64,
    a4: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    push_several(
        site,
        recv,
        key,
        method_id,
        [a0, a1, a2, a3, a4],
        callee_text,
    )
}

#[cfg(test)]
#[path = "push_tests.rs"]
mod tests;
