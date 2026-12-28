//! Real Map/Set iterator objects (#2856).
//!
//! Node's `Map.prototype.{entries,keys,values}` and
//! `Set.prototype.{entries,keys,values}` return iterator OBJECTS — not
//! arrays. Each is `Array.isArray(...) === false`, exposes a `.next()`
//! method returning `{ value, done }`, is iterable via `Symbol.iterator`,
//! and is recognized by `util.types.isMapIterator()` / `isSetIterator()`.
//!
//! Representation mirrors `array/iter_object.rs`: a regular `ObjectHeader`
//! with a dedicated class id. Field 0 holds the backing Map/Set (NaN-boxed
//! pointer, so the object scanner keeps it alive), field 1 the cursor
//! index, field 2 the iterator kind. The collection is read LIVE at each
//! `.next()` via `js_map_entry_key_at` / `js_map_entry_value_at` /
//! `js_set_value_at`, so insertion-order-after-delete (#2831) is honored.
//!
//! Dispatch lives in `object/native_call_method.rs` via the class-id check
//! next to the array iterator one; `flat_clone.rs` detects the class id so
//! `[...m.entries()]` / `Array.from(s.values())` drive `.next()`.

use crate::map::MapHeader;
use crate::object::{ObjectHeader, js_object_alloc, js_object_get_field, js_object_set_field};
use crate::set::SetHeader;
use crate::value::{JSValue, TAG_UNDEFINED, js_nanbox_get_pointer, js_nanbox_pointer};

/// Class id reserved for Map iterators. Sits just past the array iterator
/// id (0xFFFF0006) in the 0xFFFF prefix reserved for runtime-defined
/// classes.
pub use perry_abi::MAP_ITERATOR_CLASS_ID;
/// Class id reserved for Set iterators.
pub use perry_abi::SET_ITERATOR_CLASS_ID;

/// Iterator kind tags — matches the i32 stored in field 2.
const KIND_KEYS: i32 = perry_abi::ITERATOR_KIND_KEYS;
const KIND_VALUES: i32 = perry_abi::ITERATOR_KIND_VALUES;
const KIND_ENTRIES: i32 = perry_abi::ITERATOR_KIND_ENTRIES;

/// The fields of a built-in iterator object, which compiled loops read and
/// write too.
pub(crate) const BACKING_FIELD: u32 = perry_abi::ITERATOR_BACKING_SLOT as u32;
pub(crate) const CURSOR_FIELD: u32 = perry_abi::ITERATOR_CURSOR_SLOT as u32;
pub(crate) const KIND_FIELD: u32 = perry_abi::ITERATOR_KIND_SLOT as u32;
pub(crate) const EPOCH_FIELD: u32 = perry_abi::ITERATOR_EPOCH_SLOT as u32;

/// Methods implemented intrinsically by the Map/Set iterator class-id
/// dispatcher. `return` and `throw` deliberately are not here: ordinary
/// collection iterators do not define them, and a user-installed own or
/// inherited method must flow through ordinary method lookup (#9098).
#[inline]
pub(crate) fn is_intrinsic_iterator_method(method_name: &str) -> bool {
    matches!(method_name, "next" | "Symbol.iterator" | "@@iterator")
}

/// `true` when `addr` carries a Map iterator object's class id.
pub fn is_map_iterator_addr(addr: usize) -> bool {
    iterator_class_id(addr) == Some(MAP_ITERATOR_CLASS_ID)
}

/// `true` when `addr` carries a Set iterator object's class id.
pub fn is_set_iterator_addr(addr: usize) -> bool {
    iterator_class_id(addr) == Some(SET_ITERATOR_CLASS_ID)
}

fn iterator_class_id(addr: usize) -> Option<u32> {
    // `util.types.isMapIterator(v)` / `isSetIterator(v)` hand any value's
    // candidate address here. The canonical header read rejects the handle
    // band and out-of-window bits before touching memory (#10479: the old
    // `addr < GC_HEADER_SIZE + 0x1000` floor let a proxy/fetch id through).
    unsafe {
        let header = crate::value::addr_class::try_read_gc_header(addr)?;
        if crate::gc_type_is_not_object!(header.obj_type) {
            return None;
        }
        Some((*(addr as *const ObjectHeader)).class_id)
    }
}

