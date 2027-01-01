//! Array allocation primitives.
use super::*;
use crate::arena::arena_alloc_gc;
use std::ptr;

#[cold]
fn throw_invalid_array_length() -> ! {
    let bytes = b"Invalid array length";
    let msg = crate::string::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::range_error(msg))
}

/// Throw the `RangeError: Invalid array length` raised by `ArraySetLength`
/// when `ToUint32(value) !== ToNumber(value)` (a fractional / out-of-range
/// length). Does not return.
pub(crate) fn array_length_range_error() -> ! {
    throw_invalid_array_length()
}

pub(crate) fn array_length_from_number_or_throw(number: f64) -> u32 {
    if number.is_finite() && number >= 0.0 && number <= u32::MAX as f64 && number.trunc() == number
    {
        number as u32
    } else {
        throw_invalid_array_length()
    }
}

pub(crate) fn array_length_from_property_value_or_throw(value: f64) -> u32 {
    if (value.to_bits() & 0x7FFF_0000_0000_0000) < 0x7FF9_0000_0000_0000 {
        return array_length_from_number_or_throw(crate::builtins::js_number_coerce(value));
    }
    // 10.4.2.4 ArraySetLength steps 3-5: newLen = ToUint32( Desc.[[Value]] ) and
    // numberLen = ToNumber( Desc.[[Value]] ) convert the value TWICE (an object's
    // valueOf runs twice); a RangeError unless newLen == numberLen. The Number
    // fast path above converts nothing and adds no call.
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let number = crate::builtins::js_number_coerce(value.get_nanbox_f64());
    let again = crate::builtins::js_number_coerce(value.get_nanbox_f64());
    let new_len = if number.is_finite() {
        number.trunc().rem_euclid(4_294_967_296.0)
    } else {
        0.0
    };
    if new_len != again {
        throw_invalid_array_length()
    }
    new_len as u32
}

/// RULE 3 (single-path object model, `object/shape_rule3.rs`): an
/// `ArrayHeader`'s `capacity` occupies payload `+4`, the word the emitted
/// property-read path loads and compares against a cached ShapeId. A capacity
/// at or above `SHAPE_ID_BASE` would be indistinguishable from shape #1.
///
/// Rejected with the same `RangeError: Invalid array length` an out-of-range
/// `length` already raises, and BEFORE any memory is reserved. The bound is
/// 2^31-1 ELEMENTS — a dense backing block of 16 GiB — and is not reachable
/// through `new Array(n)`, which stops materialising holes at one million
/// (`js_array_constructor_single`) and represents a larger fresh array as a
/// logical length over a small store. Reaching it requires actually writing
/// 2^31 live elements.
///
/// The binding bound is tighter: [`ARRAY_MAX_CAPACITY`], the largest backing
/// store whose allocation size fits `GcHeader::size`.
#[inline]
#[must_use]
pub(crate) fn array_capacity_or_throw(capacity: u32) -> u32 {
    if capacity > ARRAY_MAX_CAPACITY {
        throw_invalid_array_length()
    }
    capacity
}

/// The largest number of physical element slots one array allocation holds.
///
/// `GcHeader::size` is a `u32` and records the whole allocation (GC header,
/// `ArrayHeader`, slots). The element base is derived from it
/// (`storage::array_front_offset`), in the runtime and in emitted code, so a
/// backing store whose size does not fit would address the wrong memory. Such
/// a request raises `RangeError: Invalid array length` before any memory is
/// reserved (`header::array_byte_size`), as node does for an array it cannot
/// hold. The capacity (logical slots plus any named-property reserve) is at
/// most 536 870 907 elements, a 4 GiB block.
pub(crate) const ARRAY_MAX_CAPACITY: u32 =
    ((u32::MAX as usize - crate::gc::GC_HEADER_SIZE - std::mem::size_of::<ArrayHeader>())
        / std::mem::size_of::<f64>()) as u32;

const _: () = assert!(ARRAY_MAX_CAPACITY <= crate::object::shape_rule3::MAX_PLUS_FOUR_WORD);

/// Consume the allocator birth proof instead of reclassifying a receiver.
/// Every caller just allocated GC_TYPE_ARRAY; the allocator resets _reserved
/// (including on a recycled address), and no element-shape/mask record exists.
/// Caller-owned reserve bits may already be set and must remain intact.
/// `raw_f64` requires an empty numeric producer; `all_ptr` requires the same
/// initialized-prefix contract as js_array_alloc_pointer_elements. Literal
/// producers publish their immediate stores before any subsequent safepoint.
#[inline(always)]
pub(super) unsafe fn initialize_fresh_array_layout(
    arr: *mut ArrayHeader,
    raw_f64: bool,
    all_ptr: bool,
) {
    debug_assert!(!raw_f64 || !all_ptr);
    use crate::gc::{
        GC_ARRAY_RAW_F64_LAYOUT, GC_LAYOUT_ALL_POINTERS, GC_LAYOUT_POINTER_FREE,
        GC_LAYOUT_SIDE_MASK,
    };
    let layout = if all_ptr {
        GC_LAYOUT_SIDE_MASK | GC_LAYOUT_ALL_POINTERS
    } else {
        GC_LAYOUT_POINTER_FREE
    };
    install_birth_layout(
        arr,
        layout | if raw_f64 { GC_ARRAY_RAW_F64_LAYOUT } else { 0 },
    );
}

/// Publish the birth layout word of a fresh array.
#[inline(always)]
pub(super) unsafe fn install_birth_layout(arr: *mut ArrayHeader, layout: u16) {
    use crate::gc::{
        GC_ARRAY_ELEMENT_SHAPE, GC_ARRAY_RAW_F64_HOLES, GC_ARRAY_RAW_F64_LAYOUT,
        GC_LAYOUT_ALL_POINTERS, GC_LAYOUT_STATE_MASK,
    };
    let header = (arr as *mut u8).sub(crate::gc::GC_HEADER_SIZE) as *mut crate::gc::GcHeader;
    debug_assert!(crate::gc_type_is_array!((*header).obj_type));
    debug_assert_eq!(
        (*header)._reserved
            & (GC_LAYOUT_STATE_MASK
                | GC_LAYOUT_ALL_POINTERS
                | GC_ARRAY_ELEMENT_SHAPE
                | GC_ARRAY_RAW_F64_LAYOUT
                | GC_ARRAY_RAW_F64_HOLES),
        0
    );
    // GC_STORE_AUDIT(POINTER_FREE): scalar birth-layout bits in the fresh,
    // unpublished header; no existing layout record or remembered edge changes.
    (*header)._reserved |= layout;
}

