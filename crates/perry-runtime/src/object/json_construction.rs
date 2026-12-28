//! Completed plain-record construction in the JSON suppression window.
use super::header::meta_form_alloc_bytes;
use super::*;
use crate::codegen_abi::LayoutWord;

/// Build the pointer-free object used by the bounded inline JSON parser.
///
/// The caller has already serviced any pending parse-boundary collection and
/// holds a [`crate::gc::GcSuppressScope`].  That makes the shape id stable
/// across the ordinary, fully-accounted arena allocation below.  We can
/// therefore publish the final shape at birth and initialize every physical
/// slot exactly once, instead of first publishing a temporary keyless shape
/// and overwriting its initialized live slots afterwards.
///
/// Unlike [`crate::arena::ConstructionBatch`], this retains the ordinary arena
/// allocation path: GC headers, object-start indexing, birth flags, pressure
/// accounting, and block rollover all remain identical to `js_object_alloc`.
#[inline(always)]
unsafe fn finish_inline_json_object(
    object: *mut ObjectHeader,
    keys: *mut ArrayHeader,
    shape_id: LayoutWord,
    fields: &[(JSValue, JSValue)],
) -> *mut ObjectHeader {
    debug_assert!(crate::gc::gc_is_suppressed());
    debug_assert!(
        fields
            .iter()
            .all(|(_, value)| !value.is_pointer() && !value.is_string())
    );

    let count = fields.len();
    let capacity = count.max(INLINE_SLOT_FLOOR);
    (*object).class_id = 0;
    (*object).parent_class_id = 0;
    // GC_STORE_AUDIT(INIT): fresh inline JSON objects have no metadata edge.
    *crate::meta_slot_of!(crate::meta_obj_runtime_born!(object)) = ptr::null_mut();
    // Charter step 3: marked plain-ordinary BEFORE the stamp, so the cached
    // `Ordinary` id is the receiver's (`mark_object_plain_ordinary`).
    shapes::store_kind::premark_plain_ordinary(object);
    // A JSON record has exactly one key per field.
    let keys_view = super::ObjectKeys::new(keys, count as u32);
    if !shapes::try_birth_stamp_preinstalled_shape(object, shape_id, keys_view, count as u32) {
        // A pending moving collection can rewrite a noncanonical cached keys
        // array without preserving a manually installed/test shape id. The
        // ordinary canonical cache stays on the single-probe path; recover a
        // matching descriptor only for the stale-id case.
        let id = shapes::layout_for_keys_ensure(keys, count as u32);
        set_object_keys_with_live(object, keys_view, count as u32);
        shapes::birth_stamp_object_shape(object, id, count as u32, super::field_rep::REP_ANY);
    }
    shapes::store_kind::check_store_facts(object);

    let slots = crate::meta_slots_of!(crate::meta_obj_runtime_born!(object)).cast::<JSValue>();
    for (index, &(_, value)) in fields.iter().enumerate() {
        // GC_STORE_AUDIT(INIT): the bounded decoder accepts pointer-free
        // scalars and short strings only.
        slots.add(index).write(value);
    }
    for index in count..capacity {
        // GC_STORE_AUDIT(INIT): initialize physical inline slack for safe reuse.
        slots.add(index).write(JSValue::undefined());
    }
    crate::gc::layout_init_pointer_free(object.cast());
    object
}

#[inline(always)]
fn inline_json_object_size(field_count: usize) -> usize {
    let capacity = field_count.max(INLINE_SLOT_FLOOR);
    meta_form_alloc_bytes(capacity)
}

