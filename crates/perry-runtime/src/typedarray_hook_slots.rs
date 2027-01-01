//! Typed-array operations selected by the program installer.
use crate::array::ArrayHeader;
pub(crate) use crate::byte_cell_support::shared_access::copy_lane as copy_shared_lane;
#[cfg(test)]
pub(crate) use crate::byte_cell_support::test_typed_array_registry_probe_count;
pub(crate) use crate::byte_cell_support::{
    ElementReadReceiver, TypedArrayCell, arena_payload_has_gc_type, classify_element_read_receiver,
    data_ptr_mut, element_kind, element_length, invalidate_caches_in_range, jsvalue_to_f64,
    jsvalue_to_uint8, owning_u32_addr, throw_range_error, throw_type_error, type_for_kind,
    typed_array_has_shared_backing,
};
pub use crate::byte_cell_support::{
    class_id_for_kind, clean_ta_ptr, elem_size_for_kind, is_offheap_sidetable_alloc, kind_for_name,
    lookup_typed_array_kind, name_for_kind, register_typed_array, typed_array_to_array_buffer,
};
use crate::closure::ClosureHeader;
use crate::feature_hooks::Hook;
pub use crate::typedarray::TypedArrayHeader;
pub use crate::typedarray::{
    CLASS_ID_BIGINT64_ARRAY, CLASS_ID_BIGUINT64_ARRAY, CLASS_ID_FLOAT16_ARRAY,
    CLASS_ID_FLOAT32_ARRAY, CLASS_ID_FLOAT64_ARRAY, CLASS_ID_INT8_ARRAY, CLASS_ID_INT16_ARRAY,
    CLASS_ID_INT32_ARRAY, CLASS_ID_UINT8_ARRAY, CLASS_ID_UINT8_CLAMPED_ARRAY,
    CLASS_ID_UINT16_ARRAY, CLASS_ID_UINT32_ARRAY, KIND_BIGINT64, KIND_BIGUINT64, KIND_FLOAT16,
    KIND_FLOAT32, KIND_FLOAT64, KIND_INT8, KIND_INT16, KIND_INT32, KIND_UINT8, KIND_UINT8_CLAMPED,
    KIND_UINT16, KIND_UINT32,
};
static COERCE_FOR_KIND: Hook<fn(u8, f64) -> f64> = Hook::empty();
pub(crate) fn coerce_for_kind(dst_kind: u8, raw: f64) -> f64 {
    COERCE_FOR_KIND.get().map_or_else(
        || f64::from_bits(crate::value::TAG_UNDEFINED),
        |run| run(dst_kind, raw),
    )
}
static FORMAT_TYPED_ARRAY: Hook<fn(*const TypedArrayHeader, usize) -> String> = Hook::empty();
pub(crate) fn format_typed_array(ta: *const TypedArrayHeader, depth: usize) -> String {
    FORMAT_TYPED_ARRAY
        .get()
        .map_or_else(String::new, |run| run(ta, depth))
}
#[cfg(test)]
static JS_NATIVE_MEMORY_COPY: Hook<extern "C" fn(u64, u64) -> ()> = Hook::empty();
#[cfg(test)]
pub(crate) extern "C" fn js_native_memory_copy(dst_raw: u64, src_raw: u64) {
    JS_NATIVE_MEMORY_COPY
        .get()
        .map_or((), |run| run(dst_raw, src_raw))
}
#[cfg(test)]
static JS_NATIVE_MEMORY_FILL_U32: Hook<extern "C" fn(u64, f64) -> ()> = Hook::empty();
#[cfg(test)]
pub(crate) extern "C" fn js_native_memory_fill_u32(view_raw: u64, value: f64) {
    JS_NATIVE_MEMORY_FILL_U32
        .get()
        .map_or((), |run| run(view_raw, value))
}
static JS_TYPED_ARRAY_AT: Hook<extern "C" fn(*const TypedArrayHeader, f64) -> f64> = Hook::empty();
pub(crate) extern "C" fn js_typed_array_at(ta: *const TypedArrayHeader, index: f64) -> f64 {
    JS_TYPED_ARRAY_AT.get().map_or_else(
        || f64::from_bits(crate::value::TAG_UNDEFINED),
        |run| run(ta, index),
    )
}
static JS_TYPED_ARRAY_COPY_WITHIN: Hook<
    extern "C" fn(*mut TypedArrayHeader, f64, f64, f64) -> *mut TypedArrayHeader,
> = Hook::empty();
pub(crate) extern "C" fn js_typed_array_copy_within(
    ta: *mut TypedArrayHeader,
    target_value: f64,
    start_value: f64,
    end_value: f64,
) -> *mut TypedArrayHeader {
    JS_TYPED_ARRAY_COPY_WITHIN
        .get()
        .map_or(std::ptr::null_mut(), |run| {
            run(ta, target_value, start_value, end_value)
        })
}
static JS_TYPED_ARRAY_EVERY: Hook<fn(*const TypedArrayHeader, *const ClosureHeader, f64) -> f64> =
    Hook::empty();
pub(crate) fn js_typed_array_every(
    ta: *const TypedArrayHeader,
    callback: *const ClosureHeader,
    this_arg: f64,
) -> f64 {
    JS_TYPED_ARRAY_EVERY.get().map_or_else(
        || f64::from_bits(crate::value::TAG_UNDEFINED),
        |run| run(ta, callback, this_arg),
    )
}
static JS_TYPED_ARRAY_FILL: Hook<
    extern "C" fn(*mut TypedArrayHeader, f64, i32, f64, i32, f64) -> *mut TypedArrayHeader,