/// The elements of an array born with room for exactly `capacity` elements
/// (`array_byte_size(capacity)`): with no front reserve the payload ends where
/// the capacity does, so they start right behind the header.
/// [`crate::array::array_elements_ptr`] gives the same address from the size
/// word of the header, which the birth has only just stored: every element
/// store would wait for that load.
///
/// # Safety
/// `ptr` is a just-born, unpublished array whose size and `capacity` are set
/// and whose storage was requested without a front reserve.
#[inline(always)]
unsafe fn newborn_elements(ptr: *mut ArrayHeader) -> *mut u64 {
    debug_assert_eq!(crate::array::array_front_offset(ptr), 0);
    ptr.add(1).cast()
}

/// Write the hole into all `n` slots of a just-born array; `n` is at least
/// [`MIN_ARRAY_CAPACITY`]. The first and the last block are written whatever
/// `n` is (they overlap below two blocks), then the blocks between them. A
/// loop over the slots ends at a different branch for every length; here
/// lengths up to two blocks take no loop at all.
///
/// # Safety
/// `elements` are the `n` slots of an array nothing references yet.
#[inline(always)]
unsafe fn fill_newborn_with_holes(elements: *mut u64, n: usize) {
    const BLOCK: usize = MIN_ARRAY_CAPACITY as usize;
    debug_assert!(n >= BLOCK);
    // GC_STORE_AUDIT(INIT): a just-allocated array nothing references yet,
    // written with a non-pointer sentinel: no old value, no edge, no barrier.
    let block = |at: usize| {
        let to = elements.add(at).cast::<[u64; BLOCK]>();
        to.write([crate::value::TAG_HOLE; BLOCK]);
    };
    block(0);
    block(n - BLOCK);
    let mut at = BLOCK;
    while at + BLOCK < n {
        block(at);
        at += BLOCK;
    }
}

crate::cteval!(pure);
/// Allocate a new array with the given initial capacity
#[unsafe(no_mangle)]
pub extern "C" fn js_array_alloc(capacity: u32) -> *mut ArrayHeader {
    // Use at least MIN_ARRAY_CAPACITY to reduce reallocations for growing arrays
    let actual_capacity = array_capacity_or_throw(capacity.max(MIN_ARRAY_CAPACITY));
    let ptr = arena_alloc_gc(
        array_byte_size(actual_capacity as usize),
        8,
        crate::gc::GC_TYPE_ARRAY,
    ) as *mut ArrayHeader;

    unsafe {
        // Initialize header
        (*ptr).length = 0;
        (*ptr).capacity = actual_capacity;
        (*ptr).named = std::ptr::null_mut();
        (*ptr).ek_prefix = 0;
        (*ptr).ek_kind = 0;
        // HOLE-initialize the whole capacity so the unused [length, capacity)
        // slack never holds stale arena bits that the whole-heap from-space
        // scan misreads as live from-space pointers.
        // No front reserve: the size is `array_byte_size(actual_capacity)`.
        fill_newborn_with_holes(newborn_elements(ptr), actual_capacity as usize);
        initialize_fresh_array_layout(ptr, true, false);
    }

    ptr
}

/// Allocate a fresh array born with an inline named-property reserve
/// (`named_props.rs`): physical slots `0..=keys` are held back for the header
/// word and the key set's values, so `capacity` logical slots follow them and
/// `array_front_offset` equals the reserve from birth. Regex exec results use
/// this so installing `index`/`input`/`groups` is a handful of slot stores
/// with no allocation. Values start `undefined`, so a collection before the
/// install sees only non-pointers. The element layout starts
/// `GC_LAYOUT_UNKNOWN` (tag-scanned), which is right for the pointer-bearing
/// payloads those producers store.
#[cfg(feature = "regex-engine")]
pub(crate) fn js_array_alloc_named_props_reserved(
    capacity: u32,
    set: crate::array::NamedPropertyKeys,
) -> *mut ArrayHeader {
    let scope = crate::gc::RuntimeHandleScope::new();
    let array = scope.root_raw_mut_ptr(js_array_alloc_tag_scanned(capacity));
    unsafe {
        let (named, array) = array.across_mut::<ArrayHeader, _>(|| {
            crate::object::layout_desc::perry_alloc_layout(match set {
                crate::array::NamedPropertyKeys::ExecResult => {
                    crate::object::runtime_layouts::REGEX_EXEC_NAMED::desc()
                }
                crate::array::NamedPropertyKeys::ExecResultIndices => {
                    crate::object::runtime_layouts::REGEX_EXEC_INDICES_NAMED::desc()
                }
                crate::array::NamedPropertyKeys::IndicesGroups => {
                    crate::object::runtime_layouts::REGEX_INDICES_GROUPS_NAMED::desc()
                }
            })
        });
        super::named_props::publish_named(array, named);
        array
    }
}

/// A fresh array whose element layout is born tag-scanned
/// (`GC_LAYOUT_UNKNOWN`, the zero layout state of a fresh header): the caller
/// writes value words of any kind into `[0, n)` and publishes `length = n`, in
/// either order: a slot holds the hole until then. If something allocates in
/// between, each store owes a newborn slot's barrier. No layout rebuild.
pub(crate) fn js_array_alloc_tag_scanned(capacity: u32) -> *mut ArrayHeader {
    let actual_capacity = array_capacity_or_throw(capacity.max(MIN_ARRAY_CAPACITY));
    let ptr = arena_alloc_gc(
        array_byte_size(actual_capacity as usize),
        8,
        crate::gc::GC_TYPE_ARRAY,
    ) as *mut ArrayHeader;
    unsafe {
        (*ptr).length = 0;
        (*ptr).capacity = actual_capacity;
        (*ptr).named = std::ptr::null_mut();
        (*ptr).ek_prefix = 0;
        (*ptr).ek_kind = 0;
        fill_fresh_capacity_with_holes(ptr);
    }
    ptr
}

/// [`js_array_alloc_tag_scanned`] through the birth that cannot collect
/// (`arena_alloc_gc_no_collect`): null on a refusal, and nothing has collected
/// then either. The capacity is NOT filled: the caller writes its prefix and
/// fills the rest with [`fill_capacity_with_holes_from`] before anything can
/// allocate or collect.
#[inline(always)]
pub(crate) fn js_array_try_alloc_tag_scanned_unfilled(capacity: u32) -> *mut ArrayHeader {
    let actual_capacity = array_capacity_or_throw(capacity.max(MIN_ARRAY_CAPACITY));
    let ptr = crate::arena::arena_alloc_gc_no_collect(
        array_byte_size(actual_capacity as usize),
        8,
        crate::gc::GC_TYPE_ARRAY,
    ) as *mut ArrayHeader;
    if ptr.is_null() {
        return ptr;
    }
    unsafe {
        (*ptr).length = 0;
        (*ptr).capacity = actual_capacity;
        (*ptr).named = std::ptr::null_mut();
        (*ptr).ek_prefix = 0;
        (*ptr).ek_kind = 0;
    }
    ptr
}

