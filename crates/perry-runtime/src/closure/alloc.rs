//! ClosureHeader, allocation, singleton caches, and capture get/set FFI.

use super::*;
use crate::codegen_abi::LayoutWord;
use std::cell::RefCell;

crate::perry_thread_local! {
    /// Singleton cache keyed by body info for non-capturing closures.
    /// See `js_closure_alloc_singleton` and `scan_singleton_closure_roots_mut`.
    /// Pointer-keyed; uses `PtrHasher` (Fibonacci-multiplicative) to
    /// skip SipHash's per-byte cost — the function-pointer keys never
    /// come from external input and are already ~uniformly distributed.
    static SINGLETON_CLOSURES: RefCell<crate::fast_hash::PtrHashMap<usize, *mut ClosureHeader>> =
        RefCell::new(crate::fast_hash::new_ptr_hash_map());

    /// Per-body small-LRU cache. Each value holds up to
    /// `MAX_CAPTURED_CLOSURE_SLOTS` (captures-bits, ClosureHeader)
    /// pairs. Multiple slots are critical for the parallel-instance
    /// async-await pattern (e.g. `Promise.all` of N async closures
    /// each capturing its own boxed `__async_step`), where a single-
    /// slot cache evicts every cycle and effectively never hits.
    /// `PtrHasher`-keyed for the same reason as the other registries
    /// here — on `promise_all_chains` this is hit on every closure
    /// alloc (150 k/run).
    static SINGLETON_CAPTURED_CLOSURES: RefCell<crate::fast_hash::PtrHashMap<usize, CapturedClosureCache>> =
        RefCell::new(crate::fast_hash::new_ptr_hash_map());
}

#[derive(Clone)]
struct CapturedClosureEntry {
    /// Non-semantic prefilter for `captures`. Hash collisions always fall
    /// through to the exact bitwise tuple comparison below.
    fingerprint: u64,
    captures: Vec<u64>,
    closure: *mut ClosureHeader,
    last_used: u64,
}

/// Direct-mapped index into the exact entry vector. A collision only falls
/// back to the bounded scan; neither the fingerprint nor this hint is ever
/// trusted without exact capture-bit equality.
const CAPTURED_HINT_SLOTS: usize = 128;

struct CapturedClosureHints {
    fingerprints: [u64; CAPTURED_HINT_SLOTS],
    indices_plus_one: [u8; CAPTURED_HINT_SLOTS],
}

struct CapturedClosureCache {
    entries: Vec<CapturedClosureEntry>,
    hints: Option<Box<CapturedClosureHints>>,
    clock: u64,
}

impl CapturedClosureCache {
    fn new() -> Self {
        Self {
            entries: Vec::new(),
            hints: None,
            clock: 0,
        }
    }

    #[inline]
    fn hint_slot(fingerprint: u64) -> usize {
        // Fold high bits before masking: capture pointers are aligned and FNV's
        // low bits alone otherwise make avoidable direct-map collisions.
        (fingerprint ^ (fingerprint >> 32)) as usize & (CAPTURED_HINT_SLOTS - 1)
    }

    #[inline]
    fn touch(&mut self, index: usize) -> *mut ClosureHeader {
        self.clock = self.clock.wrapping_add(1);
        self.entries[index].last_used = self.clock;
        self.entries[index].closure
    }

    fn lookup(&mut self, fingerprint: u64, captures: &[u64]) -> Option<*mut ClosureHeader> {
        let hint_slot = Self::hint_slot(fingerprint);
        // Hints are only a prefilter. A missing hint array must fall through
        // to the exact scan below, never read as a miss: a spurious miss
        // counts toward the adaptive bypass and would disable the literal.
        if let Some(hints) = self.hints.as_ref() {
            let hinted = hints.indices_plus_one[hint_slot];
            if hinted != 0 && hints.fingerprints[hint_slot] == fingerprint {
                let index = (hinted - 1) as usize;
                if self
                    .entries
                    .get(index)
                    .is_some_and(|entry| entry.captures.as_slice() == captures)
                {
                    return Some(self.touch(index));
                }
            }
        }

        let index = self.entries.iter().position(|entry| {
            entry.fingerprint == fingerprint && entry.captures.as_slice() == captures
        })?;
        self.set_hint(hint_slot, fingerprint, index);
        Some(self.touch(index))
    }

    fn insert(&mut self, fingerprint: u64, captures: Vec<u64>, closure: *mut ClosureHeader) {
        self.clock = self.clock.wrapping_add(1);
        let entry = CapturedClosureEntry {
            fingerprint,
            captures,
            closure,
            last_used: self.clock,
        };
        let index = if self.entries.len() < MAX_CAPTURED_CLOSURE_SLOTS {
            let index = self.entries.len();
            self.entries.push(entry);
            index
        } else {
            let (index, _) = self
                .entries
                .iter()
                .enumerate()
                .min_by_key(|(_, entry)| entry.last_used)
                .expect("full captured-closure cache must have an LRU entry");
            self.entries[index] = entry;
            index
        };
        let hint_slot = Self::hint_slot(fingerprint);
        self.set_hint(hint_slot, fingerprint, index);
    }

    fn set_hint(&mut self, slot: usize, fingerprint: u64, index: usize) {
        let hints = self.hints.get_or_insert_with(|| {
            Box::new(CapturedClosureHints {
                fingerprints: [0; CAPTURED_HINT_SLOTS],
                indices_plus_one: [0; CAPTURED_HINT_SLOTS],
            })
        });
        hints.fingerprints[slot] = fingerprint;
        hints.indices_plus_one[slot] = (index + 1) as u8;
    }

    fn clear_hints(&mut self) {
        if let Some(hints) = self.hints.as_mut() {
            hints.indices_plus_one.fill(0);
        }
    }
}

#[cfg(test)]
mod captured_closure_cache_tests {
    use super::*;

    fn fake_closure(id: usize) -> *mut ClosureHeader {
        // The cache treats these as opaque values. No test dereferences them.
        (0x1000 + id * std::mem::align_of::<ClosureHeader>()) as *mut ClosureHeader
    }

    #[test]
    fn hints_are_lazy_and_can_be_cleared_without_losing_entries() {
        let mut cache = CapturedClosureCache::new();
        assert!(cache.hints.is_none());
        cache.clear_hints();
        assert!(cache.hints.is_none());
        let captures = [42];
        let fingerprint = capture_fingerprint(&captures);
        assert_eq!(cache.lookup(fingerprint, &captures), None);
        cache.insert(fingerprint, captures.to_vec(), fake_closure(1));
        assert!(cache.hints.is_some());
        cache.clear_hints();
        assert_eq!(cache.lookup(fingerprint, &captures), Some(fake_closure(1)));
    }

    #[test]
    fn fifty_interleaved_capture_tuples_all_hit_on_the_second_round() {
        // The per-batch fan-out MAX_CAPTURED_CLOSURE_SLOTS is sized for: 50
        // activations of one literal, each with its own capture tuple, taking
        // turns. An LRU smaller than the rotation never hits.
        let mut cache = CapturedClosureCache::new();
        let tuple = |i: usize| [i as u64, 0x5eed];
        for i in 0..50 {
            let captures = tuple(i);
            let fingerprint = capture_fingerprint(&captures);
            assert_eq!(cache.lookup(fingerprint, &captures), None);
            cache.insert(fingerprint, captures.to_vec(), fake_closure(i));
        }
        for i in 0..50 {
            let captures = tuple(i);
            let fingerprint = capture_fingerprint(&captures);
            assert_eq!(
                cache.lookup(fingerprint, &captures),
                Some(fake_closure(i)),
                "tuple {i} was evicted before its second use"
            );
        }
    }

    #[test]
    fn missing_hint_array_falls_through_to_exact_scan() {
        // Hints are a prefilter only: a cache whose hint array is absent
        // must still find its entries, or every lookup would count as a
        // miss and the adaptive bypass would disable the literal.
        let mut cache = CapturedClosureCache::new();
        let captures = [7u64, 11u64];
        let fingerprint = capture_fingerprint(&captures);
        cache.insert(fingerprint, captures.to_vec(), fake_closure(3));
        cache.hints = None;
        assert_eq!(cache.lookup(fingerprint, &captures), Some(fake_closure(3)));
        assert!(
            cache.hints.is_some(),
            "a scan hit re-populates the hint for the next lookup"
        );
    }

