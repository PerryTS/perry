//! Method calls on builtin receivers (object model step 5, phase 2,
//! OBJECT_MODEL_2026-10-13.md §3.6 "Builtins", §3.7).
//!
//! An array, a string, a Map, a Set, a WeakMap, a WeakSet, a function or a
//! Buffer/`Uint8Array` byte cell (`byte_view`) resolves a method through its
//! family's intrinsic prototype
//! (`Array.prototype`, `String.prototype`, …), a sealed intrinsic layout
//! whose shadow bit says whether the program has written it
//! (`builtin_proto`, step 3). While neither that prototype nor
//! `%Object.prototype%` is shadowed and the receiver owns no property of the
//! name (its kind's own proof: a plain array header and, where it has one, a named
//! layout without the key, a Map or Set with no
//! own key and no own `[[Prototype]]` in its meta record, a weak collection on its birth layout, a function shape over `Function.prototype` that lacks the
//! key), the method the call reads is that family's builtin, which the
//! compiler names: `js_bm_<name><argc>` calls its body directly.
//!
//! A method site whose key and argument count name a builtin of some family
//! (perry-codegen `builtin_proto::BUILTIN_METHODS`) calls the entry in place
//! of the universal by-name dispatcher; every receiver the families above do
//! not prove takes that dispatcher
//! ([`super::method_call::js_method_call_slow_text`]) with the site's operands. One header-type test per family, no site state,
//! no name lookup.
//!
//! A string receiver is never wrapped: the string entries
//! (`builtin_proto_entries`) read the primitive itself.

use super::builtin_proto::{BuiltinProto, pristine};
use crate::value::{JSValue, POINTER_MASK, POINTER_TAG, TAG_UNDEFINED};

const UNDEFINED: f64 = f64::from_bits(TAG_UNDEFINED);
/// An array whose header records a descriptor or its own `[[Prototype]]` is
/// not answered by `Array.prototype` alone; nor is one with a named layout
/// (tested beside these bits in [`array_recv`]).
const ARRAY_NOT_DEFAULT: u16 = crate::gc::GC_ARRAY_KEY_ATTRS | crate::gc::GC_ARRAY_CUSTOM_PROTO;

/// The call on a receiver no family proves. The site left a built-in value to
/// the entry, so the probe is asked here: a function it finds is called. Any
/// other answer, and any other receiver (a Proxy among them, which the probe
/// never answers), takes the universal dispatcher, naming the site's callee in
/// its not-a-function TypeError.
#[cold]
#[inline(never)]
unsafe fn slow(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    args: &[f64],
    callee_text: *const std::ffi::c_char,
) -> f64 {
    use crate::codegen_abi::METHOD_SITE_LOOKED_UP;
    if site & METHOD_SITE_LOOKED_UP != 0
        && let Some(result) =
            super::method_call::call_replaced_method(recv, method_id, args, callee_text).or_else(
                || {
                    super::typed_array_chain::written::looked_up_builtin_call(
                        recv,
                        method_id,
                        args.as_ptr(),
                        args.len(),
                    )
                },
            )
    {
        return result;
    }
    let site = site & !METHOD_SITE_LOOKED_UP;
    let atom = (key & POINTER_MASK) as *const crate::StringHeader;
    if super::layout_probe::family_of(recv).is_some()
        && crate::value::is_heap_string_bits(key)
        && crate::string::is_property_atom(atom)
    {
        let method = super::layout_probe::perry_probe_get_value(
            super::shapes::ordinary_dir_addr(),
            recv.to_bits(),
            key,
            crate::string::property_atom_hash(atom),
        );
        if method.to_bits() & !POINTER_MASK == POINTER_TAG
            && crate::closure::is_closure_bits(method.to_bits())
        {
            return super::method_call::js_method_call_value(
                method,
                recv,
                args.as_ptr(),
                args.len(),
            );
        }
    }
    super::method_call::js_method_call_slow_text(
        site,
        recv,
        key,
        method_id,
        args.as_ptr(),
        args.len(),
        callee_text,
    )
}

#[inline(always)]
fn is_string(v: f64) -> bool {
    JSValue::from_bits(v.to_bits()).is_any_string()
}

