//! Callback-free metadata reads and the ordinary Get fallback for typed views.
//!
//! The type byte proves the receiver layout; annotations do not. No address or
//! backing pointer is cached. Detach/resize update the live length field, and
//! offset reads use the existing view metadata. Native arena views keep their
//! validating generic path.

use crate::value::JSValue;
use std::sync::atomic::{AtomicU8, Ordering};

/// Sticky withdrawal of the default typed-view metadata accessor proof.
/// This carries no heap pointers and needs no GC registration. Mutations are
/// rare; conservatively withdraw for all views when any relevant owner changes.
#[unsafe(no_mangle)]
pub static PERRY_TYPED_NAMED_PROPS_INVALIDATED: AtomicU8 = AtomicU8::new(0);

#[inline]
pub(crate) fn is_metadata_name(name: &[u8]) -> bool {
    matches!(name, b"length" | b"byteLength" | b"byteOffset")
}

/// The `%TypedArray%.prototype` accessors whose default answer compiled code
/// and [`try_get_named`] read from a view's structure: a mutation of one of
/// them on a typed-array prototype withdraws the proof.
#[inline]
fn withdraws_proof(name: &[u8]) -> bool {
    is_metadata_name(name) || name == b"buffer"
}

fn is_buffer_prototype(owner: usize) -> bool {
    crate::object::native_module::cached_buffer_intrinsic_prototype_value().is_some_and(|value| {
        let value = JSValue::from_bits(value.to_bits());
        value.is_pointer() && value.as_pointer::<u8>() as usize == owner
    })
}

/// Called before publication by ordinary setters, descriptors and deletion.
/// Bootstrap installs intrinsic accessors before publishing the intrinsic
/// pointer; those installs cannot invalidate a previously observed proof.
pub(crate) fn note_named_mutation(owner: usize, name: &[u8]) {
    if !withdraws_proof(name) {
        return;
    }
    unsafe {
        let Some(header) = crate::value::addr_class::try_read_gc_header(owner) else {
            return;
        };
        let prototype = crate::object_has_meta_word!(header.obj_type)
            && (crate::object::is_typed_array_prototype(owner) || is_buffer_prototype(owner));
        if prototype {
            PERRY_TYPED_NAMED_PROPS_INVALIDATED.store(1, Ordering::Release);
        }
    }
}

pub(crate) fn note_prototype_mutation(owner: usize, user_override: bool) {
    // Reflect.construct also links a fresh view through the runtime-wiring
    // path. That custom prototype must withdraw the default accessor proof.
    // Bootstrap links between builtin prototypes do not change a view's
    // default chain; only a user retarget of those prototypes withdraws it.
    if user_override {
        note_named_mutation(owner, b"length");
    }
}

/// A positive, noncollecting read. None means full Get, never "absent".
#[inline]
pub(crate) unsafe fn try_get(receiver: JSValue, name: &[u8]) -> Option<f64> {
    if !is_metadata_name(name)
        || !receiver.is_pointer()
        || PERRY_TYPED_NAMED_PROPS_INVALIDATED.load(Ordering::Acquire) != 0
    {
        return None;
    }
    let addr = receiver.as_pointer::<u8>() as usize;
    let header = crate::value::addr_class::try_read_gc_header(addr)?;
    if header.gc_flags & crate::gc::GC_FLAG_FORWARDED != 0 {
        return None;
    }
    let obj_type = crate::buffer::header::byte_cell_type(addr)?;
    // Shadow guard: own properties and a custom prototype live only in the
    // bag, so a cell without one (an owner with link 0, a view linked straight
    // to its owner) has neither; that is one load of the link.
    let bag = crate::buffer::store::bag(addr);
    if !bag.is_null()
        && (crate::buffer::store::bag_holds(bag, name)
            || crate::buffer::store::bag_holds(bag, crate::buffer::store::PROTOTYPE_KEY.as_bytes()))
    {
        return None;
    }
    match obj_type & !crate::codegen_abi::BYTES_TYPE_VIEW {
        crate::gc::GC_TYPE_BUFFER | crate::gc::GC_TYPE_BUFFER_UINT8ARRAY => {
            let buf = addr as *const crate::buffer::BufferHeader;
            Some(if name == b"byteOffset" {
                crate::buffer::buffer_byte_offset(addr) as f64
            } else {
                crate::buffer::store::length(buf as usize) as f64
            })
        }
        t if crate::gc::is_typed_array_type(t) => {
            let ta = addr as *const crate::typedarray_hook_slots::TypedArrayHeader;
            Some(match name {
                b"byteOffset" => crate::typedarray_view::js_typed_array_byte_offset(ta) as f64,
                b"byteLength" => {
                    crate::typedarray_hook_slots::element_length(ta) as f64
                        * crate::typedarray_hook_slots::elem_size_for_kind(
                            crate::typedarray_hook_slots::element_kind(ta),
                        ) as f64
                }
                _ => crate::typedarray_hook_slots::element_length(ta) as f64,
            })
        }
        _ => None,
    }
}