    #[test]
    fn bypass_drops_captured_roots_and_storage_but_preserves_returned_closure() {
        struct ClearCaches;
        impl Drop for ClearCaches {
            fn drop(&mut self) {
                test_clear_singleton_closure_caches();
            }
        }
        test_clear_singleton_closure_caches();
        let _guard = ClearCaches;
        extern "C" fn literal(_: *const ClosureHeader, _: crate::closure::JsThis) -> f64 {
            0.0
        }
        static LITERAL: crate::closure::JsFunctionInfo = crate::closure::JsFunctionInfo::of(
            literal as crate::codegen_abi::JsBody0<ClosureHeader>,
        );
        let func: *const crate::closure::JsFunctionInfo = &LITERAL;
        let key = func as usize;
        let root_count = || {
            let mut count = 0;
            scan_singleton_closure_roots_mut(&mut crate::gc::RuntimeRootVisitor::for_copy(
                &mut |_| count += 1,
            ));
            count
        };
        for i in 0..CAPTURED_MISS_STREAK_DISABLE - 1 {
            let captured = js_closure_alloc(func, 0);
            let captures = [
                crate::value::POINTER_TAG | captured as u64,
                (i as f64).to_bits(),
            ];
            js_closure_alloc_with_captures_singleton(func, 2, captures.as_ptr());
        }
        SINGLETON_CAPTURED_CLOSURES.with(|s| {
            let s = s.borrow();
            let cache = s.get(&key).unwrap();
            assert_eq!(
                cache.entries.len(),
                MAX_CAPTURED_CLOSURE_SLOTS,
                "retention must stay bounded"
            );
            assert!(cache.hints.is_some());
        });
        assert!(
            root_count() >= 2 * MAX_CAPTURED_CLOSURE_SLOTS,
            "the scanner must see the populated cache"
        );

        let captures = [999.0f64.to_bits()];
        let allocated = js_closure_alloc_with_captures_singleton(func, 1, captures.as_ptr());
        assert_eq!(js_closure_get_capture_bits(allocated, 0), captures[0]);
        SINGLETON_CAPTURED_CLOSURES.with(|s| assert!(!s.borrow().contains_key(&key)));
        CAPTURED_MISS_STREAK.with(|s| {
            assert_eq!(s.borrow().get(&key), Some(&CAPTURED_DISABLED_SENTINEL));
        });
        assert_eq!(root_count(), 0, "disabled literals must retain no roots");

        let bypassed = js_closure_alloc_with_captures_singleton(func, 1, captures.as_ptr());
        assert_eq!(js_closure_get_capture_bits(bypassed, 0), captures[0]);
        SINGLETON_CAPTURED_CLOSURES.with(|s| assert!(!s.borrow().contains_key(&key)));
        assert_eq!(root_count(), 0);
    }

    #[test]
    fn direct_hint_collision_falls_back_to_exact_capture_match() {
        let first = [0u64];
        let first_fingerprint = capture_fingerprint(&first);
        let first_slot = CapturedClosureCache::hint_slot(first_fingerprint);
        let second_word = (1..10_000u64)
            .find(|&word| {
                let fingerprint = capture_fingerprint(&[word]);
                fingerprint != first_fingerprint
                    && CapturedClosureCache::hint_slot(fingerprint) == first_slot
            })
            .expect("the bounded search must find a direct-hint collision");
        let second = [second_word];
        let second_fingerprint = capture_fingerprint(&second);

        let mut cache = CapturedClosureCache::new();
        cache.insert(first_fingerprint, first.to_vec(), fake_closure(1));
        cache.insert(second_fingerprint, second.to_vec(), fake_closure(2));

        // Inserting `second` displaced `first` from their shared hint slot.
        // Both lookups must still find their exact tuple via fallback, and
        // each fallback must repair the hint for the next lookup.
        assert_eq!(
            cache.lookup(first_fingerprint, &first),
            Some(fake_closure(1))
        );
        assert_eq!(
            cache.lookup(first_fingerprint, &first),
            Some(fake_closure(1))
        );
        assert_eq!(
            cache.lookup(second_fingerprint, &second),
            Some(fake_closure(2))
        );
        assert_eq!(cache.lookup(first_fingerprint, &second), None);
    }

    #[test]
    fn full_cache_evicts_least_recently_used_entry() {
        let mut cache = CapturedClosureCache::new();
        for word in 0..MAX_CAPTURED_CLOSURE_SLOTS as u64 {
            let captures = vec![word];
            cache.insert(
                capture_fingerprint(&captures),
                captures,
                fake_closure(word as usize + 1),
            );
        }

        let retained = [0u64];
        assert_eq!(
            cache.lookup(capture_fingerprint(&retained), &retained),
            Some(fake_closure(1))
        );

        let replacement = [MAX_CAPTURED_CLOSURE_SLOTS as u64];
        cache.insert(
            capture_fingerprint(&replacement),
            replacement.to_vec(),
            fake_closure(MAX_CAPTURED_CLOSURE_SLOTS + 1),
        );

        let evicted = [1u64];
        assert_eq!(cache.lookup(capture_fingerprint(&evicted), &evicted), None);
        assert_eq!(
            cache.lookup(capture_fingerprint(&retained), &retained),
            Some(fake_closure(1))
        );
        assert_eq!(
            cache.lookup(capture_fingerprint(&replacement), &replacement),
            Some(fake_closure(MAX_CAPTURED_CLOSURE_SLOTS + 1))
        );
    }
}