#[inline(always)]
fn boolean(b: bool) -> f64 {
    f64::from_bits(JSValue::bool(b).bits())
}

#[inline(always)]
fn boxed_ptr(p: *mut u8) -> f64 {
    f64::from_bits(POINTER_TAG | p as u64)
}

#[inline(always)]
fn raw(v: f64) -> *mut u8 {
    (v.to_bits() & POINTER_MASK) as *mut u8
}

/// The live, unforwarded heap cell `v` points at, with its GC type: a
/// POINTER-tagged value above the handle band.
#[inline(always)]
unsafe fn heap_cell(v: f64) -> Option<*const crate::gc::GcHeader> {
    let header = crate::value::addr_class::pointer_value_header(v.to_bits())?;
    (header.gc_flags & crate::gc::GC_FLAG_FORWARDED == 0).then_some(header)
}

/// [`heap_cell`] without the forwarding test (a forwarded array alias is
/// resolved by [`array_recv`]).
#[inline(always)]
unsafe fn heap_cell_any(v: f64) -> Option<*const crate::gc::GcHeader> {
    crate::value::addr_class::pointer_value_header(v.to_bits()).map(|header| header as *const _)
}

/// A plain array that owns no property `key` (`Array.prototype` answers every
/// key an array does not hold) while `Array.prototype` and
/// `%Object.prototype%` are pristine:
/// the array's live head (a pre-growth alias the program still holds is
/// answered from the head it forwards to, whose header carries the facts).
#[inline(always)]
pub(super) unsafe fn array_recv(v: f64, key: u64) -> Option<f64> {
    let bits = v.to_bits();
    let mut header = crate::value::addr_class::pointer_value_header(bits)?;
    if crate::gc_type_is_not_array!(header.obj_type) {
        return None;
    }
    let mut live = (bits & POINTER_MASK) as usize;
    if header.gc_flags & crate::gc::GC_FLAG_FORWARDED != 0 {
        live = forwarded_head(live)?;
        // `clean_arr_ptr` resolved `live` to the array the alias forwards to.
        header = crate::value::addr_class::honest_header(live);
        if crate::gc_type_is_not_array!(header.obj_type)
            || header.gc_flags & crate::gc::GC_FLAG_FORWARDED != 0
        {
            return None;
        }
    }
    // An own named property (`a.indexOf = f`) lives in the named layout, not
    // in a header bit: that layout says whether the array owns `key`.
    let arr = live as *const crate::array::ArrayHeader;
    (header._reserved & ARRAY_NOT_DEFAULT == 0
        && ((*arr).named.is_null() || named_layout_lacks(arr, key))
        && pristine(BuiltinProto::Array))
    .then(|| f64::from_bits(POINTER_TAG | live as u64))
}

/// Does the named layout of `arr` prove that `arr` owns no property `key` and
/// that its elements are plain dense slots? One own-only presence probe of the
/// holder's record (`layout_probe::probe_has`), which names every own string
/// and symbol key; an answer it cannot prove is a no. The two element tests
/// refuse what the holder also carries: descriptors on an index or `length`,
/// and indices past the dense part. A GC leaf.
///
/// # Safety
/// `arr` is a live, unforwarded array head whose `named` is not null.
#[inline(never)]
unsafe fn named_layout_lacks(arr: *const crate::array::ArrayHeader, key: u64) -> bool {
    (*arr).length <= (*arr).capacity
        && !crate::array::array_has_element_descriptors_resolved(arr)
        && super::layout_probe::probe_has(POINTER_TAG | (*arr).named as u64, key, true) == 0
}

/// The live head a forwarded array alias names, or `None`.
#[cold]
#[inline(never)]
unsafe fn forwarded_head(addr: usize) -> Option<usize> {
    let live = crate::array::clean_arr_ptr(addr as *const crate::array::ArrayHeader) as usize;
    (live != 0 && live != addr && crate::value::addr_class::is_above_handle_band(live))
        .then_some(live)
}

/// A Map with no own property and no own `[[Prototype]]`
/// while `Map.prototype` and `%Object.prototype%` are pristine.
#[inline(always)]
unsafe fn map_ok(v: f64) -> bool {
    heap_cell(v).is_some_and(|h| {
        (*h).obj_type == crate::gc::GC_TYPE_MAP
            && !super::cell_meta::builtin_cell_has_own_key_or_proto(raw(v) as usize, (*h).obj_type)
    }) && pristine(BuiltinProto::Map)
}