/// Birth the steady-state one-field JSON object from a cache entry whose exact
/// inline key bits have just matched. The current nursery allocation cannot
/// collect, so the cache's local ShapeId stays valid through publication.
///
/// A caller that serviced pending GC must use the validating path below: test
/// and embedder-created cache entries are allowed to carry a shape whose keys
/// edge needs to be reminted after movement.
#[inline(never)]
pub(crate) unsafe fn try_object_from_prevalidated_one_field(
    shape_id: LayoutWord,
    value: JSValue,
) -> Option<*mut ObjectHeader> {
    debug_assert_ne!(shape_id, LayoutWord(0));
    debug_assert!(!value.is_pointer() && !value.is_string());
    let raw = crate::arena::arena_alloc_gc_no_collect(
        inline_json_object_size(1),
        8,
        crate::gc::GC_TYPE_OBJECT,
    );
    if raw.is_null() {
        return None;
    }
    let object = raw.cast::<ObjectHeader>();
    (*object).class_id = 0;
    super::layout_desc::debug_assert_word_admits(object, 0, shape_id);
    (*object).parent_class_id = shape_id.0;
    shapes::log_stamped_shape_keys(shape_id.0);
    *crate::meta_slot_of!(crate::meta_obj_runtime_born!(object)) = ptr::null_mut();
    // Charter step 3: the cached id is an `Ordinary` (marked) record's.
    shapes::store_kind::premark_plain_ordinary(object);
    shapes::store_kind::check_store_facts(object);
    let slots = crate::meta_slots_of!(crate::meta_obj_runtime_born!(raw.cast())).cast::<JSValue>();
    slots.write(value);
    // GC_STORE_AUDIT(INIT): freshly allocated JSON object inline slot.
    slots.add(1).write(JSValue::undefined());
    crate::gc::layout_init_pointer_free(raw);
    #[cfg(debug_assertions)]
    shapes::debug_assert_object_shape_parity(object);
    Some(object)
}

/// Birth a keyless ordinary JSON object with an already-minted local shape.
/// `arena_alloc_gc_no_collect` serves only the open nursery block, so no
/// collection or old-generation carrier bookkeeping can intervene.
#[inline(always)]
pub(crate) unsafe fn try_empty_json_object_preinstalled(
    shape_id: LayoutWord,
) -> Option<*mut ObjectHeader> {
    debug_assert_ne!(shape_id, LayoutWord(0));
    let raw = crate::arena::arena_alloc_gc_no_collect(
        inline_json_object_size(0),
        8,
        crate::gc::GC_TYPE_OBJECT,
    );
    if raw.is_null() {
        return None;
    }
    let object = raw.cast::<ObjectHeader>();
    (*object).class_id = 0;
    // `parse_empty` is keyless: no keys array to log.
    shapes::debug_assert_keyless_stamp(shape_id.0);
    super::layout_desc::debug_assert_word_admits(object, 0, shape_id);
    (*object).parent_class_id = shape_id.0;
    *crate::meta_slot_of!(crate::meta_obj_runtime_born!(object)) = ptr::null_mut();
    // Charter step 3: a keyless JSON object is born marked plain-ordinary,
    // and its cached id (`parse_empty`) is the marked record's.
    shapes::store_kind::premark_plain_ordinary(object);
    shapes::store_kind::check_store_facts(object);
    let slots = crate::meta_slots_of!(crate::meta_obj_runtime_born!(raw.cast())).cast::<JSValue>();
    slots.write(JSValue::undefined());
    // GC_STORE_AUDIT(INIT): freshly allocated JSON object inline slot.
    slots.add(1).write(JSValue::undefined());
    crate::gc::layout_init_pointer_free(raw);
    #[cfg(debug_assertions)]
    shapes::debug_assert_object_shape_parity(object);
    Some(object)
}

/// Try the current nursery block without permitting collection or reserving a
/// block. A miss has no side effect and lets the caller service the ordinary
/// rollover trigger before retrying with rooted operands.
#[inline(never)]
pub(crate) unsafe fn try_object_from_inline_json_fields(
    keys: *mut ArrayHeader,
    shape_id: LayoutWord,
    fields: &[(JSValue, JSValue)],
) -> Option<*mut ObjectHeader> {
    let raw = crate::arena::arena_alloc_gc_no_collect(
        inline_json_object_size(fields.len()),
        8,
        crate::gc::GC_TYPE_OBJECT,
    );
    if raw.is_null() {
        return None;
    }
    Some(finish_inline_json_object(
        raw.cast(),
        keys,
        shape_id,
        fields,
    ))
}