> = Hook::empty();
pub(crate) extern "C" fn js_typed_array_fill(
    ta: *mut TypedArrayHeader,
    value: f64,
    has_start: i32,
    start: f64,
    has_end: i32,
    end: f64,
) -> *mut TypedArrayHeader {
    JS_TYPED_ARRAY_FILL
        .get()
        .map_or(std::ptr::null_mut(), |run| {
            run(ta, value, has_start, start, has_end, end)
        })
}
static JS_TYPED_ARRAY_FILTER: Hook<
    fn(*const TypedArrayHeader, *const ClosureHeader, f64) -> *mut TypedArrayHeader,
> = Hook::empty();
pub(crate) fn js_typed_array_filter(
    ta: *const TypedArrayHeader,
    callback: *const ClosureHeader,
    this_arg: f64,
) -> *mut TypedArrayHeader {
    JS_TYPED_ARRAY_FILTER
        .get()
        .map_or(std::ptr::null_mut(), |run| run(ta, callback, this_arg))
}
static JS_TYPED_ARRAY_FIND: Hook<fn(*const TypedArrayHeader, *const ClosureHeader, f64) -> f64> =
    Hook::empty();
pub(crate) fn js_typed_array_find(
    ta: *const TypedArrayHeader,
    callback: *const ClosureHeader,
    this_arg: f64,
) -> f64 {
    JS_TYPED_ARRAY_FIND.get().map_or_else(
        || f64::from_bits(crate::value::TAG_UNDEFINED),
        |run| run(ta, callback, this_arg),
    )
}
static JS_TYPED_ARRAY_FIND_INDEX: Hook<
    fn(*const TypedArrayHeader, *const ClosureHeader, f64) -> f64,
> = Hook::empty();
pub(crate) fn js_typed_array_find_index(
    ta: *const TypedArrayHeader,
    callback: *const ClosureHeader,
    this_arg: f64,
) -> f64 {
    JS_TYPED_ARRAY_FIND_INDEX.get().map_or_else(
        || f64::from_bits(crate::value::TAG_UNDEFINED),
        |run| run(ta, callback, this_arg),
    )
}
static JS_TYPED_ARRAY_FIND_LAST: Hook<
    fn(*const TypedArrayHeader, *const ClosureHeader, f64) -> f64,
> = Hook::empty();
pub(crate) fn js_typed_array_find_last(
    ta: *const TypedArrayHeader,
    callback: *const ClosureHeader,
    this_arg: f64,
) -> f64 {
    JS_TYPED_ARRAY_FIND_LAST.get().map_or_else(
        || f64::from_bits(crate::value::TAG_UNDEFINED),
        |run| run(ta, callback, this_arg),
    )
}
static JS_TYPED_ARRAY_FIND_LAST_INDEX: Hook<
    fn(*const TypedArrayHeader, *const ClosureHeader, f64) -> f64,
> = Hook::empty();
pub(crate) fn js_typed_array_find_last_index(
    ta: *const TypedArrayHeader,
    callback: *const ClosureHeader,
    this_arg: f64,
) -> f64 {
    JS_TYPED_ARRAY_FIND_LAST_INDEX.get().map_or_else(
        || f64::from_bits(crate::value::TAG_UNDEFINED),
        |run| run(ta, callback, this_arg),
    )
}
static JS_TYPED_ARRAY_FOR_EACH: Hook<
    fn(*const TypedArrayHeader, *const ClosureHeader, f64) -> f64,
> = Hook::empty();
pub(crate) fn js_typed_array_for_each(
    ta: *const TypedArrayHeader,
    callback: *const ClosureHeader,
    this_arg: f64,
) -> f64 {
    JS_TYPED_ARRAY_FOR_EACH.get().map_or_else(
        || f64::from_bits(crate::value::TAG_UNDEFINED),
        |run| run(ta, callback, this_arg),
    )
}
static JS_TYPED_ARRAY_GET: Hook<extern "C" fn(*const TypedArrayHeader, i32) -> f64> = Hook::empty();
pub extern "C" fn js_typed_array_get(ta: *const TypedArrayHeader, index: i32) -> f64 {
    JS_TYPED_ARRAY_GET.get().map_or_else(
        || f64::from_bits(crate::value::TAG_UNDEFINED),
        |run| run(ta, index),
    )
}
static JS_TYPED_ARRAY_INDEX_GET_DYNAMIC: Hook<extern "C" fn(*const TypedArrayHeader, f64) -> f64> =
    Hook::empty();
pub(crate) extern "C" fn js_typed_array_index_get_dynamic(
    ta: *const TypedArrayHeader,
    key: f64,
) -> f64 {
    JS_TYPED_ARRAY_INDEX_GET_DYNAMIC.get().map_or_else(
        || f64::from_bits(crate::value::TAG_UNDEFINED),
        |run| run(ta, key),
    )
}
static JS_TYPED_ARRAY_INDEX_SET_DYNAMIC: Hook<
    extern "C" fn(*mut TypedArrayHeader, f64, f64) -> f64,