unsafe fn alloc_iterator(class_id: u32, coll_nanboxed: f64, kind: i32) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let coll_h = scope.root_nanbox_f64(coll_nanboxed);
    let obj_h = scope.root_raw_mut_ptr(js_object_alloc(class_id, EPOCH_FIELD + 1));
    // Field 0: backing collection (NaN-boxed pointer so the GC scanner keeps it).
    obj_h.with_mut_ptr::<ObjectHeader, _>(|obj| {
        js_object_set_field(
            obj,
            BACKING_FIELD,
            JSValue::from_bits(coll_h.get_nanbox_f64().to_bits()),
        )
    });
    // Field 1: cursor index (index just past the last-returned entry), starts at 0.
    obj_h.with_mut_ptr::<ObjectHeader, _>(|obj| {
        js_object_set_field(obj, CURSOR_FIELD, JSValue::number(0.0))
    });
    // Field 2: iterator kind.
    obj_h.with_mut_ptr::<ObjectHeader, _>(|obj| {
        js_object_set_field(obj, KIND_FIELD, JSValue::number(kind as f64))
    });
    // Field 3: the backing collection's compaction epoch this iterator last
    // synchronised with (starts at 0 — a cursor of 0 rebases to 0 through any
    // history). `next()` rebases the cursor through every squeeze recorded
    // since, so a compaction below the cursor can never skip an entry (#6075,
    // #6165 — and the multi-hole squeeze the key-based re-derive got wrong).
    obj_h.with_mut_ptr::<ObjectHeader, _>(|obj| {
        js_object_set_field(obj, EPOCH_FIELD, JSValue::number(0.0))
    });
    // Link `[[Prototype]]` to the shared `%MapIteratorPrototype%` /
    // `%SetIteratorPrototype%` singleton so `Object.getPrototypeOf(it)` and the
    // inherited `.next` read resolve.
    obj_h.with_mut_ptr::<ObjectHeader, _>(|obj| {
        crate::object::attach_iterator_prototype(obj, class_id)
    });
    obj_h.with_mut_ptr::<ObjectHeader, _>(|obj| js_nanbox_pointer(obj as i64))
}

/// Build a fresh Map iterator object for `map` (raw pointer) of the given
/// kind. Returns the RAW iterator-object pointer as i64 (caller NaN-boxes).
unsafe fn map_iter_obj_raw(map: *const MapHeader, kind: i32) -> i64 {
    // #7570: these entries are reached from the DECLARED-type lowering of
    // `m.entries()`/`.keys()`/`.values()`, so `map` can be a `class X extends
    // Map` instance (a plain ObjectHeader) rather than a `MapHeader`. Every
    // `next()` would then read `keys_array` as the entries pointer (#8113 moved
    // the confusable word; the hazard is unchanged). Resolve onto the hidden backing before the iterator captures it.
    // Unlike the `js_map_*` entries this is not a `clean_map_ptr` caller — it
    // stores the raw pointer into the iterator object, so the redirect has to
    // happen here.
    let map = crate::map::resolve_map_receiver(map);
    if map.is_null() {
        return 0;
    }
    let nanboxed = alloc_iterator(MAP_ITERATOR_CLASS_ID, js_nanbox_pointer(map as i64), kind);
    js_nanbox_get_pointer(nanboxed)
}

unsafe fn set_iter_obj_raw(set: *const SetHeader, kind: i32) -> i64 {
    // #7570 — see `map_iter_obj_raw`.
    let set = crate::set::resolve_set_receiver(set);
    if set.is_null() {
        return 0;
    }
    let nanboxed = alloc_iterator(SET_ITERATOR_CLASS_ID, js_nanbox_pointer(set as i64), kind);
    js_nanbox_get_pointer(nanboxed)
}