/// Check mode: is `length` of the byte cell `cell` the intrinsic accessor's
/// answer? The cell owns no `length` and no prototype of its own, and no
/// built-in typed-array prototype was written; what else its bag holds does
/// not matter ([`try_get`]). Allocates nothing.
///
/// # Safety
/// `cell` is a live byte cell.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_typed_length_witness(cell: i64) -> i32 {
    i32::from(try_get(JSValue::pointer(cell as *mut u8), b"length").is_some())
}

/// [`try_get`] for every name a typed array answers from its structure while
/// it owns no property and inherits from its kind's intrinsic prototype:
/// the metadata accessors, `buffer` (the ArrayBuffer alias, created on first
/// read as the getter creates it) and `BYTES_PER_ELEMENT` (the kind
/// prototype's own data property, neither writable nor configurable). `None`
/// means the complete Get.
///
/// # Safety
/// `receiver` is any value.
pub(crate) unsafe fn try_get_named(receiver: JSValue, name: &[u8]) -> Option<f64> {
    if is_metadata_name(name) {
        return try_get(receiver, name);
    }
    let bpe = name == b"BYTES_PER_ELEMENT";
    if !bpe && name != b"buffer" || !receiver.is_pointer() {
        return None;
    }
    let addr = receiver.as_pointer::<u8>() as usize;
    let header = crate::value::addr_class::try_read_gc_header(addr)?;
    if header.gc_flags & crate::gc::GC_FLAG_FORWARDED != 0 {
        return None;
    }
    let obj_type = crate::buffer::header::byte_cell_type(addr)?;
    if !crate::gc::is_typed_array_type(obj_type) {
        return None;
    }
    let bag = crate::buffer::store::bag(addr);
    if !bag.is_null()
        && (crate::buffer::store::bag_holds(bag, name)
            || crate::buffer::store::bag_holds(bag, crate::buffer::store::PROTOTYPE_KEY.as_bytes()))
    {
        return None;
    }
    let ta = addr as *const crate::typedarray_hook_slots::TypedArrayHeader;
    if bpe {
        let kind = crate::typedarray_hook_slots::element_kind(ta);
        return Some(crate::typedarray_hook_slots::elem_size_for_kind(kind) as f64);
    }
    if PERRY_TYPED_NAMED_PROPS_INVALIDATED.load(Ordering::Acquire) != 0 {
        return None;
    }
    let buf = crate::typedarray_view::js_typed_array_backing_buffer(ta);
    (!buf.is_null()).then(|| crate::value::js_nanbox_pointer(buf as i64))
}

/// `[[Get]](ta, key)` for the typed array `handle` that compiled code proved
/// owns no property and inherits from its kind's intrinsic prototype
/// `K.prototype` (its type byte names a typed-array brand, its link is null
/// or its owner: `typed_named` in perry-codegen), for a key that is no
/// CanonicalNumericIndexString: OrdinaryGet continues at `K.prototype`, so
/// this is the receiver-layout probe of `K.prototype` itself. A data property
/// (and an absent key, `undefined`) answers; an accessor, which would need
/// `ta` as its receiver, and an unbound realm decline with the hole.
///
/// GC leaf: it allocates nothing and runs no code.
///
/// # Safety
/// `dir` is the site's shape directory; `handle` as above; `key_bits` a
/// property atom and `hash` its hash.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_typed_array_proto_get(
    dir: *const u8,
    handle: i64,
    key_bits: u64,
    hash: u64,
) -> f64 {
    let hole = f64::from_bits(crate::value::TAG_HOLE);
    let header = crate::value::addr_class::honest_header(handle as usize);
    if !crate::gc::is_typed_array_type(header.obj_type) {
        return hole;
    }
    let kind = crate::typedarray_hook_slots::element_kind(
        handle as usize as *const crate::typedarray_hook_slots::TypedArrayHeader,
    );
    let Some(proto) = crate::object::typed_array_chain::kind_prototype(kind) else {
        return hole;
    };
    crate::object::layout_probe::perry_probe_get(
        dir,
        proto as i64 - perry_abi::RECEIVER_HANDLE_FLOOR as i64,
        key_bits,
        hash,
    )
}