> = Hook::empty();
pub(crate) extern "C" fn js_typed_array_index_set_dynamic(
    ta: *mut TypedArrayHeader,
    key: f64,
    value: f64,
) -> f64 {
    JS_TYPED_ARRAY_INDEX_SET_DYNAMIC
        .get()
        .map_or(value, |run| run(ta, key, value))
}
static JS_TYPED_ARRAY_JOIN: Hook<
    extern "C" fn(
        *const TypedArrayHeader,
        *const crate::string::StringHeader,
    ) -> *mut crate::string::StringHeader,
> = Hook::empty();
pub(crate) extern "C" fn js_typed_array_join(
    ta: *const TypedArrayHeader,
    separator: *const crate::string::StringHeader,
) -> *mut crate::string::StringHeader {
    JS_TYPED_ARRAY_JOIN
        .get()
        .map_or(std::ptr::null_mut(), |run| run(ta, separator))
}
static JS_TYPED_ARRAY_JOIN_VALUE: Hook<
    extern "C" fn(*const TypedArrayHeader, f64) -> *mut crate::string::StringHeader,
> = Hook::empty();
pub(crate) extern "C" fn js_typed_array_join_value(
    ta: *const TypedArrayHeader,
    separator_value: f64,
) -> *mut crate::string::StringHeader {
    JS_TYPED_ARRAY_JOIN_VALUE
        .get()
        .map_or(std::ptr::null_mut(), |run| run(ta, separator_value))
}
static JS_TYPED_ARRAY_LENGTH: Hook<extern "C" fn(*const TypedArrayHeader) -> i32> = Hook::empty();
pub extern "C" fn js_typed_array_length(ta: *const TypedArrayHeader) -> i32 {
    JS_TYPED_ARRAY_LENGTH.get().map_or(0, |run| run(ta))
}
static JS_TYPED_ARRAY_MAP: Hook<
    fn(*const TypedArrayHeader, *const ClosureHeader, f64) -> *mut TypedArrayHeader,
> = Hook::empty();
pub(crate) fn js_typed_array_map(
    ta: *const TypedArrayHeader,
    callback: *const ClosureHeader,
    this_arg: f64,
) -> *mut TypedArrayHeader {
    JS_TYPED_ARRAY_MAP
        .get()
        .map_or(std::ptr::null_mut(), |run| run(ta, callback, this_arg))
}
static JS_TYPED_ARRAY_NEW: Hook<extern "C" fn(i32, f64) -> *mut TypedArrayHeader> = Hook::empty();
pub(crate) extern "C" fn js_typed_array_new(kind: i32, val: f64) -> *mut TypedArrayHeader {
    JS_TYPED_ARRAY_NEW.get().map_or_else(
        || crate::family_never::byte_cells_not_installed(),
        |run| run(kind, val),
    )
}
static JS_TYPED_ARRAY_NEW_EMPTY: Hook<extern "C" fn(i32, i32) -> *mut TypedArrayHeader> =
    Hook::empty();
pub extern "C" fn js_typed_array_new_empty(kind: i32, length: i32) -> *mut TypedArrayHeader {
    JS_TYPED_ARRAY_NEW_EMPTY.get().map_or_else(
        || crate::family_never::byte_cells_not_installed(),
        |run| run(kind, length),
    )
}
static JS_TYPED_ARRAY_NEW_FROM_ARRAY: Hook<
    extern "C" fn(i32, *const ArrayHeader) -> *mut TypedArrayHeader,
> = Hook::empty();
pub(crate) extern "C" fn js_typed_array_new_from_array(
    kind: i32,
    arr: *const ArrayHeader,
) -> *mut TypedArrayHeader {
    JS_TYPED_ARRAY_NEW_FROM_ARRAY.get().map_or_else(
        || crate::family_never::byte_cells_not_installed(),
        |run| run(kind, arr),
    )
}
static JS_TYPED_ARRAY_REDUCE: Hook<
    extern "C" fn(*const TypedArrayHeader, *const ClosureHeader, i32, f64) -> f64,
> = Hook::empty();
pub(crate) extern "C" fn js_typed_array_reduce(
    ta: *const TypedArrayHeader,
    callback: *const ClosureHeader,
    has_initial: i32,
    initial: f64,
) -> f64 {
    JS_TYPED_ARRAY_REDUCE.get().map_or_else(
        || f64::from_bits(crate::value::TAG_UNDEFINED),
        |run| run(ta, callback, has_initial, initial),
    )
}
static JS_TYPED_ARRAY_REDUCE_RIGHT: Hook<
    extern "C" fn(*const TypedArrayHeader, *const ClosureHeader, i32, f64) -> f64,
> = Hook::empty();
pub(crate) extern "C" fn js_typed_array_reduce_right(
    ta: *const TypedArrayHeader,
    callback: *const ClosureHeader,
    has_initial: i32,
    initial: f64,
) -> f64 {
    JS_TYPED_ARRAY_REDUCE_RIGHT.get().map_or_else(
        || f64::from_bits(crate::value::TAG_UNDEFINED),
        |run| run(ta, callback, has_initial, initial),
    )
}
static JS_TYPED_ARRAY_REVERSE: Hook<extern "C" fn(*mut TypedArrayHeader) -> *mut TypedArrayHeader> =
    Hook::empty();
pub(crate) extern "C" fn js_typed_array_reverse(
    ta: *mut TypedArrayHeader,
) -> *mut TypedArrayHeader {
    JS_TYPED_ARRAY_REVERSE
        .get()
        .map_or(std::ptr::null_mut(), |run| run(ta))
}
static JS_TYPED_ARRAY_SET: Hook<extern "C" fn(*mut TypedArrayHeader, i32, f64) -> ()> =
    Hook::empty();