// ---------------------------------------------------------------------------
// C-ABI entry points for codegen / runtime dispatch. Each takes a RAW
// Map/Set pointer (the handle from `unbox_to_i64`) and returns the RAW
// iterator-object pointer as i64; the caller NaN-boxes it.

#[unsafe(no_mangle)]
pub extern "C" fn js_map_entries_iter_obj(map: *const MapHeader) -> i64 {
    unsafe { map_iter_obj_raw(map, KIND_ENTRIES) }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_map_keys_iter_obj(map: *const MapHeader) -> i64 {
    unsafe { map_iter_obj_raw(map, KIND_KEYS) }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_map_values_iter_obj(map: *const MapHeader) -> i64 {
    unsafe { map_iter_obj_raw(map, KIND_VALUES) }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_set_values_iter_obj(set: *const SetHeader) -> i64 {
    unsafe { set_iter_obj_raw(set, KIND_VALUES) }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_set_keys_iter_obj(set: *const SetHeader) -> i64 {
    unsafe { set_iter_obj_raw(set, KIND_KEYS) }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_set_entries_iter_obj(set: *const SetHeader) -> i64 {
    unsafe { set_iter_obj_raw(set, KIND_ENTRIES) }
}

// These are only invoked from generated LLVM IR (codegen emits the
// `.entries()`/`.keys()`/`.values()` call), so they have zero internal
// Rust callers. The whole-program auto-optimize bitcode link would
// otherwise internalize + dead-strip the `#[unsafe(no_mangle)]` exports and break
// the default compile path (see project_auto_optimize_keepalive).
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_MAP_ENTRIES_ITER: extern "C" fn(*const MapHeader) -> i64 = js_map_entries_iter_obj;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_MAP_KEYS_ITER: extern "C" fn(*const MapHeader) -> i64 = js_map_keys_iter_obj;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_MAP_VALUES_ITER: extern "C" fn(*const MapHeader) -> i64 = js_map_values_iter_obj;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_SET_VALUES_ITER: extern "C" fn(*const SetHeader) -> i64 = js_set_values_iter_obj;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_SET_KEYS_ITER: extern "C" fn(*const SetHeader) -> i64 = js_set_keys_iter_obj;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_SET_ENTRIES_ITER: extern "C" fn(*const SetHeader) -> i64 = js_set_entries_iter_obj;

// #7564: the `{ value, done }` constructor was a local five-allocation copy
// with every intermediate in a bare Rust local — see `crate::iter_result` for
// what that cost and why it was a stale-from-space hazard. Since the fused
// driver's recycling moved there too, this module reaches results only through
// `iter_result::emit_iter_result_cached` and imports no constructor of its own.

/// `[key, value]` pair array for Map entries / Set entries (`[v, v]`).
pub(crate) unsafe fn make_pair_array(a: f64, b: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let a = scope.root_nanbox_f64(a);
    let b = scope.root_nanbox_f64(b);
    let arr = crate::array::js_array_alloc_literal(2);
    let values = [a.get_nanbox_f64(), b.get_nanbox_f64()];
    crate::array::fill_newborn_array(arr, values.as_ptr(), 2);
    js_nanbox_pointer(arr as i64)
}

/// The next live entry of a `Map` or a `Set` from a raw cursor and compaction
/// epoch. `cursor` is the next raw index to inspect; `epoch` is the collection's
/// compaction epoch after the step.
pub(crate) struct CollectionEntry {
    pub cursor: u32,
    pub epoch: u32,
    pub key: f64,
    pub value: f64,
}

/// Find the next live entry of `collection` at or after `cursor` (rebased from
/// `epoch`), without allocating.
pub(crate) unsafe fn next_collection_entry(
    collection: crate::object::map_set_subclass::CollectionBacking,
    cursor: u32,
    epoch: u32,
) -> Option<CollectionEntry> {
    match collection {
        crate::object::map_set_subclass::CollectionBacking::Map(map) => {
            let at = crate::map::map_cursor_next_raw(map, cursor, epoch)?;
            Some(CollectionEntry {
                cursor: at + 1,
                epoch: crate::map::map_compaction_epoch(map),
                key: crate::map::map_entry_key_raw(map, at),
                value: crate::map::map_entry_value_raw(map, at),
            })
        }
        crate::object::map_set_subclass::CollectionBacking::Set(set) => {
            let at = crate::set::set_cursor_next_raw(set, cursor, epoch)?;
            let value = crate::set::set_value_raw(set, at);
            Some(CollectionEntry {
                cursor: at + 1,
                epoch: crate::set::set_compaction_epoch(set),
                key: value,
                value,
            })
        }
    }
}

/// Dispatch `.next()` / `[Symbol.iterator]()` on a Map iterator object.
pub unsafe fn dispatch_map_iterator_method(iter_obj: *mut ObjectHeader, method_name: &str) -> f64 {
    crate::collection_hook_slots::map_iterator_step()(
        iter_obj,
        method_name,
        crate::iter_result::IterResultTarget::Object,
        true,
    )
}

/// Builtin advance only — the canonical prototype thunk's entry (#9019).
pub(crate) unsafe fn dispatch_map_iterator_method_builtin(
    iter_obj: *mut ObjectHeader,
    method_name: &str,
) -> f64 {
    crate::collection_hook_slots::map_iterator_step()(
        iter_obj,
        method_name,
        crate::iter_result::IterResultTarget::Object,
        false,
    )
}

pub(crate) unsafe fn dispatch_map_iterator_method_emit(
    iter_obj: *mut ObjectHeader,
    method_name: &str,
    target: crate::iter_result::IterResultTarget,
    honor_override: bool,
) -> f64 {
    dispatch_collection_iterator_method_emit(iter_obj, method_name, target, honor_override)
}

/// Dispatch `.next()` / `[Symbol.iterator]()` on a Set iterator object.
pub unsafe fn dispatch_set_iterator_method(iter_obj: *mut ObjectHeader, method_name: &str) -> f64 {
    crate::collection_hook_slots::set_iterator_step()(
        iter_obj,
        method_name,
        crate::iter_result::IterResultTarget::Object,
        true,
    )
}

/// Builtin advance only — see [`dispatch_map_iterator_method_builtin`].
pub(crate) unsafe fn dispatch_set_iterator_method_builtin(
    iter_obj: *mut ObjectHeader,
    method_name: &str,
) -> f64 {
    crate::collection_hook_slots::set_iterator_step()(
        iter_obj,
        method_name,
        crate::iter_result::IterResultTarget::Object,
        false,
    )
}

pub(crate) unsafe fn dispatch_set_iterator_method_emit(
    iter_obj: *mut ObjectHeader,
    method_name: &str,
    target: crate::iter_result::IterResultTarget,
    honor_override: bool,
) -> f64 {
    dispatch_collection_iterator_method_emit(iter_obj, method_name, target, honor_override)
}

unsafe fn dispatch_collection_iterator_method_emit(
    iter: *mut ObjectHeader,
    method_name: &str,
    target: crate::iter_result::IterResultTarget,
    honor_override: bool,
) -> f64 {
    match method_name {
        "next" => {
            if honor_override {
                let scope = crate::gc::RuntimeHandleScope::new();
                let iter_h = scope.root_nanbox_f64(js_nanbox_pointer(iter as i64));
                if let Some(result) =
                    crate::object::call_overridden_iterator_next(iter, (*iter).class_id)
                {
                    return result;
                }
                let iter = js_nanbox_get_pointer(iter_h.get_nanbox_f64()) as *mut ObjectHeader;
                let value = advance_collection_iterator(iter);
                return crate::iter_result::emit_iter_result(
                    target,
                    crate::iter_result::IterResultOrder::ValueDone,
                    value.unwrap_or(JSValue::undefined()),
                    value.is_none(),
                );
            }
            let value = advance_collection_iterator(iter);
            crate::iter_result::emit_iter_result(
                target,
                crate::iter_result::IterResultOrder::ValueDone,
                value.unwrap_or(JSValue::undefined()),
                value.is_none(),
            )
        }
        "Symbol.iterator" | "@@iterator" => js_nanbox_pointer(iter as i64),
        _ => f64::from_bits(TAG_UNDEFINED),
    }
}

/// The first `count` slots of an iterator object, when they lie in the object
/// itself. The address is good until the next allocation.
#[inline(always)]
pub(crate) unsafe fn inline_iterator_slots(obj: *mut ObjectHeader, count: u32) -> Option<*mut u64> {
    (!crate::object::overflow::has_overflow(obj)
        && crate::object::object_live_slot_count(obj) >= count)
        .then(|| obj.add(1).cast())
}

/// One step of a branded Map or Set iterator: its next value, or `None` when
/// it is exhausted. Only the pair of an `entries()` iterator allocates, after
/// the last use of `iter`.
pub(crate) unsafe fn advance_collection_iterator(iter: *mut ObjectHeader) -> Option<JSValue> {
    let slots = inline_iterator_slots(iter, EPOCH_FIELD + 1);
    let read_field = |field: u32| -> u64 {
        match slots {
            Some(base) => *base.add(field as usize),
            None => js_object_get_field(iter, field).bits(),
        }
    };
    let backing = JSValue::from_bits(read_field(BACKING_FIELD));
    if !backing.is_pointer() {
        return None;
    }
    let cursor = f64::from_bits(read_field(CURSOR_FIELD)) as u32;
    let kind = f64::from_bits(read_field(KIND_FIELD)) as i32;
    let seen = f64::from_bits(read_field(EPOCH_FIELD)) as u32;
    let collection = if (*iter).class_id == MAP_ITERATOR_CLASS_ID {
        crate::object::map_set_subclass::CollectionBacking::Map(
            backing.as_pointer::<MapHeader>().cast_mut(),
        )
    } else {
        crate::object::map_set_subclass::CollectionBacking::Set(
            backing.as_pointer::<SetHeader>().cast_mut(),
        )
    };
    let Some(entry) = next_collection_entry(collection, cursor, seen) else {
        // An exhausted iterator stays exhausted when entries are appended.
        js_object_set_field(iter, BACKING_FIELD, JSValue::undefined());
        return None;
    };
    match slots {
        Some(base) => {
            // GC_STORE_AUDIT(POINTER_FREE): the cursor and the epoch, a Number over a Number.
            *base.add(CURSOR_FIELD as usize) = JSValue::number(f64::from(entry.cursor)).bits();
            // GC_STORE_AUDIT(POINTER_FREE): as above.
            *base.add(EPOCH_FIELD as usize) = JSValue::number(f64::from(entry.epoch)).bits();
        }
        None => {
            js_object_set_field(iter, CURSOR_FIELD, JSValue::number(f64::from(entry.cursor)));
            js_object_set_field(iter, EPOCH_FIELD, JSValue::number(f64::from(entry.epoch)));
        }
    }
    let value = match kind {
        KIND_KEYS => entry.key,
        KIND_VALUES => entry.value,
        _ => make_pair_array(entry.key, entry.value),
    };
    Some(JSValue::from_bits(value.to_bits()))
}

/// Native consumer of the same Map/Set advance used by manual next calls.
pub(crate) unsafe fn dispatch_collection_iterator_step(
    obj: *mut ObjectHeader,
    out: *mut crate::iter_result::IteratorStep,
) {
    let target = crate::iter_result::IterResultTarget::Step(out);
    match (*obj).class_id {
        MAP_ITERATOR_CLASS_ID => {
            crate::collection_hook_slots::map_iterator_step()(obj, "next", target, false);
        }
        SET_ITERATOR_CLASS_ID => {
            crate::collection_hook_slots::set_iterator_step()(obj, "next", target, false);
        }
        _ => unreachable!(),
    }
}

/// Public result-object protocol; only native compiled steps may elide it.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_for_of_next(iter: f64) -> f64 {
    let result = crate::object::js_native_call_method(
        iter,
        b"next".as_ptr() as *const i8,
        4,
        std::ptr::null(),
        0,
    );
    crate::symbol::js_iterator_result_validate(result)
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_FOR_OF_NEXT: unsafe extern "C-unwind" fn(f64) -> f64 = js_for_of_next;