/// Fills elements `from..capacity` of a just-born array with the hole.
///
/// # Safety
/// `ptr` is a fresh array nothing else references yet.
#[inline(always)]
pub(crate) unsafe fn fill_capacity_with_holes_from(ptr: *mut ArrayHeader, from: u32) {
    // No front reserve: every caller's array comes from
    // `js_array_try_alloc_tag_scanned_unfilled` or `js_array_alloc_tag_scanned`,
    // which ask for `array_byte_size(capacity)`.
    let elements = newborn_elements(ptr);
    for i in from as usize..(*ptr).capacity as usize {
        // GC_STORE_AUDIT(INIT): a just-allocated array nothing references yet,
        // written with a non-pointer sentinel: no old value, no edge, no barrier.
        // Volatile, or the loop becomes a call to `memset_pattern16`, which
        // costs more than the few slots a copy leaves over.
        elements.add(i).write_volatile(crate::value::TAG_HOLE);
    }
}

/// Allocate a fresh array whose initialized prefix is known to contain only
/// heap pointers. Runtime producers such as `String.prototype.split` use this
/// instead of starting as a raw-f64 array and immediately invalidating that
/// representation on their first string store.
///
/// The caller must grow `length` only after writing each pointer slot. That
/// keeps the all-pointer layout precise if allocation triggers a collection
/// while the result is being materialized.
pub(crate) fn js_array_alloc_pointer_elements(capacity: u32) -> *mut ArrayHeader {
    let actual_capacity = array_capacity_or_throw(capacity.max(MIN_ARRAY_CAPACITY));
    let ptr = arena_alloc_gc(
        array_byte_size(actual_capacity as usize),
        8,
        crate::gc::GC_TYPE_ARRAY,
    ) as *mut ArrayHeader;

    unsafe {
        (*ptr).length = 0;
        (*ptr).capacity = actual_capacity;
        (*ptr).named = std::ptr::null_mut();
        (*ptr).ek_prefix = 0;
        (*ptr).ek_kind = 0;
        // The caller writes a slot before it publishes the length that
        // covers it, so every slot it does not reach stays a hole.
        fill_fresh_capacity_with_holes(ptr);
        initialize_fresh_array_layout(ptr, false, true);
    }

    ptr
}

/// A realm array birth. Its layout word is the one
/// `perry_abi::realm_header::array_reserved` derives from the declared element
/// kind; the realm manifest producer and the image emitter derive the same
/// word, and no birth claims the raw-f64 representation (that is the generic
/// `[]` allocator's guess at future numeric pushes, not a declared fact).
///
/// The array is empty with `capacity` hole slots. For `Pointers` the caller
/// writes each slot before it publishes the length that covers it, as for
/// [`js_array_alloc_pointer_elements`]. Integrity is a transition after the
/// birth (`js_object_freeze`), not a birth bit. Inlined so the declared kind
/// and arena of each birth site fold into its word.
#[inline]
pub fn realm_array_alloc(
    capacity: u32,
    elements: perry_abi::realm_header::ArrayElements,
    longlived: bool,
) -> *mut ArrayHeader {
    let actual_capacity = array_capacity_or_throw(capacity.max(MIN_ARRAY_CAPACITY));
    let size = array_byte_size(actual_capacity as usize);
    let ptr = if longlived {
        crate::arena::arena_alloc_gc_longlived(size, 8, crate::gc::GC_TYPE_ARRAY)
    } else {
        arena_alloc_gc(size, 8, crate::gc::GC_TYPE_ARRAY)
    } as *mut ArrayHeader;
    unsafe {
        (*ptr).length = 0;
        (*ptr).capacity = actual_capacity;
        (*ptr).named = std::ptr::null_mut();
        (*ptr).ek_prefix = 0;
        (*ptr).ek_kind = 0;
        fill_fresh_capacity_with_holes(ptr);
        install_birth_layout(
            ptr,
            perry_abi::realm_header::array_reserved(
                elements,
                perry_abi::realm_header::Integrity::Extensible,
            ),
        );
    }
    ptr
}

/// A realm array of strings: a `Pointers` birth whatever the count, filled
/// in order, each slot written before the length that covers it.
pub fn realm_string_array(items: &[&str], longlived: bool) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let arr = scope.root_raw_mut_ptr(realm_array_alloc(
        items.len() as u32,
        perry_abi::realm_header::ArrayElements::Pointers,
        longlived,
    ));
    for item in items {
        let bytes = item.as_bytes();
        let string = scope.root_string_ptr(if longlived {
            crate::string::js_string_from_bytes_longlived(bytes.as_ptr(), bytes.len() as u32)
        } else {
            crate::string::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32)
        });
        let pushed = arr.with_mut_ptr(|arr| {
            string.with_mut_ptr(|string| {
                let pushed =
                    crate::array::js_array_push(arr, crate::value::JSValue::string_ptr(string));
                // The birth reserved a slot for every item.
                debug_assert_eq!(pushed, arr);
                pushed
            })
        });
        arr.set_raw_mut_ptr(pushed);
    }
    arr.with_mut_ptr(|arr: *mut ArrayHeader| {
        f64::from_bits(crate::value::JSValue::array_ptr(arr).bits())
    })
}

/// Allocate storage for an independently owned canonical key list. These
/// lists never grow, so no minimum-capacity reserve or initialized slack is
/// needed. The caller fills every slot before publishing length and records
/// old-to-young barriers if a large allocation is born in old generation.
/// Write `TAG_HOLE` into every slot of a just-allocated array's capacity.
///
/// `[length, capacity)` is hole-filled on every array
/// (`array_truncate_length`), and arena memory can hold stale bits, so a
/// caller that fills only a prefix leaves holes, never garbage, behind it.
///
/// # Safety
/// `ptr` is a just-allocated, unpublished GC_TYPE_ARRAY whose `capacity` is set.
unsafe fn fill_fresh_capacity_with_holes(ptr: *mut ArrayHeader) {
    let elements = crate::array::array_elements_ptr(ptr as *const ArrayHeader);
    for i in 0..(*ptr).capacity as usize {
        // GC_STORE_AUDIT(INIT): a just-allocated array nothing references yet,
        // written with a non-pointer sentinel: no old value, no edge, no barrier.
        std::ptr::write(elements.add(i), crate::value::TAG_HOLE);
    }
}

pub(crate) fn js_array_alloc_key_list(capacity: u32, all_ptr: bool) -> *mut ArrayHeader {
    alloc_key_list(capacity, all_ptr, false, false)
}

/// An owned key list with a traced attributes reserve.
pub(crate) fn js_array_alloc_key_list_reserved(capacity: u32, all_ptr: bool) -> *mut ArrayHeader {
    alloc_key_list(capacity, all_ptr, true, false)
}

/// I3: canonical backings are old from birth and never relocate. This is a
/// movement pin, not a root: a full trace still reclaims an unreachable list.
pub(crate) fn js_array_alloc_canonical_keys(
    capacity: u32,
    all_ptr: bool,
    with_attrs: bool,
) -> *mut ArrayHeader {
    alloc_key_list(capacity, all_ptr, with_attrs, true)
}