pub(crate) extern "C" fn js_typed_array_set(ta: *mut TypedArrayHeader, index: i32, value: f64) {
    JS_TYPED_ARRAY_SET
        .get()
        .map_or((), |run| run(ta, index, value))
}
static JS_TYPED_ARRAY_SET_FROM: Hook<extern "C" fn(*mut TypedArrayHeader, f64, f64) -> f64> =
    Hook::empty();
pub(crate) extern "C" fn js_typed_array_set_from(
    ta: *mut TypedArrayHeader,
    source_value: f64,
    offset_value: f64,
) -> f64 {
    JS_TYPED_ARRAY_SET_FROM.get().map_or_else(
        || f64::from_bits(crate::value::TAG_UNDEFINED),
        |run| run(ta, source_value, offset_value),
    )
}
static JS_TYPED_ARRAY_SLICE: Hook<
    extern "C" fn(*const TypedArrayHeader, i32, i32) -> *mut TypedArrayHeader,
> = Hook::empty();
pub(crate) extern "C" fn js_typed_array_slice(
    ta: *const TypedArrayHeader,
    start: i32,
    end: i32,
) -> *mut TypedArrayHeader {
    JS_TYPED_ARRAY_SLICE
        .get()
        .map_or(std::ptr::null_mut(), |run| run(ta, start, end))
}
static JS_TYPED_ARRAY_SOME: Hook<fn(*const TypedArrayHeader, *const ClosureHeader, f64) -> f64> =
    Hook::empty();
pub(crate) fn js_typed_array_some(
    ta: *const TypedArrayHeader,
    callback: *const ClosureHeader,
    this_arg: f64,
) -> f64 {
    JS_TYPED_ARRAY_SOME.get().map_or_else(
        || f64::from_bits(crate::value::TAG_UNDEFINED),
        |run| run(ta, callback, this_arg),
    )
}
static JS_TYPED_ARRAY_SORT_DEFAULT: Hook<
    extern "C" fn(*mut TypedArrayHeader) -> *mut TypedArrayHeader,
> = Hook::empty();
pub(crate) extern "C" fn js_typed_array_sort_default(
    ta: *mut TypedArrayHeader,
) -> *mut TypedArrayHeader {
    JS_TYPED_ARRAY_SORT_DEFAULT
        .get()
        .map_or(std::ptr::null_mut(), |run| run(ta))
}
static JS_TYPED_ARRAY_SORT_WITH_COMPARATOR: Hook<
    extern "C" fn(*mut TypedArrayHeader, *const ClosureHeader) -> *mut TypedArrayHeader,
> = Hook::empty();
pub(crate) extern "C" fn js_typed_array_sort_with_comparator(
    ta: *mut TypedArrayHeader,
    comparator: *const ClosureHeader,
) -> *mut TypedArrayHeader {
    JS_TYPED_ARRAY_SORT_WITH_COMPARATOR
        .get()
        .map_or(std::ptr::null_mut(), |run| run(ta, comparator))
}
static JS_TYPED_ARRAY_SUBARRAY: Hook<
    extern "C" fn(*const TypedArrayHeader, i32, f64, i32, f64) -> *mut TypedArrayHeader,
> = Hook::empty();
pub(crate) extern "C" fn js_typed_array_subarray(
    ta: *const TypedArrayHeader,
    has_begin: i32,
    begin: f64,
    has_end: i32,
    end: f64,
) -> *mut TypedArrayHeader {
    JS_TYPED_ARRAY_SUBARRAY
        .get()
        .map_or(std::ptr::null_mut(), |run| {
            run(ta, has_begin, begin, has_end, end)
        })
}
static JS_TYPED_ARRAY_TO_REVERSED: Hook<
    extern "C" fn(*const TypedArrayHeader) -> *mut TypedArrayHeader,
> = Hook::empty();
pub(crate) extern "C" fn js_typed_array_to_reversed(
    ta: *const TypedArrayHeader,
) -> *mut TypedArrayHeader {
    JS_TYPED_ARRAY_TO_REVERSED
        .get()
        .map_or(std::ptr::null_mut(), |run| run(ta))
}
static JS_TYPED_ARRAY_TO_SORTED_DEFAULT: Hook<
    extern "C" fn(*const TypedArrayHeader) -> *mut TypedArrayHeader,
> = Hook::empty();
pub(crate) extern "C" fn js_typed_array_to_sorted_default(
    ta: *const TypedArrayHeader,
) -> *mut TypedArrayHeader {
    JS_TYPED_ARRAY_TO_SORTED_DEFAULT
        .get()
        .map_or(std::ptr::null_mut(), |run| run(ta))
}
static JS_TYPED_ARRAY_TO_SORTED_WITH_COMPARATOR: Hook<
    extern "C" fn(*const TypedArrayHeader, *const ClosureHeader) -> *mut TypedArrayHeader,
> = Hook::empty();
pub(crate) extern "C" fn js_typed_array_to_sorted_with_comparator(
    ta: *const TypedArrayHeader,
    comparator: *const ClosureHeader,
) -> *mut TypedArrayHeader {
    JS_TYPED_ARRAY_TO_SORTED_WITH_COMPARATOR
        .get()
        .map_or(std::ptr::null_mut(), |run| run(ta, comparator))
}
static JS_TYPED_ARRAY_VIEW: Hook<extern "C" fn(i32, f64, f64, f64) -> *mut TypedArrayHeader> =
    Hook::empty();
