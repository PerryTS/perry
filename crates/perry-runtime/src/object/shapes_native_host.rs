//! The NativeHost shape step: a host-born object keeps every owner fact of its
//! current shape and changes only its kind, so the kind is the brand that routes
//! its internal methods to the traced native peer (`host_objects`).
use super::shapes::{
    debug_assert_object_shape_parity, object_shape_descriptor, publish_shape_result,
    receiver_facts_of_current, shape_descriptor_ensure_with_generation, shape_word_is_writable,
    stamp_object_shape_id_with_carrier_note, ShapeObjectKind,
};
use crate::codegen_abi::LayoutWord;

/// Publish native semantics while preserving all current owner shape facts.
/// Returns the new layout word, or `LayoutWord(0)` for a receiver whose shape
/// word cannot be written.
///
/// # Safety
/// `obj` is a live, shaped `GC_TYPE_OBJECT` `ObjectHeader`.
pub(crate) unsafe fn transition_object_shape_to_native_host(
    obj: *mut crate::object::ObjectHeader,
) -> LayoutWord {
    if obj.is_null() || !shape_word_is_writable(obj) {
        return LayoutWord(0);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let root = scope.root_raw_mut_ptr(obj);
    let current = object_shape_descriptor(obj).expect("native birth must have a shape");
    let (id, obj) = root.across_mut::<crate::object::ObjectHeader, _>(|| {
        publish_shape_result(shape_descriptor_ensure_with_generation(
            current.keys as usize as *const crate::ArrayHeader,
            current.logical_key_count,
            current.live_inline_slot_count,
            current.semantic_generation,
            ShapeObjectKind::NativeHost,
            current.proto_id,
            receiver_facts_of_current(obj, &current),
        ))
    });
    stamp_object_shape_id_with_carrier_note(obj, id);
    debug_assert_object_shape_parity(obj);
    id
}