fn alloc_key_list(
    capacity: u32,
    all_ptr: bool,
    with_attrs: bool,
    canonical: bool,
) -> *mut ArrayHeader {
    let capacity = array_capacity_or_throw(capacity);
    let reserve = if with_attrs {
        crate::object::key_attrs::KEYS_ATTRS_FRONT_SLOTS
    } else {
        0
    };
    let bytes = array_byte_size(capacity as usize + reserve);
    let ptr = if canonical {
        // Layout metadata, not an ECMAScript object: born with no realm.
        crate::arena::arena_alloc_gc_realmless(bytes, 8, crate::gc::GC_TYPE_ARRAY, true)
    } else {
        arena_alloc_gc(bytes, 8, crate::gc::GC_TYPE_ARRAY)
    } as *mut ArrayHeader;
    unsafe {
        (*ptr).length = 0;
        (*ptr).capacity = capacity;
        (*ptr).named = std::ptr::null_mut();
        (*ptr).ek_prefix = 0;
        (*ptr).ek_kind = 0;
        let header = crate::gc::header_from_trusted_user_ptr(ptr.cast()).cast_mut();
        if canonical {
            #[cfg(perry_gc_instruments)]
            crate::arena::alloc_life::shape_shared(header);
            (*header).gc_flags |= crate::gc::GC_FLAG_SHAPE_SHARED;
        }
        if with_attrs {
            (*header)._reserved |= crate::gc::GC_ARRAY_KEY_ATTRS;
            // GC_STORE_AUDIT(INIT): unpublished reserve, initialized to a non-pointer.
            std::ptr::write(ptr.add(1) as *mut u64, crate::value::TAG_HOLE);
        }
        fill_fresh_capacity_with_holes(ptr);
        initialize_fresh_array_layout(ptr, false, all_ptr);
        debug_assert_eq!(crate::array::array_front_offset(ptr), reserve);
    }
    ptr
}

/// Create a new empty array (convenience alias for `js_array_alloc(0)`).
/// Used by perry-ui audio code.
#[unsafe(no_mangle)]
pub extern "C" fn js_array_create() -> i64 {
    js_array_alloc(0) as i64
}

/// Allocate a new array with the given capacity AND set length = capacity.
/// Used for `new Array(n)` which in JavaScript creates an array with length n.
/// Reachable slots (`0..capacity`) are initialized to TAG_HOLE — a sentinel
/// distinct from TAG_UNDEFINED so the `in` operator and `Object.keys` can
/// distinguish a never-written slot from one explicitly set to `undefined`.
/// Reads via `js_array_get_f64` translate TAG_HOLE → TAG_UNDEFINED so the
/// sentinel never leaks to user code (matches issue #323).
/// Slots beyond `capacity` (up to `actual_capacity`) are unreachable through
/// the bounds-checked accessor, so they're left as-is.
///
/// Caveat: keys-arrays built by `js_object_alloc` (via shape) and one-shot
/// scratch arrays where the caller is about to overwrite every slot pay a
/// tiny init cost here; the alternative — a separate uninitialized variant —
/// would silently re-introduce the issue #323 bug class for any future caller
/// that forgets to overwrite.
#[unsafe(no_mangle)]
pub extern "C" fn js_array_alloc_with_length(capacity: u32) -> *mut ArrayHeader {
    let capacity = array_capacity_or_throw(capacity);
    let actual_capacity = capacity.max(MIN_ARRAY_CAPACITY);
    let ptr = arena_alloc_gc(
        array_byte_size(actual_capacity as usize),
        8,
        crate::gc::GC_TYPE_ARRAY,
    ) as *mut ArrayHeader;

    unsafe {
        (*ptr).length = capacity; // Set length = requested capacity
        (*ptr).capacity = actual_capacity;
        (*ptr).named = std::ptr::null_mut();
        (*ptr).ek_prefix = 0;
        (*ptr).ek_kind = 0;
        // No front reserve: the size is `array_byte_size(actual_capacity)`.
        // The whole capacity: `[length, capacity)` is hole-filled on every
        // array (`array_truncate_length`).
        fill_newborn_with_holes(newborn_elements(ptr), actual_capacity as usize);
        initialize_fresh_array_layout(ptr, false, false);
    }

    ptr
}

/// Allocate an exact-sized holey array for runtime-owned side storage.
///
/// Unlike [`js_array_alloc_with_length`], this does not add
/// [`MIN_ARRAY_CAPACITY`] growth headroom. Callers must know their final width;
/// the spill buffer used by JSON tape materialization does, and padding every
/// parsed object to the minimum side slots could dominate the object itself.
pub(crate) fn js_array_alloc_with_length_exact(capacity: u32) -> *mut ArrayHeader {
    let capacity = array_capacity_or_throw(capacity);
    let ptr = arena_alloc_gc(
        array_byte_size(capacity as usize),
        8,
        crate::gc::GC_TYPE_ARRAY,
    ) as *mut ArrayHeader;

    unsafe {
        (*ptr).length = capacity;
        (*ptr).capacity = capacity;
        (*ptr).named = std::ptr::null_mut();
        (*ptr).ek_prefix = 0;
        (*ptr).ek_kind = 0;
        // No front reserve: the size is `array_byte_size(capacity)`.
        let elements_ptr = newborn_elements(ptr);
        for i in 0..capacity as usize {
            // GC_STORE_AUDIT(POINTER_FREE): TAG_HOLE is a non-pointer sentinel for fresh array slots.
            std::ptr::write(elements_ptr.add(i), crate::value::TAG_HOLE);
        }
        initialize_fresh_array_layout(ptr, false, false);
    }

    ptr
}

/// Runtime path for `Array(value)` / `new Array(value)`.
///
/// A single Number argument is interpreted as an array length and must be a
/// finite uint32. Any other single argument is stored as element 0.
#[unsafe(no_mangle)]
pub extern "C" fn js_array_constructor_single(value: f64) -> *mut ArrayHeader {
    if let Some(number) = value_bits_to_number(value.to_bits()) {
        let length = array_length_from_number_or_throw(number);
        // ArrayCreate records the requested uint32 length; it does not require
        // a dense backing store for every hole.  Allocating `new Array(2^32-1)`
        // as one contiguous element buffer tried to reserve roughly 32 GiB and
        // either hung or exhausted the process.  Keep ordinary-sized arrays
        // dense, but represent a large fresh holey array exactly like a later
        // sparse length extension: a small backing store plus the full logical
        // length. Indexed reads already treat `index >= capacity` as a hole.
        // wpfacts admits a proven element read only up to the same bound.
        let arr = if length > perry_abi::MAX_FRESH_DENSE_ARRAY_LENGTH {
            let arr = js_array_alloc(0);
            unsafe {
                (*arr).length = length;
                // The empty birth carries the dense raw-f64 claim (vacuously
                // true at length 0). With a length over the 16-slot store it
                // is false: its readers (the message serializer's bulk copy,
                // the guarded numeric element read) take `length` raw slots.
                clear_array_numeric_layout(arr);
            }
            arr
        } else {
            js_array_alloc_with_length(length)
        };
        if length > 0 {
            // #6011: user-facing `new Array(n)` — every slot is TAG_HOLE, so
            // the raw-f64-or-holes invariant holds by construction and the
            // packed-f64 range-loop guard can skip its verify walk. This is
            // the ONLY `js_array_alloc_with_length` caller that may mark:
            // internal callers (shape keys arrays, sort scratch, …)
            // direct-write slots without the layout-noting store helpers.
            unsafe { mark_array_raw_f64_holes_fresh(arr) };
        }
        return arr;
    }

    let scope = crate::gc::RuntimeHandleScope::new();
    let value_handle = scope.root_nanbox_f64(value);
    let arr = js_array_alloc(1);
    unsafe {
        (*arr).length = 1;
        let value = value_handle.get_nanbox_f64();
        note_array_slot(arr, 0, value.to_bits());
    }
    arr
}