pub(crate) extern "C" fn js_typed_array_view(
    kind: i32,
    source: f64,
    offset_value: f64,
    length_value: f64,
) -> *mut TypedArrayHeader {
    JS_TYPED_ARRAY_VIEW.get().map_or_else(
        || crate::family_never::byte_cells_not_installed(),
        |run| run(kind, source, offset_value, length_value),
    )
}
static JS_TYPED_ARRAY_WITH: Hook<
    extern "C" fn(*const TypedArrayHeader, f64, f64) -> *mut TypedArrayHeader,
> = Hook::empty();
pub(crate) extern "C" fn js_typed_array_with(
    ta: *const TypedArrayHeader,
    index: f64,
    value: f64,
) -> *mut TypedArrayHeader {
    JS_TYPED_ARRAY_WITH
        .get()
        .map_or(std::ptr::null_mut(), |run| run(ta, index, value))
}
#[cfg(test)]
static JS_UINT8ARRAY_GET: Hook<extern "C" fn(*const TypedArrayHeader, i32) -> i32> = Hook::empty();
#[cfg(test)]
pub(crate) extern "C" fn js_uint8array_get(target: *const TypedArrayHeader, index: i32) -> i32 {
    JS_UINT8ARRAY_GET.get().map_or(0, |run| run(target, index))
}
#[cfg(test)]
static JS_UINT8ARRAY_SET: Hook<extern "C" fn(*mut TypedArrayHeader, i32, i32) -> ()> =
    Hook::empty();
#[cfg(test)]
pub(crate) extern "C" fn js_uint8array_set(target: *mut TypedArrayHeader, index: i32, value: i32) {
    JS_UINT8ARRAY_SET
        .get()
        .map_or((), |run| run(target, index, value))
}

static PROTOTYPE_CONSTRUCTOR_PATCH: Hook<unsafe fn(u8, usize) -> Option<f64>> = Hook::empty();
pub(crate) unsafe fn prototype_constructor_patch(kind: u8, owner: usize) -> Option<f64> {
    PROTOTYPE_CONSTRUCTOR_PATCH
        .get()
        .and_then(|run| unsafe { run(kind, owner) })
}
static TO_BIGINT_FOR_STORE: Hook<fn(f64) -> f64> = Hook::empty();
pub(crate) fn to_bigint_for_store(value: f64) -> f64 {
    TO_BIGINT_FOR_STORE.get().map_or_else(
        || f64::from_bits(crate::value::TAG_UNDEFINED),
        |run| run(value),
    )
}
static TO_NUMBER: Hook<fn(f64) -> f64> = Hook::empty();
pub fn to_number(raw: f64) -> f64 {
    TO_NUMBER.get().map_or_else(
        || f64::from_bits(crate::value::TAG_UNDEFINED),
        |run| run(raw),
    )
}
pub use crate::byte_cell_support::typed_array_alloc;
type TypedArrayFastIndexGetFn = fn(usize, u8, f64) -> Option<f64>;
static TYPED_ARRAY_FAST_INDEX_GET: Hook<TypedArrayFastIndexGetFn> = Hook::empty();
pub(crate) fn typed_array_fast_index_get(ptr: usize, kind: u8, index: f64) -> Option<f64> {
    TYPED_ARRAY_FAST_INDEX_GET
        .get()
        .and_then(|run| run(ptr, kind, index))
}
type TypedArrayFastIndexSetFn = fn(usize, u8, f64, f64) -> bool;
static TYPED_ARRAY_FAST_INDEX_SET: Hook<TypedArrayFastIndexSetFn> = Hook::empty();
pub(crate) fn typed_array_fast_index_set(ptr: usize, kind: u8, index: f64, value: f64) -> bool {
    TYPED_ARRAY_FAST_INDEX_SET
        .get()
        .is_some_and(|run| run(ptr, kind, index, value))
}
// R-ONE-PROBE: the element helpers for a receiver its caller already admitted.
static TYPED_ARRAY_FAST_INDEX_GET_CELL: Hook<fn(TypedArrayCell, f64) -> Option<f64>> =
    Hook::empty();
pub(crate) fn typed_array_fast_index_get_cell(cell: TypedArrayCell, index: f64) -> Option<f64> {
    TYPED_ARRAY_FAST_INDEX_GET_CELL
        .get()
        .and_then(|run| run(cell, index))
}
static TYPED_ARRAY_FAST_INDEX_SET_CELL: Hook<fn(TypedArrayCell, f64, f64) -> bool> = Hook::empty();
pub(crate) fn typed_array_fast_index_set_cell(
    cell: TypedArrayCell,
    index: f64,
    value: f64,
) -> bool {
    TYPED_ARRAY_FAST_INDEX_SET_CELL
        .get()
        .is_some_and(|run| run(cell, index, value))
}
static TYPED_ARRAY_SET_ELEMENT: Hook<fn(TypedArrayCell, i64, f64)> = Hook::empty();
pub(crate) fn typed_array_set_element(cell: TypedArrayCell, index: i64, value: f64) {
    TYPED_ARRAY_SET_ELEMENT
        .get()
        .map_or((), |run| run(cell, index, value))
}
static TYPED_ARRAY_FROM_SOURCE_RAW_VALUES: Hook<unsafe fn(f64) -> crate::gc::HeldValues> =
    Hook::empty();