#[inline]
fn capture_fingerprint(captures: &[u64]) -> u64 {
    // FNV-1a over fixed-width capture words. The cache never trusts this as an
    // identity: it only avoids calling slice equality (and its outlined
    // `memcmp`) for entries that cannot possibly match.
    let mut hash = 0xcbf2_9ce4_8422_2325u64 ^ captures.len() as u64;
    for &word in captures {
        hash ^= word;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// Header for heap-allocated closures (a function object).
///
/// The ShapeId sits at payload +4, the word an `ObjectHeader` keeps its
/// ShapeId in, so ONE header compare names any receiver's shape. What a cell
/// IS comes from its `GcHeader` type byte; there is no magic word.
#[repr(C)]
pub struct ClosureHeader {
    /// Capture count in bits 0..22, immutable builtin [[Construct]] identity
    /// in bits 23..29, and the two `this` flags in bits 30..31.
    pub capture_count: u32,
    /// The function object's ShapeId (`closure::shape`): a
    /// `ShapeObjectKind::Function` / `FunctionDictionary` id in the exotic band.
    pub shape_id: LayoutWord,
    /// The function object's own-property bag (`closure::props`, D1): null
    /// until the first own property, then a traced, rewritten raw-pointer
    /// child edge (`gc::layout`'s `ClosureCaptures` arm). It sits at +8, the
    /// offset of `ObjectHeader`'s meta word.
    pub props: *mut crate::object::ObjectHeader,
    /// The body's static [`JsFunctionInfo`](crate::closure::JsFunctionInfo):
    /// its code address and every fact a caller needs about the body.
    pub info: *const crate::closure::JsFunctionInfo,
}

impl ClosureHeader {
    /// The body's code address (a sentinel for bound values), or null when
    /// `self` is not a live function object with a body.
    ///
    /// The info word is dereferenced, so the cell is proven first
    /// ([`get_valid_func_ptr`](crate::closure::get_valid_func_ptr)): callers
    /// compare an arbitrary receiver's code against a known body, and the
    /// word at this offset of any other heap cell is not an info.
    ///
    /// # Safety
    /// `self` points into mapped memory (the proof reads its GC header).
    #[inline(always)]
    pub unsafe fn code(&self) -> *const u8 {
        crate::closure::get_valid_func_ptr(self)
    }
}

const _: () = {
    assert!(std::mem::offset_of!(ClosureHeader, capture_count) == 0);
    assert!(
        std::mem::offset_of!(ClosureHeader, shape_id) == crate::codegen_abi::CLOSURE_SHAPE_OFFSET
    );
    #[cfg(target_pointer_width = "64")]
    {
        assert!(
            std::mem::offset_of!(ClosureHeader, info) == crate::codegen_abi::CLOSURE_INFO_OFFSET
        );
        assert!(
            std::mem::offset_of!(ClosureHeader, props) == crate::codegen_abi::CLOSURE_PROPS_OFFSET
        );
        assert!(std::mem::size_of::<ClosureHeader>() == crate::codegen_abi::CLOSURE_HEADER_SIZE);
    }
};

/// Byte offset of the ShapeId word within `ClosureHeader` (4 on every target:
/// the u32 capture count precedes it).
pub const CLOSURE_SHAPE_OFFSET: usize = std::mem::offset_of!(ClosureHeader, shape_id);

/// Ordinary births may carry only captures and the two `this` flags.
/// Reject overflow before masking; builtin birth stamps its declaration only
/// after the same ordinary allocation funnel has initialized the object.
#[inline(always)]
pub(crate) fn ordinary_capture_count(word: u32) -> usize {
    assert_eq!(
        word & crate::codegen_abi::CLOSURE_CONSTRUCT_MASK,
        0,
        "ordinary closure capture count overlaps builtin identity"
    );
    debug_assert_eq!(
        word & crate::codegen_abi::CLOSURE_CONSTRUCT_MASK,
        0,
        "ordinary closures have no builtin constructor identity"
    );
    real_capture_count(word) as usize
}

#[cfg(test)]
mod capture_bound_tests {
    use super::ordinary_capture_count;
    use crate::codegen_abi::*;

    #[test]
    fn capture_limit_and_this_flags_do_not_overlap_identity() {
        let max = checked_closure_capture_count(CLOSURE_CAPTURE_COUNT_MASK as usize);
        assert_eq!(
            ordinary_capture_count(max | CLOSURE_CAPTURES_THIS_FLAG | CLOSURE_NO_THIS_REBIND_FLAG),
            max as usize
        );
    }

    #[test]
    #[should_panic(expected = "23-bit header capacity")]
    fn unencoded_overflow_is_rejected_before_truncation() {
        checked_closure_capture_count(CLOSURE_CAPTURE_COUNT_MASK as usize + 1);
    }

    #[test]
    #[should_panic(expected = "overlaps builtin identity")]
    fn encoded_overflow_is_rejected_before_masking() {
        ordinary_capture_count(1 << CLOSURE_CONSTRUCT_SHIFT);
    }
}

#[inline]
pub fn closure_payload_size(actual_count: usize) -> usize {
    crate::codegen_abi::checked_closure_capture_count(actual_count);
    std::mem::size_of::<ClosureHeader>() + actual_count * std::mem::size_of::<u64>()
}

#[inline]
pub fn closure_alloc_storage(actual_count: usize) -> *mut u8 {
    let payload = closure_payload_size(actual_count);
    if crate::gc::GC_HEADER_SIZE + payload <= crate::gc::LARGE_OBJECT_THRESHOLD_BYTES {
        crate::arena::arena_alloc_gc(
            payload,
            std::mem::align_of::<ClosureHeader>(),
            crate::gc::GC_TYPE_CLOSURE,
        )
    } else {
        crate::gc::gc_malloc(payload, crate::gc::GC_TYPE_CLOSURE)
    }
}

/// [`closure_alloc_storage`] with the no-collect contract: `Some` came out of
/// the already-open nursery block (nothing moved, no trigger check); `None`
/// means the caller must take the collecting path.
#[inline(always)]
fn closure_alloc_storage_no_collect(actual_count: usize) -> Option<*mut u8> {
    let payload = closure_payload_size(actual_count);
    if crate::gc::GC_HEADER_SIZE + payload > crate::gc::LARGE_OBJECT_THRESHOLD_BYTES {
        return None;
    }
    let raw = crate::arena::arena_alloc_gc_no_collect(
        payload,
        std::mem::align_of::<ClosureHeader>(),
        crate::gc::GC_TYPE_CLOSURE,
    );
    (!raw.is_null()).then_some(raw)
}

/// Compact bound birth. This is inlined only into the shared bind entry,
/// never into generated call sites. All managed slots are initialized before
/// publication; the collecting installer roots and refreshes the same slots.
#[inline(always)]
pub(crate) unsafe fn closure_alloc_bound_function(
    target: u64,
    receiver: u64,
    args: &[f64],
) -> *mut ClosureHeader {
    const MAX_INLINE_ARGS: usize = 4;
    assert!(args.len() <= MAX_INLINE_ARGS);
    let count = 3 + args.len();
    let shape_id = super::shape::function_bound_shape();
    let Some(raw) = closure_alloc_storage_no_collect(count) else {
        let mut captures = [0u64; 3 + MAX_INLINE_ARGS];
        captures[0] = target;
        captures[1] = receiver;
        captures[2] = super::dispatch::bound::inline_args_marker(args.len(), true);
        for (slot, arg) in captures[3..].iter_mut().zip(args) {
            *slot = arg.to_bits();
        }
        return closure_alloc_init_collecting(
            &super::BOUND_FUNCTION_INFO,
            count as u32,
            captures.as_ptr(),
            true,
            shape_id,
        );
    };
    note_closure_alloc();
    let closure = raw as *mut ClosureHeader;
    (*closure).capture_count = count as u32;
    (*closure).shape_id = shape_id;
    (*closure).info = &super::BOUND_FUNCTION_INFO;
    // GC_STORE_AUDIT(INIT): fresh closure, null own-property edge.
    super::props::clear_store(closure);
    let slots = closure_capture_slots_mut(closure);
    // GC_STORE_AUDIT(BARRIERED): initialized managed captures, newborn barrier.
    slots.write(target);
    slots.add(1).write(receiver);
    slots
        .add(2)
        .write(super::dispatch::bound::inline_args_marker(args.len(), true));
    for (i, arg) in args.iter().enumerate() {
        // GC_STORE_AUDIT(BARRIERED): Each inline bound argument written into capture slot3+i is covered by runtime_write_barrier_newborn_slots(closure, slots, count) whenever newborn_parent_needs_barrier is true; complete capture extent includes these arguments (alloc.rs542-553).
        slots.add(3 + i).write(arg.to_bits());
    }
    if crate::gc::newborn_parent_needs_barrier(closure as usize) {
        crate::gc::runtime_write_barrier_newborn_slots(closure as usize, slots, count);
    }
    closure
}

/// One-call birth of a fresh (non-singleton) capturing closure: allocation,
/// header, capture slots and layout in a single runtime entry.
///
/// Replaces `js_closure_alloc` + one `js_closure_set_capture_bits` per
/// capture, where every setter re-resolved the header, re-checked forwarding,
/// re-dispatched on the object kind for the layout note and paid the write
/// barrier's page-table classification again. Here the slots are copied in
/// bulk from `captures_ptr`, the layout is classified once from the finished
/// slots, and the barrier resolves the parent once for all slots. The
/// pointer-free sentinel fill `js_closure_alloc` performs is unnecessary:
/// every slot is written before the object is reachable from anywhere.
///
/// `captures_ptr` slots are plain capture bits. Boxed births use the sibling
/// entry below to avoid per-address capture masks.
#[unsafe(no_mangle)]
pub extern "C" fn js_closure_alloc_init(
    info: *const crate::closure::JsFunctionInfo,
    capture_count: u32,
    captures_ptr: *const u64,
) -> *mut ClosureHeader {
    note_closure_alloc();
    let actual_count = ordinary_capture_count(capture_count);
    if actual_count == 0 || captures_ptr.is_null() {
        return js_closure_alloc(info, capture_count);
    }
    // Raw input words are valid only on the no-collect arm. The fallback
    // owns mutable roots before allocating and never reads the input again.
    // Resolved BEFORE the storage exists: minting a base shape touches only
    // the shape table, never the GC heap.
    let shape_id = super::shape::birth_shape_for_body(info);
    let own = info_own_slots(info);
    let raw = match closure_alloc_storage_no_collect(actual_count + own) {
        Some(raw) => raw,
        None => {
            return closure_alloc_init_collecting(
                info,
                capture_count,
                captures_ptr,
                false,
                shape_id,
            )
        }
    };
    let ptr = raw as *mut ClosureHeader;
    unsafe {
        (*ptr).capture_count = capture_count;
        (*ptr).shape_id = shape_id;
        (*ptr).info = info;
        // GC_STORE_AUDIT(INIT): fresh closure, null props edge.
        super::props::clear_store(ptr);
        let slots = closure_capture_slots_mut(ptr);
        // A handful of captures is the common case; a counted store loop
        // beats the `memcpy` PLT call the runtime-length copy compiles to
        // (perf: 2.6% of a one-capture birth was that call).
        if actual_count <= 8 {
            for i in 0..actual_count {
                // GC_STORE_AUDIT(BARRIERED): copied captures are followed by
                // the closure layout/barrier rebuild below (`any_pointer`),
                // exactly as the `copy_nonoverlapping` arm beneath this one.
                std::ptr::write(slots.add(i), *captures_ptr.add(i));
            }
        } else {
            std::ptr::copy_nonoverlapping(captures_ptr, slots, actual_count);
        }
        hole_own_slots(slots.add(actual_count), own);
        let any_pointer =
            crate::gc::layout_init_from_slots(ptr as *mut u8, slots as *const u64, actual_count);
        // Pointer-free births (numbers, booleans, SSO strings) have nothing
        // for a barrier to remember or shade; the classification above
        // already proved it. A pointer-bearing birth from the no-collect
        // nursery path owes the remembered set nothing either (its header is
        // not TENURED) and needs no shading while no incremental cycle is live
        // anywhere — the runtime twin of codegen's #7511 parent gate, read from
        // the live header, so a cycle or a promotion still takes the barrier.
        if any_pointer && crate::gc::newborn_parent_needs_barrier(ptr as usize) {
            crate::gc::runtime_write_barrier_newborn_slots(
                ptr as usize,
                slots as *const u64,
                actual_count,
            );
        }
    }
    ptr
}

/// Compiler-proven fixed-layout birth. `header` packs the capture count/flags
/// in its low word and the intrinsic ShapeId in its high word. At most three
/// capture words arrive in registers and are stored directly in the payload.
/// No buffer copy, body classification or shape lookup occurs on this path.
///
/// All captures use UNKNOWN's tag-checked scan (ordinary tagged values and raw
/// box pointers alike). On a nursery refusal the one shared collecting helper
/// roots the input words before allocating, then reads their current addresses.
#[unsafe(no_mangle)]
pub extern "C" fn js_closure_alloc_small(
    info: *const crate::closure::JsFunctionInfo,
    header: u64,
    capture0: u64,
    capture1: u64,
    capture2: u64,
) -> *mut ClosureHeader {
    let capture_count = header as u32;
    let count = ordinary_capture_count(capture_count);
    let shape_id = (header >> 32) as u32;
    assert!(count <= 3);
    debug_assert!(
        shape_id >= crate::codegen_abi::FUNCTION_LAYOUT_WORD
            && (shape_id < crate::codegen_abi::FUNCTION_LAYOUT_WORD + 4
                || shape_id
                    == crate::codegen_abi::FUNCTION_LAYOUT_WORD
                        + crate::codegen_abi::NON_CONSTRUCTOR_FAMILY_INDEX)
    );
    let own = info_own_slots(info);
    let Some(raw) = closure_alloc_storage_no_collect(count + own) else {
        let words = [capture0, capture1, capture2];
        return closure_alloc_init_collecting(
            info,
            capture_count,
            words.as_ptr(),
            true,
            LayoutWord(shape_id),
        );
    };
    note_closure_alloc();
    let closure = raw as *mut ClosureHeader;
    unsafe {
        // GC_STORE_AUDIT(INIT): the two adjacent scalar header words
        // are one immediate layout image; neither word is a GC edge.
        #[cfg(target_endian = "little")]
        closure.cast::<u64>().write(header);
        #[cfg(target_endian = "big")]
        {
            (*closure).capture_count = capture_count;
            (*closure).shape_id = shape_id;
        }
        (*closure).info = info;
        // GC_STORE_AUDIT(INIT): fresh closure, null own-property edge.
        super::props::clear_store(closure);
        let slots = closure_capture_slots_mut(closure);
        // GC_STORE_AUDIT(BARRIERED): fresh UNKNOWN slots, completed before
        // publication and shaded by the newborn barrier below when required.
        if count > 0 {
            slots.write(capture0);
        }
        // GC_STORE_AUDIT(BARRIERED): same newborn capture range.
        if count > 1 {
            slots.add(1).write(capture1);
        }
        // GC_STORE_AUDIT(BARRIERED): same newborn capture range.
        if count > 2 {
            slots.add(2).write(capture2);
        }
        hole_own_slots(slots.add(count), own);
        if count != 0 && crate::gc::newborn_parent_needs_barrier(closure as usize) {
            crate::gc::runtime_write_barrier_newborn_slots(closure as usize, slots, count);
        }
    }
    closure
}

/// Fresh closure birth with raw box pointers, possibly mixed with ordinary
/// captures. Identity, body Shape and capture flags are identical to
/// `js_closure_alloc`; boxes themselves are shared, never copied. UNKNOWN
/// capture layout keeps tag-checked tracing in the header without an address
/// mask. The slow arm roots both tagged values and raw box pointers before
/// any allocation and installs their current addresses afterwards.
#[unsafe(no_mangle)]
pub extern "C" fn js_closure_alloc_init_boxed(
    info: *const crate::closure::JsFunctionInfo,
    capture_count: u32,
    captures_ptr: *const u64,
) -> *mut ClosureHeader {
    let actual_count = ordinary_capture_count(capture_count);
    if actual_count == 0 || captures_ptr.is_null() {
        return js_closure_alloc(info, capture_count);
    }
    let shape_id = super::shape::birth_shape_for_body(info);
    js_closure_alloc_fixed(
        info,
        (u64::from(shape_id.0) << 32) | u64::from(capture_count),
        captures_ptr,
    )
}

/// Larger compiler-proven births share the same fixed header contract as
/// `js_closure_alloc_small`. Only the capture volume needs a buffer copy.
#[unsafe(no_mangle)]
pub extern "C" fn js_closure_alloc_fixed(
    info: *const crate::closure::JsFunctionInfo,
    header: u64,
    captures_ptr: *const u64,
) -> *mut ClosureHeader {
    let capture_count = header as u32;
    let actual_count = ordinary_capture_count(capture_count);
    let shape_id = (header >> 32) as u32;
    if actual_count == 0 || captures_ptr.is_null() {
        return closure_alloc_empty(info, capture_count, LayoutWord(shape_id));
    }
    let own = info_own_slots(info);
    match closure_alloc_storage_no_collect(actual_count + own) {
        Some(raw) => {
            note_closure_alloc();
            let closure = raw as *mut ClosureHeader;
            unsafe {
                // GC_STORE_AUDIT(INIT): scalar count and ShapeId header image.
                #[cfg(target_endian = "little")]
                closure.cast::<u64>().write(header);
                #[cfg(target_endian = "big")]
                {
                    (*closure).capture_count = capture_count;
                    (*closure).shape_id = shape_id;
                }
                (*closure).info = info;
                // GC_STORE_AUDIT(INIT): fresh closure, null props edge.
                super::props::clear_store(closure);
                // The nursery allocator already supplies UNKNOWN. Mixed raw
                // boxes and tagged words use its tag-checked scan directly;
                // making the payload pointer-free and then classifying every
                // capture merely returns it to the same UNKNOWN state.
                debug_assert_eq!(
                    (*(raw.sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader))._reserved
                        & crate::gc::GC_LAYOUT_STATE_MASK,
                    0, // GC_LAYOUT_UNKNOWN, as supplied by arena allocation.
                );
                let slots = closure_capture_slots_mut(closure);
                // GC_STORE_AUDIT(BARRIERED): every capture is initialized
                // before publication; UNKNOWN traces raw and tagged words,
                // and the newborn barrier below shades them when required.
                if actual_count <= 8 {
                    for i in 0..actual_count {
                        // GC_STORE_AUDIT(BARRIERED): the same fresh capture range.
                        slots.add(i).write(*captures_ptr.add(i));
                    }
                } else {
                    std::ptr::copy_nonoverlapping(captures_ptr, slots, actual_count);
                }
                hole_own_slots(slots.add(actual_count), own);
                if crate::gc::newborn_parent_needs_barrier(closure as usize) {
                    crate::gc::runtime_write_barrier_newborn_slots(
                        closure as usize,
                        slots,
                        actual_count,
                    );
                }
            }
            closure
        }
        None => closure_alloc_init_collecting(
            info,
            capture_count,
            captures_ptr,
            true,
            LayoutWord(shape_id),
        ),
    }
}

#[cold]
#[optimize(size)]
#[inline(never)]
fn closure_alloc_init_collecting(
    info: *const crate::closure::JsFunctionInfo,
    capture_count: u32,
    captures_ptr: *const u64,
    boxed: bool,
    shape_id: LayoutWord,
) -> *mut ClosureHeader {
    let count = ordinary_capture_count(capture_count);
    let scope = crate::gc::RuntimeHandleScope::new();
    let values = unsafe { std::slice::from_raw_parts(captures_ptr, count) };
    let rooted = scope.root_nanbox_u64_slice_iter(values);
    let closure = closure_alloc_empty(info, capture_count, shape_id);
    // Read through the roots only after the allocation; consume them while
    // installing slots, without any intervening collecting operation.
    unsafe { closure_install_fresh_capture_words(closure, rooted, boxed) };
    closure
}

/// Write `values` into the capture slots of `closure`, a closure fresh from
/// `js_closure_alloc` (pointer-free birth state, no allocation since), in ONE
/// step: raw stores, one layout decision (`GC_LAYOUT_UNKNOWN` when any word
/// can be a pointer — no per-slot mask, no side-table entry to prune at the
/// next minor), one newborn barrier. Every word must be one the tag-checked
/// scan understands: a NaN-boxed value, a raw heap pointer, or 0.
///
/// # Safety
/// `closure` is fresh and holds at least `values.len()` capture slots; the
/// values are current (read through roots AFTER the allocation).
pub(crate) unsafe fn closure_install_boxed_captures(closure: *mut ClosureHeader, values: &[u64]) {
    closure_install_fresh_capture_words(closure, values.iter().copied(), true);
}

/// The parent has its pointer-free birth layout, and no operation in this
/// installer can collect. A rooted iterator may therefore refresh each word
/// directly into its final slot before one layout decision and barrier.
unsafe fn closure_install_fresh_capture_words(
    closure: *mut ClosureHeader,
    values: impl ExactSizeIterator<Item = u64>,
    boxed: bool,
) {
    let count = values.len();
    debug_assert!(real_capture_count((*closure).capture_count) as usize >= count);
    let slots = closure_capture_slots_mut(closure);
    let mut any_pointer = false;
    for (i, bits) in values.enumerate() {
        // GC_STORE_AUDIT(BARRIERED): fresh closure captures, followed by the
        // one layout decision and newborn barrier below.
        std::ptr::write(slots.add(i), bits);
        if boxed {
            any_pointer |= crate::gc::layout_pointer_bearing_bits(bits);
        }
    }
    let pointer_layout = if boxed {
        if any_pointer {
            crate::gc::layout_init_unknown_fresh(closure as *mut u8);
        }
        any_pointer
    } else {
        crate::gc::layout_init_from_slots(closure as *mut u8, slots, count)
    };
    if pointer_layout {
        if crate::gc::newborn_parent_needs_barrier(closure as usize) {
            crate::gc::runtime_write_barrier_newborn_slots(
                closure as usize,
                slots as *const u64,
                count,
            );
        }
    }
}

#[inline]
pub unsafe fn closure_capture_slots_mut(closure: *mut ClosureHeader) -> *mut u64 {
    (closure as *mut u8).add(std::mem::size_of::<ClosureHeader>()) as *mut u64
}

#[inline]
unsafe fn closure_capture_slots(closure: *const ClosureHeader) -> *const u64 {
    (closure as *const u8).add(std::mem::size_of::<ClosureHeader>()) as *const u64
}

#[inline]
pub unsafe fn note_closure_capture_slot(
    closure: *mut ClosureHeader,
    index: usize,
    value_bits: u64,
) {
    // Standard generational-GC discipline: callers store `value_bits` into the
    // slot *before* calling here; we then record the layout bit and fire the
    // post-store write barrier. The captured value remains rooted on the
    // caller's Rust stack between the store and this call, so a minor GC
    // triggered in that window cannot drop it.
    let slot = closure_capture_slots_mut(closure).add(index);
    crate::gc::layout_note_slot(closure as usize, index, value_bits);
    // The caller wrote the slot of this live closure: its header carries the
    // generation proof, as on the bulk-init path above.
    crate::gc::runtime_write_barrier_resolved_slot(closure as usize, slot as usize, value_bits);
}

#[inline]
pub unsafe fn rebuild_closure_layout_and_barriers(closure: *mut ClosureHeader, slot_count: usize) {
    let slots = closure_capture_slots_mut(closure);
    crate::gc::layout_rebuild_from_slots(closure as *mut u8, slots as *const u64, slot_count);
    for i in 0..slot_count {
        let slot = slots.add(i);
        crate::gc::runtime_write_barrier_slot(closure as usize, slot as usize, *slot);
    }
}

#[inline]
pub(crate) unsafe fn gc_capture_slot_range(
    closure: *mut ClosureHeader,
) -> Option<crate::gc::HeapSlotRange> {
    if closure.is_null() {
        return None;
    }
    let capture_count = real_capture_count((*closure).capture_count) as usize;
    if capture_count > 1_000_000 {
        return None;
    }
    // The body's own slots follow the captures (`JsFunctionInfo::own_slots`).
    let own_slots = closure_own_slot_count(closure);
    Some(crate::gc::HeapSlotRange::new(
        closure_capture_slots_mut(closure),
        capture_count + own_slots,
    ))
}

/// Allocate a closure with space for captured values.
/// The two high bits of `capture_count` may carry `CAPTURES_THIS_FLAG` (the
/// LAST capture slot holds `this`) and `NO_THIS_REBIND_FLAG`. Both are
/// preserved in the stored header; the allocation size uses only the count
/// (`real_capture_count`).
/// Returns pointer to ClosureHeader
/// The own slots a body's function objects are born with
/// (`JsFunctionInfo::own_slots`): every birth reserves them after the captures.
#[inline(always)]
fn info_own_slots(info: *const crate::closure::JsFunctionInfo) -> usize {
    if info.is_null() {
        0
    } else {
        unsafe { (*info).own_slots as usize }
    }
}

/// An own slot is born a hole: its key is own, its value not made yet.
#[inline(always)]
unsafe fn hole_own_slots(slots: *mut u64, own: usize) {
    for i in 0..own {
        // GC_STORE_AUDIT(POINTER_FREE): the hole tag is an immediate, never a heap reference.
        slots.add(i).write(crate::value::TAG_HOLE);
    }
}

/// The own slots `closure` HAS: its info's count when its cell holds them
/// after its captures. Every birth reserves them; a cell born without the
/// room (an image cell) has none, and its own values live in its bag. The
/// cell's size says which, so no birth and its info can disagree.
///
/// # Safety
/// `closure` is a live closure cell.
#[inline(always)]
pub unsafe fn closure_own_slot_count(closure: *const ClosureHeader) -> usize {
    let info = (*closure).info;
    if info.is_null() {
        return 0;
    }
    // Every birth (runtime funnel, codegen inline birth, realm image cell)
    // reserves exactly `info.own_slots` after the captures.
    let own = (*info).own_slots as usize;
    debug_assert!(
        own == 0 || {
            let header = crate::value::addr_class::honest_header(closure as usize);
            header.size as usize
                >= crate::gc::GC_HEADER_SIZE
                    + std::mem::size_of::<ClosureHeader>()
                    + (real_capture_count((*closure).capture_count) as usize + own) * 8
        },
        "a closure was born without room for its info's own slots"
    );
    own
}

#[unsafe(no_mangle)]
pub extern "C" fn js_closure_alloc(
    info: *const crate::closure::JsFunctionInfo,
    capture_count: u32,
) -> *mut ClosureHeader {
    let shape_id = super::shape::birth_shape_for_body(info);
    closure_alloc_empty(info, capture_count, shape_id)
}

/// A non-capturing literal: the compiler supplies its intrinsic ShapeId.
#[unsafe(no_mangle)]
pub extern "C" fn js_closure_alloc_empty(
    info: *const crate::closure::JsFunctionInfo,
    shape_id: u32,
) -> *mut ClosureHeader {
    let shape_id = LayoutWord(shape_id);

    closure_alloc_empty(info, 0, shape_id)
}

#[inline(never)]
fn closure_alloc_empty(
    info: *const crate::closure::JsFunctionInfo,
    capture_count: u32,
    shape_id: LayoutWord,
) -> *mut ClosureHeader {
    note_closure_alloc();
    let actual_count = ordinary_capture_count(capture_count);
    let own = info_own_slots(info);
    let raw = closure_alloc_storage(actual_count + own);
    let ptr = raw as *mut ClosureHeader;

    unsafe {
        (*ptr).capture_count = capture_count; // Preserve flag in high bit
        (*ptr).shape_id = shape_id;
        (*ptr).info = info;
        // GC_STORE_AUDIT(INIT): fresh closure, null props edge.
        super::props::clear_store(ptr);
        // #7154: a fresh closure's capture slots are raw recycled arena bytes.
        // They are invisible to the collector while the layout says
        // POINTER_FREE, but any code path (conservative scan, diagnostic
        // from-space scan, a later layout rebuild over the whole slot range)
        // that reads them decodes garbage as a reference. Initialize them to a
        // non-pointer sentinel, mirroring what `js_object_alloc` does for
        // object fields and what #7138 did for unused array capacity.
        let slots = closure_capture_slots_mut(ptr);
        for i in 0..actual_count {
            // GC_STORE_AUDIT(INIT): fresh closure capture slot, pointer-free sentinel.
            std::ptr::write(slots.add(i), crate::value::TAG_UNDEFINED);
        }
        hole_own_slots(slots.add(actual_count), own);
        crate::gc::layout_init_pointer_free(ptr as *mut u8);
    }

    ptr
}

pub static CLOSURE_ALLOC_COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Count one closure allocation: [`CLOSURE_ALLOC_COUNT`] under the MT
/// profile. A test build also counts it on the allocating thread, since the
/// global count is shared by every test running in parallel; a test measures
/// its own allocations with [`closure_allocs_on_this_thread`].
#[inline(always)]
fn note_closure_alloc() {
    crate::promise::bump(&CLOSURE_ALLOC_COUNT);
    #[cfg(test)]
    CLOSURE_ALLOCS_ON_THREAD.with(|c| c.set(c.get() + 1));
}

#[cfg(test)]
thread_local! {
    static CLOSURE_ALLOCS_ON_THREAD: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Closures allocated on the calling thread so far (test builds).
#[cfg(test)]
pub(crate) fn closure_allocs_on_this_thread() -> u64 {
    CLOSURE_ALLOCS_ON_THREAD.with(|c| c.get())
}
pub static CLOSURE_CAP_SINGLETON_HIT: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);
pub static CLOSURE_CAP_SINGLETON_MISS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

/// Singleton-cached closure allocation for non-capturing closures and FuncRef
/// wrappers. The same body info always yields the SAME ClosureHeader, so a
/// hot loop like `arr.filter(x => x.kind === 'foo')` doesn't allocate (and
/// trigger GC against) a fresh closure on every iteration.
///
/// Per-call cost: one thread-local hashmap lookup + one branch + one load.
/// Avoids even the nursery allocation for hot no-capture cases — a single
/// hot non-capturing closure inside a tight for-loop used to be a visible
/// allocation source in sync-hotpath / perf-comprehensive.
///
/// Safety: the cached closure has zero captures, so it has no per-call
/// state — sharing it across all call sites is observationally identical
/// to allocating fresh. The closure is GC-rooted by the singleton table's
/// mutable scanner so it stays live across collections.
#[unsafe(no_mangle)]
pub extern "C" fn js_closure_alloc_singleton(
    info: *const crate::closure::JsFunctionInfo,
) -> *mut ClosureHeader {
    // Fast path: already cached. Drop the borrow before any potential
    // alloc so allocation/GC can re-enter SINGLETON_CLOSURES if needed.
    if let Some(cached) = SINGLETON_CLOSURES.with(|s| s.borrow().get(&(info as usize)).copied()) {
        return cached;
    }
    // The body's one no-capture closure, minted on its first use whichever
    // init asks first: the SNAP census counts it as the runtime's.
    let _census = crate::snap_census::first_use();
    let allocated = js_closure_alloc(info, 0);
    SINGLETON_CLOSURES.with(|s| {
        s.borrow_mut().insert(info as usize, allocated);
    });
    crate::gc::runtime_write_barrier_root_raw_ptr(allocated as *const u8);
    allocated
}

/// The no-capture singleton `js_closure_alloc_singleton` already minted for
/// `info`, without minting one. Lets a caller that decorates the singleton
/// (name, length) do so once rather than on every lookup. The table's slot is
/// GC-rewritten, so a value read here is current until the next allocation.
pub(crate) fn singleton_closure_if_cached(
    info: *const crate::closure::JsFunctionInfo,
) -> Option<*mut ClosureHeader> {
    SINGLETON_CLOSURES.with(|s| s.borrow().get(&(info as usize)).copied())
}

/// Mutable GC scanner for singleton closure caches.
///
/// No-capture cache values are raw closure pointers. Captured cache entries
/// additionally keep a bit-exact capture tuple as the cache key; each key word
/// can be a NaN-boxed JSValue or a raw heap pointer, matching closure capture
/// storage. The mutable visitor lets copied-minor rewrite both the closure's
/// heap capture slots and the cache key words after moving young captures.
pub fn scan_singleton_closure_roots_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    SINGLETON_CLOSURES.with(|s| {
        let mut closures = s.borrow_mut();
        for closure in closures.values_mut() {
            visitor.visit_raw_mut_ptr_slot(closure);
        }
    });
    SINGLETON_CAPTURED_CLOSURES.with(|s| {
        let mut captured = s.borrow_mut();
        for cache in captured.values_mut() {
            for entry in cache.entries.iter_mut() {
                visitor.visit_raw_mut_ptr_slot(&mut entry.closure);
                for word in entry.captures.iter_mut() {
                    visitor.visit_nanbox_u64_slot(word);
                }
                // A copying collection may have rewritten pointer-bearing
                // capture words. Keep the non-semantic prefilter synchronized
                // with the exact tuple that remains authoritative.
                entry.fingerprint = capture_fingerprint(&entry.captures);
            }
            // Fingerprints and exact tuples were just rewritten in place. A
            // hint is disposable acceleration state; clearing avoids an
            // address-derived pre-GC fingerprint/index ever being consulted.
            cache.clear_hints();
        }
    });
}

#[cfg(test)]
pub(crate) fn test_clear_singleton_closure_caches() {
    perry_closure_forget_singletons_v1();
}

/// Embedder FFI: forget this heap's singleton closure caches, so the next
/// non-capturing closure / function reference of each body is a fresh
/// allocation. For an embedder that starts an image afresh in a new realm of
/// the same heap (a new document of the same page in one process): a cached
/// closure keeps the realm it was allocated in, and a host does not run a
/// callback whose realm is gone. Closures already handed out stay valid.
/// Returns how many cached closures were forgotten.
#[unsafe(no_mangle)]
pub extern "C" fn perry_closure_forget_singletons_v1() -> usize {
    let plain = SINGLETON_CLOSURES.with(|s| {
        let mut s = s.borrow_mut();
        let n = s.len();
        s.clear();
        n
    });
    let captured = SINGLETON_CAPTURED_CLOSURES.with(|s| {
        let mut s = s.borrow_mut();
        let n = s.values().map(|cache| cache.entries.len()).sum::<usize>();
        s.clear();
        n
    });
    CAPTURED_MISS_STREAK.with(|s| s.borrow_mut().clear());
    plain + captured
}

#[cfg(test)]
pub(crate) fn test_seed_singleton_closure_cache(
    info: *const crate::closure::JsFunctionInfo,
    closure: *mut ClosureHeader,
) {
    SINGLETON_CLOSURES.with(|s| {
        s.borrow_mut().insert(info as usize, closure);
    });
}

#[cfg(test)]
pub(crate) fn test_seed_captured_singleton_closure_cache(
    info: *const crate::closure::JsFunctionInfo,
    capture_key: Vec<u64>,
    closure: *mut ClosureHeader,
) {
    SINGLETON_CAPTURED_CLOSURES.with(|s| {
        s.borrow_mut()
            .entry(info as usize)
            .or_insert_with(CapturedClosureCache::new)
            .insert(capture_fingerprint(&capture_key), capture_key, closure);
    });
}

#[cfg(test)]
pub(crate) fn test_singleton_closure_cache_entry(
    info: *const crate::closure::JsFunctionInfo,
) -> Option<*mut ClosureHeader> {
    SINGLETON_CLOSURES.with(|s| s.borrow().get(&(info as usize)).copied())
}

#[cfg(test)]
pub(crate) fn test_captured_singleton_closure_cache_entries(
    info: *const crate::closure::JsFunctionInfo,
) -> Vec<(Vec<u64>, *mut ClosureHeader)> {
    SINGLETON_CAPTURED_CLOSURES.with(|s| {
        s.borrow()
            .get(&(info as usize))
            .map(|cache| {
                cache
                    .entries
                    .iter()
                    .map(|entry| (entry.captures.clone(), entry.closure))
                    .collect()
            })
            .unwrap_or_default()
    })
}
/// Maximum number of (captures-tuple, ClosureHeader) entries cached
/// per-`func_ptr` in `SINGLETON_CAPTURED_CLOSURES`. Sized to absorb the
/// parallel-instance async-await pattern (e.g. `Promise.all` of N
/// concurrent unitOfWork calls each capturing their own boxed
/// `__async_step`) without filling the cache when N is large. The
/// LRU eviction inside the slot list keeps the most-recently-seen
/// entries hot. Empirical: capping at 64 keeps memory bounded but
/// covers the per-batch fan-out shape (50 promises) found in
/// `benchmarks/app-patterns/kernels/promise_all_chains.ts`. A literal
/// whose captures never repeat is disabled by the miss streak below, and
/// disabling it drops the cache together with every root it held.
///
/// 2026-09-24: that kernel no longer reaches this cache (0 hits, 0 misses
/// under `PERRY_MT_PROFILE=1` at 8 and at 64 slots); its async steps are
/// served by the step-chain reuse instead. 64 is kept as the tuned value
/// rather than cut on the evidence of a workload that no longer exercises it.
const MAX_CAPTURED_CLOSURE_SLOTS: usize = 64;
const _: () = assert!(
    MAX_CAPTURED_CLOSURE_SLOTS <= u8::MAX as usize,
    "hint_indices_plus_one stores an entry index plus one in a u8"
);
/// Per-body cache miss-streak counter for the adaptive bypass.
/// Closures whose captures change every call (per-call boxes for
/// `__step` / `__gen_state`, etc.) miss 100% of the time on the
/// captures-tuple cache; after `CAPTURED_MISS_STREAK_DISABLE` consecutive
/// misses we mark the body as "cache-disabled" and route it to a
/// direct `js_closure_alloc + memcpy` with no HashMap touch, no Vec scan,
/// no Vec::to_vec capture-tuple allocation. Disabling drops the cache and
/// its roots; bypass remains permanent for this literal. Hits before the
/// threshold reset the counter.
const CAPTURED_MISS_STREAK_DISABLE: u32 = 256;
const CAPTURED_DISABLED_SENTINEL: u32 = u32::MAX;
crate::perry_thread_local! {
    static CAPTURED_MISS_STREAK: RefCell<crate::fast_hash::PtrHashMap<usize, u32>> =
        RefCell::new(crate::fast_hash::new_ptr_hash_map());
}

/// Per-body bounded LRU cache for closures with captures. Exact capture
/// bits select a cached closure; misses allocate a fresh closure. After a
/// sustained miss streak, drop the cache and bypass it for this literal.
///
/// `captures_ptr` points at `capture_count` consecutive 8-byte values
/// matching the layout `js_closure_set_capture_f64` writes.
#[unsafe(no_mangle)]
pub extern "C" fn js_closure_alloc_with_captures_singleton(
    info: *const crate::closure::JsFunctionInfo,
    capture_count: u32,
    captures_ptr: *const u64,
) -> *mut ClosureHeader {
    let n = ordinary_capture_count(capture_count);
    let captures_slice: &[u64] = if n == 0 || captures_ptr.is_null() {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(captures_ptr, n) }
    };
    let fingerprint = capture_fingerprint(captures_slice);

    // Adaptive bypass: if this body has missed the cache N times in
    // a row, skip the cache entirely. Async-step closures (`__step` /
    // `next` / `throw` / `__then_v` / `__then_e`) all capture a fresh
    // box pointer per invocation so they miss 100% of the time; the
    // bypass turns cache-lookup overhead into a direct allocation + memcpy.
    let streak =
        CAPTURED_MISS_STREAK.with(|m| m.borrow().get(&(info as usize)).copied().unwrap_or(0));
    if streak == CAPTURED_DISABLED_SENTINEL {
        crate::promise::bump(&CLOSURE_CAP_SINGLETON_MISS);
        let capture_scope = crate::gc::RuntimeHandleScope::new();
        let capture_handles: Vec<_> = captures_slice
            .iter()
            .map(|bits| capture_scope.root_nanbox_u64(*bits))
            .collect();
        let allocated = js_closure_alloc(info, capture_count);
        if n > 0 && !captures_ptr.is_null() {
            let rewritten_captures: Vec<u64> = capture_handles
                .iter()
                .map(|handle| handle.get_nanbox_u64())
                .collect();
            unsafe {
                let dest = closure_capture_slots_mut(allocated);
                // GC_STORE_AUDIT(BARRIERED): copied captures are followed by closure layout/barrier rebuild.
                std::ptr::copy_nonoverlapping(rewritten_captures.as_ptr(), dest, n);
                rebuild_closure_layout_and_barriers(allocated, n);
            }
        }
        return allocated;
    }

    // Fast path: use the tuple fingerprint's direct-mapped hint, then exact
    // bit-equality of every capture slot. Hint collisions fall back to the
    // bounded entry scan and repair the hint. Entries carry a monotonic
    // last-use timestamp, so lookups no longer memmove the Vec yet full-cache
    // eviction preserves the same least-recently-used policy.
    if let Some(cached) = SINGLETON_CAPTURED_CLOSURES.with(|s| {
        let mut s = s.borrow_mut();
        s.get_mut(&(info as usize))
            .and_then(|cache| cache.lookup(fingerprint, captures_slice))
    }) {
        crate::promise::bump(&CLOSURE_CAP_SINGLETON_HIT);
        // Cache hit — reset the streak so a workload that briefly
        // thrashed then settled into stable captures gets caching back.
        CAPTURED_MISS_STREAK.with(|m| {
            m.borrow_mut().insert(info as usize, 0);
        });
        return cached;
    }
    crate::promise::bump(&CLOSURE_CAP_SINGLETON_MISS);

    // Slow path: allocate, populate captures, and insert with a fresh usage
    // timestamp. If the entry list is full, replace its oldest timestamp.
    let capture_scope = crate::gc::RuntimeHandleScope::new();
    let capture_handles: Vec<_> = captures_slice
        .iter()
        .map(|bits| capture_scope.root_nanbox_u64(*bits))
        .collect();
    let allocated = js_closure_alloc(info, capture_count);
    let rewritten_captures: Vec<u64> = capture_handles
        .iter()
        .map(|handle| handle.get_nanbox_u64())
        .collect();
    if n > 0 && !captures_ptr.is_null() {
        unsafe {
            let dest = closure_capture_slots_mut(allocated);
            // GC_STORE_AUDIT(BARRIERED): cached closure captures are followed by layout/barrier rebuild.
            std::ptr::copy_nonoverlapping(rewritten_captures.as_ptr(), dest, n);
            rebuild_closure_layout_and_barriers(allocated, n);
        }
    }
    crate::gc::runtime_write_barrier_root_raw_ptr(allocated as *const u8);
    for &bits in &rewritten_captures {
        crate::gc::runtime_write_barrier_root_nanbox(bits);
    }
    SINGLETON_CAPTURED_CLOSURES.with(|s| {
        let mut s = s.borrow_mut();
        s.entry(info as usize)
            .or_insert_with(CapturedClosureCache::new)
            .insert(
                capture_fingerprint(&rewritten_captures),
                rewritten_captures,
                allocated,
            );
    });
    // Bump the miss-streak counter; flip to disabled sentinel when we
    // hit the threshold.
    CAPTURED_MISS_STREAK.with(|m| {
        let mut m = m.borrow_mut();
        let entry = m.entry(info as usize).or_insert(0);
        if *entry < CAPTURED_DISABLED_SENTINEL - 1 {
            *entry += 1;
            if *entry >= CAPTURED_MISS_STREAK_DISABLE {
                *entry = CAPTURED_DISABLED_SENTINEL;
                // Removing the value frees entries, capture tuples and lazy
                // hints, and removes every GC root owned by this literal.
                // The returned closure remains owned by the caller.
                SINGLETON_CAPTURED_CLOSURES.with(|s| {
                    s.borrow_mut().remove(&(info as usize));
                });
            }
        }
    });
    allocated
}

