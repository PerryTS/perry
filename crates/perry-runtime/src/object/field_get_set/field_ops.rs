//! Field set/get FFI entry points + WARN_NULL_PTR circuit breaker.
//! Pure relocation out of field_get_set.rs (issue #1103 split).

use super::*;

// Issue #922: Rate-limit and bound the [WARN_NULL_PTR] message stream
// + abort the process when a runaway loop is detected.
//
// Background: when codegen emits an `Expr::New { ... }` whose constructor
// args include a NULL POINTER_TAG (typically the result of a cross-module
// reference to an export that didn't link, or an async-step rejected-
// before-resolved capture), every constructor invocation calls
// `js_object_set_field` once per field. One `eprintln!` line per call would drown the
// actionable signal in noise (#922: 5.7M+ identical lines on a single Fastify route hit).
//
// Hard limits + circuit breaker:
//   * The per-call [WARN_NULL_PTR] log line is gated behind PERRY_DEBUG=1
//     (issue #924) and ALSO rate-limited to `WARN_NULL_PTR_LOG_LIMIT`
//     (=64) per thread under PERRY_DEBUG so even debug runs don't drown
//     in noise. After the limit a one-time `...further entries suppressed`
//     notice fires.
//   * `WARN_NULL_PTR_ABORT_LIMIT` (=100_000) -- if the SAME obj+
//     field_index has been written with a null POINTER_TAG this many
//     times consecutively, eprintln a one-line diagnostic and trigger
//     `std::process::abort()`. This is UNCONDITIONAL (not gated by
//     PERRY_DEBUG) because a 100K-iteration same-site loop is real
//     corruption, not happy-path noise. The async-step reentry guard
//     at `crates/perry-runtime/src/promise.rs::ASYNC_STEP_REENTRY_BOUND`
//     bounds the loop at 10K iterations BEFORE this fires in the normal
//     case; this is the catch-all for paths the async-step guard misses
//     (e.g. sync `throw_not_callable` inside a non-async fastify hook).
const WARN_NULL_PTR_LOG_LIMIT: u64 = 64;
const WARN_NULL_PTR_ABORT_LIMIT: u64 = 100_000;

crate::perry_thread_local! {
    static WARN_NULL_PTR_STATE: std::cell::Cell<WarnNullPtrState>
        = const { std::cell::Cell::new(WarnNullPtrState {
            total_count: 0,
            last_obj: 0,
            last_field_index: u32::MAX,
            consecutive_same_site: 0,
        }) };
}

#[derive(Copy, Clone)]
struct WarnNullPtrState {
    total_count: u64,
    last_obj: usize,
    last_field_index: u32,
    consecutive_same_site: u64,
}

#[cold]
#[optimize(size)]
#[inline(never)]
fn record_warn_null_ptr(obj: *mut ObjectHeader, field_index: u32, class_id: u32) {
    let (total_count, should_abort) = WARN_NULL_PTR_STATE.with(|cell| {
        let mut s = cell.get();
        s.total_count = s.total_count.saturating_add(1);
        let same_site = s.last_obj == obj as usize && s.last_field_index == field_index;
        s.consecutive_same_site = if same_site {
            s.consecutive_same_site.saturating_add(1)
        } else {
            1
        };
        s.last_obj = obj as usize;
        s.last_field_index = field_index;
        let total = s.total_count;
        let abort = s.consecutive_same_site >= WARN_NULL_PTR_ABORT_LIMIT;
        cell.set(s);
        (total, abort)
    });
    // perry#924: the per-call log is gated behind PERRY_DEBUG=1. Even
    // under PERRY_DEBUG we cap at WARN_NULL_PTR_LOG_LIMIT occurrences
    // per thread (issue #922 -- the production loop produced 5.7M of
    // these and the actionable signal got buried).
    if cfg!(perry_diagnostics)
        && total_count <= WARN_NULL_PTR_LOG_LIMIT
        && std::env::var_os("PERRY_DEBUG").is_some()
    {
        eprintln!(
            "[WARN_NULL_PTR] js_object_set_field: null POINTER_TAG at obj={:p} field_index={} class_id={} -- replacing with undefined",
            obj, field_index, class_id
        );
        if total_count == WARN_NULL_PTR_LOG_LIMIT {
            eprintln!(
                "[WARN_NULL_PTR] further entries suppressed after {} occurrences -- this usually indicates an unresolved import or an uninitialized cross-module export being constructed into an object field",
                WARN_NULL_PTR_LOG_LIMIT
            );
        }
    }
    if should_abort {
        eprintln!(
            "[PERRY ABORT] js_object_set_field: detected runaway null POINTER_TAG writes at obj={:p} field_index={} class_id={} ({}+ consecutive same-site writes -- issue #922 circuit breaker). Common cause: an async function throws across an await boundary inside try/catch AND the catch arm re-enters the same await, OR an unresolved import was constructed into a field. Convert to a result-tag pattern (see issue #921 workaround) or check perry --print-hir for an uninitialized capture.",
            obj, field_index, class_id, WARN_NULL_PTR_ABORT_LIMIT
        );
        std::process::abort();
    }
}