pub(crate) unsafe fn typed_array_from_source_raw_values(val: f64) -> crate::gc::HeldValues {
    TYPED_ARRAY_FROM_SOURCE_RAW_VALUES
        .get()
        .map_or_else(crate::gc::HeldValues::new, |run| unsafe { run(val) })
}

/// What `%TypedArray%.from` reads its elements from.
pub(crate) enum TypedArraySource {
    /// An exhausted iterable.
    Values(crate::gc::HeldValues),
    /// An array-like of this length, read index by index between callbacks.
    ArrayLike(u32),
}
static TYPED_ARRAY_FROM_SOURCE: Hook<unsafe fn(f64) -> TypedArraySource> = Hook::empty();
pub(crate) unsafe fn typed_array_from_source(val: f64) -> TypedArraySource {
    TYPED_ARRAY_FROM_SOURCE.get().map_or_else(
        || TypedArraySource::Values(crate::gc::HeldValues::new()),
        |run| unsafe { run(val) },
    )
}

static TYPED_ARRAY_TO_ARRAY: Hook<fn(*const TypedArrayHeader) -> *mut crate::array::ArrayHeader> =
    Hook::empty();
pub(crate) fn typed_array_to_array(ta: *const TypedArrayHeader) -> *mut crate::array::ArrayHeader {
    TYPED_ARRAY_TO_ARRAY
        .get()
        .map_or(std::ptr::null_mut(), |run| run(ta))
}
pub(crate) mod species {
    pub(crate) use super::{prototype_constructor_patch, to_number};
}
pub(crate) mod bigint {
    pub(crate) use super::{coerce_for_kind, to_bigint_for_store};
    pub(crate) use crate::byte_cell_support::{is_bigint_kind, throw_bigint_number_mix};
}
/// `Buffer.prototype`'s member table: a Buffer exists only in a program the
/// typed-array install covers (the `Buffer` identifier, `node:buffer` and every
/// module that births one name it), so an empty slot leaves only `constructor`.
static BUFFER_PROTOTYPE_MEMBERS: Hook<fn(*mut crate::object::ObjectHeader)> = Hook::empty();
pub(crate) fn buffer_prototype_members(proto: *mut crate::object::ObjectHeader) {
    if let Some(install) = BUFFER_PROTOTYPE_MEMBERS.get() {
        install(proto);
    }
}
/// The `[[Get]]` of a `Buffer.prototype` member on a Buffer once the program
/// wrote that prototype (`buffer_dispatch::buffer_written_member`): only a
/// program that builds `Buffer.prototype` can write it, and that program
/// installs this group.
static BUFFER_WRITTEN_MEMBER: Hook<fn(usize, &str) -> Option<crate::value::JSValue>> =
    Hook::empty();
pub(crate) fn buffer_written_member(addr: usize, name: &str) -> Option<crate::value::JSValue> {
    BUFFER_WRITTEN_MEMBER
        .get()
        .and_then(|lookup| lookup(addr, name))
}
/// Canonical `Buffer.prototype` method lookup for unwritten `Buffer.prototype`
/// reads (`b.readUInt8`, `b[k]`): returns the installed `Buffer.prototype`
/// closure without allocating a bound closure per read (#10527).
static BUFFER_PROTOTYPE_METHOD_VALUE: Hook<fn(usize, &str) -> Option<crate::value::JSValue>> =
    Hook::empty();
pub(crate) fn buffer_prototype_method_value(
    addr: usize,
    name: &str,
) -> Option<crate::value::JSValue> {
    BUFFER_PROTOTYPE_METHOD_VALUE
        .get()
        .and_then(|lookup| lookup(addr, name))
}
/// The name dispatch on a Buffer once the program wrote `Buffer.prototype`
/// (`buffer_dispatch::dispatch_buffer_method` behind the shadow bit), same
/// group; an empty slot is the builtin dispatch.
static BUFFER_WRITTEN_DISPATCH: Hook<crate::object::BufferDispatch> = Hook::empty();
pub(crate) fn written_buffer_dispatch() -> crate::object::BufferDispatch {
    BUFFER_WRITTEN_DISPATCH
        .get()
        .unwrap_or(crate::object::dispatch_builtin_buffer_method)
}
/// Method dispatch over Buffers and typed arrays. perry leaves these out only
/// when no byte value can exist (`family_reach`; for wasm
/// `optimized_libs::features`), and a byte cell born under that claim aborts
/// at its birth (`family_never`), so a dispatch that finds its slot empty is
/// a compiler defect.
static BUFFER_DISPATCH: Hook<crate::object::BufferDispatch> = Hook::empty();
static UINT8_DISPATCH: Hook<Uint8Dispatch> = Hook::empty();
static TYPED_ARRAY_PROTO: Hook<fn(*mut crate::object::ObjectHeader)> = Hook::empty();
static TYPED_ARRAY_PROTO_FILL: Hook<fn(crate::object::layout_desc::DeclFill) -> f64> =
    Hook::empty();