/// Get the function pointer from a closure
#[unsafe(no_mangle)]
pub extern "C" fn js_closure_get_func(closure: *const ClosureHeader) -> *const u8 {
    crate::closure::get_valid_func_ptr(closure)
}

/// Get a captured value (as f64) by index
#[unsafe(no_mangle)]
pub extern "C" fn js_closure_get_capture_f64(closure: *const ClosureHeader, index: u32) -> f64 {
    f64::from_bits(js_closure_get_capture_bits(closure, index))
}

/// Set a captured value (as f64) by index
#[unsafe(no_mangle)]
pub extern "C" fn js_closure_set_capture_f64(closure: *mut ClosureHeader, index: u32, value: f64) {
    js_closure_set_capture_bits(closure, index, value.to_bits());
}

/// Get a captured value's raw JSValueBits by index.
#[unsafe(no_mangle)]
pub extern "C" fn js_closure_get_capture_bits(closure: *const ClosureHeader, index: u32) -> u64 {
    if closure.is_null() {
        return 0;
    }
    unsafe {
        if index as usize >= real_capture_count((*closure).capture_count) as usize {
            return 0;
        }
        *closure_capture_slots(closure).add(index as usize)
    }
}

/// What a call of the function value `bits` returns, when its body is
/// exactly `return <captured binding>` (`FN_RETURNS_CAPTURE` on its info):
/// the same loads the body executes (the capture word, then the value in the
/// cell it names when the binding lives in one), at the same moment. `None`
/// for every other value or body, and for a binding in its dead zone
/// (`TAG_TDZ`, which the call reports by throwing) or a hole: the caller then
/// makes the call.
///
/// No allocation, no user code, no collection: a GC leaf. Every word read is
/// the closure's own data, its cell's, or its immutable info. The flag is the
/// license: codegen sets it only for a body that is exactly these loads, and
/// the closure's capture slot holds the binding's cell from birth (the cell
/// rule, `box::is_live_capture_cell`), so the cell is read as the body reads
/// it, unchecked. The mutator never sees a forwarded object.
///
/// # Safety
/// `bits` is any value of the running agent.
#[inline]
pub(crate) unsafe fn returned_capture_bits(bits: u64) -> Option<u64> {
    let header = crate::value::addr_class::pointer_value_header(bits)?;
    if header.obj_type != crate::gc::GC_TYPE_CLOSURE {
        return None;
    }
    let closure = (bits & crate::value::POINTER_MASK) as *const ClosureHeader;
    let info = (*closure).info;
    if info.is_null() || (*info).flags & crate::codegen_abi::FN_RETURNS_CAPTURE == 0 {
        return None;
    }
    debug_assert!((*info).trusted_code.is_null());
    let index = (*info).trusted_captures;
    if index >= real_capture_count((*closure).capture_count) {
        return None;
    }
    let word = *closure_capture_slots(closure).add(index as usize);
    let value = match (*info).trusted_boxed_mask {
        0 => word,
        // The binding's cell: a JSValue box (its value at offset 0) or a
        // scope object (the binding's slot), as the body reads it.
        cell_offset => {
            debug_assert!(crate::r#box::is_live_capture_cell(word));
            *(((word & crate::value::POINTER_MASK) + (cell_offset - 1)) as *const u64)
        }
    };
    if value == crate::value::TAG_TDZ || value == crate::value::TAG_HOLE {
        return None;
    }
    Some(value)
}

/// Set a captured value's raw JSValueBits by index.
#[unsafe(no_mangle)]
pub extern "C" fn js_closure_set_capture_bits(
    closure: *mut ClosureHeader,
    index: u32,
    value_bits: u64,
) {
    if closure.is_null() {
        return;
    }
    unsafe {
        let captures_ptr = closure_capture_slots_mut(closure);
        crate::gc::satb_pre_store(captures_ptr.add(index as usize) as *const u64);
        // GC_STORE_AUDIT(BARRIERED): closure bits capture write is immediately recorded via note_closure_capture_slot.
        *captures_ptr.add(index as usize) = value_bits;
        note_closure_capture_slot(closure, index as usize, value_bits);
    }
}

/// Store a plain word (an id, fd, index, flag, length, a static name pointer, a
/// function entry address) into a capture slot of a fresh closure. The word is
/// not a GC edge, so the closure layout is left as it is: the generic setters
/// note the slot through `layout_pointer_bearing_bits`, which calls any
/// 8-aligned word >= 0x1000 a pointer, so a word that merely lands 8-aligned
/// (a link-placed address, a counter value) would demote a pointer-free
/// closure to a pointer-bearing layout. Linking, code motion or counter values
/// must not change runtime work. Real heap references keep the pointer setters.
#[inline]
pub fn closure_set_capture_word(closure: *mut ClosureHeader, index: u32, word: i64) {
    if closure.is_null() {
        return;
    }
    unsafe {
        // GC_STORE_AUDIT(POINTER_FREE): the word is not a heap reference; the collector never reads it as an edge.
        *closure_capture_slots_mut(closure).add(index as usize) = word as u64;
    }
}

/// Store a heap reference (the address of a GC object: a promise, a closure,
/// an array, an object, a cell) into a capture slot, as a `POINTER_TAG` value.
/// A capture slot is a JS value slot: the collector reads it as value bits, so
/// the edge carries its tag like every other value and is never a bare
/// address. Null stays the zero word. Read it back with
/// [`closure_capture_ref`].
///
/// Out of line, like the `extern "C"` setter it replaces at each call site:
/// the tag is applied in one body instead of at every site.
#[inline(never)]
pub fn closure_set_capture_ref(closure: *mut ClosureHeader, index: u32, addr: i64) {
    let addr = addr as u64 & crate::value::POINTER_MASK;
    let bits = if addr == 0 {
        0
    } else {
        crate::value::POINTER_TAG | addr
    };
    js_closure_set_capture_bits(closure, index, bits);
}

/// The address a capture slot written by [`closure_set_capture_ref`] holds:
/// the payload of a pointer-, string- or bigint-tagged word, 0 for an empty
/// slot or any other value. An untagged word is returned as it is: a slot
/// whose writer still stores the bare address. Out of line for the same reason
/// as the setter.
#[inline(never)]
pub fn closure_capture_ref(closure: *const ClosureHeader, index: u32) -> i64 {
    let bits = js_closure_get_capture_bits(closure, index);
    let tag = bits & crate::value::TAG_MASK;
    if tag == crate::value::POINTER_TAG
        || tag == crate::value::STRING_TAG
        || tag == crate::value::BIGINT_TAG
    {
        (bits & crate::value::POINTER_MASK) as i64
    } else if tag == 0 {
        bits as i64
    } else {
        0
    }
}

/// A code address (a function entry) stored as a plain capture word.
pub(crate) fn closure_set_code_word(closure: *mut ClosureHeader, index: u32, code: usize) {
    closure_set_capture_word(closure, index, code as i64);
}

/// Set a capture slot which codegen has proven contains a raw variable-box
/// pointer. Keeping this separate from the generic setter prevents arbitrary
/// pointer-shaped JS values from becoming false box-lifetime edges.
#[unsafe(no_mangle)]
pub extern "C" fn js_closure_set_box_capture_ptr(
    closure: *mut ClosureHeader,
    index: u32,
    value: i64,
) {
    js_closure_set_capture_bits(
        closure,
        index,
        crate::value::POINTER_TAG | (value as u64 & crate::value::POINTER_MASK),
    );
}

/// Get a captured value (as i64 pointer) by index
#[unsafe(no_mangle)]
pub extern "C" fn js_closure_get_capture_ptr(closure: *const ClosureHeader, index: u32) -> i64 {
    js_closure_get_capture_bits(closure, index) as i64
}

/// Set a captured value (as i64 pointer) by index
#[unsafe(no_mangle)]
pub extern "C" fn js_closure_set_capture_ptr(closure: *mut ClosureHeader, index: u32, value: i64) {
    js_closure_set_capture_bits(closure, index, value as u64);
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_CLOSURE_GET_CAPTURE_BITS: extern "C" fn(*const ClosureHeader, u32) -> u64 =
    js_closure_get_capture_bits;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_CLOSURE_SET_CAPTURE_BITS: extern "C" fn(*mut ClosureHeader, u32, u64) =
    js_closure_set_capture_bits;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_CLOSURE_SET_BOX_CAPTURE_PTR: extern "C" fn(*mut ClosureHeader, u32, i64) =
    js_closure_set_box_capture_ptr;

/// `PERRY_GC_CENSUS`: singleton-closure caches (entries point INTO the GC
/// heap; only the table storage is counted here).
pub(super) fn singleton_closure_census() -> Vec<crate::gc::census::SideTableRow> {
    use crate::gc::census::{map_bytes, vec_bytes};
    let mut rows = Vec::new();
    SINGLETON_CLOSURES.with(|m| {
        let m = m.borrow();
        rows.push(("closure.singletons", m.len(), map_bytes(&m)));
    });
    SINGLETON_CAPTURED_CLOSURES.with(|m| {
        let m = m.borrow();
        let inner: usize = m
            .values()
            .map(|c| {
                vec_bytes(&c.entries)
                    + c.hints
                        .as_ref()
                        .map_or(0, |_| std::mem::size_of::<CapturedClosureHints>())
                    + c.entries
                        .iter()
                        .map(|e| vec_bytes(&e.captures))
                        .sum::<usize>()
            })
            .sum();
        rows.push((
            "closure.captured_singletons",
            m.len(),
            map_bytes(&m) + inner,
        ));
    });
    rows
}