/// Known metadata names after the proof was withdrawn. Resolve own properties
/// and the actual prototype chain, with the original view as getter receiver.
/// Both inputs stay rooted across bootstrap and arbitrary user getters.
///
/// `receiver` is the by-name ABI word: a `POINTER_TAG` value or a raw word of
/// unknown kind, a heap address or a native registry id. A raw word is boxed
/// by the unknown-word constructor, which boxes the id band as `HANDLE_TAG`
/// (never the heap-only `JSValue::pointer`), and only for a metadata name.
#[inline]
pub(crate) unsafe fn get(receiver: u64, key: *const crate::StringHeader) -> Option<f64> {
    let bytes =
        std::slice::from_raw_parts(crate::string::string_data(key), (*key).byte_len as usize);
    if !withdraws_proof(bytes) {
        return None;
    }
    let value = match receiver >> 48 {
        0 => JSValue::from_bits(crate::value::js_nanbox_pointer(receiver as i64).to_bits()),
        0x7FFD => JSValue::from_bits(receiver),
        _ => return None,
    };
    if let Some(result) = try_get(value, bytes) {
        return Some(result);
    }
    if !value.is_pointer() {
        return None;
    }
    let addr = value.as_pointer::<u8>() as usize;
    let header = crate::value::addr_class::try_read_gc_header(addr)?;
    // Let the ordinary by-name walk clean forwarded receivers before Get.
    if header.gc_flags & crate::gc::GC_FLAG_FORWARDED != 0 {
        return None;
    }
    let prototype_name = match header.obj_type & !crate::codegen_abi::BYTES_TYPE_VIEW {
        crate::gc::GC_TYPE_BUFFER => "Buffer",
        crate::gc::GC_TYPE_BUFFER_UINT8ARRAY => "Uint8Array",
        t if crate::gc::is_typed_array_type(t) => {
            crate::typedarray_hook_slots::name_for_kind(crate::typedarray_hook_slots::element_kind(
                addr as *const crate::typedarray_hook_slots::TypedArrayHeader,
            ))
        }
        _ => return None,
    };
    // Known ASCII name: no UTF-8 validation or CanonicalNumericIndexString work.
    let name = match bytes {
        b"length" => "length",
        b"byteLength" => "byteLength",
        b"buffer" => "buffer",
        _ => "byteOffset",
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(f64::from_bits(value.bits()));
    let key = scope.root_raw_const_ptr(key);
    let own = if matches!(
        header.obj_type,
        crate::gc::GC_TYPE_BUFFER | crate::gc::GC_TYPE_BUFFER_UINT8ARRAY
    ) {
        crate::buffer::buffer_read_own_prop(addr, name)
    } else {
        crate::typedarray_props::typed_array_get_property_value_by_name(addr, name)
    };
    if own.is_some() {
        return own;
    }
    let proto = match crate::object::prototype_chain::object_static_prototype(addr) {
        Some(bits) => f64::from_bits(bits),
        None if prototype_name == "Buffer" => {
            crate::object::native_module::buffer_intrinsic_prototype_value()
        }
        #[cfg(feature = "native-host-objects")]
        None if crate::gc::host_active() => {
            crate::object::global_this::host_binary_intrinsics::prototype_of(
                receiver.get_nanbox_f64(),
            )
            .unwrap_or_else(|| {
                crate::object::throw_object_type_error(b"TypedArray native prototype missing")
            })
        }
        None => crate::object::builtin_prototype_value(prototype_name),
    };
    let addr = JSValue::from_bits(receiver.get_nanbox_f64().to_bits()).as_pointer::<u8>() as usize;
    Some(
        key.with_const_ptr(|key_ptr| {
            crate::object::prototype_chain::resolve_inherited_field_from_prototype(
                addr,
                proto.to_bits(),
                key_ptr,
            )
        })
        .map(|v| f64::from_bits(v.bits()))
        .unwrap_or_else(|| f64::from_bits(crate::value::TAG_UNDEFINED)),
    )
}

#[cfg(test)]
#[path = "typedarray_named_tests.rs"]
mod tests;