/// [`map_ok`] for a Set.
#[inline(always)]
unsafe fn set_ok(v: f64) -> bool {
    heap_cell(v).is_some_and(|h| {
        (*h).obj_type == crate::gc::GC_TYPE_SET
            && !super::cell_meta::builtin_cell_has_own_key_or_proto(raw(v) as usize, (*h).obj_type)
    }) && pristine(BuiltinProto::Set)
}

/// A WeakMap (`brand` `CLASS_ID_WEAKMAP`) or WeakSet still on its birth
/// layout (`shapes::branded_birth_layout`: created by its own constructor,
/// no own key, no `[[Prototype]]` of its own, no exotic mark; a subclass
/// instance is born on another layout) while its family's prototype and
/// `%Object.prototype%` are pristine. The layout word is the whole proof.
#[inline(always)]
unsafe fn weak_ok(v: f64, brand: u32) -> bool {
    heap_cell(v).is_some_and(|h| {
        crate::gc_type_is_object!((*h).obj_type)
            && (*(raw(v) as *const super::ObjectHeader)).parent_class_id
                == super::shapes::branded_birth_layout(brand)
    }) && pristine(if brand == crate::weakref::CLASS_ID_WEAKSET {
        BuiltinProto::WeakSet
    } else {
        BuiltinProto::WeakMap
    })
}

const WEAKMAP: u32 = crate::weakref::CLASS_ID_WEAKMAP;
const WEAKSET: u32 = crate::weakref::CLASS_ID_WEAKSET;

mod byte_view;
use byte_view::{byte_view_ok, is_byte_view_receiver_type};
mod function_receiver;
mod push_several;
pub(super) use function_receiver::function_ok;
pub(crate) use function_receiver::{call_enters, is_intrinsic_body as enters_body};
pub(in crate::object) use function_receiver::{function_apply, function_call};

#[inline(never)]
unsafe fn array_push(recv: f64, values: &[f64]) -> f64 {
    let arr = raw(recv) as *mut crate::array::ArrayHeader;
    crate::array::push_guard(arr, values.len() as u32);
    let mut a = arr;
    for v in values {
        a = crate::array::js_array_push_f64_spec(a, *v);
    }
    crate::array::js_array_length(a) as f64
}