/// The base64/hex methods of `Uint8Array.prototype`. The realm holds their
/// functions in every program, and both byte installs fill the slot, so a
/// receiver that passed their brand check finds it filled.
static UINT8_CODEC: Hook<Uint8Codec> = Hook::empty();
type Uint8Codec = unsafe fn(usize, &str, crate::gc::RootedArgs<'_>, bool) -> Option<f64>;
pub(crate) fn uint8_codec() -> Uint8Codec {
    UINT8_CODEC.installed()
}
type Uint8Dispatch = unsafe fn(usize, &str, crate::gc::RootedArgs<'_>) -> Option<f64>;
pub(crate) fn buffer_dispatch() -> crate::object::BufferDispatch {
    BUFFER_DISPATCH.installed()
}
pub(crate) fn uint8_dispatch() -> Uint8Dispatch {
    UINT8_DISPATCH.installed()
}
/// Runs while the realm is built, in every program.
pub(crate) fn typed_array_proto_methods(proto: *mut crate::object::ObjectHeader) {
    // Unit tests have no link step, and `Hook::get`'s fallback there installs
    // every feature before the realm exists.
    #[cfg(test)]
    install_byte_dispatch();
    if let Some(install) = TYPED_ARRAY_PROTO.peek() {
        install(proto);
    }
}
/// Whether `%TypedArray%.prototype` can be born on its declared layout. The
/// realm defines that layout in programs whose features leave the methods out,
/// and those keep an ordinary prototype.
pub(crate) fn typed_array_proto_fill_installed() -> bool {
    #[cfg(test)]
    install_byte_dispatch();
    TYPED_ARRAY_PROTO_FILL.peek().is_some()
}
/// The methods of a `%TypedArray%.prototype` born on its declared layout
/// (R-DECL-FILL); returns `values`, which `@@iterator` is.
pub(crate) fn typed_array_proto_fill(fill: crate::object::layout_desc::DeclFill) -> f64 {
    #[cfg(test)]
    install_byte_dispatch();
    TYPED_ARRAY_PROTO_FILL.installed()(fill)
}
pub(crate) fn install_byte_dispatch() {
    crate::perry_install_once!({
        BUFFER_DISPATCH.set(crate::object::dispatch_installed_buffer_method);
        UINT8_CODEC.set(crate::object::buffer_dispatch::dispatch_builtin_buffer_body);
        UINT8_DISPATCH
            .set(crate::object::typed_array_proto_thunks::dispatch_installed_uint8_method);
        TYPED_ARRAY_PROTO
            .set(crate::object::typed_array_proto_thunks::install_typed_array_proto_methods);
        TYPED_ARRAY_PROTO_FILL
            .set(crate::object::typed_array_proto_thunks::fill_typed_array_proto_methods);
        crate::family_never::installed(crate::family_never::BYTE_DISPATCH);
    });
}
pub(crate) fn install() {
    crate::perry_install_once!({
        crate::object::global_this::member_slots::install_bytes();
        UINT8_CODEC.set(crate::object::buffer_dispatch::dispatch_builtin_buffer_body);
        BUFFER_WRITTEN_MEMBER.set(crate::object::buffer_written_member_lookup);
        BUFFER_PROTOTYPE_METHOD_VALUE
            .set(crate::object::native_module::callable_exports::buffer_prototype_method_value);
        BUFFER_WRITTEN_DISPATCH.set(crate::object::dispatch_written_buffer_lookup);
        BUFFER_PROTOTYPE_MEMBERS
            .set(crate::object::native_module::callable_exports::install_buffer_prototype_members);
        COERCE_FOR_KIND.set(crate::typedarray::bigint::coerce_for_kind);
        FORMAT_TYPED_ARRAY.set(crate::typedarray::format_typed_array_at_depth);
        #[cfg(test)]
        JS_NATIVE_MEMORY_COPY.set(crate::typedarray::js_native_memory_copy);
        #[cfg(test)]
        JS_NATIVE_MEMORY_FILL_U32.set(crate::typedarray::js_native_memory_fill_u32);
        JS_TYPED_ARRAY_AT.set(crate::typedarray::js_typed_array_at);
        JS_TYPED_ARRAY_COPY_WITHIN.set(crate::typedarray::js_typed_array_copy_within);
        JS_TYPED_ARRAY_EVERY.set(crate::typedarray::typed_array_every_this);
        JS_TYPED_ARRAY_FILL.set(crate::typedarray::js_typed_array_fill);
        JS_TYPED_ARRAY_FILTER.set(crate::typedarray::typed_array_filter_this);
        JS_TYPED_ARRAY_FIND.set(crate::typedarray::typed_array_find_this);
        JS_TYPED_ARRAY_FIND_INDEX.set(crate::typedarray::typed_array_find_index_this);
        JS_TYPED_ARRAY_FIND_LAST.set(crate::typedarray::typed_array_find_last_this);
        JS_TYPED_ARRAY_FIND_LAST_INDEX.set(crate::typedarray::typed_array_find_last_index_this);
        JS_TYPED_ARRAY_FOR_EACH.set(crate::typedarray::typed_array_for_each_this);
        JS_TYPED_ARRAY_GET.set(crate::typedarray::js_typed_array_get);
        JS_TYPED_ARRAY_INDEX_GET_DYNAMIC.set(crate::typedarray::js_typed_array_index_get_dynamic);
        JS_TYPED_ARRAY_INDEX_SET_DYNAMIC
            .set(crate::typedarray_props::js_typed_array_index_set_dynamic);
        JS_TYPED_ARRAY_JOIN.set(crate::typedarray::js_typed_array_join);
        JS_TYPED_ARRAY_JOIN_VALUE.set(crate::typedarray::js_typed_array_join_value);
        JS_TYPED_ARRAY_LENGTH.set(crate::typedarray::js_typed_array_length);
        JS_TYPED_ARRAY_MAP.set(crate::typedarray::typed_array_map_this);
        JS_TYPED_ARRAY_NEW.set(crate::typedarray::js_typed_array_new);
        JS_TYPED_ARRAY_NEW_EMPTY.set(crate::typedarray::js_typed_array_new_empty);
        JS_TYPED_ARRAY_NEW_FROM_ARRAY.set(crate::typedarray::js_typed_array_new_from_array);
        JS_TYPED_ARRAY_REDUCE.set(crate::typedarray::js_typed_array_reduce);
        JS_TYPED_ARRAY_REDUCE_RIGHT.set(crate::typedarray::js_typed_array_reduce_right);
        JS_TYPED_ARRAY_REVERSE.set(crate::typedarray::js_typed_array_reverse);
        JS_TYPED_ARRAY_SET.set(crate::typedarray::js_typed_array_set);
        JS_TYPED_ARRAY_SET_FROM.set(crate::typedarray::js_typed_array_set_from);
        JS_TYPED_ARRAY_SLICE.set(crate::typedarray::js_typed_array_slice);
        JS_TYPED_ARRAY_SOME.set(crate::typedarray::typed_array_some_this);
        JS_TYPED_ARRAY_SORT_DEFAULT.set(crate::typedarray::js_typed_array_sort_default);
        JS_TYPED_ARRAY_SORT_WITH_COMPARATOR
            .set(crate::typedarray::js_typed_array_sort_with_comparator);
        JS_TYPED_ARRAY_SUBARRAY.set(crate::typedarray::js_typed_array_subarray);
        JS_TYPED_ARRAY_TO_REVERSED.set(crate::typedarray::js_typed_array_to_reversed);
        JS_TYPED_ARRAY_TO_SORTED_DEFAULT.set(crate::typedarray::js_typed_array_to_sorted_default);
        JS_TYPED_ARRAY_TO_SORTED_WITH_COMPARATOR
            .set(crate::typedarray::js_typed_array_to_sorted_with_comparator);
        JS_TYPED_ARRAY_VIEW.set(crate::typedarray_view::js_typed_array_view);
        JS_TYPED_ARRAY_WITH.set(crate::typedarray::js_typed_array_with);
        #[cfg(test)]
        JS_UINT8ARRAY_GET.set(crate::typedarray::js_uint8array_get);
        #[cfg(test)]
        JS_UINT8ARRAY_SET.set(crate::typedarray::js_uint8array_set);
        PROTOTYPE_CONSTRUCTOR_PATCH.set(crate::typedarray::species::prototype_constructor_patch);
        TO_BIGINT_FOR_STORE.set(crate::typedarray::bigint::to_bigint_for_store);
        TO_NUMBER.set(crate::typedarray::species::to_number);
        TYPED_ARRAY_FAST_INDEX_GET.set(crate::typedarray::typed_array_fast_index_get);
        TYPED_ARRAY_FAST_INDEX_SET.set(crate::typedarray::typed_array_fast_index_set);
        TYPED_ARRAY_FAST_INDEX_GET_CELL.set(crate::typedarray::typed_array_fast_index_get_cell);
        TYPED_ARRAY_FAST_INDEX_SET_CELL.set(crate::typedarray::typed_array_fast_index_set_cell);
        TYPED_ARRAY_SET_ELEMENT.set(crate::typedarray::typed_array_set_element);
        TYPED_ARRAY_FROM_SOURCE_RAW_VALUES
            .set(crate::typedarray::typed_array_from_source_raw_values);
        TYPED_ARRAY_FROM_SOURCE.set(crate::typedarray::typed_array_from_source);
        TYPED_ARRAY_TO_ARRAY.set(crate::typedarray::typed_array_to_array);
        TYPED_ARRAY_METHOD_DISPATCH
            .set(crate::object::native_call_method::typed_array_method_tower);
        crate::family_never::installed(crate::family_never::TYPED_ARRAY);
    });
}
type TypedArrayMethodDispatchFn =
    unsafe fn(*mut TypedArrayHeader, &str, crate::gc::RootedArgs<'_>) -> Option<f64>;
/// The name dispatch of a `%TypedArray%.prototype` method on a typed array
/// (`native_call_method::typed_array::typed_array_method_tower`). The tower
/// and every operation it names are members of this group, so the
/// always-linked callers reach it through this slot. They hold a typed array,
/// and a typed array exists only in a program whose typed-array group is
/// installed (`family_reach` decides the install, and a byte cell born
/// without it aborts at its birth: `family_never`), so an empty slot is the
/// never arm: it aborts, it does not answer.
///
/// Declared after `install` (and filled on the last line of its block) so
/// that no line above moves: see `family_never`.
static TYPED_ARRAY_METHOD_DISPATCH: Hook<TypedArrayMethodDispatchFn> = Hook::empty();
/// # Safety
/// `ta` is a live typed array; the caller keeps it alive.
#[inline(never)]
pub(crate) unsafe fn dispatch_typed_array_method(
    ta: *mut TypedArrayHeader,
    method_name: &str,
    args: crate::gc::RootedArgs<'_>,
) -> Option<f64> {
    match TYPED_ARRAY_METHOD_DISPATCH.get() {
        Some(tower) => tower(ta, method_name, args),
        None => crate::family_never::byte_cells_not_installed(),
    }
}