/// Retry after the caller has serviced the ordinary block-rollover trigger.
/// GC remains suppressed only while the newborn lacks its final shape.
#[inline(never)]
pub(crate) unsafe fn object_from_inline_json_fields(
    keys: *mut ArrayHeader,
    shape_id: LayoutWord,
    fields: &[(JSValue, JSValue)],
) -> *mut ObjectHeader {
    let raw = crate::arena::arena_alloc_gc(
        inline_json_object_size(fields.len()),
        8,
        crate::gc::GC_TYPE_OBJECT,
    );
    finish_inline_json_object(raw.cast(), keys, shape_id, fields)
}

pub(crate) unsafe fn object_from_json_fields_preinstalled(
    batch: &mut Option<crate::arena::ConstructionBatch>,
    keys: *mut ArrayHeader,
    shape_id: LayoutWord,
    values: &[JSValue],
) -> *mut ObjectHeader {
    let count = values.len();
    let capacity = count.max(INLINE_SLOT_FLOOR);
    let size = meta_form_alloc_bytes(capacity);
    let raw = batch.as_mut().map_or(ptr::null_mut(), |b| {
        b.try_alloc(size, crate::gc::GC_TYPE_OBJECT)
    });
    let obj = if raw.is_null() {
        // #10123: a wide document's property storage crosses the birth
        // threshold and is then born tenured, where no minor will ever sweep
        // it -- so it holds its whole field set live after the document is
        // dead. Keep it young while the copier can still move it. This is the
        // site the scope has to cover: the storage is minted HERE, not inside
        // `js_json_parse_result`, which is why scoping the parse entry alone
        // changed nothing (the allocation saw mask=0).
        let _wide = crate::gc::JsonWideBirthScope::objects();
        super::alloc_plain::alloc_plain_record_inline_keys_stamped(count as u32, keys, shape_id)
    } else {
        let obj = raw.cast::<ObjectHeader>();
        (*obj).class_id = 0;
        (*obj).parent_class_id = 0;
        // GC_STORE_AUDIT(INIT): fresh record has no metadata edge.
        *crate::meta_slot_of!(crate::meta_obj_runtime_born!(obj)) = ptr::null_mut();
        shapes::store_kind::premark_plain_ordinary(obj);
        // Keep shape publication in the existing mint-and-stamp funnel.
        let keys_view = super::ObjectKeys::new(keys, count as u32);
        if !shapes::try_birth_stamp_preinstalled_shape(obj, shape_id, keys_view, count as u32) {
            let id = shapes::layout_for_keys_ensure(keys, count as u32);
            set_object_keys_with_live(obj, keys_view, count as u32);
            let rep = super::field_rep::REP_ANY;
            shapes::birth_stamp_object_shape(obj, id, count as u32, rep);
        }
        crate::gc::layout_init_pointer_free(raw);
        obj
    };
    shapes::store_kind::check_store_facts(obj);
    let slots = crate::meta_slots_of!(crate::meta_obj_runtime_born!(obj)).cast::<JSValue>();
    let mut saw_pointer = false;
    for (index, &value) in values.iter().enumerate() {
        if batch.is_none() {
            // Allocate-black births retain their normal remembering and
            // shading. Suppression alone cannot elide those.
            store_object_field_slot_layout_deferred(obj, index, value.bits());
        } else {
            // GC_STORE_AUDIT(INIT): unpublished record, no marking or callbacks;
            // final layout and old-to-young pages are published below.
            slots.add(index).write(value);
            let tag = value.bits() & crate::value::TAG_MASK;
            saw_pointer |=
                tag == crate::value::POINTER_TAG || crate::value::is_heap_string_bits(value.bits());
        }
    }
    // Initialize only physical slack, not fields that we immediately replace.
    for index in count..capacity {
        // GC_STORE_AUDIT(INIT): physical slack is not a live shape field.
        slots.add(index).write(JSValue::undefined());
    }
    if saw_pointer {
        if let Some(batch) = batch {
            batch.finish_json_slots(obj.cast(), slots.cast(), count);
        }
    }
    obj
}