/// `recv.add(a0)` (families T, WeakSet).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_add1(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if set_ok(recv) {
        return boxed_ptr(crate::set::js_set_add(raw(recv).cast(), a0).cast());
    }
    if weak_ok(recv, WEAKSET) {
        return crate::weakref::operations::set(
            recv,
            a0,
            UNDEFINED,
            crate::weakref::operations::Receiver::Folded(WEAKSET),
        );
    }
    let args: [f64; 1] = [a0];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.at()` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_at0(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_at0(recv);
    }
    let args: [f64; 0] = [];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.at(a0)` (families AS).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_at1(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_at1(recv, a0);
    }
    if let Some(recv) = array_recv(recv, key) {
        return super::builtin_proto_entries::js_array_b_at1(recv, a0);
    }
    let args: [f64; 1] = [a0];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.charAt()` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_charAt0(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_charAt0(recv);
    }
    let args: [f64; 0] = [];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.charAt(a0)` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_charAt1(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_charAt1(recv, a0);
    }
    let args: [f64; 1] = [a0];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.charCodeAt()` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_charCodeAt0(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_charCodeAt0(recv);
    }
    let args: [f64; 0] = [];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.charCodeAt(a0)` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_charCodeAt1(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_charCodeAt1(recv, a0);
    }
    let args: [f64; 1] = [a0];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.codePointAt()` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_codePointAt0(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_codePointAt0(recv);
    }
    let args: [f64; 0] = [];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.codePointAt(a0)` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_codePointAt1(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_codePointAt1(recv, a0);
    }
    let args: [f64; 1] = [a0];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.concat()` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_concat0(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_concat0(recv);
    }
    let args: [f64; 0] = [];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.concat(a0)` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_concat1(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_concat1(recv, a0);
    }
    let args: [f64; 1] = [a0];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.concat(a0, a1)` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_concat2(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    a1: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_concat2(recv, a0, a1);
    }
    let args: [f64; 2] = [a0, a1];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.delete(a0)` (families MT, WeakMap, WeakSet).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_delete1(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if map_ok(recv) {
        return boolean(crate::map::js_map_delete(raw(recv).cast(), a0) != 0);
    }
    if set_ok(recv) {
        return boolean(crate::set::js_set_delete(raw(recv).cast(), a0) != 0);
    }
    if weak_ok(recv, WEAKMAP) {
        return crate::weakref::operations::delete(
            recv,
            a0,
            crate::weakref::operations::Receiver::Folded(WEAKMAP),
        );
    }
    if weak_ok(recv, WEAKSET) {
        return crate::weakref::operations::delete(
            recv,
            a0,
            crate::weakref::operations::Receiver::Folded(WEAKSET),
        );
    }
    let args: [f64; 1] = [a0];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.endsWith()` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_endsWith0(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_endsWith0(recv);
    }
    let args: [f64; 0] = [];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.endsWith(a0)` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_endsWith1(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_endsWith1(recv, a0);
    }
    let args: [f64; 1] = [a0];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.endsWith(a0, a1)` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_endsWith2(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    a1: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_endsWith2(recv, a0, a1);
    }
    let args: [f64; 2] = [a0, a1];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.entries()` (families A).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_entries0(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if let Some(recv) = array_recv(recv, key) {
        return super::builtin_proto_entries::js_array_b_entries0(recv);
    }
    let args: [f64; 0] = [];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.every(a0)` (families A).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_every1(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if let Some(recv) = array_recv(recv, key) {
        return super::builtin_proto_entries::js_array_b_every1(recv, a0);
    }
    let args: [f64; 1] = [a0];
    slow(site, recv, key, method_id, &args, callee_text)
}

crate::cteval!(dispatch);
/// `recv.filter(a0)` (families A).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_filter1(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if let Some(recv) = array_recv(recv, key) {
        return super::builtin_proto_entries::js_array_b_filter1(recv, a0);
    }
    let args: [f64; 1] = [a0];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.find(a0)` (families A).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_find1(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if let Some(recv) = array_recv(recv, key) {
        return super::builtin_proto_entries::js_array_b_find1(recv, a0);
    }
    let args: [f64; 1] = [a0];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.findIndex(a0)` (families A).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_findIndex1(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if let Some(recv) = array_recv(recv, key) {
        return super::builtin_proto_entries::js_array_b_findIndex1(recv, a0);
    }
    let args: [f64; 1] = [a0];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.findLast(a0)` (families A).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_findLast1(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if let Some(recv) = array_recv(recv, key) {
        return super::builtin_proto_entries::js_array_b_findLast1(recv, a0);
    }
    let args: [f64; 1] = [a0];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.findLastIndex(a0)` (families A).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_findLastIndex1(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if let Some(recv) = array_recv(recv, key) {
        return super::builtin_proto_entries::js_array_b_findLastIndex1(recv, a0);
    }
    let args: [f64; 1] = [a0];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.flat()` (families A).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_flat0(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if let Some(recv) = array_recv(recv, key) {
        return super::builtin_proto_entries::js_array_b_flat0(recv);
    }
    let args: [f64; 0] = [];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.flatMap(a0)` (families A).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_flatMap1(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if let Some(recv) = array_recv(recv, key) {
        return super::builtin_proto_entries::js_array_b_flatMap1(recv, a0);
    }
    let args: [f64; 1] = [a0];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.forEach(a0)` (families A).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_forEach1(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if let Some(recv) = array_recv(recv, key) {
        return super::builtin_proto_entries::js_array_b_forEach1(recv, a0);
    }
    let args: [f64; 1] = [a0];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.get(a0)` (families M, WeakMap).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_get1(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if map_ok(recv) {
        return crate::map::js_map_get_proven(raw(recv).cast(), a0);
    }
    if weak_ok(recv, WEAKMAP) {
        // `weak_ok` read the receiver's birth-layout word: its brand.
        return crate::weakref::operations::get_birth_layout(recv, a0);
    }
    let args: [f64; 1] = [a0];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.has(a0)` (families MT, WeakMap, WeakSet).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_has1(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if map_ok(recv) {
        return boolean(crate::map::js_map_has_proven(raw(recv).cast(), a0));
    }
    if set_ok(recv) {
        return boolean(crate::set::js_set_has(raw(recv).cast(), a0) != 0);
    }
    if weak_ok(recv, WEAKMAP) {
        return crate::weakref::operations::has(
            recv,
            a0,
            crate::weakref::operations::Receiver::Folded(WEAKMAP),
        );
    }
    if weak_ok(recv, WEAKSET) {
        return crate::weakref::operations::has(
            recv,
            a0,
            crate::weakref::operations::Receiver::Folded(WEAKSET),
        );
    }
    let args: [f64; 1] = [a0];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.includes()` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_includes0(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_includes0(recv);
    }
    let args: [f64; 0] = [];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.includes(a0)` (families AS).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_includes1(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_includes1(recv, a0);
    }
    if let Some(recv) = array_recv(recv, key) {
        return super::builtin_proto_entries::js_array_b_includes1(recv, a0);
    }
    let args: [f64; 1] = [a0];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.includes(a0, a1)` (families AS).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_includes2(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    a1: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_includes2(recv, a0, a1);
    }
    if let Some(recv) = array_recv(recv, key) {
        return super::builtin_proto_entries::js_array_b_includes2(recv, a0, a1);
    }
    let args: [f64; 2] = [a0, a1];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.indexOf()` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_indexOf0(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_indexOf0(recv);
    }
    let args: [f64; 0] = [];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.indexOf(a0)` (families AS).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_indexOf1(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_indexOf1(recv, a0);
    }
    if let Some(recv) = array_recv(recv, key) {
        return super::builtin_proto_entries::js_array_b_indexOf1(recv, a0);
    }
    let args: [f64; 1] = [a0];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.indexOf(a0, a1)` (families AS).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_indexOf2(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    a1: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_indexOf2(recv, a0, a1);
    }
    if let Some(recv) = array_recv(recv, key) {
        return super::builtin_proto_entries::js_array_b_indexOf2(recv, a0, a1);
    }
    let args: [f64; 2] = [a0, a1];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.join()` (families A).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_join0(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if let Some(recv) = array_recv(recv, key) {
        return super::builtin_proto_entries::js_array_b_join0(recv);
    }
    let args: [f64; 0] = [];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.join(a0)` (families A).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_join1(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if let Some(recv) = array_recv(recv, key) {
        return super::builtin_proto_entries::js_array_b_join1(recv, a0);
    }
    let args: [f64; 1] = [a0];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.keys()` (families A).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_keys0(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if let Some(recv) = array_recv(recv, key) {
        return super::builtin_proto_entries::js_array_b_keys0(recv);
    }
    let args: [f64; 0] = [];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.lastIndexOf()` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_lastIndexOf0(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_lastIndexOf0(recv);
    }
    let args: [f64; 0] = [];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.lastIndexOf(a0)` (families AS).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_lastIndexOf1(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_lastIndexOf1(recv, a0);
    }
    if let Some(recv) = array_recv(recv, key) {
        return super::builtin_proto_entries::js_array_b_lastIndexOf1(recv, a0);
    }
    let args: [f64; 1] = [a0];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.lastIndexOf(a0, a1)` (families AS).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_lastIndexOf2(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    a1: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_lastIndexOf2(recv, a0, a1);
    }
    if let Some(recv) = array_recv(recv, key) {
        return super::builtin_proto_entries::js_array_b_lastIndexOf2(recv, a0, a1);
    }
    let args: [f64; 2] = [a0, a1];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.localeCompare()` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_localeCompare0(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_localeCompare0(recv);
    }
    let args: [f64; 0] = [];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.localeCompare(a0)` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_localeCompare1(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_localeCompare1(recv, a0);
    }
    let args: [f64; 1] = [a0];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.map(a0)` (families A).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_map1(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if let Some(recv) = array_recv(recv, key) {
        return super::builtin_proto_entries::js_array_b_map1(recv, a0);
    }
    let args: [f64; 1] = [a0];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.match()` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_match0(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_match0(recv);
    }
    let args: [f64; 0] = [];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.match(a0)` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_match1(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_match1(recv, a0);
    }
    let args: [f64; 1] = [a0];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.matchAll()` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_matchAll0(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_matchAll0(recv);
    }
    let args: [f64; 0] = [];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.matchAll(a0)` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_matchAll1(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_matchAll1(recv, a0);
    }
    let args: [f64; 1] = [a0];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.normalize()` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_normalize0(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_normalize0(recv);
    }
    let args: [f64; 0] = [];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.normalize(a0)` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_normalize1(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_normalize1(recv, a0);
    }
    let args: [f64; 1] = [a0];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.padEnd(a0)` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_padEnd1(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_padEnd1(recv, a0);
    }
    let args: [f64; 1] = [a0];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.padEnd(a0, a1)` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_padEnd2(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    a1: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_padEnd2(recv, a0, a1);
    }
    let args: [f64; 2] = [a0, a1];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.padStart(a0)` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_padStart1(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_padStart1(recv, a0);
    }
    let args: [f64; 1] = [a0];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.padStart(a0, a1)` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_padStart2(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    a1: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_padStart2(recv, a0, a1);
    }
    let args: [f64; 2] = [a0, a1];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.pop()` (families A).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_pop0(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if let Some(recv) = array_recv(recv, key) {
        return crate::array::js_array_pop_f64(raw(recv).cast());
    }
    let args: [f64; 0] = [];
    slow(site, recv, key, method_id, &args, callee_text)
}

crate::cteval!(dispatch);
/// `recv.push(a0)` (families A).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_push1(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if let Some(recv) = array_recv(recv, key) {
        return array_push(recv, &[a0]);
    }
    let args: [f64; 1] = [a0];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.reduce(a0)` (families A).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_reduce1(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if let Some(recv) = array_recv(recv, key) {
        return super::builtin_proto_entries::js_array_b_reduce1(recv, a0);
    }
    let args: [f64; 1] = [a0];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.reduce(a0, a1)` (families A).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_reduce2(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    a1: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if let Some(recv) = array_recv(recv, key) {
        return super::builtin_proto_entries::js_array_b_reduce2(recv, a0, a1);
    }
    let args: [f64; 2] = [a0, a1];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.reduceRight(a0)` (families A).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_reduceRight1(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if let Some(recv) = array_recv(recv, key) {
        return super::builtin_proto_entries::js_array_b_reduceRight1(recv, a0);
    }
    let args: [f64; 1] = [a0];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.reduceRight(a0, a1)` (families A).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_reduceRight2(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    a1: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if let Some(recv) = array_recv(recv, key) {
        return super::builtin_proto_entries::js_array_b_reduceRight2(recv, a0, a1);
    }
    let args: [f64; 2] = [a0, a1];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.repeat(a0)` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_repeat1(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_repeat1(recv, a0);
    }
    let args: [f64; 1] = [a0];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.replace()` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_replace0(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_replace0(recv);
    }
    let args: [f64; 0] = [];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.replace(a0)` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_replace1(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_replace1(recv, a0);
    }
    let args: [f64; 1] = [a0];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.replace(a0, a1)` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_replace2(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    a1: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_replace2(recv, a0, a1);
    }
    let args: [f64; 2] = [a0, a1];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.replaceAll()` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_replaceAll0(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_replaceAll0(recv);
    }
    let args: [f64; 0] = [];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.replaceAll(a0)` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_replaceAll1(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_replaceAll1(recv, a0);
    }
    let args: [f64; 1] = [a0];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.replaceAll(a0, a1)` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_replaceAll2(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    a1: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_replaceAll2(recv, a0, a1);
    }
    let args: [f64; 2] = [a0, a1];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.search()` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_search0(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_search0(recv);
    }
    let args: [f64; 0] = [];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.search(a0)` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_search1(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_search1(recv, a0);
    }
    let args: [f64; 1] = [a0];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.set(a0, a1)` (families M, WeakMap).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_set2(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    a1: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if map_ok(recv) {
        return boxed_ptr(crate::map::js_map_set_proven(raw(recv).cast(), a0, a1).cast());
    }
    if weak_ok(recv, WEAKMAP) {
        return crate::weakref::operations::set(
            recv,
            a0,
            a1,
            crate::weakref::operations::Receiver::Folded(WEAKMAP),
        );
    }
    let args: [f64; 2] = [a0, a1];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.shift()` (families A).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_shift0(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if let Some(recv) = array_recv(recv, key) {
        return super::builtin_proto_entries::js_array_b_shift0(recv);
    }
    let args: [f64; 0] = [];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.slice()` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_slice0(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_slice0(recv);
    }
    let args: [f64; 0] = [];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.slice(a0)` (families AS, Buffer).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_slice1(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_slice1(recv, a0);
    }
    if let Some(recv) = array_recv(recv, key) {
        return super::builtin_proto_entries::js_array_b_slice1(recv, a0);
    }
    let view = crate::buffer::js_buffer_view_direct(recv, a0, UNDEFINED);
    if view.to_bits() != crate::value::TAG_HOLE {
        return view;
    }
    let args: [f64; 1] = [a0];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.slice(a0, a1)` (families AS, Buffer).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_slice2(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    a1: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_slice2(recv, a0, a1);
    }
    if let Some(recv) = array_recv(recv, key) {
        return super::builtin_proto_entries::js_array_b_slice2(recv, a0, a1);
    }
    let view = crate::buffer::js_buffer_view_direct(recv, a0, a1);
    if view.to_bits() != crate::value::TAG_HOLE {
        return view;
    }
    let args: [f64; 2] = [a0, a1];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.some(a0)` (families A).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_some1(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if let Some(recv) = array_recv(recv, key) {
        return super::builtin_proto_entries::js_array_b_some1(recv, a0);
    }
    let args: [f64; 1] = [a0];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.sort(a0)` (families A).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_sort1(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if let Some(recv) = array_recv(recv, key) {
        return super::builtin_proto_entries::js_array_b_sort1(recv, a0);
    }
    let args: [f64; 1] = [a0];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.split()` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_split0(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_split0(recv);
    }
    let args: [f64; 0] = [];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.split(a0)` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_split1(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_split1(recv, a0);
    }
    let args: [f64; 1] = [a0];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.split(a0, a1)` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_split2(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    a1: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_split2(recv, a0, a1);
    }
    let args: [f64; 2] = [a0, a1];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.startsWith()` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_startsWith0(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_startsWith0(recv);
    }
    let args: [f64; 0] = [];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.startsWith(a0)` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_startsWith1(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_startsWith1(recv, a0);
    }
    let args: [f64; 1] = [a0];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.startsWith(a0, a1)` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_startsWith2(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    a1: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_startsWith2(recv, a0, a1);
    }
    let args: [f64; 2] = [a0, a1];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.substr(a0)` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_substr1(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_substr1(recv, a0);
    }
    let args: [f64; 1] = [a0];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.substr(a0, a1)` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_substr2(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    a1: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_substr2(recv, a0, a1);
    }
    let args: [f64; 2] = [a0, a1];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.substring()` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_substring0(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_substring0(recv);
    }
    let args: [f64; 0] = [];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.substring(a0)` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_substring1(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_substring1(recv, a0);
    }
    let args: [f64; 1] = [a0];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.substring(a0, a1)` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_substring2(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    a1: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_substring2(recv, a0, a1);
    }
    let args: [f64; 2] = [a0, a1];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.toLowerCase()` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_toLowerCase0(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_toLowerCase0(recv);
    }
    let args: [f64; 0] = [];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.toReversed()` (families A).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_toReversed0(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if let Some(recv) = array_recv(recv, key) {
        return super::builtin_proto_entries::js_array_b_toReversed0(recv);
    }
    let args: [f64; 0] = [];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.toSorted()` (families A).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_toSorted0(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if let Some(recv) = array_recv(recv, key) {
        return super::builtin_proto_entries::js_array_b_toSorted0(recv);
    }
    let args: [f64; 0] = [];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.toSorted(a0)` (families A).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_toSorted1(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if let Some(recv) = array_recv(recv, key) {
        return super::builtin_proto_entries::js_array_b_toSorted1(recv, a0);
    }
    let args: [f64; 1] = [a0];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.toUpperCase()` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_toUpperCase0(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_toUpperCase0(recv);
    }
    let args: [f64; 0] = [];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.trim()` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_trim0(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_trim0(recv);
    }
    let args: [f64; 0] = [];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.trimEnd()` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_trimEnd0(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_trimEnd0(recv);
    }
    let args: [f64; 0] = [];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.trimStart()` (families S).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_trimStart0(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_string(recv) {
        return super::builtin_proto_entries::js_string_m_trimStart0(recv);
    }
    let args: [f64; 0] = [];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.values()` (families A).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_values0(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if let Some(recv) = array_recv(recv, key) {
        return super::builtin_proto_entries::js_array_b_values0(recv);
    }
    let args: [f64; 0] = [];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// `recv.with(a0, a1)` (families A).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_with2(
    site: u64,
    recv: f64,
    key: u64,
    method_id: i64,
    a0: f64,
    a1: f64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if let Some(recv) = array_recv(recv, key) {
        return super::builtin_proto_entries::js_array_b_with2(recv, a0, a1);
    }
    let args: [f64; 2] = [a0, a1];
    slow(site, recv, key, method_id, &args, callee_text)
}

/// The families a [`js_bm_lookup`] site names (perry-codegen
/// `builtin_proto::BUILTIN_METHODS`).
const FAMILY_STRING: u64 = 1;
const FAMILY_ARRAY: u64 = 2;
const FAMILY_MAP: u64 = 4;
const FAMILY_SET: u64 = 8;
const FAMILY_BYTES: u64 = 32;
/// A Node Buffer alone: the names `Buffer.prototype` defines itself.
const FAMILY_BUFFER: u64 = 64;

crate::cteval!(dispatch);
/// The lookup half of a split method call (#11910) whose key names a builtin
/// method of the families in `families`: a receiver of one of them that the
/// family's pristine prototype answers reads nothing observable, so the
/// answer is "by name after the arguments" (`METHOD_CALL_BY_NAME_DIRECT`),
/// and the call half calls the `js_bm_` entry; anything else is
/// [`super::method_call::js_method_lookup`].
///
/// # Safety
/// As `js_method_lookup`; `key_bits` is the site's key atom.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_bm_lookup(
    dir: *const u8,
    recv: f64,
    key_bits: u64,
    hash: u64,
    method_id: i64,
    families: u64,
) -> f64 {
    let direct = f64::from_bits(super::method_call::METHOD_CALL_BY_NAME_DIRECT);
    if is_string(recv) {
        if families & FAMILY_STRING != 0 && pristine(BuiltinProto::String) {
            return direct;
        }
    } else if let Some(h) = heap_cell_any(recv) {
        // One header read picks the family; an ordinary object takes the
        // probe's lookup at once.
        let admitted = match (*h).obj_type {
            crate::gc_array_type_pat!() => {
                families & FAMILY_ARRAY != 0 && array_recv(recv, key_bits).is_some()
            }
            crate::gc::GC_TYPE_MAP => families & FAMILY_MAP != 0 && map_ok(recv),
            crate::gc::GC_TYPE_SET => families & FAMILY_SET != 0 && set_ok(recv),
            // The Map and Set families' entries name only methods a WeakMap
            // and a WeakSet also have (`get`/`set`/`has`/`delete`,
            // `add`/`has`/`delete`).
            crate::gc_object_type_pat!() => {
                (families & FAMILY_MAP != 0 && weak_ok(recv, WEAKMAP))
                    || (families & FAMILY_SET != 0 && weak_ok(recv, WEAKSET))
            }
            t if is_byte_view_receiver_type(t) => {
                (families & FAMILY_BYTES != 0 && byte_view_ok(recv))
                    || (families & FAMILY_BUFFER != 0
                        && crate::buffer::js_buffer_numeric_plain(recv) != 0)
            }
            _ => false,
        };
        if admitted {
            return direct;
        }
    }
    let looked_up = super::method_call::js_method_lookup(dir, recv, key_bits, hash, method_id);
    // The call half's `js_bm_` entry looks the method up after the arguments.
    super::method_call::builtin_before_arguments(looked_up, recv, method_id)
}

#[cfg(test)]
mod named_array_tests;
#[cfg(test)]
mod native_constructor_tests;
