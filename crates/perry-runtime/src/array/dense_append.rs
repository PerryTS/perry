//! Bulk append of a dense element run, and the two steps of an array literal
//! with a spread: its birth from a leading one, and the append of a value.
//! `list.push(...a)` is the same append, for a receiver that cannot tell.

use super::*;

/// Append the first `count` elements of `source` to `dest`, a hole as
/// `undefined`. The state is the one `count` pushes reach. Allocates nothing.
///
/// # Safety
/// `dest` and `source` are distinct live, forwarding-resolved Array heads.
/// `count` elements are inside `source`'s store and fit in `dest`'s capacity
/// past its length.
pub(super) unsafe fn append_dense_run(
    dest: *mut ArrayHeader,
    source: *const ArrayHeader,
    count: u32,
) {
    debug_assert!(count <= (*source).capacity);
    let from = array_elements_ptr(source) as *const u64;
    let to = array_elements_ptr(dest).add((*dest).length as usize);
    crate::gc::satb_log_range(to, count as usize);
    let claims = element_claims(source, 0, count);
    append_words::<false>(dest, from, count, claims, (*source).ek_prefix);
}

/// Append all of `source` to `arr`, growing it at most once, when `arr` is a
/// plain extensible Array. For a `push` that is all it does (23.1.3.23): such an
/// array has no setter, descriptor or integrity level that a `Set` could meet,
/// and its length stays below 2^32. Returns the head that holds the run, or
/// `None`, with nothing changed, for any other receiver. May collect.
///
/// # Safety
/// `source` is a live, forwarding-resolved head whose elements are what its
/// iteration yields ([`dense_spread_source`]). `arr` may be any receiver word.
pub(super) unsafe fn append_if_plain(
    arr: *mut ArrayHeader,
    source: *const ArrayHeader,
) -> Option<*mut ArrayHeader> {
    let refusals =
        crate::gc::OBJ_FLAG_FROZEN | crate::gc::OBJ_FLAG_SEALED | crate::gc::OBJ_FLAG_NO_EXTEND;
    // A property still holds the head that its list had before it grew.
    let dest = super::push_pop::direct_plain_push_receiver(arr).or_else(|| {
        super::push_pop::direct_plain_push_receiver(clean_owned_arr_ptr(arr).cast_mut())
    })?;
    if std::ptr::eq(dest, source) || array_object_flags_resolved(dest) & refusals != 0 {
        return None;
    }
    let count = (*source).length;
    let wanted = (*dest)
        .length
        .checked_add(count)
        .filter(|&wanted| wanted <= super::alloc::ARRAY_MAX_CAPACITY)?;
    if wanted <= (*dest).capacity {
        append_dense_run(dest, source, count);
        return Some(dest);
    }
    let grown = super::push_pop::grow_backing::<false>(dest, wanted);
    if !grown.is_null() {
        append_dense_run(grown, source, count);
        return Some(grown);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let source = scope.root_raw_const_ptr(source);
    let (grown, source) = source
        .across_const::<ArrayHeader, _>(|| super::push_pop::grow_backing::<true>(dest, wanted));
    append_dense_run(grown, clean_arr_ptr(source), count);
    Some(grown)
}

/// What the header of `source` proves about its elements `start..start +
/// count`: raw doubles, only pointers, no pointer, or nothing. The
/// all-pointer claim tells the collector what to visit; only the dense prefix
/// proves that no element is a hole. "No pointer" is a value of the state
/// field, not a bit of its own: [`claims_no_pointer`] reads it.
unsafe fn element_claims(source: *const ArrayHeader, start: u32, count: u32) -> u16 {
    use crate::gc::{GC_ARRAY_RAW_F64_LAYOUT, GC_LAYOUT_ALL_POINTERS, GC_LAYOUT_STATE_MASK};
    let flags = array_object_flags_resolved(source);
    if (*source).ek_prefix >= start + count {
        flags & (GC_ARRAY_RAW_F64_LAYOUT | GC_LAYOUT_ALL_POINTERS | GC_LAYOUT_STATE_MASK)
    } else {
        flags & (GC_ARRAY_RAW_F64_LAYOUT | GC_LAYOUT_STATE_MASK)
    }
}

/// Do `claims` say that no element is a pointer?
fn claims_no_pointer(claims: u16) -> bool {
    claims & crate::gc::GC_LAYOUT_STATE_MASK == crate::gc::GC_LAYOUT_POINTER_FREE
}

/// Do the `count` words at `from` keep what `claims` says of them?
#[cfg(any(test, debug_assertions))]
unsafe fn claims_hold(from: *const u64, count: u32, claims: u16) -> bool {
    use crate::gc::{GC_ARRAY_RAW_F64_LAYOUT, GC_LAYOUT_ALL_POINTERS};
    (0..count as usize).all(|i| {
        let bits = *from.add(i);
        let pointer = crate::gc::layout_pointer_bearing_bits(bits);
        let raw = value_bits_to_number(bits).is_some_and(|number| number.to_bits() == bits);
        (claims & GC_ARRAY_RAW_F64_LAYOUT == 0 || raw)
            && (claims & GC_LAYOUT_ALL_POINTERS == 0 || pointer)
            && (!claims_no_pointer(claims) || !pointer)
    })
}

/// Append elements `start..start + count` of `source` to `dest` as a copy that
/// keeps holes. Allocates nothing.
///
/// # Safety
/// As [`append_dense_run`]; the range is inside `source`'s store, and `dest`
/// is an array this copy made: nothing else has seen it.
pub(super) unsafe fn append_part(
    dest: *mut ArrayHeader,
    source: *const ArrayHeader,
    start: u32,
    count: u32,
) {
    let from = (array_elements_ptr(source) as *const u64).add(start as usize);
    let claims = element_claims(source, start, count);
    let dense = (*source).ek_prefix.saturating_sub(start);
    append_words::<true>(dest, from, count, claims, dense);
}

/// Append one value to an array this copy made. Allocates nothing.
///
/// # Safety
/// As [`append_part`], with room for one more element. `value` is a value of
/// the program, so no hole.
pub(super) unsafe fn append_value(dest: *mut ArrayHeader, value: f64) {
    debug_assert_ne!(value.to_bits(), crate::value::TAG_HOLE);
    append_words::<true>(dest, &value.to_bits(), 1, 0, 1);
}

/// The birth of a copy with `count` elements that cannot collect, or null.
pub(super) fn try_copy_birth(count: u32) -> *mut ArrayHeader {
    let young = js_array_try_alloc_tag_scanned_unfilled(count);
    if !young.is_null() {
        // SAFETY: a fresh array nothing else references yet.
        unsafe {
            super::alloc::initialize_fresh_array_layout(young, true, false);
            fill_capacity_with_holes_from(young, count);
        }
    }
    young
}

/// A fresh array holding elements `start..start + count` of `source`, holes
/// kept.
///
/// # Safety
/// `source` is a live, forwarding-resolved Array head whose slots are its
/// elements, with the range inside its store and nothing allocated since the
/// range was read.
pub(super) unsafe fn part_of(
    source: *const ArrayHeader,
    start: u32,
    count: u32,
) -> *mut ArrayHeader {
    let young = try_copy_birth(count);
    if !young.is_null() {
        append_part(young, source, start, count);
        return young;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let source = scope.root_raw_const_ptr(source);
    let (array, source) = source.across_const::<ArrayHeader, _>(|| js_array_alloc(count));
    append_part(array, clean_arr_ptr(source), start, count);
    array
}

/// Append the `count` element words at `from`, which `claims` describes as
/// [`element_claims`] does and of which the first `dense` are no holes. With
/// `KEEP` a hole stays a hole; without, it is the `undefined` iteration gives. The
/// layout, the dense prefix and the barrier are settled once for the run. The
/// function that copies is nested, so no other caller can leave them out. What
/// the slots held is not logged for a running mark: those of a newborn array
/// may be uninitialized.
///
/// # Safety
/// As [`append_dense_run`].
unsafe fn append_words<const KEEP: bool>(
    dest: *mut ArrayHeader,
    from: *const u64,
    count: u32,
    claims: u16,
    dense: u32,
) {
    use crate::gc::{
        GC_ARRAY_RAW_F64_HOLES, GC_ARRAY_RAW_F64_LAYOUT, GC_LAYOUT_ALL_POINTERS,
        GC_LAYOUT_POINTER_FREE, GC_LAYOUT_SIDE_MASK, GC_LAYOUT_STATE_MASK,
    };

    /// Copy `n` words. A few of them go as two windows that may overlap,
    /// because a loop of any width becomes the library call whose setup
    /// outweighs them.
    ///
    /// # Safety
    /// As `ptr::copy_nonoverlapping`.
    #[inline(always)]
    unsafe fn copy_words(from: *const u64, to: *mut u64, n: usize) {
        unsafe fn windows<const W: usize>(from: *const u64, to: *mut u64, n: usize) {
            let head = from.cast::<[u64; W]>().read();
            let tail = from.add(n - W).cast::<[u64; W]>().read();
            // GC_STORE_AUDIT(BARRIERED): `append_words` ends with the barrier.
            to.cast::<[u64; W]>().write(head);
            to.add(n - W).cast::<[u64; W]>().write(tail);
        }
        match n {
            0 => {}
            1 => windows::<1>(from, to, n),
            2..=4 => windows::<2>(from, to, n),
            5..=8 => windows::<4>(from, to, n),
            // GC_STORE_AUDIT(BARRIERED): `append_words` ends with the barrier.
            _ => std::ptr::copy_nonoverlapping(from, to, n),
        }
    }

    let start = (*dest).length;
    let n = count as usize;
    debug_assert!(start + count <= (*dest).capacity);
    #[cfg(any(test, debug_assertions))]
    assert!(claims_hold(from, count, claims));
    let flags = array_object_flags_resolved(dest);
    // An array a copy made has no element-shape proof yet.
    debug_assert!(!KEEP || flags & crate::gc::GC_ARRAY_ELEMENT_SHAPE == 0);
    if !KEEP && flags & crate::gc::GC_ARRAY_ELEMENT_SHAPE != 0 {
        // The element-shape proof is kept or revoked element by element.
        for i in 0..n {
            let bits = element_or_undefined(*from.add(i));
            let index = (*dest).length as usize;
            // GC_STORE_AUDIT(BARRIERED): note_array_slot records layout and
            // emits the write barrier before the slot becomes reachable.
            note_array_slot(dest, index, bits);
            (*dest).length += 1;
            ek_note_published(dest, index);
        }
        return;
    }
    if count == 0 {
        return;
    }
    let to = array_elements_ptr(dest).add(start as usize);
    let pointers = claims & GC_LAYOUT_ALL_POINTERS != 0;
    let (mut any_pointer, mut all_pointers, mut all_numbers) = (pointers, pointers, !pointers);
    copy_words(from, to, n);
    if claims & (GC_ARRAY_RAW_F64_LAYOUT | GC_LAYOUT_ALL_POINTERS) == 0 {
        // Each scan stops at the element that decides it, so that a long run of
        // mixed values costs little more than its copy.
        let run = std::slice::from_raw_parts_mut(to, n);
        if !KEEP {
            for word in run.iter_mut().skip(dense as usize) {
                // GC_STORE_AUDIT(POINTER_FREE): an immediate replaces a hole word.
                *word = element_or_undefined(*word);
            }
        }
        let raw = flags & (GC_ARRAY_RAW_F64_LAYOUT | GC_ARRAY_RAW_F64_HOLES) != 0;
        all_numbers = run.iter_mut().all(|word| {
            // Its raw double is the word itself.
            if super::alloc::is_ordinary_number(*word) {
                return true;
            }
            let number = value_bits_to_number(*word);
            if let Some(number) = number.filter(|_| raw) {
                // GC_STORE_AUDIT(POINTER_FREE): the raw double of the same Number.
                *word = number.to_bits();
            }
            number.is_some()
        });
        let pointer = |word: &u64| crate::gc::layout_pointer_bearing_bits(*word);
        let scan = !all_numbers && !claims_no_pointer(claims);
        all_pointers = scan && run.iter().all(pointer);
        any_pointer = all_pointers || (scan && run.iter().any(pointer));
    }

    // Clearing the layout state makes the collector test every slot's tag.
    let layout = GC_LAYOUT_STATE_MASK | GC_LAYOUT_ALL_POINTERS;
    let pointer_free = flags & GC_LAYOUT_STATE_MASK == GC_LAYOUT_POINTER_FREE;
    let mut settled = flags;
    if !all_numbers {
        settled &= !(GC_ARRAY_RAW_F64_LAYOUT | GC_ARRAY_RAW_F64_HOLES);
    }
    if pointer_free && start == 0 && all_pointers {
        settled = (settled & !layout) | GC_LAYOUT_SIDE_MASK | GC_LAYOUT_ALL_POINTERS;
    } else if (pointer_free && any_pointer)
        || (flags & GC_LAYOUT_ALL_POINTERS != 0 && !all_pointers)
    {
        settled &= !layout;
    }
    if settled != flags {
        let header = dest.cast::<u8>().sub(crate::gc::GC_HEADER_SIZE);
        // GC_STORE_AUDIT(POINTER_FREE): scalar layout bits of the header.
        (*header.cast::<crate::gc::GcHeader>())._reserved = settled;
        crate::typed_feedback::invalidate_representation_change(dest as usize);
    }
    if any_pointer && crate::gc::newborn_parent_needs_barrier(dest as usize) {
        crate::gc::runtime_write_barrier_newborn_slots(dest as usize, to, n);
    }
    (*dest).length = start + count;
    let prefix = (*dest).ek_prefix;
    if prefix == start {
        // Numbers and pointers are no holes; a kept hole ends the prefix.
        let known = !KEEP || all_numbers || all_pointers;
        let added = if known { count } else { dense.min(count) };
        ek_set_prefix(dest, prefix, start + added);
    }
    ek_debug_verify(dest);
}

/// The value array iteration yields for an element word.
#[inline(always)]
fn element_or_undefined(bits: u64) -> u64 {
    if bits == crate::value::TAG_HOLE {
        crate::value::TAG_UNDEFINED
    } else {
        bits
    }
}

/// A fresh array holding the elements of `source`, with room for `extra` more.
/// `source` is what [`dense_spread_source`] answered, with nothing allocated
/// since.
pub(super) fn dense_spread_birth(source: *const ArrayHeader, extra: u32) -> *mut ArrayHeader {
    // SAFETY: `source` is a live, non-exotic Array head, so its length is
    // within its capacity. The first birth cannot collect; the second one can,
    // so the source is taken from its root below it.
    unsafe {
        let length = (*source).length;
        let capacity = length.saturating_add(extra);
        let young = js_array_try_alloc_tag_scanned_unfilled(capacity);
        if !young.is_null() {
            super::alloc::initialize_fresh_array_layout(young, true, false);
            fill_capacity_with_holes_from(young, length);
            let from = array_elements_ptr(source) as *const u64;
            let claims = element_claims(source, 0, length);
            append_words::<false>(young, from, length, claims, (*source).ek_prefix);
            return young;
        }
        let scope = crate::gc::RuntimeHandleScope::new();
        let source = scope.root_raw_const_ptr(source);
        let (array, source) = source.across_const::<ArrayHeader, _>(|| js_array_alloc(capacity));
        append_dense_run(array, clean_arr_ptr(source), length);
        array
    }
}

/// The array a literal starts with when its first element is `...source`:
/// that spread's values, with room for the literal's `extra` other elements.
fn spread_first(source: f64, extra: u32) -> *mut ArrayHeader {
    if let Some(array) = dense_spread_source(source) {
        return dense_spread_birth(array, extra);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let source = scope.root_nanbox_f64(source);
    let array = js_array_alloc(extra);
    js_array_spread_append(array, source.get_nanbox_f64())
}

crate::cteval!(pure);
// The iterator protocol can throw through the generated caller, so the test
// archives, which unwind, need the unwinding ABI (see `js_array_spread_append`).
#[cfg(panic = "abort")]
#[unsafe(no_mangle)]
pub extern "C" fn js_array_spread_first(source: f64, extra: u32) -> *mut ArrayHeader {
    spread_first(source, extra)
}

crate::cteval!(pure);
#[cfg(not(panic = "abort"))]
#[unsafe(no_mangle)]
pub extern "C-unwind" fn js_array_spread_first(source: f64, extra: u32) -> *mut ArrayHeader {
    spread_first(source, extra)
}

crate::cteval!(pure);
/// Append `value` to the array of a literal still being built. No program code
/// has seen that array, so it is an ordinary extensible one with no element
/// descriptor, and only the layout of the slot is in question.
///
/// # Safety
/// `array` is the current head of an array literal's accumulator.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_array_literal_push(
    array: *mut ArrayHeader,
    value: f64,
) -> *mut ArrayHeader {
    use crate::gc::{GC_ARRAY_ELEMENT_SHAPE, GC_ARRAY_RAW_F64_LAYOUT, GC_LAYOUT_ALL_POINTERS};
    debug_assert!(std::ptr::eq(clean_arr_ptr_mut(array), array));
    if (*array).length >= (*array).capacity {
        return super::push_pop::js_array_push_f64_resolved(array, value);
    }
    let length = (*array).length;
    let claims = GC_ARRAY_RAW_F64_LAYOUT | GC_ARRAY_ELEMENT_SHAPE | GC_LAYOUT_ALL_POINTERS;
    let numbers = array_object_flags_resolved(array) & claims == GC_ARRAY_RAW_F64_LAYOUT;
    // Every tagged word is a NaN.
    if numbers && !value.is_nan() && (*array).ek_prefix == length {
        // GC_STORE_AUDIT(POINTER_FREE): a double over a hole, in an array that
        // already claims raw doubles: no edge appears or goes, no claim changes.
        std::ptr::write(array_elements_ptr(array).add(length as usize).cast(), value);
        (*array).length = length + 1;
        (*array).ek_prefix = length + 1;
        return array;
    }
    append_words::<false>(array, &value.to_bits(), 1, 0, 0);
    array
}

/// `arr.push(...source)` for a receiver proven an Array whose `push` is the
/// realm's. The iteration is complete before the first element is pushed.
fn push_spread(arr: *mut ArrayHeader, source: f64) -> *mut ArrayHeader {
    if let Some(dense) = dense_spread_source(source) {
        // SAFETY: `dense` is a live head whose elements are its iteration.
        if let Some(head) = unsafe { append_if_plain(arr, dense) } {
            return head;
        }
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let arr = scope.root_raw_mut_ptr(arr);
    let (list, arr) =
        arr.across_mut::<ArrayHeader, _>(|| super::iterator::array_from_spread_value(source));
    js_array_push_list(arr, list)
}

crate::cteval!(pure);
/// Returns the (possibly reallocated) head of `arr`.
#[cfg(panic = "abort")]
#[unsafe(no_mangle)]
pub extern "C" fn js_array_push_spread(arr: *mut ArrayHeader, source: f64) -> *mut ArrayHeader {
    push_spread(arr, source)
}

crate::cteval!(pure);
/// Returns the (possibly reallocated) head of `arr`.
#[cfg(not(panic = "abort"))]
#[unsafe(no_mangle)]
pub extern "C-unwind" fn js_array_push_spread(
    arr: *mut ArrayHeader,
    source: f64,
) -> *mut ArrayHeader {
    push_spread(arr, source)
}