/// A Number has one encoding in every JS value: the raw double. No store into
/// an object field slot carries the INT32 word (top 32 bits `0x7FFE_0000`;
/// the top-16 test would also match prototype refs, `0x7FFE_0001`), so a
/// field the facts prove holds Numbers is read as a plain double. Debug
/// builds only: the callers are `#[cfg(debug_assertions)]` statements, so
/// a release build compiles the store entries exactly as before.
#[cfg(debug_assertions)]
#[inline(always)]
pub(crate) fn debug_assert_one_number_encoding(bits: u64) {
    debug_assert!(
        bits >> 32 != 0x7FFE_0000,
        "INT32 Number word {bits:#018x} stored into an object field"
    );
}

/// Set a field on an object by index
#[unsafe(no_mangle)]
pub extern "C" fn js_object_set_field(obj: *mut ObjectHeader, field_index: u32, value: JSValue) {
    #[cfg(debug_assertions)]
    debug_assert_one_number_encoding(value.bits());
    let obj = {
        let b = obj as u64;
        let t = b >> 48;
        if t >= 0x7FF8 {
            if t == 0x7FFC
                || (b & 0x0000_FFFF_FFFF_FFFF) == 0
                || (b & 0x0000_FFFF_FFFF_FFFF) < 0x10000
            {
                return;
            }
            (b & 0x0000_FFFF_FFFF_FFFF) as *mut ObjectHeader
        } else {
            obj
        }
    };
    if obj.is_null() || (obj as usize) < 0x10000 {
        return;
    }
    unsafe {
        // Bounds check: guard against out-of-range field writes that corrupt adjacent
        // arena allocations. js_object_alloc_with_shape uses max(field_count, 8) physical
        // slots, but the stored field_count is the logical count. Class objects from
        // js_object_alloc_class_with_keys use exactly field_count slots.
        // We use a generous limit of max(field_count, 8) to avoid false positives from
        // js_object_alloc_with_shape's extra padding while still catching real overflows.
        if crate::object::overflow::has_overflow(obj)
            && field_index >= crate::object::object_live_slot_count(obj)
        {
            crate::object::overflow::store_index(obj, field_index, value.bits());
            return;
        }
        if crate::object::overflow::has_overflow(obj)
            && field_index < crate::object::object_live_slot_count(obj)
        {
            let old = crate::object::field_get_set::object_field_at_with_live(
                obj,
                field_index,
                crate::object::object_live_slot_count(obj),
            );
            if old.bits() == crate::value::TAG_HOLE && value.bits() != crate::value::TAG_HOLE {
                let shape = crate::object::shapes::object_shape_descriptor(obj).unwrap();
                // The key whose storage slot this is: a slot-permuted list's
                // key `field_index` is another key.
                let keys = crate::object::ObjectKeys::new(
                    shape.keys as usize as *mut ArrayHeader,
                    shape.logical_key_count,
                );
                let key = (0..keys.count())
                    .find(|&p| keys.storage_slot(p) == field_index)
                    .map_or(JSValue::undefined(), |p| keys.get(p));
                if key.is_any_string() {
                    let raw =
                        crate::value::js_get_string_pointer_unified(f64::from_bits(key.bits()));
                    crate::object::overflow::store_routed(
                        obj,
                        raw as *const crate::StringHeader,
                        f64::from_bits(value.bits()),
                    );
                    return;
                }
            }
        }
        let stored_field_count = crate::object::object_live_slot_count(obj);
        let alloc_limit = crate::object::object_inline_capacity(obj);
        if field_index >= alloc_limit {
            eprintln!(
                "[PERRY WARN] js_object_set_field: OOB write field_index={} alloc_limit={} (field_count={}) obj={:p} class_id={}",
                field_index, alloc_limit, stored_field_count, obj, (*obj).class_id
            );
            return;
        }
        // Guard: null POINTER_TAG (0x7FFD_0000_0000_0000) is never legitimate -- replace with undefined.
        // The diagnostic + circuit breaker live in `record_warn_null_ptr` (issue #922).
        // perry#924: the [WARN_NULL_PTR] log line itself is gated behind
        // `PERRY_DEBUG=1` inside `record_warn_null_ptr`; the circuit
        // breaker abort path is unconditional (it's a real corruption
        // signal, not happy-path noise).
        let vbits = value.bits();
        let value = if (vbits >> 48) == 0x7FFD && (vbits & 0x0000_FFFF_FFFF_FFFF) == 0 {
            record_warn_null_ptr(obj, field_index, (*obj).class_id);
            JSValue::undefined()
        } else {
            value
        };
        // #7164 publication order (same invariant as the two "#7154
        // publication order" sites in field_set_by_name/tail.rs): widen
        // `field_count` FIRST, before the store. `object::gc_field_slot_range`
        // bounds the collector's view of the payload by `field_count`, so a
        // write at an index the count does not yet cover is invisible to BOTH
        // tracing and evacuation rewriting -- a pointer stored there is never
        // marked (swept while live) and never rewritten (stale from-space
        // pointer left in a live slot) by a copying minor. This is the
        // BY-INDEX counterpart of that bug: `alloc_limit` above already bounds
        // `field_index` below the physical capacity, and every physical slot
        // is undefined-initialized at allocation (`object/alloc.rs`), so
        // widening here can only ever expose non-pointer sentinels ahead of
        // the store that is about to fill this one in.
        //
        // #8113: `stored_field_count` is reused rather than re-read. The bound
        // is a shape-table probe now, not a header word, and nothing between
        // the read above and here can change it (the null-pointer guard only
        // substitutes the VALUE).
        if field_index >= stored_field_count {
            set_object_live_slot_count(obj, field_index + 1);
        }
        // The funnel: the field-representation store check (charter step 5).
        crate::object::store_object_field_slot(obj, field_index as usize, value.bits());
    }
}

