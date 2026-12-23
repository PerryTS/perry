//! Buffer own-property / method-value reads for the object-deref tail.
//!
//! Split out of `get_field_by_name_tail.rs` to keep that file under the
//! 2000-line budget (it is a single very large function).

use super::*;

/// Node's Buffer IS an object (a Uint8Array), so user code can store properties
/// on one — and an own key SHADOWS the prototype method of the same name. Perry
/// keeps buffers outside the object model, so both halves were missing:
/// `buf.foo = v` was dropped and `typeof buf.writeInt8` read `undefined`
/// (methods dispatched on CALL only).
///
/// mysql2 sizes every outgoing packet with exactly that idiom (`MockBuffer`):
/// it walks `Packet.prototype`, replaces the matching write methods on a
/// ZERO-LENGTH Buffer with a no-op, serializes once to MEASURE, then allocates
/// for real. With the `typeof mock[k] === "function"` probe false, nothing was
/// replaced, the measuring pass wrote into the empty Buffer, and the MySQL
/// handshake died with RangeError [ERR_OUT_OF_RANGE].
///
/// Returns `None` when the key names neither an own property nor a Buffer
/// method, so the caller falls through to the rest of the property walk.
pub(super) fn buffer_own_prop_or_method(
    obj: *const ObjectHeader,
    key_bytes: &[u8],
) -> Option<JSValue> {
    let name = std::str::from_utf8(key_bytes).ok()?;
    // IntegerIndexedExotic [[Get]] is answered by the holder's bytes before
    // ordinary expandos, including canonical-invalid indices.
    if let Some(value) =
        unsafe { crate::typedarray_props::byte_buffer_index_get_by_name(obj as usize, name) }
    {
        return Some(JSValue::from_bits(value.to_bits()));
    }
    if let Some(accessor) = super::get_accessor_descriptor(obj as usize, name) {
        if accessor.get == 0 {
            return Some(JSValue::undefined());
        }
        let receiver = crate::value::js_nanbox_pointer(obj as i64);
        return Some(unsafe { super::invoke_accessor_getter(accessor.get, receiver) });
    }
    if let Some(v) = crate::buffer::buffer_get_own_prop(obj as usize, name) {
        return Some(JSValue::from_bits(v.to_bits()));
    }
    // BUFEQ: once the program wrote `Buffer.prototype`, its own member is
    // what the chain holds; the canonical `Buffer.prototype` closure below
    // is the unwritten answer.
    if let Some(member) = crate::object::buffer_dispatch::buffer_written_member(obj as usize, name)
    {
        return Some(member);
    }
    // #10527: return the canonical `Buffer.prototype` closure so method reads
    // have stable identity (`b.readUInt8 === b.readUInt8 === Buffer.prototype.readUInt8`)
    // and do not allocate a bound closure on every read.
    if let Some(method) =
        crate::object::buffer_dispatch::buffer_prototype_method(obj as usize, name)
    {
        return Some(method);
    }
    // Every other method is inherited, and the read is the function the chain
    // holds (the caller walks it). A closure bound to the NAME is no method
    // value: its call looked the name up on `obj` again, so it recursed
    // without end once `obj`'s chain led back to it, and ran on `obj` whatever
    // `this` it was given. Only a KeyObject or CryptoKey, whose cell has no
    // modeled chain, still has its methods by name.
    if !crate::buffer::is_key_cell(obj as usize) {
        return None;
    }
    // The bound closure keeps the name POINTER and re-reads it at call time
    // (`dispatch_bound_method`), so it must not point into the key string:
    // that is a movable GC heap allocation, and `key_bytes` borrows its
    // interior. Bind the `'static` literal instead.
    if let Some(method) = crate::object::buffer_dispatch::buffer_method_name_static(name) {
        let bound = crate::object::js_class_method_bind(
            crate::value::js_nanbox_pointer(obj as i64),
            method.as_ptr(),
            method.len(),
        );
        return Some(JSValue::from_bits(bound.to_bits()));
    }
    None
}

/// What the byte view at `addr` inherits under `name`: the read of its real
/// [[Prototype]] chain, for a caller that has read the own properties.
/// `undefined` for a KeyObject or CryptoKey (no modeled chain).
pub(crate) fn byte_view_inherited(addr: usize, name: &[u8]) -> JSValue {
    if crate::buffer::is_key_cell(addr) {
        return JSValue::undefined();
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let view = scope.root_raw_const_ptr(addr as *const ObjectHeader);
    let key = crate::string::canonical_key(name) as *const crate::StringHeader;
    view.with_const_ptr(|view: *const ObjectHeader| unsafe {
        super::get_field_by_name_tail::buffer_inherited_field(view, key)
    })
}

/// The intrinsic constructor name of an ArrayBuffer / SharedArrayBuffer /
/// DataView cell (the kinds `buffer::is_non_indexed_buffer_view` admits).
pub(crate) fn view_kind_name(addr: usize) -> &'static str {
    if crate::buffer::is_data_view(addr) {
        "DataView"
    } else if crate::buffer::is_shared_array_buffer(addr) {
        "SharedArrayBuffer"
    } else {
        "ArrayBuffer"
    }
}

/// [[Prototype]] of an ArrayBuffer / SharedArrayBuffer / DataView: the recorded
/// one (`Object.setPrototypeOf`, a subclass), else its kind's intrinsic.
pub(crate) fn view_prototype_bits(addr: usize) -> u64 {
    super::super::prototype_chain::object_static_prototype(addr)
        .unwrap_or_else(|| crate::object::builtin_prototype_value(view_kind_name(addr)).to_bits())
}

/// A view reads its own properties and then its actual prototype, retaining
/// the view as the receiver of inherited accessors.
pub(crate) fn view_get(obj: *const ObjectHeader, key: *const crate::StringHeader) -> JSValue {
    let addr = obj as usize;
    if !key.is_null() {
        let key_bytes = unsafe {
            std::slice::from_raw_parts(crate::string::string_data(key), (*key).byte_len as usize)
        };
        if let Ok(name) = std::str::from_utf8(key_bytes) {
            if let Some(v) = crate::buffer::buffer_read_own_prop(addr, name) {
                return JSValue::from_bits(v.to_bits());
            }
        }
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver_h = scope.root_raw_const_ptr(obj);
    let key_h = scope.root_raw_const_ptr(key);
    let proto_bits = receiver_h
        .with_const_ptr(|receiver: *const ObjectHeader| view_prototype_bits(receiver as usize));
    // Re-read both pointers after materializing the intrinsic prototype, which
    // can allocate. Neither raw pointer is retained across that operation.
    receiver_h.with_const_ptr(|receiver: *const ObjectHeader| {
        key_h.with_const_ptr(|key: *const crate::StringHeader| {
            super::super::prototype_chain::resolve_inherited_field_from_prototype(
                receiver as usize,
                proto_bits,
                key,
            )
            .unwrap_or_else(JSValue::undefined)
        })
    })
}

#[cfg(test)]
#[path = "data_view_constructor_tests.rs"]
mod data_view_constructor_tests;

#[cfg(test)]
#[path = "buffer_proto_index_tests.rs"]
mod buffer_proto_index_tests;