/// Allocate a new array with `length == capacity == capacity` in the
/// **longlived arena** (issue #179). Used to build the shape-cache
/// `keys_array` backing storage, which is cache-resident for the life
/// of the thread and anchored by `scan_shape_cache_roots`.
///
/// Caller fills element slots immediately via direct writes (same
/// contract as `js_array_alloc_with_length`). Uses exact capacity — no
/// `MIN_ARRAY_CAPACITY` padding — because keys arrays never grow
/// (shapes are immutable once built).
#[unsafe(no_mangle)]
pub extern "C" fn js_array_alloc_with_length_longlived(capacity: u32) -> *mut ArrayHeader {
    let capacity = array_capacity_or_throw(capacity);
    let ptr = crate::arena::arena_alloc_gc_longlived(
        array_byte_size(capacity as usize),
        8,
        crate::gc::GC_TYPE_ARRAY,
    ) as *mut ArrayHeader;

    unsafe {
        (*ptr).length = capacity;
        (*ptr).capacity = capacity;
        (*ptr).named = std::ptr::null_mut();
        (*ptr).ek_prefix = 0;
        (*ptr).ek_kind = 0;
        initialize_fresh_array_layout(ptr, false, false);
    }

    ptr
}

/// Allocate and initialize an array from a list of f64 values
#[unsafe(no_mangle)]
pub extern "C" fn js_array_from_f64(elements: *const f64, count: u32) -> *mut ArrayHeader {
    let arr = js_array_alloc(count);
    unsafe {
        (*arr).length = count;
        let arr_elements = crate::array::array_elements_ptr(arr as *const ArrayHeader) as *mut f64;
        // GC_STORE_AUDIT(BARRIERED): bulk array initialization is followed by layout/barrier rebuild.
        ptr::copy_nonoverlapping(elements, arr_elements, count as usize);
        rebuild_array_layout(arr);
    }
    arr
}

/// `Array.from({length: N, 0: a, 1: b, ...})` — read the `length` property
/// and emit `obj[0]..obj[N-1]` in order (missing slots fill with `undefined`
/// per spec). Receivers without a numeric `length` property produce an
/// empty array (ToLength coerces non-numbers to 0).
pub(crate) unsafe fn js_array_from_arraylike(
    obj: *const crate::object::ObjectHeader,
) -> *mut ArrayHeader {
    js_array_from_arraylike_with_missing(obj, f64::from_bits(crate::value::TAG_UNDEFINED))
}

pub(crate) unsafe fn js_array_from_arraylike_holey(
    obj: *const crate::object::ObjectHeader,
) -> *mut ArrayHeader {
    js_array_from_arraylike_with_missing(obj, f64::from_bits(crate::value::TAG_HOLE))
}

/// Is `obj` a plain ordinary data object that provably owns and inherits no
/// indexed property, so every `HasProperty(obj, <index>)` answers false?
///
/// Own keys: the shape is a default-attribute data shape (no accessors, no
/// tombstones, no overflow) whose key list holds no canonical array index.
/// Inherited: the receiver stands on the default `Object.prototype` (class id
/// 0, no recorded or null prototype), and `Object.prototype` has never been
/// given an indexed property (`OBJECT_PROTO_HAS_INDEX`, flipped by every
/// index write / `defineProperty` on it, so a later addition is seen by the
/// next call). Anything else keeps the spec-shaped per-index walk.
pub(crate) unsafe fn arraylike_has_no_indexed_properties(
    obj: *const crate::object::ObjectHeader,
) -> bool {
    if crate::array::object_prototype_has_index_flag() {
        return false;
    }
    let value = f64::from_bits(crate::value::JSValue::pointer(obj as *const u8).bits());
    let Some((receiver, shape)) = crate::object::descriptors::own_keys::ordinary_data_shape(value)
    else {
        return false;
    };
    // A closed object literal carries an anonymous class id, but its DEFAULT
    // shape prototype proves no class vtable sits on its chain; a declared class
    // instance or a synthetic id has a different prototype identity.
    let class_id = (*receiver).class_id;
    if class_id != 0
        && (class_id >= crate::object::shapes::SYNTHETIC_CLASS_ID_BASE
            || shape.proto_id != crate::object::shapes::PROTO_ID_DEFAULT)
    {
        return false;
    }
    if crate::object::shapes::object_prototype_word(receiver) != 0 {
        return false;
    }
    let keys =
        crate::object::ObjectKeys::new(shape.keys as *mut ArrayHeader, shape.logical_key_count);
    !crate::object::keys_contain_array_index(keys)
}