/// Get the class ID of an object.
///
/// Returns 0 unless `obj` is a real GC-arena-allocated class instance.
/// Issue #350 (round 2): the codegen's `idispatch` tower for unknown-receiver
/// method calls (e.g. `set.has(c)` when the static type is `ReadonlySet<T>`,
/// or `a.componentTypeSet.has(c)` where `a` is `Archetype | undefined`) uses
/// this function to compare the receiver's class id against every user
/// class implementing the same method name. Without the GC-type guard we
/// blindly read 4 bytes at offset 4 of the receiver — which for a
/// `SetHeader` (layout `{ size: u32, capacity: u32, elements: *mut f64 }`) is
/// its `capacity` field. `js_set_alloc(0)` defaults capacity to 4, which
/// collides with whichever user class lands at id 4, routing the call into the
/// wrong method body and crashing on the bogus `this` pointer.
///
/// # Perry-GC leaf contract (#9480)
///
/// Codegen may keep dispatch operands in SSA across this probe. Its complete
/// call graph is address-range checks, Set/Map registry membership reads, a
/// validated `GcHeader` read, and the final scalar `class_id` load. Registry
/// lookup can initialize/consult Rust TLS storage but cannot allocate in the
/// Perry heap, poll its collector, invoke generated JavaScript, or throw. This
/// is `extern "C"` (not `C-unwind`) and has no explicit panic/throw path, so it
/// cannot unwind back into generated code.
#[unsafe(no_mangle)]
pub extern "C" fn js_object_get_class_id(obj: *const ObjectHeader) -> u32 {
    if crate::value::addr_class::is_handle_band(obj as usize) {
        return 0;
    }
    // The GC-kind check below already excludes Map and Set headers.
    unsafe {
        if !is_valid_obj_ptr(obj as *const u8) {
            return 0;
        }
        let gc_header =
            (obj as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
        if crate::gc_type_is_not_object!((*gc_header).obj_type) {
            return 0;
        }
        (*obj).class_id
    }
}

/// Free an object (for manual memory management / testing)
#[unsafe(no_mangle)]
pub extern "C" fn js_object_free(_obj: *mut ObjectHeader) {
    // No-op: GC handles deallocation of arena-allocated objects
}

/// Convert an object pointer to a JSValue
#[unsafe(no_mangle)]
pub extern "C" fn js_object_to_value(obj: *const ObjectHeader) -> JSValue {
    JSValue::pointer(obj as *const u8)
}

/// Extract an object pointer from a JSValue
#[unsafe(no_mangle)]
pub extern "C" fn js_value_to_object(value: JSValue) -> *mut ObjectHeader {
    value.as_pointer::<ObjectHeader>() as *mut ObjectHeader
}

/// Get a field as f64 (returns raw JSValue bits as f64)
/// This preserves NaN-boxing for strings and other pointer types
#[unsafe(no_mangle)]
pub extern "C" fn js_object_get_field_f64(obj: *const ObjectHeader, field_index: u32) -> f64 {
    let value = js_object_get_field(obj, field_index);
    f64::from_bits(value.bits())
}

/// Set a field from f64 (interprets raw bits as JSValue)
/// This preserves NaN-boxing for strings and other pointer types
#[unsafe(no_mangle)]
pub extern "C" fn js_object_set_field_f64(obj: *mut ObjectHeader, field_index: u32, value: f64) {
    // Check frozen flag — frozen objects reject all writes
    if !obj.is_null() && (obj as usize) > 0x10000 {
        unsafe {
            let gc =
                (obj as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
            if (*gc)._reserved & crate::gc::OBJ_FLAG_FROZEN != 0 {
                return;
            }
        }
    }
    js_object_set_field(obj, field_index, JSValue::from_bits(value.to_bits()));
}

/// Set a field by index with a raw f64 value (for dynamic object creation)
/// This is a convenience wrapper that takes field_index as u32 and value as f64.
/// Honors `Object.freeze` and per-key `writable: false` descriptors so codegen
/// paths that resolve property writes to a field index still respect the JS
/// invariants set up by `Object.defineProperty`.
#[unsafe(no_mangle)]
pub extern "C" fn js_object_set_field_by_index(
    obj: *mut ObjectHeader,
    key: *const crate::string::StringHeader,
    field_index: u32,
    value: f64,
) {
    #[cfg(debug_assertions)]
    debug_assert_one_number_encoding(value.to_bits());
    if obj.is_null() || (obj as usize) < 0x10000 {
        return;
    }
    unsafe {
        // Frozen objects reject all writes.
        let gc = (obj as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
        if (*gc)._reserved & crate::gc::OBJ_FLAG_FROZEN != 0 {
            return;
        }
        // Per-key writable / accessor check when the key string is provided.
        if !key.is_null() {
            let name_ptr = (key as *const u8).add(std::mem::size_of::<crate::StringHeader>());
            let name_len = (*key).byte_len as usize;
            let name_bytes = std::slice::from_raw_parts(name_ptr, name_len);
            if let Ok(name) = std::str::from_utf8(name_bytes) {
                // Gate on the per-object descriptor flag: `ACCESSOR_DESCRIPTORS`
                // is keyed by raw address, so a fresh object reusing a freed
                // address must not pick up the previous tenant's stale accessor
                // (it would silently drop `obj.k = v` for a getter-only stale
                // entry). A fresh allocation has the flag clear.
                if super::super::object_has_descriptors(obj as usize) {
                    if let Some(acc) = get_accessor_descriptor(obj as usize, name) {
                        if acc.set != 0 {
                            let closure = (acc.set & crate::value::POINTER_MASK)
                                as *const crate::closure::ClosureHeader;
                            if !closure.is_null() {
                                crate::closure::js_closure_call1(
                                    closure,
                                    crate::closure::plain_call_receiver(),
                                    value,
                                );
                            }
                        }
                        return;
                    }
                }
                if let Some(attrs) = get_property_attrs(obj as usize, name) {
                    if !attrs.writable() {
                        return;
                    }
                }
            }
        }
    }
    js_object_set_field(obj, field_index, JSValue::from_bits(value.to_bits()));
}

/// Set the keys array for an object (used for Object.keys() support)
/// The keys_array should be an array of string pointers
///
/// #10868 step 2.5 stage 1b: the list is canonicalized on the way in. The
/// census named this site — 21 of the 24 remaining duplicate-content mints on
/// the same-content fixture came from here — and that is the whole argument
/// for a census over a perf gate: a producer outside the funnel costs a
/// duplicate LAYOUT, which no timing and no parity row can see.
#[unsafe(no_mangle)]
pub extern "C" fn js_object_set_keys(obj: *mut ObjectHeader, keys_array: *mut ArrayHeader) {
    unsafe {
        let scope = crate::gc::RuntimeHandleScope::new();
        let obj_handle = scope.root_raw_mut_ptr(obj);
        // Generated code hands in a freshly built, exclusively owned list.
        let keys = crate::object::ObjectKeys::owned(keys_array);
        let len = keys.count();
        let proof = crate::object::canonical_keys::SharedLayout::of_receiver(obj);
        let (published, obj) = obj_handle.across_mut(|| match proof {
            Some(proof) => {
                crate::object::canonical_keys::canonicalize(&proof, keys_array, len).view()
            }
            // A latched receiver's list is its own; publishing it as a shared
            // layout is what lost 407 of 8,192 keys before the proof existed.
            None => keys,
        });
        set_object_keys(obj, published);
        // S5: every key the list places past the live inline bound is a
        // SPILL position, and the ShapeId just published proves storage for
        // it (`spill_reserve_claimed`). The caller's later
        // `js_object_set_field` writes inline slots only.
        let live = crate::object::object_live_slot_count(obj);
        // `spill_reserve_claimed` roots the receiver itself across its
        // allocations; the handle re-reads it for every position.
        for index in live..len {
            obj_handle.with_mut_ptr(|obj: *mut ObjectHeader| {
                crate::object::spill_reserve_claimed(obj as usize, index as usize)
            });
        }
    }
}