unsafe fn js_array_from_arraylike_with_missing(
    obj: *const crate::object::ObjectHeader,
    missing_value: f64,
) -> *mut ArrayHeader {
    if obj.is_null() {
        return js_array_alloc(0);
    }
    // Every read below can run a getter, so the receiver and the result are
    // read back from their roots.
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj_h = scope.root_raw_const_ptr(obj);
    let length_val = obj_h.with_const_ptr(|obj| {
        crate::object::js_object_get_field_by_name_f64(
            obj,
            crate::string::static_key_atom(b"length"),
        )
    });
    // 7.1.20 ToLength( 7.1.4 ToNumber( length ) ): an object `length` runs its
    // `@@toPrimitive` / `valueOf` / `toString`.
    let length_val = if (length_val.to_bits() & 0x7FFF_0000_0000_0000) < 0x7FF9_0000_0000_0000 {
        length_val
    } else {
        crate::builtins::js_number_coerce(length_val)
    };
    let length_bits = length_val.to_bits();
    // ToLength coercion: NaN / undefined / non-finite / negative → 0.
    let len = if length_val.is_nan()
        || !length_val.is_finite()
        || length_val < 0.0
        || (length_bits >> 48) >= 0x7FF8
    {
        0u32
    } else {
        length_val as u32
    };
    let arr = js_array_alloc(len);
    (*arr).length = len;
    clear_array_numeric_layout(arr);
    let elements = crate::array::array_elements_ptr(arr as *const ArrayHeader) as *mut f64;
    let missing = missing_value.to_bits();
    for i in 0..len as usize {
        // GC_STORE_AUDIT(POINTER_FREE): `missing` is the undefined / hole sentinel.
        ptr::write(elements.add(i) as *mut u64, missing);
    }
    // `length` was read above and may have run user code, so the proof that no
    // index can be found is taken now. When it holds, `HasProperty(obj, i)` is
    // false for every `i` and no per-index lookup can observe anything.
    if obj_h.with_const_ptr(|obj| arraylike_has_no_indexed_properties(obj)) {
        rebuild_array_layout_exact(arr);
        return arr;
    }
    let arr_h = scope.root_raw_mut_ptr(arr);
    let key_h = scope.root_nanbox_f64(missing_value);
    let receiver = || {
        obj_h.with_const_ptr(|obj: *const crate::object::ObjectHeader| {
            crate::value::js_nanbox_pointer(obj as i64)
        })
    };
    for i in 0..len {
        let key_str = i.to_string();
        let key = crate::string::js_string_from_bytes(key_str.as_ptr(), key_str.len() as u32);
        key_h.set_nanbox_f64(crate::value::js_nanbox_string(key as i64));
        let has_property =
            crate::object::js_object_has_property(receiver(), key_h.get_nanbox_f64());
        if crate::value::js_is_truthy(has_property) == 0 {
            continue;
        }
        let v = obj_h.with_const_ptr(|obj| {
            let key = crate::value::js_nanbox_get_pointer(key_h.get_nanbox_f64());
            crate::object::js_object_get_field_by_name_f64(obj, key as *const crate::StringHeader)
        });
        arr_h.with_mut_ptr(|arr: *mut ArrayHeader| {
            let elements = crate::array::array_elements_ptr(arr as *const ArrayHeader) as *mut f64;
            // GC_STORE_AUDIT(BARRIERED): arraylike element write is immediately recorded via note_array_slot.
            *elements.add(i as usize) = v;
            note_array_slot(arr, i as usize, v.to_bits());
        });
    }
    arr_h.with_mut_ptr(|arr: *mut ArrayHeader| {
        refresh_array_numeric_layout(arr);
        arr
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn js_array_from_arraylike_holey_value(boxed: f64) -> *mut ArrayHeader {
    let bits = boxed.to_bits();
    let jv = crate::value::JSValue::from_bits(bits);
    if jv.is_undefined() || jv.is_null() {
        crate::object::has_own_helpers::throw_to_object_nullish_type_error();
    }
    if crate::proxy_hooks::proxy_is_proxy(boxed) != 0 {
        return super::generic_copy::proxy_holey_snapshot(boxed);
    }
    if !jv.is_pointer() {
        return crate::array::js_array_from_value(boxed);
    }
    let raw_addr = (bits & 0x0000_FFFF_FFFF_FFFF) as usize;
    unsafe {
        if let Some(arr) =
            crate::object::arguments_object_to_array(raw_addr as *const crate::object::ObjectHeader)
        {
            return arr;
        }
        if raw_addr >= crate::gc::GC_HEADER_SIZE + 0x1000 {
            let hdr = (raw_addr as *const u8).sub(crate::gc::GC_HEADER_SIZE)
                as *const crate::gc::GcHeader;
            if crate::gc_type_is_object!((*hdr).obj_type)
                && crate::typedarray_hook_slots::lookup_typed_array_kind(raw_addr).is_none()
                && !crate::buffer::is_registered_buffer(raw_addr)
            {
                return js_array_from_arraylike_holey(
                    raw_addr as *const crate::object::ObjectHeader,
                );
            }
        }
    }
    crate::array::js_array_from_value(boxed)
}

/// Store a freshly built part string into slot `index` of an all-pointer
/// result array and publish the slot.
///
/// Mirrors `string/split.rs`'s `store_split_string`: the array is allocated
/// with `length == 0` and each element is published only after its write and
/// barrier, so a collection triggered by the NEXT part's allocation never scans
/// an uninitialized slot.
///
/// # Safety
///
/// `arr` must be a live all-pointer `GC_TYPE_ARRAY` with capacity > `index`,
/// and `string` a live `StringHeader`.
unsafe fn store_codepoint_string(
    arr: *mut ArrayHeader,
    index: usize,
    string: *mut crate::string::StringHeader,
) {
    let elements = crate::array::array_elements_ptr(arr as *const ArrayHeader) as *mut f64;
    let value = crate::value::js_nanbox_string(string as i64);
    // GC_STORE_AUDIT(BARRIERED): codepoint array slot is followed by a runtime write barrier.
    ptr::write(elements.add(index), value);
    crate::gc::runtime_write_barrier_slot(
        arr as usize,
        elements.add(index) as usize,
        value.to_bits(),
    );
    (*arr).length = (index + 1) as u32;
}

/// `Array.from(string)` — split the source string into Unicode code points and
/// emit each as a 1-code-point string element (matches `[..."hello"]` /
/// `for (const c of "hello")` semantics). Surrogate pairs in UTF-16 source
/// space materialize as a single code point per ECMA-262 §22.1.5 String
/// Iterator Records, so `[..."🎉"]` yields a 1-element array (not 2).
///
/// Perry string payloads are WTF-8, not UTF-8: a lone surrogate (`"a\ud83db"`, the half of
/// a pair a slicing bug or a chunked decoder leaves behind) is a legal payload that
/// `from_utf8` rejects. Step the raw bytes with the bounded `wtf8_step` decoder, which
/// yields one code point per step and reports a lone surrogate as its own single-unit
/// step, exactly as the string iterator does (#9431).
pub(crate) unsafe fn js_array_from_string_codepoints(
    s: *const crate::string::StringHeader,
) -> *mut ArrayHeader {
    if s.is_null() {
        return js_array_alloc(0);
    }
    let byte_len = (*s).byte_len as usize;
    if byte_len == 0 {
        return js_array_alloc(0);
    }

    // GC safety: `js_string_from_bytes` allocates, and a collection can both
    // reclaim and (under evacuation) MOVE the source string and the result
    // array, so no raw `elements` pointer or borrow of the source payload may live across a
    // per-element allocation. Root both, re-read the source
    // after each allocation, and store each part into the rooted array
    // immediately.
    let scope = crate::gc::RuntimeHandleScope::new();
    let s_handle = scope.root_string_ptr(s);
    let src_has_lone_surrogates = (*s).flags & crate::string::STRING_FLAG_HAS_LONE_SURROGATES != 0;

    // Pass 1: count the code points. No allocation here, so the payload cannot
    // move under us.
    let mut count = 0usize;
    {
        let bytes = std::slice::from_raw_parts(crate::string::string_data(s), byte_len);
        let mut i = 0usize;
        while i < bytes.len() {
            let (advance, _, _) = crate::string::wtf8_step(bytes, i);
            i = (i + advance).min(bytes.len());
            count += 1;
        }
    }

    // Pass 2: allocate the result, then fill it slot by slot.
    let (arr, _) = s_handle.across_const::<crate::string::StringHeader, _>(|| {
        js_array_alloc_pointer_elements(count as u32)
    });
    let arr_handle = scope.root_raw_mut_ptr(arr);
    // The CURRENT array pointer, refreshed from every `across_mut` re-read
    // below. Nothing between one refresh and the next allocates
    // (`with_const_ptr` only copies into a stack buffer and
    // `store_codepoint_string` is a direct slot write + barrier), so this is
    // always valid — including at the final return, which needs no re-read.
    let mut arr_latest = arr;

    let mut offset = 0usize;
    for index in 0..count {
        // Copy the sequence into a stack buffer BEFORE allocating:
        // `js_string_from_bytes` allocates first and copies second, so handing
        // it a pointer into the GC heap is the #5062 dangling-source class. A
        // WTF-8 sequence is at most 4 bytes.
        let mut buf = [0u8; 4];
        // The copy into `buf` is the whole validity window for the string
        // pointer, so scope it with `with_const_ptr` — nothing in the closure
        // allocates, and the pointer never escapes it.
        let seq_len = s_handle.with_const_ptr::<crate::string::StringHeader, _>(|s_now| {
            let bytes = std::slice::from_raw_parts(
                crate::string::string_data(s_now),
                (*s_now).byte_len as usize,
            );
            if offset >= bytes.len() {
                return 0;
            }
            let (advance, _, _) = crate::string::wtf8_step(bytes, offset);
            let end = (offset + advance).min(bytes.len());
            let len = end - offset;
            buf[..len].copy_from_slice(&bytes[offset..end]);
            offset = end;
            len
        });
        if seq_len == 0 {
            break;
        }
        // `js_string_from_bytes` hardcodes flags = 0, so a lone surrogate
        // carved out of a WTF-8 source would lose its marker and
        // `isWellFormed()` on the element would wrongly report true.
        let seq = &buf[..seq_len];
        let (sh, arr_now) = arr_handle.across_mut::<ArrayHeader, _>(|| {
            if src_has_lone_surrogates && crate::string::bytes_have_lone_surrogate(seq) {
                crate::string::js_string_from_wtf8_bytes(seq.as_ptr(), seq_len as u32)
            } else {
                crate::string::js_string_from_bytes(seq.as_ptr(), seq_len as u32)
            }
        });
        arr_latest = arr_now;
        store_codepoint_string(arr_now, index, sh);
    }
    arr_latest
}

crate::cteval!(pure);
/// Exact-sized array allocation for array literals `[a, b, c, ...]`.
///
/// Unlike `js_array_alloc`, this does NOT apply minimum-capacity padding.
/// Every byte allocated is a byte the literal uses, which keeps tight-loop
/// allocation pressure proportional to the literal size. `length` is pre-set
/// to `capacity` so the codegen
/// only needs to emit direct stores for each element; no per-element
/// `js_array_push_f64` call with redundant capacity check.
///
/// Caller contract: the codegen evaluates every element expression *before*
/// calling this function, then emits direct stores to `(arr+8) + i*8` with no
/// intervening GC-triggering operation. Between this call and completion of
/// the stores, the array header reports `length == capacity` but elements are
/// uninitialized; only pure LLVM stores may execute in that window.
#[unsafe(no_mangle)]
pub extern "C" fn js_array_alloc_literal(capacity: u32) -> *mut ArrayHeader {
    let capacity = array_capacity_or_throw(capacity);
    let ptr = arena_alloc_gc(
        array_byte_size(capacity as usize),
        8,
        crate::gc::GC_TYPE_ARRAY,
    ) as *mut ArrayHeader;
    unsafe { finish_literal_header(ptr, capacity) };
    ptr
}

/// [`js_array_alloc_literal`] in the open block; null where that could collect.
pub(crate) fn array_alloc_literal_no_collect(capacity: u32) -> *mut ArrayHeader {
    let ptr = crate::arena::arena_alloc_gc_no_collect(
        array_byte_size(capacity as usize),
        8,
        crate::gc::GC_TYPE_ARRAY,
    ) as *mut ArrayHeader;
    if !ptr.is_null() {
        unsafe { finish_literal_header(ptr, capacity) };
    }
    ptr
}

#[inline(always)]
unsafe fn finish_literal_header(ptr: *mut ArrayHeader, capacity: u32) {
    (*ptr).length = capacity;
    (*ptr).capacity = capacity;
    (*ptr).named = std::ptr::null_mut();
    (*ptr).ek_prefix = 0;
    (*ptr).ek_kind = 0;
    initialize_fresh_array_layout(ptr, false, false);
}

/// #5391: build an array literal from a stack buffer of `n` pre-evaluated
/// element values in ONE call, replacing the inline alloc + per-element
/// store/layout-note/barrier sequence codegen otherwise emits at every literal
/// site. For oversized modules that inline expansion makes individual functions
/// enormous (a minified data-table builder reached 18MB of IR), which `clang
/// -O0` compiles in superlinear time; outlining the construction keeps the call
/// site to a buffer fill + one call.
///
/// Mirrors the inline `lower_array_literal` semantics: allocate via
/// `js_array_alloc_literal` (length pre-set to `n`), copy each value, then note
/// the slot layout and emit the write barrier per element. Both GC helpers
/// no-op for non-pointer values, so the per-element calls are unconditional and
/// correct for any mix of numbers and heap references.
#[unsafe(no_mangle)]
pub extern "C" fn js_array_from_values(values: *const f64, n: u32) -> *mut ArrayHeader {
    let arr = js_array_alloc_literal(n);
    if !values.is_null() && n != 0 {
        unsafe { fill_newborn_array(arr, values, n) };
    }
    arr
}

/// Write the elements of `arr`, a newborn from [`js_array_alloc_literal`] of
/// length `n`, and publish them.
///
/// # Safety
/// `values` holds `n` values, and no collection ran since the birth of `arr`.
pub(crate) unsafe fn fill_newborn_array(arr: *mut ArrayHeader, values: *const f64, n: u32) {
    let elems = crate::array::array_elements_ptr(arr as *const ArrayHeader) as *mut f64;
    // The birth row of EK §3.1: P = the leading run of non-hole values.
    let mut run = n;
    for i in 0..n as usize {
        let v = *values.add(i);
        if run == n && v.to_bits() == crate::value::TAG_HOLE {
            run = i as u32;
        }
        // GC_STORE_AUDIT(BARRIERED): newborn element stores, published below
        // by `publish_newborn_elements` (one layout decision and the newborn
        // barrier) before anything can allocate.
        core::ptr::write(elems.add(i), v);
    }
    publish_newborn_elements(arr, n as usize);
    super::ek_set_prefix(arr, (*arr).ek_prefix, run);
}

/// The layout and barrier of elements `0..n` of `arr`, a newborn from
/// [`js_array_alloc_literal`] (`length == n`, pointer-free birth layout, no
/// element-shape proof) whose slots were all written with nothing allocated
/// since its birth: the state the per-slot `js_gc_note_slot_layout` +
/// `js_write_barrier_slot` sequence reaches, decided once. A pointer-bearing
/// element weakens the payload to the tag scan (and clears the numeric
/// sub-flags, as its first slot note would); the newborn barrier then
/// remembers or shades what the parent's generation and an incremental cycle
/// require (the closure births' rule). An all-scalar payload stays
/// pointer-free, which every slot note would have left it.
///
/// # Safety
/// As stated: `arr` is that newborn and no collection ran since its birth.
#[inline]
pub(crate) unsafe fn publish_newborn_elements(arr: *mut ArrayHeader, n: usize) {
    let elems = crate::array::array_elements_ptr(arr as *const ArrayHeader) as *const u64;
    let pointer =
        |bits: u64| !is_ordinary_number(bits) && crate::gc::layout_pointer_bearing_bits(bits);
    if (0..n).any(|i| pointer(*elems.add(i))) {
        publish_newborn_pointers(arr, elems, n);
    }
}

/// A positive normal Number: the cheapest proof that a slot holds no pointer
/// and no hole, and true of nearly every number a program stores.
#[inline(always)]
pub(crate) fn is_ordinary_number(bits: u64) -> bool {
    bits.wrapping_sub(1 << 52) < 0x7FE << 52
}

#[inline(never)]
unsafe fn publish_newborn_pointers(arr: *mut ArrayHeader, elems: *const u64, n: usize) {
    crate::array::clear_array_numeric_layout_ptr(arr as usize);
    crate::gc::layout_mark_unknown(arr as *mut u8);
    if crate::gc::newborn_parent_needs_barrier(arr as usize) {
        crate::gc::runtime_write_barrier_newborn_slots(arr as usize, elems, n);
    }
}

/// Descriptor tag bytes for [`js_value_from_const_descriptor`]. MUST match the
/// serializer in `perry-codegen/src/expr/array_literal.rs`.
const DESC_NUMBER: u8 = 0; // + 8 bytes little-endian f64
const DESC_ARRAY: u8 = 1; // + 4 bytes little-endian u32 count, then `count` values
const DESC_TRUE: u8 = 2;
const DESC_FALSE: u8 = 3;
const DESC_NULL: u8 = 4;
const DESC_UNDEFINED: u8 = 5;

/// #8583 follow-up: materialize a large, fully-CONSTANT array literal from a
/// static rodata descriptor in ONE call, instead of the N per-subarray
/// `js_array_from_values` allocations codegen otherwise emits. A minified bundle
/// data table — a giant nested constant numeric array (the Claude Code bundle's
/// `__33499`) — lowered to 11,104 allocations and a 245k-instruction body that
/// made `rewrite-statepoints-for-gc` fan out; this collapses it to one call over
/// a compact rodata blob.
///
/// Returns a FRESH, mutable value each call: JS array literals are mutable, so
/// the descriptor is a template, never a shared constant. GC is suppressed for
/// the whole build so the partially-built parent arrays held across nested child
/// allocations cannot be collected or moved (mirrors `js_json_parse` and the
/// lazy-array materializer). The blob is compiler-generated and trusted, but
/// every read is bounds-checked so a malformed descriptor declines to
/// `undefined` rather than reading out of bounds.
#[unsafe(no_mangle)]
pub extern "C" fn js_value_from_const_descriptor(ptr: *const u8, len: u32) -> f64 {
    if ptr.is_null() || len == 0 {
        return f64::from_bits(crate::value::JSValue::undefined().bits());
    }
    let _suppress = crate::gc::GcSuppressScope::new();
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len as usize) };
    let mut pos = 0usize;
    let bits = build_const_value(bytes, &mut pos);
    f64::from_bits(bits)
}

/// Recursively build the JS value at `bytes[*pos]`, advancing `*pos`. Callers
/// hold GC suppressed, so heap pointers materialized here stay live and pinned
/// for the duration of the whole build.
fn build_const_value(bytes: &[u8], pos: &mut usize) -> u64 {
    use crate::value::JSValue;
    let undefined = || JSValue::undefined().bits();
    let Some(&tag) = bytes.get(*pos) else {
        return undefined();
    };
    *pos += 1;
    match tag {
        DESC_NUMBER => {
            if *pos + 8 > bytes.len() {
                return undefined();
            }
            let mut b = [0u8; 8];
            b.copy_from_slice(&bytes[*pos..*pos + 8]);
            *pos += 8;
            JSValue::number(f64::from_le_bytes(b)).bits()
        }
        DESC_ARRAY => {
            if *pos + 4 > bytes.len() {
                return undefined();
            }
            let mut c = [0u8; 4];
            c.copy_from_slice(&bytes[*pos..*pos + 4]);
            *pos += 4;
            let count = u32::from_le_bytes(c);
            let arr = js_array_alloc_literal(count);
            // All-number rows keep the raw-f64 layout fast path; any pointer
            // element (a nested array) is downgraded per-slot by
            // `store_array_slot`, so gate the numeric mark on a pure-number row.
            let mut all_number = count > 0;
            for i in 0..count as usize {
                if bytes.get(*pos).copied() != Some(DESC_NUMBER) {
                    all_number = false;
                }
                let elem = build_const_value(bytes, pos);
                unsafe { crate::array::store_array_slot(arr, i, elem) };
            }
            if all_number {
                crate::array::js_array_mark_numeric_f64_layout(arr);
            }
            JSValue::pointer(arr as *const u8).bits()
        }
        DESC_TRUE => JSValue::bool(true).bits(),
        DESC_FALSE => JSValue::bool(false).bits(),
        DESC_NULL => JSValue::null().bits(),
        DESC_UNDEFINED => undefined(),
        _ => undefined(),
    }
}

#[cfg(test)]
mod newborn_fill_tests {
    use super::*;

    /// Red controls: leave out the last block, or start it at `n - BLOCK + 1`.
    #[test]
    fn the_block_fill_writes_every_slot_and_nothing_else() {
        const EDGE: usize = 8;
        for n in MIN_ARRAY_CAPACITY as usize..=300 {
            let mut words = vec![7u64; n + 2 * EDGE];
            unsafe { fill_newborn_with_holes(words.as_mut_ptr().add(EDGE), n) };
            for (i, word) in words.iter().enumerate() {
                let slot = (EDGE..EDGE + n).contains(&i);
                let want = if slot { crate::value::TAG_HOLE } else { 7 };
                assert_eq!(*word, want, "{n} slots, word {i}");
            }
        }
    }
}
