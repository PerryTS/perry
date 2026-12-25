//! push / pop / shift / unshift / set_length / delete + grow primitive.
use super::*;
use crate::proxy_hooks::{proxy_delete, proxy_get, proxy_has, proxy_set};
use crate::{gc, string, value};
use std::ptr;

#[path = "push_pop/growth.rs"]
mod growth;
use growth::initialize_growth_slack;
pub(super) use growth::install_array_growth_forwarding_with;
#[cfg(test)]
pub(crate) use growth::GrowInPlaceTestGuard;

#[path = "push_pop/guards.rs"]
mod guards;
pub(crate) use guards::array_length_is_non_writable;
pub(super) use guards::throw_cannot_delete_array_index;
use guards::throw_frozen_array_mutation;
use guards::throw_non_writable_length;
pub(crate) use guards::{push_guard, throw_non_extensible_array_push};

#[inline]
pub(crate) fn guard_writable_length(arr: *const ArrayHeader) {
    if array_length_is_non_writable(arr) {
        throw_non_writable_length();
    }
}

/// The `_reserved` flags of `arr`'s header when that header is a plain
/// `GC_TYPE_ARRAY`, read without re-classifying an already-resolved head.
/// `None` for anything else `clean_arr_ptr` can hand back unchanged (a typed
/// array, a Buffer), which keeps the registry-probing generic helpers in
/// charge of those.
#[inline]
unsafe fn resolved_plain_array_flags(arr: *const ArrayHeader) -> Option<u16> {
    let gc_header = super::header::array_gc_header(arr)?;
    (crate::gc_type_is_array!((*gc_header).obj_type)).then(|| (*gc_header)._reserved)
}

crate::cteval!(pure);
/// Guard called from the static `push_single`/`push` codegen path so that
/// frozen + non-writable-`length` checks fire even for `arr.push()` with no
/// arguments.  ECMA-262 §23.1.3.21 always performs `Set(O,"length",…,true)`;
/// `argc` is the call's static argument count, which decides whether the first
/// failing `Set` is the element add or the `length` write ([`push_guard`]).
#[unsafe(no_mangle)]
pub extern "C" fn js_array_push_guard(arr: *mut ArrayHeader, argc: u32) {
    let arr = clean_arr_ptr_mut(arr);
    if arr.is_null() {
        return;
    }
    push_guard(arr, argc);
}

#[unsafe(no_mangle)]
pub extern "C" fn js_array_grow(arr: *mut ArrayHeader, min_capacity: u32) -> *mut ArrayHeader {
    if arr.is_null() || (arr as usize) < 0x1000 {
        return js_array_alloc(min_capacity);
    }
    // Issue #233: resolve any existing forwarding chain before deciding
    // whether to grow — caller may pass a stale pre-grow pointer.
    let arr = clean_arr_ptr_mut(arr);
    if arr.is_null() {
        return js_array_alloc(min_capacity);
    }
    // SAFETY: `clean_arr_ptr_mut` returned a live, forwarding-resolved head.
    unsafe { grow_backing::<true>(arr, min_capacity) }
}

crate::cteval!(pure);
/// Room for one more element in a plain array whose push admission generated
/// code has just proved, without collecting.
///
/// The inline push tier (`expr/array_push.rs`) reaches here only from its
/// `apush.nofwd` block, after it read a live, non-forwarded `GC_TYPE_ARRAY`
/// header with no integrity bits, a null named layout and a pristine prototype
/// chain, and the only test that failed was `length < capacity`. It then stores
/// the element inline into the returned head, exactly as it does when there is
/// room, so a regrowth no longer pays the generic push (`push_spec_if_plain`,
/// the descriptor guard, a handle scope, the classifying slot store).
///
/// The head returned has `capacity > length`, and is either `arr` itself
/// (extended in place, see [`growth::try_extend_in_place`]) or a young
/// replacement with a forwarding stub left at `arr`. Null means "declined,
/// nothing changed": anything this would have to collect for, a receiver the
/// cheap header re-check does not admit, an old or large source. The caller
/// then takes its complete push.
///
/// Never collects, never runs JavaScript, never throws: the caller's value and
/// receiver registers stay valid across the call. Not a GC leaf: a large grow
/// births young-large storage, which arms the loop poll
/// (`arm_young_after_large_birth`), so its class is `AllocOnly`.
#[unsafe(no_mangle)]
pub extern "C" fn js_array_grow_for_push(arr: *mut ArrayHeader) -> *mut ArrayHeader {
    let Some(header) = (unsafe { value::addr_class::try_read_gc_header(arr as usize) }) else {
        return ptr::null_mut();
    };
    if crate::gc_type_is_not_array!(header.obj_type)
        || header.gc_flags & (gc::GC_FLAG_FORWARDED | gc::GC_FLAG_TENURED) != 0
        || header._reserved & (gc::OBJ_FLAG_SEALED | gc::OBJ_FLAG_NO_EXTEND | gc::OBJ_FLAG_FROZEN)
            != 0
    {
        return ptr::null_mut();
    }
    unsafe {
        let length = (*arr).length;
        // `%Array.prototype%` (which must refuse) owns a named layout, so it
        // is declined here with every other receiver that has one.
        if length != (*arr).capacity || length >= 100_000_000 || !(*arr).named.is_null() {
            return ptr::null_mut();
        }
        // The in-place arm first, on the header just read: it needs none of
        // `grow_backing`'s re-classification.
        let header = (arr as *mut u8).sub(gc::GC_HEADER_SIZE) as *mut gc::GcHeader;
        if growth::try_extend_in_place(arr, header, grown_capacity(length, length + 1)) {
            return arr;
        }
        grow_backing::<false>(arr, length + 1)
    }
}

/// The capacity a grow from `old_capacity` asks for: at least 16 more slots,
/// doubling once that is more, clamped to the allocation ceiling, and never
/// below `min_capacity` (which the caller validates against the ceiling).
#[inline]
fn grown_capacity(old_capacity: u32, min_capacity: u32) -> u32 {
    let grown = std::cmp::max(
        old_capacity.saturating_mul(2),
        old_capacity.saturating_add(16),
    );
    let doubled = std::cmp::min(grown, super::alloc::ARRAY_MAX_CAPACITY);
    std::cmp::max(doubled, min_capacity)
}

/// [`js_array_grow`] on a resolved head. With `MAY_COLLECT == false` a grow
/// the open nursery block cannot serve returns null with nothing changed,
/// instead of allocating where a collection could run, and so does a request
/// the collecting form would answer by throwing (an `%Array.prototype%`
/// receiver, a capacity past the allocation ceiling): that instantiation
/// neither collects nor throws, and its caller retries through the complete
/// form.
///
/// # Safety
/// `arr` is a live, forwarding-resolved array head.
pub(super) unsafe fn grow_backing<const MAY_COLLECT: bool>(
    arr: *mut ArrayHeader,
    min_capacity: u32,
) -> *mut ArrayHeader {
    grow_backing_to::<MAY_COLLECT>(arr, min_capacity, false)
}

/// Give the fresh, unpublished array `arr` a capacity of at least
/// `capacity` slots and return its head: `arr` itself when it already has
/// them or the open nursery block can lengthen it where it stands, else a
/// replacement of exactly that capacity (the old head becomes a forwarding
/// stub nobody holds). The birth of an at-rest Array whose length may move
/// reserves its proven upper bound this way (`layout_slot::
/// js_array_rest_reserve`), so no later store reallocates it. May collect.
///
/// # Safety
/// `arr` is a live, forwarding-resolved array head.
pub(crate) unsafe fn reserve_capacity(arr: *mut ArrayHeader, capacity: u32) -> *mut ArrayHeader {
    grow_backing_to::<true>(arr, capacity, true)
}

/// [`grow_backing`]; `exact` asks for `min_capacity` slots and no growth
/// slack ([`reserve_capacity`]).
///
/// # Safety
/// `arr` is a live, forwarding-resolved array head.
unsafe fn grow_backing_to<const MAY_COLLECT: bool>(
    arr: *mut ArrayHeader,
    min_capacity: u32,
    exact: bool,
) -> *mut ArrayHeader {
    if let Some(flags) = unsafe { resolved_plain_array_flags(arr) } {
        if flags & (gc::OBJ_FLAG_SEALED | gc::OBJ_FLAG_NO_EXTEND | gc::OBJ_FLAG_FROZEN) != 0 {
            // The collecting form answers "no room" with the unchanged head;
            // the no-collect form promises room on every non-null return.
            return if MAY_COLLECT { arr } else { ptr::null_mut() };
        }
    } else if !MAY_COLLECT {
        return ptr::null_mut();
    } else if array_is_sealed_or_no_extend(arr) || array_is_frozen(arr) {
        return arr;
    }
    unsafe { grow_backing_unguarded::<MAY_COLLECT>(arr, min_capacity, exact) }
}

/// [`grow_backing_to`] without the integrity refusal: the store of a sealed
/// or non-extensible Array grows when its `length` does (ArraySetLength adds
/// no property). Every element add goes through the guarded form.
///
/// # Safety
/// `arr` is a live, forwarding-resolved array head.
unsafe fn grow_backing_unguarded<const MAY_COLLECT: bool>(
    arr: *mut ArrayHeader,
    min_capacity: u32,
    exact: bool,
) -> *mut ArrayHeader {
    unsafe {
        let old_capacity = (*arr).capacity;
        if min_capacity <= old_capacity {
            return arr;
        }
        #[cfg(feature = "external-gc")]
        if gc::host_active() {
            if !MAY_COLLECT {
                return ptr::null_mut();
            }
            gc::host_array_growth_prepare(arr as usize);
        }
        // A sparse Array's far elements live in its named layout. A store
        // that grows over them must take them in (`adopt_sparse_indices`),
        // which the no-collect form does not do: it declines.
        let sparse_source = (*arr).length > old_capacity;
        if sparse_source && !MAY_COLLECT {
            return ptr::null_mut();
        }
        // DEC 250 (i): `%Array.prototype%` never gains an element. It has no
        // element room (`seal_realm`), and this is the one place an existing
        // array's capacity grows, so every dense add to it (push, unshift,
        // splice, concat-into, a store past its end) arrives here; a sparse
        // index store refuses in `note_array_index_write`. Cold: only a real
        // reallocation asks.
        if arr as usize == super::array_prototype_addr_if_resolved() {
            if !MAY_COLLECT {
                return ptr::null_mut();
            }
            crate::object::builtin_proto::refuse_index_add(
                crate::object::builtin_proto::BuiltinProto::Array,
            );
        }

        // Double up to ARRAY_MAX_CAPACITY, or honor a larger minimum.
        // The allocation ceiling keeps both the u32 byte size and the
        // capacity word (which shares the shape-id band) representable.
        // Clamp doubling before validating min_capacity so only a request
        // beyond the ceiling throws, rather than an oversized growth factor.
        //
        // A small array grows by at least 16 slots: a fresh `[]` (four slots)
        // filled by a loop otherwise reallocates at 4, 8, 16 and 32 elements,
        // and each reallocation (allocate, copy, forwarding stub) costs about
        // 800 instructions, against about 55 for an in-capacity push. Sixteen
        // pushes into `[]` paid two of them, 64% of the loop (the chess
        // engine's per-node move lists); now one. Large arrays still double.
        let wanted = if exact {
            min_capacity
        } else {
            grown_capacity(old_capacity, min_capacity)
        };
        if !MAY_COLLECT
            && wanted as usize + crate::array::key_attrs_reserve(arr)
                > super::alloc::ARRAY_MAX_CAPACITY as usize
        {
            return ptr::null_mut();
        }
        // The no-collect form has just declined every request past the
        // ceiling, so `wanted` is its capacity as is. Only the collecting form
        // can answer with the RangeError, and the no-collect one carries no
        // edge to the throw at all (`js_array_grow_for_push` never throws).
        let new_capacity = if MAY_COLLECT {
            super::alloc::array_capacity_or_throw(wanted)
        } else {
            wanted
        };
        // A named-property reserve (`named_props.rs`) travels with the array:
        // the replacement allocation keeps the same number of physical slots
        // in front of logical element 0, so `capacity` excludes them on both
        // sides and the element copy below is verbatim at the same byte offset.
        let old_header = (arr as *mut u8).sub(gc::GC_HEADER_SIZE) as *mut gc::GcHeader;
        // The common case of a loop filling a fresh array: nothing was
        // allocated after it, so the open nursery block can lengthen it where
        // it stands. No copy, no forwarding stub, no new address for an alias
        // to chase (see `try_extend_in_place`).
        if growth::try_extend_in_place(arr, old_header, new_capacity) {
            return if sparse_source {
                growth::adopt_sparse_indices(arr, old_capacity)
            } else {
                arr
            };
        }
        let reserve = crate::array::key_attrs_reserve(arr);
        // The source is a live allocation, so its size is within the ceiling.
        // The no-collect form declined a target past it above; only the
        // collecting form can still meet the RangeError here.
        let old_size = array_byte_size_within_ceiling(old_capacity as usize + reserve);
        let new_size = if MAY_COLLECT {
            array_byte_size(new_capacity as usize + reserve)
        } else {
            array_byte_size_within_ceiling(new_capacity as usize + reserve)
        };

        // A growth stub outlives the array operation: aliases can keep its
        // address and `clean_arr_ptr` follows it on a later access. Therefore
        // a non-moving source must not forward into the copying nursery. A
        // minor does not trace a retained `GC_FLAG_FORWARDED` stub as a normal
        // array object, so its payload forwarding word is outside ordinary
        // layout and remembered-set scanning. It would neither move nor retain
        // a young target; resetting from-space would leave the permanent old
        // stub pointing at recycled bytes.
        //
        // For a young source, use the nursery only when the already-open block
        // can satisfy the grow without collecting, and a large target only
        // when its young dedicated backing needs no collection either (it is
        // non-moving, so a young stub may forward into it like into Eden).
        // If that allocation would collect, the source may be promoted while
        // its handle is reloaded; birth the target old instead so the
        // post-collection source cannot acquire the same old->young
        // forwarding edge.
        //
        // An image source is the exception: its stub is immortal and its
        // forwarding word is a root every collector visits, copies through and
        // rewrites (`gc::image_cells::install_image_forwarding`), so a young
        // target is as safe behind it as behind any remembered image slot.
        let source_generation = crate::arena::classify_heap_generation(arr as usize);
        let source_is_image =
            growth::growth_stub_source(arr as usize) == growth::GrowthStubSource::Image;
        let source_requires_old_target = !source_is_image
            && ((*old_header).gc_flags & gc::GC_FLAG_TENURED != 0
                || !matches!(source_generation, crate::arena::HeapGeneration::Nursery));
        if !MAY_COLLECT
            && (source_requires_old_target
                || crate::gc_type_is_not_array!((*old_header).obj_type)
                || (*old_header).gc_flags & gc::GC_FLAG_ARENA == 0)
        {
            return ptr::null_mut();
        }
        let young = if source_requires_old_target {
            ptr::null_mut()
        } else {
            let small = crate::arena::arena_alloc_gc_no_collect(new_size, 8, gc::GC_TYPE_ARRAY);
            if small.is_null() {
                crate::arena::arena_alloc_gc_large_young_no_collect(new_size, 8, gc::GC_TYPE_ARRAY)
            } else {
                small
            }
        };
        let (new_ptr, arr) = if !young.is_null() {
            // No collection, so the source address remains valid without a
            // transient root. Only the old/refill branch needs a handle.
            (young as *mut ArrayHeader, arr)
        } else if !MAY_COLLECT {
            // Declined before anything was written: the source is untouched.
            return ptr::null_mut();
        } else {
            let scope = gc::RuntimeHandleScope::new();
            let source = scope.root_raw_mut_ptr(arr);
            let target =
                crate::arena::arena_alloc_gc_old_born_tenured(new_size, 8, gc::GC_TYPE_ARRAY)
                    as *mut ArrayHeader;
            (target, source.get_raw_mut_ptr::<ArrayHeader>())
        };
        let shifted = array_front_offset(arr) != reserve;
        (*new_ptr).length = (*arr).length;
        (*new_ptr).capacity = new_capacity;
        // GC_STORE_AUDIT(BARRIERED): growth carries the traced ordinary named layout.
        (*new_ptr).named = (*arr).named;
        // Growth keeps every slot below `length` at its logical index, so the
        // element kind word carries over exactly.
        (*new_ptr).ek_prefix = (*arr).ek_prefix;
        (*new_ptr).ek_kind = (*arr).ek_kind;
        // A null named layout contributes no old-to-young edge. The
        // fresh replacement needs this barrier only when that edge exists.
        if !(*new_ptr).named.is_null() {
            gc::runtime_write_barrier_slot(
                new_ptr as usize,
                std::ptr::addr_of_mut!((*new_ptr).named) as usize,
                value::js_nanbox_pointer((*new_ptr).named as i64).to_bits(),
            );
        }
        // Copy the live dense prefix; sparse indices remain in the named layout.
        let used = (*arr).length.min(old_capacity) as usize;
        // The source is forwarded below and the copy is born during the cycle
        // (implicitly live, never scanned), so the words the source still
        // holds are logged: a forwarded source is never traced again.
        gc::satb_log_range(array_elements_ptr(arr) as *const u64, used);
        gc::satb_pre_store_ptr(std::ptr::addr_of!((*arr).named));
        // GC_STORE_AUDIT(BARRIERED): growth normalizes the live backing
        // prefix, transfers its layout, and replays its write barriers below.
        ptr::copy_nonoverlapping(array_elements_ptr(arr), array_elements_ptr(new_ptr), used);
        // A sparse logical length can make the barrier replay below inspect
        // slots past `used`: initialize those now. For a dense source every
        // subsequent read is in the copied live prefix. Its slack can wait
        // until the old backing has become a forwarding stub, avoiding a
        // resident high-water containing both the dead backing and new slack.
        let sparse = (*arr).length as usize > used;
        if sparse {
            initialize_growth_slack(new_ptr, used, new_capacity as usize);
        }
        let old_header = (arr as *mut u8).sub(gc::GC_HEADER_SIZE) as *mut gc::GcHeader;
        let new_header = (new_ptr as *mut u8).sub(gc::GC_HEADER_SIZE) as *mut gc::GcHeader;
        (*new_header)._reserved = (*old_header)._reserved;
        // Header-carried layout facts were copied above. Only these two
        // authoritative bits can owe an address-keyed array record a move.
        if crate::gc_type_is_not_array!((*old_header).obj_type)
            || (*old_header)._reserved & (gc::GC_ARRAY_CUSTOM_PROTO | gc::GC_ARRAY_ELEMENT_SHAPE)
                != 0
        {
            gc::layout_transfer(arr as *mut u8, new_ptr as *mut u8);
        }
        if reserve != 0 {
            // Array expandos, sparse numeric indices and exec-result values
            // live in the reserve slots. Growth is not a collector move, so
            // carry them to the replacement head explicitly (barriered) before
            // the old address becomes a forwarding stub (#9371, #9201).
            crate::array::carry_key_attrs_reserve(arr, new_ptr, reserve);
        }
        // `js_array_grow` is an allocation replacement outside the collector,
        // so GC's normal side-table rekey phase does not run. Preserve every
        // accessor/property descriptor already owned by the old array before
        // turning it into a forwarding stub (reduceRight getter-order cases
        // commonly install index 1, then grow again while installing index 2).
        // #7742-adjacent: the copy above is verbatim at offset 0, so the old
        // store's dirty-page coverage can be TRANSLATED to the new address
        // instead of re-derived from 3 M slot values. Falls back to the full
        // value-derived replay whenever the translation declines.
        // An image source has no slot bits to translate (its coverage is the
        // whole cell, `gc::image_cells`): an old replacement re-derives its own.
        if young.is_null()
            && (shifted
                || source_is_image
                || !gc::relocate_copied_old_object_remembered_slots(
                    new_ptr as usize,
                    arr as usize,
                    new_ptr as usize,
                    old_size,
                ))
        {
            replay_array_growth_write_barriers(new_ptr);
        }

        // Issue #233: install a forwarding pointer at the OLD location
        // so any stale reference (e.g. an async function's caller still
        // holding the pre-grow pointer in its parameter slot) resolves
        // to the new head via clean_arr_ptr's GC_FLAG_FORWARDED follow.
        // Uses the same forwarding-slot representation as GC evacuation:
        // first 8 bytes of payload (length+capacity) become the new user
        // ptr. Unlike GC-evacuation originals, array-growth stubs stay
        // retained because stale array references rely on clean_arr_ptr
        // following this chain.
        // Ownership comes from the same canonical arena/malloc classifier
        // that clean_arr_ptr uses while following this stub. In particular,
        // valid low-address macOS arena allocations are accepted, while
        // handles, synthetic pointers, and unrelated allocations are rejected
        // before a header dereference.
        let installed =
            install_array_growth_forwarding_with(arr as usize, new_ptr as *mut u8, |addr| {
                if matches!(source_generation, crate::arena::HeapGeneration::Unknown) {
                    // The resolver has a native-storage exception; keep the
                    // ownership classifier when no R2 region proved this head.
                    value::addr_class::try_read_tracked_gc_header(addr)
                } else {
                    // R2 proved ownership, and any collecting allocation
                    // refreshed the source through its handle.
                    std::ptr::NonNull::new(old_header)
                }
            });
        // The installer admits by the source's shape (`growth_stub_source`):
        // an arena cell or an image cell; anything else is not an Array this
        // runtime births, so a refusal here is a broken invariant.
        if MAY_COLLECT {
            assert!(
                installed,
                "array growth could not install a forwarding stub for the tracked source at {:#x}",
                arr as usize
            );
        } else {
            // Admitted below only for an arena-owned GC_TYPE_ARRAY nursery
            // source, which is exactly what the installer accepts.
            debug_assert!(installed);
        }

        // A retained stub needs its GC header and first forwarding word, not
        // the old elements/named slots. Keep its address, extent and allocator
        // ownership intact; return only complete interior payload pages.
        // GENERATION_PAGE_SIZE is the minimum supported OS page granularity,
        // not a workload threshold. Smaller ranges contain no releasable page
        // and need no OS page-size query during small-array startup work.
        let stub_bytes = std::mem::size_of::<u64>();
        // An image cell's bytes are the program's data section: never
        // returned to the OS (the stub is immortal and the cell keeps its extent).
        let discard_pages =
            !source_is_image && old_size - stub_bytes >= crate::arena::GENERATION_PAGE_SIZE;
        #[cfg(feature = "external-gc")]
        let discard_pages = discard_pages && !gc::host_active();
        if discard_pages {
            crate::arena::discard_dead_payload_pages(
                (arr as *mut u8).add(stub_bytes),
                old_size - stub_bytes,
            );
        }
        if !sparse {
            initialize_growth_slack(new_ptr, used, new_capacity as usize);
        }

        if sparse_source {
            return growth::adopt_sparse_indices(new_ptr, old_capacity);
        }
        new_ptr
    }
}

/// Push an element to the end of an array, growing if needed
/// #5135: read `Get(proxy, "length")` and ToLength-coerce it. Used by the
/// proxy-array push path so immer drafts (Proxies typed as arrays) mutate
/// through their traps instead of a native ArrayHeader deref.
unsafe fn proxy_array_length(proxy: f64) -> u64 {
    super::generic::al_length(proxy) as u64
}

/// #5135: `Set(proxy, <string key>, value)` through the proxy's `set` trap. The
/// key string is allocated fresh per call so an intervening GC can't leave a
/// stale interior pointer.
pub(super) unsafe fn proxy_set_str_key(proxy: f64, key_bytes: &[u8], value: f64) {
    let key = string::js_string_from_bytes(key_bytes.as_ptr(), key_bytes.len() as u32);
    let key_f64 = value::js_nanbox_string(key as i64);
    if proxy_set(proxy, key_f64, value).to_bits() != value::TAG_TRUE {
        crate::collection_iter::throw_type_error(&format!(
            "'set' on proxy: trap returned falsish for property '{}'",
            String::from_utf8_lossy(key_bytes),
        ));
    }
}

/// `Get(proxy, <string key>)` through the proxy's `get` trap; fresh key
/// string per call, same GC rationale as `proxy_set_str_key`.
unsafe fn proxy_get_str_key(proxy: f64, key_bytes: &[u8]) -> f64 {
    let key = string::js_string_from_bytes(key_bytes.as_ptr(), key_bytes.len() as u32);
    let key_f64 = value::js_nanbox_string(key as i64);
    proxy_get(proxy, key_f64)
}

/// `HasProperty(proxy, <string key>)` through the proxy's `has` trap.
unsafe fn proxy_has_str_key(proxy: f64, key_bytes: &[u8]) -> bool {
    let key = string::js_string_from_bytes(key_bytes.as_ptr(), key_bytes.len() as u32);
    let key_f64 = value::js_nanbox_string(key as i64);
    proxy_has(proxy, key_f64).to_bits() == value::TAG_TRUE
}

/// Spec `DeletePropertyOrThrow(proxy, <string key>)`: routes the
/// `deleteProperty` trap and throws the spec TypeError when the trap reports
/// failure — `pop`/`shift`/`unshift` must abort BEFORE their length write
/// rather than report a successful mutation.
pub(super) unsafe fn proxy_delete_str_key_or_throw(proxy: f64, key_bytes: &[u8]) {
    let key = string::js_string_from_bytes(key_bytes.as_ptr(), key_bytes.len() as u32);
    let key_f64 = value::js_nanbox_string(key as i64);
    if proxy_delete(proxy, key_f64).to_bits() != value::TAG_TRUE {
        let msg = format!(
            "'deleteProperty' on proxy: trap returned falsish for property '{}'",
            String::from_utf8_lossy(key_bytes)
        );
        crate::collection_iter::throw_type_error(&msg);
    }
}

/// Resolve a relative-index argument (`splice`/`fill` start, `fill` end) to
/// an absolute index clamped to `[0, len]`.
fn proxy_relative_index(v: f64, len: u64) -> u64 {
    let n = crate::builtins::js_to_integer_or_infinity(v);
    if n < 0.0 {
        (len as f64 + n).max(0.0) as u64
    } else {
        n.min(len as f64) as u64
    }
}

/// `Array.prototype` mutators on a Proxy receiver, spec-routed through the
/// proxy's `get`/`set`/`deleteProperty` traps (§23.1.3.21 push, §23.1.3.19
/// pop, §23.1.3.24 shift, §23.1.3.32 unshift, §23.1.3.26 reverse, §23.1.3.31
/// splice — length reads/writes and every element move go through
/// `[[Get]]`/`[[Set]]`, which is what fires the traps).
///
/// Proxy layouts never enter dense ArrayHeader bodies. Typed calls and
/// borrowed prototype calls share these algorithms through the generic
/// receiver admission.
///
////// `sort` is NOT here: `js_arraylike_sort` → `object_sort` already runs the
/// spec algorithm over the proxy-aware `al_*` primitives (and roots its
/// carried values). `fill` lives in [`proxy_array_fill`] below (its
/// `has_start`/`has_end` shape matches `js_array_fill_generic`, its caller),
/// and `copyWithin` in `js_array_copy_within_value`, which routes proxies
/// itself. Returns `None` for anything else — callers keep their previous
/// fall-through behavior.
pub(super) fn proxy_array_mutator(
    proxy: f64,
    method: &str,
    args_ptr: *const f64,
    args_len: usize,
) -> Option<f64> {
    let undefined = f64::from_bits(value::TAG_UNDEFINED);
    // Every trap below runs arbitrary user JS, which can allocate and move
    // heap values. Root the proxy and the incoming args once and reload each
    // carried value from its handle after any trap/allocating call (same
    // pattern as `js_native_call_method`'s dispatch prologue). The proxy
    // cell is nonmoving, and its handle retains the target/handler edges.
    let scope = gc::RuntimeHandleScope::new();
    let proxy_handle = scope.root_nanbox_f64(proxy);
    let original_args: Vec<f64> = if args_len > 0 && !args_ptr.is_null() {
        unsafe { std::slice::from_raw_parts(args_ptr, args_len).to_vec() }
    } else {
        Vec::new()
    };
    let arg_handles = scope.root_nanbox_f64_slice(&original_args);
    let p = &proxy_handle;
    let arg = |i: usize| -> f64 {
        arg_handles
            .get(i)
            .map(|h| h.get_nanbox_f64())
            .unwrap_or(undefined)
    };
    unsafe {
        match method {
            // §23.1.3.21 Array.prototype.push
            "push" => {
                let len = proxy_array_length(p.get_nanbox_f64());
                for i in 0..args_len {
                    proxy_set_str_key(
                        p.get_nanbox_f64(),
                        (len + i as u64).to_string().as_bytes(),
                        arg(i),
                    );
                }
                let new_len = len + args_len as u64;
                proxy_set_str_key(p.get_nanbox_f64(), b"length", new_len as f64);
                Some(new_len as f64)
            }
            // §23.1.3.19 Array.prototype.pop
            "pop" => {
                let len = proxy_array_length(p.get_nanbox_f64());
                if len == 0 {
                    proxy_set_str_key(p.get_nanbox_f64(), b"length", 0.0);
                    return Some(undefined);
                }
                let idx = (len - 1).to_string();
                let value_handle =
                    scope.root_nanbox_f64(proxy_get_str_key(p.get_nanbox_f64(), idx.as_bytes()));
                proxy_delete_str_key_or_throw(p.get_nanbox_f64(), idx.as_bytes());
                proxy_set_str_key(p.get_nanbox_f64(), b"length", (len - 1) as f64);
                Some(value_handle.get_nanbox_f64())
            }
            // §23.1.3.24 Array.prototype.shift — HasProperty gates each move:
            // a hole in the source deletes the destination instead of
            // materializing an own `undefined`.
            "shift" => {
                let len = proxy_array_length(p.get_nanbox_f64());
                if len == 0 {
                    proxy_set_str_key(p.get_nanbox_f64(), b"length", 0.0);
                    return Some(undefined);
                }
                let first_handle =
                    scope.root_nanbox_f64(proxy_get_str_key(p.get_nanbox_f64(), b"0"));
                for k in 1..len {
                    let from = k.to_string();
                    let to = (k - 1).to_string();
                    if proxy_has_str_key(p.get_nanbox_f64(), from.as_bytes()) {
                        let v_handle = scope.root_nanbox_f64(proxy_get_str_key(
                            p.get_nanbox_f64(),
                            from.as_bytes(),
                        ));
                        proxy_set_str_key(
                            p.get_nanbox_f64(),
                            to.as_bytes(),
                            v_handle.get_nanbox_f64(),
                        );
                    } else {
                        proxy_delete_str_key_or_throw(p.get_nanbox_f64(), to.as_bytes());
                    }
                }
                proxy_delete_str_key_or_throw(p.get_nanbox_f64(), (len - 1).to_string().as_bytes());
                proxy_set_str_key(p.get_nanbox_f64(), b"length", (len - 1) as f64);
                Some(first_handle.get_nanbox_f64())
            }
            // §23.1.3.32 Array.prototype.unshift — same HasProperty gating on
            // the right-shift loop.
            "unshift" => {
                let len = proxy_array_length(p.get_nanbox_f64());
                let count = args_len as u64;
                if count > 0 {
                    for k in (0..len).rev() {
                        let from = k.to_string();
                        let to = (k + count).to_string();
                        if proxy_has_str_key(p.get_nanbox_f64(), from.as_bytes()) {
                            let v_handle = scope.root_nanbox_f64(proxy_get_str_key(
                                p.get_nanbox_f64(),
                                from.as_bytes(),
                            ));
                            proxy_set_str_key(
                                p.get_nanbox_f64(),
                                to.as_bytes(),
                                v_handle.get_nanbox_f64(),
                            );
                        } else {
                            proxy_delete_str_key_or_throw(p.get_nanbox_f64(), to.as_bytes());
                        }
                    }
                    for i in 0..args_len {
                        proxy_set_str_key(p.get_nanbox_f64(), i.to_string().as_bytes(), arg(i));
                    }
                }
                let new_len = len + count;
                proxy_set_str_key(p.get_nanbox_f64(), b"length", new_len as f64);
                Some(new_len as f64)
            }
            // §23.1.3.26 Array.prototype.reverse — four-case swap with
            // HasProperty gating each side: a hole DELETES the opposite slot
            // instead of materializing an own `undefined`. Returns the
            // receiver.
            "reverse" => {
                let len = proxy_array_length(p.get_nanbox_f64());
                for lower in 0..len / 2 {
                    let upper = len - lower - 1;
                    let lower_key = lower.to_string();
                    let upper_key = upper.to_string();
                    let lower_handle =
                        if proxy_has_str_key(p.get_nanbox_f64(), lower_key.as_bytes()) {
                            Some(scope.root_nanbox_f64(proxy_get_str_key(
                                p.get_nanbox_f64(),
                                lower_key.as_bytes(),
                            )))
                        } else {
                            None
                        };
                    let upper_handle =
                        if proxy_has_str_key(p.get_nanbox_f64(), upper_key.as_bytes()) {
                            Some(scope.root_nanbox_f64(proxy_get_str_key(
                                p.get_nanbox_f64(),
                                upper_key.as_bytes(),
                            )))
                        } else {
                            None
                        };
                    match (&lower_handle, &upper_handle) {
                        (Some(l), Some(u)) => {
                            proxy_set_str_key(
                                p.get_nanbox_f64(),
                                lower_key.as_bytes(),
                                u.get_nanbox_f64(),
                            );
                            proxy_set_str_key(
                                p.get_nanbox_f64(),
                                upper_key.as_bytes(),
                                l.get_nanbox_f64(),
                            );
                        }
                        (None, Some(u)) => {
                            proxy_set_str_key(
                                p.get_nanbox_f64(),
                                lower_key.as_bytes(),
                                u.get_nanbox_f64(),
                            );
                            proxy_delete_str_key_or_throw(p.get_nanbox_f64(), upper_key.as_bytes());
                        }
                        (Some(l), None) => {
                            proxy_delete_str_key_or_throw(p.get_nanbox_f64(), lower_key.as_bytes());
                            proxy_set_str_key(
                                p.get_nanbox_f64(),
                                upper_key.as_bytes(),
                                l.get_nanbox_f64(),
                            );
                        }
                        (None, None) => {}
                    }
                }
                Some(p.get_nanbox_f64())
            }
            // §23.1.3.31 Array.prototype.splice — removed elements land in a
            // FRESH real array (holes preserved: absent sources leave the
            // pre-holed slot untouched); tail moves are HasProperty-gated and
            // a refused `deleteProperty` throws BEFORE the length write.
            "splice" => {
                let len = proxy_array_length(p.get_nanbox_f64());
                let actual_start = if args_len >= 1 {
                    proxy_relative_index(arg(0), len)
                } else {
                    0
                };
                let actual_delete_count = if args_len == 0 {
                    0
                } else if args_len == 1 {
                    len - actual_start
                } else {
                    let dc = crate::builtins::js_to_integer_or_infinity(arg(1));
                    dc.max(0.0).min((len - actual_start) as f64) as u64
                };
                // ArrayCreate throws RangeError for a count ≥ 2^32 (test262
                // splice/create-non-array-invalid-len).
                if actual_delete_count > u32::MAX as u64 {
                    crate::array::array_length_range_error();
                }
                let (removed, removed_is_plain) = super::species::array_species_create(
                    p.get_nanbox_f64(),
                    actual_delete_count as usize,
                );
                let removed_handle = scope.root_nanbox_f64(removed);
                for k in 0..actual_delete_count {
                    let from = (actual_start + k).to_string();
                    if proxy_has_str_key(p.get_nanbox_f64(), from.as_bytes()) {
                        let value = scope.root_nanbox_f64(proxy_get_str_key(
                            p.get_nanbox_f64(),
                            from.as_bytes(),
                        ));
                        if removed_is_plain {
                            crate::array::js_array_set_f64(
                                value::js_nanbox_get_pointer(removed_handle.get_nanbox_f64())
                                    as *mut ArrayHeader,
                                k as u32,
                                value.get_nanbox_f64(),
                            );
                        } else {
                            super::species::species_result_define(
                                removed_handle.get_nanbox_f64(),
                                k as usize,
                                value.get_nanbox_f64(),
                            );
                        }
                    }
                }
                if !removed_is_plain {
                    // Step 13: Set(A, "length", actualDeleteCount, true).
                    super::species::species_result_set_length(
                        removed_handle.get_nanbox_f64(),
                        actual_delete_count as usize,
                    );
                }
                let item_count = args_len.saturating_sub(2) as u64;
                if item_count < actual_delete_count {
                    // Close the gap: shift the tail down…
                    let mut k = actual_start;
                    while k < len - actual_delete_count {
                        let from = (k + actual_delete_count).to_string();
                        let to = (k + item_count).to_string();
                        if proxy_has_str_key(p.get_nanbox_f64(), from.as_bytes()) {
                            let v_handle = scope.root_nanbox_f64(proxy_get_str_key(
                                p.get_nanbox_f64(),
                                from.as_bytes(),
                            ));
                            proxy_set_str_key(
                                p.get_nanbox_f64(),
                                to.as_bytes(),
                                v_handle.get_nanbox_f64(),
                            );
                        } else {
                            proxy_delete_str_key_or_throw(p.get_nanbox_f64(), to.as_bytes());
                        }
                        k += 1;
                    }
                    // …then delete the vacated trailing slots.
                    let mut k = len;
                    while k > len - actual_delete_count + item_count {
                        proxy_delete_str_key_or_throw(
                            p.get_nanbox_f64(),
                            (k - 1).to_string().as_bytes(),
                        );
                        k -= 1;
                    }
                } else if item_count > actual_delete_count {
                    // Open a gap: shift the tail up, high index first.
                    let mut k = len - actual_delete_count;
                    while k > actual_start {
                        let from = (k + actual_delete_count - 1).to_string();
                        let to = (k + item_count - 1).to_string();
                        if proxy_has_str_key(p.get_nanbox_f64(), from.as_bytes()) {
                            let v_handle = scope.root_nanbox_f64(proxy_get_str_key(
                                p.get_nanbox_f64(),
                                from.as_bytes(),
                            ));
                            proxy_set_str_key(
                                p.get_nanbox_f64(),
                                to.as_bytes(),
                                v_handle.get_nanbox_f64(),
                            );
                        } else {
                            proxy_delete_str_key_or_throw(p.get_nanbox_f64(), to.as_bytes());
                        }
                        k -= 1;
                    }
                }
                for j in 0..args_len.saturating_sub(2) {
                    proxy_set_str_key(
                        p.get_nanbox_f64(),
                        (actual_start + j as u64).to_string().as_bytes(),
                        arg(2 + j),
                    );
                }
                proxy_set_str_key(
                    p.get_nanbox_f64(),
                    b"length",
                    (len - actual_delete_count + item_count) as f64,
                );
                Some(removed_handle.get_nanbox_f64())
            }
            _ => None,
        }
    }
}

/// §23.1.3.7 `Array.prototype.fill` on a Proxy receiver — the length read and
/// every element write go through the proxy's traps. Parameter shape matches
/// [`js_array_fill_generic`](crate::array::js_array_fill_generic), its only
/// caller besides the prototype thunk (which routes through it). Returns the
/// receiver.
pub(super) fn proxy_array_fill(
    proxy: f64,
    value: f64,
    has_start: i32,
    start: f64,
    has_end: i32,
    end: f64,
) -> f64 {
    let scope = gc::RuntimeHandleScope::new();
    let proxy_handle = scope.root_nanbox_f64(proxy);
    let value_handle = scope.root_nanbox_f64(value);
    unsafe {
        let len = proxy_array_length(proxy_handle.get_nanbox_f64());
        let k = if has_start != 0 {
            proxy_relative_index(start, len)
        } else {
            0
        };
        // Spec: `end === undefined` resolves to `len`, not ToIntegerOrInfinity
        // (which would give 0) — mirror the dense branch's undefined check.
        let end_absent = has_end == 0 || value::JSValue::from_bits(end.to_bits()).is_undefined();
        let final_index = if end_absent {
            len
        } else {
            proxy_relative_index(end, len)
        };
        for i in k..final_index {
            proxy_set_str_key(
                proxy_handle.get_nanbox_f64(),
                i.to_string().as_bytes(),
                value_handle.get_nanbox_f64(),
            );
        }
        proxy_handle.get_nanbox_f64()
    }
}

crate::cteval!(pure);
/// Returns a pointer to the (possibly reallocated) array
#[unsafe(no_mangle)]
pub extern "C" fn js_array_push_f64(arr: *mut ArrayHeader, value: f64) -> *mut ArrayHeader {
    if let Some(plain) = direct_plain_push_receiver(arr) {
        return unsafe { js_array_push_f64_resolved(plain, value) };
    }
    // #5135: a Proxy whose static type is an array (immer drafts) reaches here
    // with the masked proxy id. Perform the spec `Array.prototype.push` for a
    // single element directly through the proxy's `get`/`set` traps:
    //   len = ToLength(Get(P, "length")); Set(P, len, value); Set(P, "length", len+1)
    // Routing through the native push (`js_native_call_method`) would recurse
    // back here with the same proxy. Return `arr` unchanged so the codegen's
    // realloc write-back is a no-op (the proxy mutates its target in place).
    if let Some(proxy) = array_ptr_as_proxy(arr) {
        let len = unsafe { proxy_array_length(proxy) };
        unsafe {
            proxy_set_str_key(proxy, len.to_string().as_bytes(), value);
            proxy_set_str_key(proxy, b"length", (len as f64) + 1.0);
        }
        return arr;
    }
    // An object-backed Array subclass carries `GC_TYPE_OBJECT`, so the tracked
    // resolver below is a guaranteed miss for it. Ask the dense subclass append
    // first, off the header tag the guarded element tiers already read; every
    // rejected case (no dense proof, integrity flags, tail not learned) keeps
    // the complete route below. wolf-ecs `packed.push(id)` on an `Archetype`
    // paid the resolver twice per push once #8897 routed field pushes here.
    if object_backed_push_fast(arr, value) {
        return arr;
    }
    let cleaned = clean_arr_ptr_mut(arr);
    if cleaned.is_null() {
        // #7574: a `class X extends Array` instance (or any array-like object)
        // in a `T[]`-annotated binding. Pre-fix `clean_arr_ptr` waved its
        // `ObjectHeader` through and the store below overwrote `keys_array` /
        // `meta` — the SECOND push SIGSEGVed (exit 139). Run the spec-generic
        // `Array.prototype.push` on the object instead, and return the ORIGINAL
        // receiver so codegen's realloc write-back leaves the binding pointing
        // at the instance (returning a fresh empty array here is what made the
        // push look silently dropped).
        if crate::array::subclass::array_subclass_fast_push_one_raw(arr, value).is_some() {
            return arr;
        }
        if let Some(recv) = crate::array::subclass::array_object_receiver(arr) {
            return array_like_method(arr, recv, "push", &[value]);
        }
        return js_array_alloc(0);
    }
    unsafe { js_array_push_f64_resolved(cleaned, value) }
}

/// Fill a FRESH array with `n` staged values, exactly as `n` successive
/// [`js_array_push_f64`] calls would, in one call.
///
/// `arr` must be the untouched result of `js_array_alloc(n)` (or larger):
/// an ordinary, extensible array with length 0 and room for `n` elements, so
/// no element store ever has to grow it. This allocates nothing and runs no
/// JavaScript. That is what lets codegen stage the values in an untraced
/// stack buffer: it does so only when lowering them could not collect, and
/// nothing between the staging stores and this call can either.
///
/// # Safety
///
/// `arr` as above; `values` points at `n` readable `f64`s.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_array_fill_values(
    arr: *mut ArrayHeader,
    values: *const f64,
    n: u32,
) -> *mut ArrayHeader {
    assert!(
        !arr.is_null() && (*arr).length == 0 && n <= (*arr).capacity,
        "js_array_fill_values: not a fresh array with room for {n} elements"
    );
    for i in 0..n {
        let value = *values.add(i as usize);
        // Re-read per element: a pointer store changes the numeric layout
        // flags the next canonicalization reads, as it does across pushes.
        let flags = array_object_flags_resolved(arr);
        // GC_STORE_AUDIT(BARRIERED): the resolved store performs the layout
        // note and write barrier as part of the slot write.
        store_array_slot_resolved(arr, i as usize, value, flags);
        (*arr).length = i + 1;
        crate::array::ek_note_published(arr, i as usize);
    }
    arr
}

/// The dense object-backed Array-subclass append, dispatched off the receiver's
/// `GC_TYPE_OBJECT` header tag before any allocator/registry resolution. The
/// caller has already demoted a uniquely-owned heap string in `value`.
#[inline]
fn object_backed_push_fast(arr: *mut ArrayHeader, value: f64) -> bool {
    if crate::gc_type_is_not_object!(crate::array::array_receiver_gc_tag(arr).0) {
        return false;
    }
    crate::array::subclass::array_subclass_fast_push_one_raw(arr, value).is_some()
}

/// Push into a live, forwarding-resolved plain Array. The caller owns all
/// receiver-brand and Proxy handling; keeping this core separate lets the
/// guarded u31 entry reuse the resolved header instead of classifying it a
/// second time through `js_array_push_f64`.
#[inline]
unsafe fn js_array_push_f64_resolved(arr: *mut ArrayHeader, value: f64) -> *mut ArrayHeader {
    // One resolved header word answers every policy/layout question below.
    // Re-entering the public helpers here would run `clean_arr_ptr` (and its
    // allocator-ownership proof) once for each individual bit test.
    // SAFETY: `clean_arr_ptr_mut` just returned this live head and no
    // allocation or safepoint intervenes before the read.
    let flags = unsafe { array_object_flags_resolved(arr) };
    if flags & gc::OBJ_FLAG_FROZEN != 0 {
        push_guard(arr, 1);
    }
    // A non-writable `length` is a descriptor in the named layout; the resolved
    // probe answers "none" without re-classifying the head, and only a
    // receiver that has some pays for the complete check.
    if super::header::array_has_element_descriptors_resolved(arr) {
        guard_writable_length(arr);
    }
    if flags & (gc::OBJ_FLAG_SEALED | gc::OBJ_FLAG_NO_EXTEND) != 0 {
        return arr;
    }
    let length = (*arr).length;
    let capacity = (*arr).capacity;

    if length >= capacity {
        return super::append::grow(arr, length, value);
    }

    // GC_STORE_AUDIT(BARRIERED): the resolved store performs the layout
    // note and write barrier as part of the slot write.
    store_array_slot_resolved(arr, length as usize, value, flags);
    (*arr).length = length + 1;
    crate::array::ek_note_published(arr, length as usize);
    arr
}

/// A receiver an append can store into through [`js_array_push_f64_resolved`]
/// without the tracked-allocation resolver or the complete exotic predicate:
/// a live, non-forwarded, sane ordinary Array whose own header carries no
/// indexed descriptors while no prototype index is installed anywhere (the
/// sticky byte the generated element guards read). Those are exactly the
/// conditions under which `push`'s observable `Set` equals the dense append,
/// so both the internal CreateDataProperty append and the user-observable
/// `Array.prototype.push` may take it. Everything else — forwarding stubs,
/// lazy/external receivers, Proxies, subclasses, typed arrays — returns `None`
/// and keeps its complete route.
#[inline(always)]
fn direct_plain_push_receiver(arr: *mut ArrayHeader) -> Option<*mut ArrayHeader> {
    unsafe { value::addr_class::try_read_gc_header(arr as usize) }
        .filter(|header| {
            crate::gc_type_is_array!(header.obj_type)
                && header.gc_flags & gc::GC_FLAG_FORWARDED == 0
                && unsafe { (*arr).named.is_null() }
                && !super::array_index_fast_path_invalid_for(header._reserved)
        })
        .and_then(|_| unsafe {
            let length = (*arr).length;
            let capacity = (*arr).capacity;
            (length <= capacity && length <= 100_000_000).then_some(arr)
        })
}

/// Single-element push for a value constructively proved by generated code to
/// be a nonnegative signed-i32 Number. Besides avoiding value classification,
/// this entry returns the semantic push result through `new_length`, so the
/// caller does not immediately redispatch `js_array_length` on the receiver.
///
/// Every unproved receiver state either retains the complete resolved
/// algorithm (Array-subclass integrity flags, first-seen tail transitions,
/// growth) or — for the receivers whose push can run user code (indexed
/// descriptors / prototype indices, Proxy traps, foreign families) — returns
/// null so the generated caller performs the complete public push itself.
/// That is what keeps this symbol allocate-but-never-reenter.
#[unsafe(no_mangle)]
pub extern "C" fn js_array_push_u31_with_length(
    arr: *mut ArrayHeader,
    value: u32,
    new_length: *mut u32,
) -> *mut ArrayHeader {
    let number = f64::from(value);

    // Generated callers hand this entry a freshly decoded JS receiver.  The
    // ordinary-array and object-backed Array-subclass headers are therefore
    // safe to classify with the same magnitude-checked live-header probe used
    // by the generated Array element tiers.  Doing that before the complete
    // forwarding/allocator-ownership resolver matters for the ECS kernels:
    // every plain `SparseSet.packed.push(id)` used to pay a tracked-allocation
    // lookup, and every Array-subclass push paid that lookup only to learn that
    // it was not an `ArrayHeader` before repeating the header read in the
    // subclass path.
    //
    // Only a non-forwarded, sane ordinary Array is consumed here.  Forwarding
    // stubs, lazy/external receivers and every other brand retain
    // `clean_arr_ptr_mut` below; the resolved helper retains the complete
    // frozen/sealed/descriptor/grow and GC-bookkeeping behavior.
    //
    // `push` is an observable `Set`: an Array carrying indexed descriptors, a
    // sparse tail, or an indexed property on `Array.prototype` /
    // `Object.prototype` must take the descriptor-aware `js_array_push_f64_spec`
    // route exactly as the statically typed push lowering does. The direct arm
    // reads those conditions from the header word it already holds plus the
    // sticky prototype-invalidation byte the generated guards use; the
    // resolved arm asks the complete predicate.
    if let Some(cleaned) = direct_plain_push_receiver(arr) {
        let pushed = unsafe { js_array_push_f64_resolved(cleaned, number) };
        if !new_length.is_null() {
            unsafe { *new_length = (*pushed).length };
        }
        return pushed;
    }

    if let Some(length) = crate::array::subclass::array_subclass_fast_push_u31_raw(arr, value) {
        if !new_length.is_null() {
            unsafe { *new_length = length as u32 };
        }
        return arr;
    }

    let cleaned = clean_arr_ptr_mut(arr);
    if cleaned.is_null() || crate::array::array_iteration_is_exotic(cleaned) {
        // Not handled here. An exotic receiver (indexed descriptors, an indexed
        // prototype property, a registered buffer / typed-array view) needs the
        // observable `Set`, and a receiver the resolver does not own (a Proxy,
        // a foreign family) needs the complete public push — both can run user
        // code through accessors or traps. This entry is classified
        // allocate-but-never-reenter in `gc_call_effects`, so it must never
        // reach those paths; the generated caller takes its complete guarded
        // push (`js_array_push_guard` + `js_array_push_f64`) on a null result.
        return std::ptr::null_mut();
    }
    let pushed = unsafe { js_array_push_f64_resolved(cleaned, number) };
    if !new_length.is_null() {
        unsafe { *new_length = (*pushed).length };
    }
    pushed
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_ARRAY_PUSH_U31_WITH_LENGTH: extern "C" fn(
    *mut ArrayHeader,
    u32,
    *mut u32,
) -> *mut ArrayHeader = js_array_push_u31_with_length;

/// User-observable `Array.prototype.push` for a statically known Array.
///
/// Most runtime callers use [`js_array_push_f64`] as an internal
/// CreateDataProperty-style append while building a fresh result array. Those
/// writes must ignore inherited indexed setters. JavaScript `push`, however,
/// performs `Set` and therefore needs the descriptor-aware path whenever the
/// receiver or its prototype chain is exotic.
#[unsafe(no_mangle)]
pub extern "C" fn js_array_push_f64_spec(arr: *mut ArrayHeader, value: f64) -> *mut ArrayHeader {
    push_spec_if_plain(arr, value).unwrap_or_else(|| push_spec_declined(arr, value))
}

/// [`js_array_push_f64_spec`]'s first arm: `Some(new head)` when the receiver
/// is a plain live array, `None` — having done nothing — otherwise. Shared with
/// `js_array_push_f64_spec_or_own` (#11021), whose absence proof it also is:
/// admission requires a null named layout (`ArrayHeader.named`), so such a
/// receiver owns no named property, `push` included, and one probe answers both.
///
/// `inline(always)`: both entries are hot, and with two callers the shipping
/// profile outlined it from the second, costing that one a call per push.
#[inline(always)]
pub(crate) fn push_spec_if_plain(arr: *mut ArrayHeader, value: f64) -> Option<*mut ArrayHeader> {
    let plain = direct_plain_push_receiver(arr)?;
    // A non-extensible receiver must THROW here, not decline silently.
    // `js_array_push_f64_resolved` answers `SEALED | NO_EXTEND` with a bare
    // `return arr`, which is right for its other caller — `js_array_push_f64`
    // is the INTERNAL CreateDataProperty-style append that runtime code uses
    // to build fresh result arrays, and those must not throw. It is wrong for
    // user `push`: `Object.preventExtensions(a); a.push(1)` silently kept the
    // old length where Node raises TypeError. `Object.seal` happened to throw
    // only because sealing also marks the receiver's element descriptors,
    // which sends it down the exotic route instead of this one.
    //
    // FROZEN is left to the resolved append below, which throws its own
    // frozen message; only the extensibility bits are answered here.
    // SAFETY: `direct_plain_push_receiver` just proved the resolved head.
    let flags = unsafe { array_object_flags_resolved(plain) };
    if flags & gc::OBJ_FLAG_FROZEN == 0
        && flags & (gc::OBJ_FLAG_SEALED | gc::OBJ_FLAG_NO_EXTEND) != 0
    {
        throw_non_extensible_array_push(plain);
    }
    Some(unsafe { js_array_push_f64_resolved(plain, value) })
}

/// [`js_array_push_f64_spec`] for every receiver [`push_spec_if_plain`]
/// declines.
pub(crate) fn push_spec_declined(arr: *mut ArrayHeader, value: f64) -> *mut ArrayHeader {
    if array_ptr_as_proxy(arr).is_some() {
        return js_array_push_f64(arr, value);
    }
    // Object-backed Array subclass: the dense append needs neither the tracked
    // resolver nor the exotic probe (both are classification misses for an
    // OBJECT header).
    if crate::gc_type_is_object!(crate::array::array_receiver_gc_tag(arr).0) {
        if crate::array::subclass::array_subclass_fast_push_one_raw(arr, value).is_some() {
            return arr;
        }
    }
    let cleaned = clean_arr_ptr_mut(arr);
    if cleaned.is_null() {
        return js_array_push_f64(arr, value);
    }
    if crate::array::array_iteration_is_exotic(cleaned) {
        return push_array_spec_path(cleaned, value);
    }
    // As in `push_spec_if_plain`, which declines an array with named
    // properties: the internal append below leaves such a receiver as it is.
    if array_is_sealed_or_no_extend(cleaned) && !array_is_frozen(cleaned) {
        throw_non_extensible_array_push(cleaned);
    }
    js_array_push_f64(cleaned, value)
}

/// `arr.push(...items)` with any number of items, for a receiver proven an
/// Array whose `push` is the realm's (23.1.3.23): one length read, one Set per
/// item, one length Set. Returns the (possibly reallocated) head. An
/// integrity level or a read-only `length` throws before anything is written.
#[unsafe(no_mangle)]
pub extern "C" fn js_array_push_variadic(
    arr: *mut ArrayHeader,
    items: *const f64,
    count: u32,
) -> *mut ArrayHeader {
    let arr = clean_arr_ptr_mut(arr);
    if arr.is_null() {
        crate::collection_iter::throw_type_error("Array.prototype.push called on no Array");
    }
    // The items are read once, into roots, before anything can collect.
    let scope = gc::RuntimeHandleScope::new();
    let arr_handle = scope.root_raw_mut_ptr(arr);
    let args = super::generic_object::root_args(&scope, items, count as usize);
    if crate::array::array_iteration_is_exotic(arr) {
        // An indexed accessor or prototype index can run code between the
        // Sets: the generic algorithm, over one length read.
        let values: Vec<f64> = args.iter().map(|a| a.get_nanbox_f64()).collect();
        let recv = f64::from_bits(crate::value::JSValue::pointer(arr as *mut u8).bits());
        push_guard(arr, count);
        super::generic_object::object_push(recv, values.as_ptr(), values.len());
        return clean_arr_ptr_mut(arr_handle.get_raw_mut_ptr::<ArrayHeader>());
    }
    push_guard(arr, count);
    for arg in &args {
        let head = js_array_push_f64_spec(
            arr_handle.get_raw_mut_ptr::<ArrayHeader>(),
            arg.get_nanbox_f64(),
        );
        arr_handle.set_raw_mut_ptr(head);
    }
    arr_handle.get_raw_mut_ptr::<ArrayHeader>()
}

/// [`js_array_push_variadic`] over the elements of `list`, the argument list
/// a spread call collected (a dense array no program code has seen).
#[unsafe(no_mangle)]
pub extern "C" fn js_array_push_list(
    arr: *mut ArrayHeader,
    list: *const ArrayHeader,
) -> *mut ArrayHeader {
    let list = clean_arr_ptr(list);
    if list.is_null() {
        return js_array_push_variadic(arr, ptr::null(), 0);
    }
    let (items, count) = unsafe {
        (
            crate::array::array_elements_ptr(list) as *const f64,
            (*list).length,
        )
    };
    js_array_push_variadic(arr, items, count)
}

/// The observable Set/Set-length path for push when indexed descriptors,
/// sparse storage, or prototype indices make the dense append inequivalent.
fn push_array_spec_path(arr: *mut ArrayHeader, value: f64) -> *mut ArrayHeader {
    let scope = gc::RuntimeHandleScope::new();
    let arr_handle = scope.root_raw_mut_ptr(arr);
    let value_handle = scope.root_nanbox_f64(value);
    let length = unsafe { (*arr_handle.get_raw_mut_ptr::<ArrayHeader>()).length };

    if length == u32::MAX {
        // 2^32-1 is a named property, not an Array index. The element Set is
        // observable before the final ArraySetLength rejects 2^32.
        let key_text = length.to_string();
        let key = string::js_string_from_bytes(key_text.as_ptr(), key_text.len() as u32);
        unsafe {
            array_named_property_set(
                arr_handle.get_raw_mut_ptr::<ArrayHeader>(),
                key,
                value_handle.get_nanbox_f64(),
            );
        }
        crate::array::array_length_range_error();
    }

    // `Array.prototype.push` step 4.d specifies `Set(O, …, true)` — the
    // mutator's own Throw, independent of the caller's strictness (#9394).
    let next = crate::array::array_spec_set(
        arr_handle.get_raw_mut_ptr::<ArrayHeader>(),
        length,
        value_handle.get_nanbox_f64(),
        true,
    );
    let next = clean_arr_ptr_mut(next);
    if !next.is_null() {
        arr_handle.set_raw_mut_ptr(next);
    }
    unsafe {
        let current = clean_arr_ptr_mut(arr_handle.get_raw_mut_ptr::<ArrayHeader>());
        arr_handle.set_raw_mut_ptr(current);
        // An inherited setter above can change either integrity condition.
        if array_is_frozen(current) {
            push_guard(current, 1);
        }
    }
    finish_spec_length(&arr_handle, length + 1)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_array_push_hole(arr: *mut ArrayHeader) -> *mut ArrayHeader {
    js_array_push_f64(arr, f64::from_bits(value::TAG_HOLE))
}

#[unsafe(no_mangle)]
pub extern "C" fn js_array_numeric_push_f64_unboxed(
    arr: *mut ArrayHeader,
    value: f64,
) -> *mut ArrayHeader {
    let arr = clean_arr_ptr_mut(arr);
    if arr.is_null() {
        return js_array_alloc(0);
    }
    // ONE read of the already-resolved header answers all three integrity
    // questions. Each of `array_is_sealed_or_no_extend`, `array_is_frozen` and
    // `guard_writable_length` went through the non-resolved
    // `array::header::array_object_flags`, which re-runs `clean_arr_ptr` — the
    // allocator-ownership and forwarding classification — before every single
    // bit test. On a pointer `clean_arr_ptr_mut` resolved on the line above,
    // that is three further resolutions to re-derive a fact already proved.
    //
    // `array_object_flags_from_tag` keeps the exact semantics of the helpers it
    // replaces: a receiver whose header is not `GC_TYPE_ARRAY` (a Buffer, a
    // typed array) reads as flags `0`, just as `array_object_flags` returned 0
    // for it, so the exotic check below still owns those receivers.
    //
    // Measured on `for (…) { a.push(v); a.pop(); }`: `array_object_flags` was
    // 24.0% of all samples in the loop, every one of them from this function.
    let flags = crate::array::array_object_flags_from_tag(crate::array::array_receiver_gc_tag(arr));
    if flags & (gc::OBJ_FLAG_SEALED | gc::OBJ_FLAG_NO_EXTEND | gc::OBJ_FLAG_FROZEN) != 0 {
        return arr;
    }
    guard_writable_length(arr);
    unsafe {
        if crate::array::array_iteration_is_exotic_cleaned(arr) {
            return js_array_push_f64_spec(arr, value);
        }
        if crate::array::array_numeric_raw_f64_push_inbounds_resolved(arr, value) {
            return arr;
        }
    }
    js_array_push_f64(arr, value)
}

// This raw numeric-array helper is called from generated code, so release/LTO
// builds may otherwise internalize and strip the `#[unsafe(no_mangle)]` export.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_ARRAY_NUMERIC_PUSH_F64_UNBOXED: extern "C" fn(
    *mut ArrayHeader,
    f64,
) -> *mut ArrayHeader = js_array_numeric_push_f64_unboxed;

/// Push every element of `source` to the end of `target`, growing as needed.
/// Returns a pointer to the (possibly reallocated) target. Refs #488
/// drizzle-sqlite: drizzle's `mergeQueries` does
/// `result.params.push(...query.params)` which the HIR lowers to
/// `NativeMethodCall { module: "array", method: "push_spread" }` —
/// pre-fix, codegen had no arm for `push_spread`, falling through to the
/// "Unknown native method" catch-all that lowered receiver+args for side
/// effects and returned the `0.0` sentinel. The push never happened and
/// SQL queries went out with 0 params, so INSERT silently inserted
/// nothing and SELECT returned `count=0`. This helper plus the
/// matching codegen arm in `lower_native_method_call` does the actual
/// push loop.
#[unsafe(no_mangle)]
pub extern "C" fn js_array_push_spread_f64(
    target: *mut ArrayHeader,
    source: *const ArrayHeader,
) -> *mut ArrayHeader {
    let source = clean_arr_ptr(source);
    if source.is_null() {
        return target;
    }
    // Use the shared dense-source proof and iterator materializer so
    // own/prototype overrides, accessors, holes and abrupt completion cannot
    // diverge from the typed-local path. Keep pushing through the public
    // helper because a generic receiver may be a Proxy or object-backed Array
    // subclass rather than a plain dense Array.
    let scope = gc::RuntimeHandleScope::new();
    let target_handle = scope.root_raw_mut_ptr(target);
    let boxed = value::js_nanbox_pointer(source as i64);
    // Materializing the spread source allocates, so take the destination's
    // address from the rooted slot AFTER that call rather than before it.
    let (source, target) = target_handle.across_mut::<ArrayHeader, _>(|| {
        match crate::array::dense_spread_source(boxed) {
            Some(source) => source,
            None => crate::array::js_array_clone_for_spread(boxed) as *const ArrayHeader,
        }
    });
    if source.is_null() {
        return target;
    }
    let source_handle = scope.root_raw_const_ptr(source);
    unsafe {
        let src_len = (*source).length;
        let mut current = target;
        for i in 0..src_len as usize {
            let source = clean_arr_ptr(source_handle.get_raw_const_ptr::<ArrayHeader>());
            if source.is_null() {
                break;
            }
            let elements = crate::array::array_elements_ptr(source) as *const f64;
            let source_value = *elements.add(i);
            let value = if source_value.to_bits() == value::TAG_HOLE {
                f64::from_bits(value::TAG_UNDEFINED)
            } else {
                source_value
            };
            current = js_array_push_f64(current, value);
        }
        current
    }
}

/// Pop an element from the end of an array.
/// Returns the removed element, or `undefined` if the array is empty (per
/// ECMAScript §23.1.3.21 — `Array.prototype.pop` on an empty array returns
/// undefined, NOT NaN). Pre-fix this returned `f64::NAN` (bare NaN bits,
/// which compare `!== undefined`); callers like `@perryts/mysql`'s pool
/// `acquire()` did `const entry = this.idle.shift(); if (entry !== undefined)`
/// and took the wrong branch on an empty pool. Issue #536.
#[unsafe(no_mangle)]
pub extern "C" fn js_array_pop_f64(arr: *mut ArrayHeader) -> f64 {
    const TAG_UNDEFINED_F64: f64 = f64::from_bits(0x7FFC_0000_0000_0001u64);
    // The common plain-Array case can be completed from one live header read.
    // `clean_arr_ptr_mut` is intentionally much stronger: it proves allocator
    // ownership, follows forwarding chains, recognizes lazy/external storage,
    // and validates several foreign receiver families.  That proof is needed
    // by the generic public entry but redundant after the guards below have
    // established the exact non-forwarded Array layout.
    //
    // A dense own final slot makes Get/Delete/Set(length) unobservable.  Any
    // integrity/descriptor flag, indexed-prototype invalidation, hole,
    // forwarding stub, empty receiver, or malformed bound declines to the
    // unchanged algorithms below.  Leaving the retired physical word intact
    // matches the existing dense branch later in this function; the logical
    // length is the GC trace bound and a later push overwrites the word before
    // publishing the larger length.
    if let Some(header) = unsafe { value::addr_class::try_read_gc_header(arr as usize) } {
        let guarded_flags = gc::OBJ_FLAG_FROZEN | gc::OBJ_FLAG_SEALED | gc::OBJ_FLAG_NO_EXTEND;
        if crate::gc_type_is_array!(header.obj_type)
            && header.gc_flags & gc::GC_FLAG_FORWARDED == 0
            && !unsafe { array_has_element_descriptors_resolved(arr) }
            && header._reserved & guarded_flags == 0
            && !super::array_index_fast_path_invalid_for(header._reserved)
        {
            unsafe {
                let length = (*arr).length;
                let capacity = (*arr).capacity;
                // An empty plain array: `Set(O, "length", 0)` is a no-op on a
                // writable length (a non-writable one is a key of the array's
                // named layout, and it is excluded above), and
                // there is no index to Get or Delete — the answer is
                // `undefined`. Without this arm the drained pool's
                // `pool.pop() ?? []` ran the whole generic tower (subclass and
                // plain-object probes, a tracked classification, the flag
                // resolution) to reach the same `length == 0` return.
                if length == 0 {
                    return TAG_UNDEFINED_F64;
                }
                if length <= capacity && length <= 100_000_000 {
                    let new_length = length - 1;
                    let elements =
                        crate::array::array_elements_ptr(arr as *const ArrayHeader).cast::<f64>();
                    let value = ptr::read(elements.add(new_length as usize));
                    if value.to_bits() != value::TAG_HOLE {
                        crate::array::array_truncate_length(arr, new_length);
                        return value;
                    }
                }
            }
        }
    }
    // Borrowed array-like receiver (`obj.pop = Array.prototype.pop; obj.pop()`):
    // the thunk hands this dense helper the plain object pointer. Run the
    // spec-generic engine instead of reading the object as an `ArrayHeader`.
    if let Some(value) = crate::array::subclass::array_subclass_fast_pop_raw(arr) {
        return value;
    }
    if let Some(recv) = crate::array::plain_object_value(arr) {
        return crate::array::generic_object_pop(recv);
    }
    let arr = clean_arr_ptr_mut(arr);
    if arr.is_null() {
        return TAG_UNDEFINED_F64;
    }
    if let Some(recv) = super::generic_object::restricted_array_value(arr) {
        return crate::array::generic_object_pop(recv);
    }
    // Resolve the header flags ONCE. `array_is_frozen`, `guard_writable_length`
    // and `array_iteration_is_exotic` each re-ran `clean_arr_ptr` on the head
    // this function had just resolved — three classifications per pop on an
    // object pool's `pool.pop()`.
    let plain_flags = unsafe { resolved_plain_array_flags(arr) };
    match plain_flags {
        Some(flags) => {
            if flags & gc::OBJ_FLAG_FROZEN != 0 {
                throw_frozen_array_mutation();
            }
            guard_writable_length(arr);
        }
        None => {
            if array_is_frozen(arr) {
                throw_frozen_array_mutation();
            }
            guard_writable_length(arr);
        }
    }
    unsafe {
        let length = (*arr).length;
        if length == 0 {
            return TAG_UNDEFINED_F64;
        }

        let new_length = length - 1;
        let exotic = match plain_flags {
            Some(_) => crate::array::array_iteration_is_exotic_resolved(arr),
            None => crate::array::array_iteration_is_exotic(arr),
        };
        if !exotic {
            let elements_ptr =
                crate::array::array_elements_ptr(arr as *const ArrayHeader) as *mut f64;
            let value = if new_length < (*arr).capacity {
                *elements_ptr.add(new_length as usize)
            } else {
                // Over-long array: no slot backs this index.
                f64::from_bits(value::TAG_HOLE)
            };
            crate::array::array_truncate_length(arr, new_length);
            // #9462: the popped slot can be a HOLE — `[1, ,].pop()`,
            // `new Array(3).pop()`, `delete a[a.length - 1]` then pop. The
            // dense fast path above explicitly DECLINES on `TAG_HOLE` and
            // lands here, where the raw slot was returned untranslated; the
            // sentinel's bits are a NaN, so `typeof v` was "number",
            // `String(v)` was "NaN" and `v !== undefined` — the same shape as
            // #536's bare-NaN empty pop, which this exact function was already
            // fixed for once. The element READ arm of `js_array_get_f64`
            // translates the sentinel; so must the element REMOVE arm.
            if value.to_bits() == value::TAG_HOLE {
                return TAG_UNDEFINED_F64;
            }
            return value;
        }

        let scope = gc::RuntimeHandleScope::new();
        let arr_handle = scope.root_raw_mut_ptr(arr);
        // `Get(O, ToString(newLength))` must consult the prototype chain. It
        // can also run an accessor which allocates, moves `arr`, freezes it,
        // or makes its length non-writable, so keep both values rooted and
        // resolve the receiver again after every observable operation.
        let (value_handle, arr) = arr_handle.across_mut::<ArrayHeader, _>(|| {
            scope.root_nanbox_f64(crate::array::array_spec_get(arr, new_length))
        });
        let arr = clean_arr_ptr_mut(arr);

        // DeletePropertyOrThrow only targets an own property. An inherited
        // value is returned without deleting it from Array.prototype.
        let (_, arr) = arr_handle.across_mut::<ArrayHeader, _>(|| {
            if crate::array::array_has_own_index(arr, new_length)
                && js_array_delete(arr, new_length) == 0
            {
                throw_cannot_delete_array_index(new_length);
            }
        });

        let arr = clean_arr_ptr_mut(arr);
        if array_is_frozen(arr) {
            throw_frozen_array_mutation();
        }
        guard_writable_length(arr);
        crate::array::array_truncate_length(arr, new_length);
        value_handle.get_nanbox_f64()
    }
}

/// Set the length of an array, JS-spec style.
///
/// Closes #304: `arr.length = N` must truncate when N < length and create holes
/// when N > length. Pre-fix Perry routed this through the generic
/// `js_object_set_field_by_name(obj, "length", N)` path which silently set a
/// new "length" property on the array's hidden object dispatch but never
/// touched the `ArrayHeader.length` field — so `arr.length` still read back
/// the original value, and the elements were never cleared.
///
/// `new_length` arrives as f64 from the codegen (assignment value is a
/// JSValue). The JS ArraySetLength path coerces it with `Number(...)`, then
/// rejects NaN, negative, fractional, infinite, and >uint32 lengths with
/// `RangeError: Invalid array length`.
/// `arr.length = v` as the user-visible assignment — `Set(O, "length", v, true)`
/// (PutValue with `Throw = true`, ECMA-262 §13.15.2). A frozen array's `length`
/// is a non-writable data property, so the write must throw a **TypeError**
/// rather than silently no-op — even when `v` equals the current length or is an
/// invalid length (V8 rejects the non-writable write before coercing the value,
/// so a frozen `arr.length = -1` is a TypeError, not a RangeError; hence the
/// guard precedes `array_length_from_property_value_or_throw`).
///
/// This throwing variant is separate from `js_array_set_length` so the *internal*
/// callers of the latter (`Object.defineProperty(arr, "length", …)`,
/// array-object length coercion, stream/url bookkeeping) keep their silent,
/// non-throwing `[[DefineOwnProperty]]`/no-Throw contract. Only the assignment
/// codegen paths (`field_set_by_name` / `property_set` / proxy `PutValue`) route
/// here. test262 built-ins/Array length-write-on-frozen.
/// `arr.length = 0` on a plain dense array, decided from one header read.
///
/// Both `length =` entries resolve the receiver through `clean_arr_ptr_mut`
/// (allocator ownership, forwarding, the Buffer / typed-array registries),
/// coerce the new length, resolve the flags a second time and probe the
/// named-property table before reaching the plain-shrink branch — for an
/// object pool's `pooled.length = 0` that tower was the whole cost, five
/// thousand times a frame. Exactly the header facts the pop fast path proves
/// are enough here: a `GC_TYPE_ARRAY` head that is not forwarded, none of the
/// integrity flags, no element descriptor (a non-writable `length` is a key of
/// the array's named layout, so neither entry has anything to throw), a
/// dense `length <= capacity`, and no named properties. The work is the
/// plain-shrink branch's, unchanged: holes over the retired prefix, the
/// length, one layout rebuild. Anything else declines to the full entry.
#[inline(always)]
fn try_truncate_plain_array_to_zero(arr: *mut ArrayHeader) -> bool {
    let Some(header) = (unsafe { value::addr_class::try_read_gc_header(arr as usize) }) else {
        return false;
    };
    let guarded_flags = gc::OBJ_FLAG_FROZEN | gc::OBJ_FLAG_SEALED | gc::OBJ_FLAG_NO_EXTEND;
    if crate::gc_type_is_not_array!(header.obj_type)
        || header.gc_flags & gc::GC_FLAG_FORWARDED != 0
        || unsafe { array_has_element_descriptors_resolved(arr) }
        || header._reserved & guarded_flags != 0
    {
        return false;
    }
    unsafe {
        let cur = (*arr).length;
        if cur > (*arr).capacity || array_has_named_properties_resolved(arr) {
            return false;
        }
        if cur == 0 {
            return true;
        }
        let elements = crate::array::array_elements_ptr(arr as *const ArrayHeader) as *mut u64;
        // GCCONC slice 3 (SATB): every element leaves the object.
        crate::gc::satb_log_range(elements, cur as usize);
        for i in 0..cur {
            // GC_STORE_AUDIT(BARRIERED): the suffix becomes unreachable when
            // length is published below; rebuild_array_layout then rebuilds
            // the complete live-prefix layout/barrier state.
            ptr::write(elements.add(i as usize), value::TAG_HOLE);
        }
        (*arr).length = 0;
        // EK §3.3: the reset at length 0.
        crate::array::ek_lower_prefix(arr, 0);
        rebuild_array_layout(arr);
    }
    true
}

#[unsafe(no_mangle)]
pub extern "C" fn js_array_set_length_strict(arr: *mut ArrayHeader, new_length: f64) {
    // #9422: a rejected STRICT `Set(O, "length", n, true)` must throw, and this
    // entry recognised only ONE of the two ways `length` can be non-writable.
    // `Object.freeze` sets `OBJ_FLAG_FROZEN`, which it tested; an explicit
    // `Object.defineProperty(arr, "length", { writable: false })` records the
    // attribute in the descriptor side table WITHOUT freezing the array, and
    // that shape fell through to the sloppy body, whose own non-writable arm is
    // a silent `return` (see `js_array_set_length` below, where the comment
    // says the strict throw "is handled by the caller's PutValue" -- this IS
    // that caller). Node throws for every `arr.length = n` on a non-writable
    // `length`, including a same-value write: OrdinarySet consults the own
    // descriptor and returns false before it ever looks at `n`.
    //
    // `array_length_is_non_writable` is not new. It is the predicate
    // `push`/`pop`/`shift`/`unshift` have guarded with since test262
    // Array.prototype.push/set-length-*-non-writable -- those mutators perform
    // the same `Set(O, "length", ..., true)`. This is the one such site that
    // was not using it.
    //
    // It runs BEFORE the zero-truncate fast path on purpose: a write the spec
    // rejects must not reach a shortcut that stores.
    let cleaned = clean_arr_ptr_mut(arr);
    if !cleaned.is_null()
        && (array_object_flags(cleaned) & gc::OBJ_FLAG_FROZEN != 0
            || array_length_is_non_writable(cleaned))
    {
        throw_non_writable_length();
    }
    if new_length.to_bits() == 0 && try_truncate_plain_array_to_zero(arr) {
        return;
    }
    if cleaned.is_null() {
        // #7574: `a.length = n` on a `class X extends Array` instance reaches here through the
        // `is_array_expr`-keyed `property_set` lowering. Writing the first `ObjectHeader` word
        // (`class_id`) would corrupt class identity, so perform the Array-exotic
        // `Set(O, "length", n, true)` on the object instead.
        if let Some(recv) = crate::array::subclass::array_object_receiver(arr) {
            crate::array::subclass::array_object_set_length(recv, new_length);
        }
        return;
    }
    // ArraySetLength returned false: an element that cannot be deleted
    // stopped the truncation, and `Set(O, "length", n, true)` throws.
    if let Err(index) = array_set_length(cleaned, new_length) {
        throw_cannot_delete_array_index(index);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_array_set_length(arr: *mut ArrayHeader, new_length: f64) {
    // The sloppy `Set(O, "length", n, false)`: a blocked truncation is silent.
    let _ = array_set_length(arr, new_length);
}

/// `Reflect.set(arr, "length", n)`: the [[Set]]'s own boolean. `false` for a
/// frozen Array, a read-only `length` and a truncation an undeletable element
/// stopped; an invalid length still throws its RangeError.
pub(crate) fn array_set_length_reflect(arr: *mut ArrayHeader, new_length: f64) -> bool {
    let cleaned = clean_arr_ptr_mut(arr);
    if cleaned.is_null() {
        return true;
    }
    if array_object_flags(cleaned) & gc::OBJ_FLAG_FROZEN != 0
        || array_length_is_non_writable(cleaned)
    {
        return false;
    }
    array_set_length(cleaned, new_length).is_ok()
}

/// ArraySetLength (ECMA-262 §10.4.2.4) for `arr.length = n`.
///
/// `Err(index)`: the truncation stopped at an element that cannot be deleted
/// (a non-configurable index, any element of a sealed Array); `length` is now
/// `index + 1`. A frozen Array and a read-only `length` leave the Array as it
/// is and answer `Ok` (the strict entry throws for them before it calls).
///
/// Extensibility does not enter: a non-extensible or sealed Array may shrink
/// (it loses the elements that can be deleted) and may grow (a longer
/// `length` adds no property).
fn array_set_length(arr: *mut ArrayHeader, new_length: f64) -> Result<(), u32> {
    if new_length.to_bits() == 0 && try_truncate_plain_array_to_zero(arr) {
        return Ok(());
    }
    let arr = clean_arr_ptr_mut(arr);
    if arr.is_null() {
        return Ok(());
    }
    let (arr, n) = if crate::value::JSValue::from_bits(new_length.to_bits()).is_number() {
        (arr, array_length_from_property_value_or_throw(new_length))
    } else {
        let scope = crate::gc::RuntimeHandleScope::new();
        let receiver = scope.root_raw_mut_ptr(arr);
        let n = array_length_from_property_value_or_throw(new_length);
        (receiver.with_mut_ptr(clean_arr_ptr_mut), n)
    };
    unsafe {
        let cur = (*arr).length;
        // The head was resolved a line ago; read its flags directly when the
        // header really is an array (the common case) instead of classifying
        // it a second time through `array_object_flags`.
        let flags = match resolved_plain_array_flags(arr) {
            Some(flags) => flags,
            None => array_object_flags(arr),
        };
        if flags & gc::OBJ_FLAG_FROZEN != 0 {
            return Ok(());
        }
        if n < cur && flags & gc::OBJ_FLAG_SEALED != 0 {
            // Every element of a sealed Array is non-configurable: the highest
            // present index at or above `n` stops the truncation. The holes
            // above it go.
            if let Some(index) = highest_present_index(arr, n, cur) {
                if index + 1 < cur {
                    crate::array::array_truncate_length(arr, index + 1);
                    refresh_array_numeric_layout(arr);
                }
                return Err(index);
            }
        }
        // `defineProperty(arr, "length", {writable:false})` records the flag
        // in the attrs side table; an ordinary `arr.length = n` write must
        // then no-op (strict-mode throw is handled by the caller's PutValue).
        if n != cur
            && array_has_element_descriptors(arr)
            && crate::object::get_property_attrs(arr as usize, "length")
                .map(|a| !a.writable())
                .unwrap_or(false)
        {
            return Ok(());
        }
        if n < cur {
            // ArraySetLength deletes indices from high to low. This must clear
            // descriptor-backed indices as well as dense slots: an accessor at
            // index 0 cannot remain observable after its getter truncates the
            // array to zero. If a non-configurable index blocks deletion, keep
            // that index and restore length to index + 1 per §10.4.2.4.
            //
            // A large logical extension does not allocate its holes (see the
            // growth branch below), so do not walk those holes when the length
            // is restored. Far materialized indices live in the named-property
            // table. Delete them first, in the same descending order required
            // by ArraySetLength, then visit the allocated dense prefix.
            let capacity = (*arr).capacity;
            // With no indexed descriptors and no side-table properties, every
            // own index in the truncated suffix is an ordinary dense slot.
            // ArraySetLength has no observable per-index operation in this
            // case, so clear the suffix in one runtime region and rebuild the
            // live-prefix GC layout once. This preserves the holes required if
            // the array grows again without paying String construction and
            // three descriptor/expando probes for every removed element.
            if !array_has_element_descriptors(arr)
                && cur <= capacity
                && !array_has_named_properties_resolved(arr)
            {
                // Plain shrink: nothing below can run user code or allocate
                // on the GC heap (hole stores, a length write, a layout
                // rebuild from the surviving slots), so the head needs no
                // handle scope. `pooled.length = 0` in an object pool is this
                // branch every time.
                let elements =
                    crate::array::array_elements_ptr(arr as *const ArrayHeader) as *mut u64;
                // GCCONC slice 3 (SATB): the suffix leaves the object.
                crate::gc::satb_log_range(elements.add(n as usize), (cur - n) as usize);
                for i in n..cur {
                    // GC_STORE_AUDIT(BARRIERED): the suffix becomes unreachable
                    // when length is published below; rebuild_array_layout then
                    // rebuilds the complete live-prefix layout/barrier state.
                    ptr::write(elements.add(i as usize), value::TAG_HOLE);
                }
                (*arr).length = n;
                // EK §3.1 `length = n`: the prefix stops at the new length.
                crate::array::ek_lower_prefix(arr, n);
                rebuild_array_layout(arr);
                return Ok(());
            }
            let scope = gc::RuntimeHandleScope::new();
            let _arr_handle = scope.root_raw_mut_ptr(arr);
            if cur > capacity {
                let mut sparse_indices: Vec<u32> = array_named_property_names(arr, false)
                    .into_iter()
                    .filter_map(|name| {
                        let index = name.parse::<u32>().ok()?;
                        (index != u32::MAX
                            && index >= n.max(capacity)
                            && index < cur
                            && index.to_string() == name)
                            .then_some(index)
                    })
                    .collect();
                sparse_indices.sort_unstable();
                sparse_indices.dedup();
                for i in sparse_indices.into_iter().rev() {
                    if js_array_delete(arr, i) == 0 {
                        (*arr).length = i + 1;
                        refresh_array_numeric_layout(arr);
                        return Err(i);
                    }
                }
            }
            for i in (n..cur.min(capacity)).rev() {
                if js_array_delete(arr, i) == 0 {
                    (*arr).length = i + 1;
                    refresh_array_numeric_layout(arr);
                    return Err(i);
                }
            }
            (*arr).length = n;
            // EK §3.1: every removed slot went through the delete funnel,
            // which lowered the prefix; the length bound states it.
            crate::array::ek_lower_prefix(arr, n);
            refresh_array_numeric_layout(arr);
        } else if n > cur {
            let scope = gc::RuntimeHandleScope::new();
            let _arr_handle = scope.root_raw_mut_ptr(arr);
            // Growing `length` creates holes conceptually; it must not allocate
            // a dense backing store proportional to the requested length.
            // Test262's descriptor probe writes 2^32-1 here. Keep large sparse
            // extensions logical and let later indexed writes choose storage.
            if n > (*arr).capacity && n > 1_000_000 {
                (*arr).length = n;
                // A raise of `length` that writes no slot and notes nothing.
                crate::array::element_shape::clear_element_shape(arr);
                refresh_array_numeric_layout(arr);
                return Ok(());
            }
            // Extend: pad with TAG_HOLE. Past-capacity extensions go
            // through `js_array_grow` which installs a forwarding pointer at
            // the OLD location (issue #233 mechanism), so the caller's stale
            // pointer transparently follows the chain to the resized buffer
            // on the next access — no callsite-side writeback needed.
            // A longer `length` adds no property, so a sealed or
            // non-extensible Array takes it too: its store grows by the
            // unguarded form (`js_array_grow` refuses such an Array, which is
            // right for an element add).
            let target = if n > (*arr).capacity {
                if flags & (gc::OBJ_FLAG_SEALED | gc::OBJ_FLAG_NO_EXTEND) != 0 {
                    grow_backing_unguarded::<true>(arr, n, false)
                } else {
                    js_array_grow(arr, n)
                }
            } else {
                arr
            };
            if !target.is_null() {
                // Only slots the store has: a growth that was refused leaves a
                // logical length over the old store.
                for i in cur..n.min((*target).capacity) {
                    note_array_slot(target, i as usize, value::TAG_HOLE);
                }
                (*target).length = n;
                if n > (*target).capacity {
                    refresh_array_numeric_layout(target);
                }
            }
        }
        // n == cur is a no-op.
    }
    Ok(())
}

/// The highest index in `[from, to)` that is an own property of `arr`: a
/// dense non-hole slot, a far element in the named layout or an accessor.
unsafe fn highest_present_index(arr: *mut ArrayHeader, from: u32, to: u32) -> Option<u32> {
    let capacity = (*arr).capacity;
    if to > capacity {
        let far = array_named_property_names(arr, false)
            .into_iter()
            .filter_map(|name| crate::object::canonical_array_index(&name))
            .filter(|&index| index >= from.max(capacity) && index < to)
            .max();
        if far.is_some() {
            return far;
        }
    }
    (from..to.min(capacity))
        .rev()
        .find(|&index| crate::array::indexing::array_has_own_index(arr, index))
}

/// Delete an element from an array by index, creating a "hole".
/// Clears the element without changing the array length.
/// Matches JavaScript `delete arr[index]` semantics.
/// Returns 1 (true) on success, 0 (false) on failure.
#[unsafe(no_mangle)]
pub extern "C" fn js_array_delete(arr: *mut ArrayHeader, index: u32) -> i32 {
    let obj = arr as *mut crate::object::ObjectHeader;
    if crate::object::is_arguments_object(obj) {
        let name = index.to_string();
        let key = string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        return crate::object::js_object_delete_field(obj, key);
    }
    let arr = clean_arr_ptr_mut(arr);
    if arr.is_null() {
        return 1;
    }
    unsafe {
        let length = (*arr).length;
        if index >= length {
            return 1; // delete on out-of-bounds always returns true in JS
        }
        let key = index.to_string();
        if let Some(attrs) = crate::object::get_property_attrs(arr as usize, &key) {
            if !attrs.configurable() {
                return 0;
            }
        }
        if index < (*arr).capacity {
            note_array_slot(arr, index as usize, value::TAG_HOLE);
        }
        // Sparse indices live in the named-property side table rather than the
        // dense allocation. Always clear that representation too: a later
        // growth can make a formerly sparse index fall below capacity.
        array_named_property_delete_by_name(arr, &key);
        crate::object::clear_property_attrs(arr as usize, &key);
        crate::object::clear_accessor_descriptor(arr as usize, &key);
        1
    }
}

/// Shift an element from the beginning of an array.
/// Returns the removed element, or `undefined` if the array is empty (per
/// ECMAScript §23.1.3.27). See the matching note on `js_array_pop_f64` —
/// returning bare `f64::NAN` here was a perry bug that broke the
/// `entry !== undefined` check in connection-pool drivers like
/// `@perryts/mysql`. Issue #536.
#[unsafe(no_mangle)]
pub extern "C" fn js_array_shift_f64(arr: *mut ArrayHeader) -> f64 {
    const TAG_UNDEFINED_F64: f64 = f64::from_bits(0x7FFC_0000_0000_0001u64);
    let recv = arr;
    let arr = clean_arr_ptr_mut(recv);
    if arr.is_null() {
        // Borrowed array-like receiver — see `js_array_pop_f64`.
        return match crate::array::subclass::array_object_receiver(object_word(recv)) {
            Some(recv) => crate::array::generic_object_shift(recv),
            None => TAG_UNDEFINED_F64,
        };
    }
    unsafe {
        let length = (*arr).length;
        if length == 0 {
            if array_is_frozen(arr) {
                throw_frozen_array_mutation();
            }
            guard_writable_length(arr);
            return TAG_UNDEFINED_F64;
        }

        // A raw memmove is only equivalent to Shift when every observable
        // indexed operation is an ordinary dense-array access. Indexed
        // descriptors and prototype properties require the specified live
        // HasProperty/Get/Set/Delete order; their accessors can also freeze the
        // receiver or make `length` non-writable before the final length Set.
        if crate::array::array_iteration_is_exotic(arr)
            || (crate::object::prototype_chain::array_static_proto_recorded()
                && array_custom_prototype(arr).is_some())
            || array_object_flags_resolved(arr) & (gc::OBJ_FLAG_FROZEN | gc::OBJ_FLAG_SEALED) != 0
        {
            return shift_array_spec_path(arr);
        }
        super::storage::shift_dense(arr)
    }
}

/// ECMA-262 Array.prototype.shift for a real array whose indexed operations
/// are observable. The loop keeps the original length while consulting live
/// presence and values, and roots both the receiver and carried values across
/// accessors which may allocate or move either one.
unsafe fn shift_array_spec_path(arr: *mut ArrayHeader) -> f64 {
    let scope = gc::RuntimeHandleScope::new();
    let arr_handle = scope.root_raw_mut_ptr(arr);
    let first_handle = scope.root_nanbox_f64(f64::from_bits(value::TAG_UNDEFINED));
    let from_value_handle = scope.root_nanbox_f64(f64::from_bits(value::TAG_UNDEFINED));
    let len = (*arr).length;

    let (first, _) = arr_handle.across_mut::<ArrayHeader, _>(|| {
        arr_handle.with_mut_ptr(|current| crate::array::array_spec_get(current, 0))
    });
    first_handle.set_nanbox_f64(first);

    for from in 1..len {
        let from_present = arr_handle.with_mut_ptr::<ArrayHeader, _>(|current| {
            crate::array::array_spec_has_index(current, from)
        });
        let to = from - 1;
        if from_present {
            let (value, _) = arr_handle.across_mut::<ArrayHeader, _>(|| {
                arr_handle.with_mut_ptr(|current| crate::array::array_spec_get(current, from))
            });
            from_value_handle.set_nanbox_f64(value);
            shift_array_spec_set(&arr_handle, to, &from_value_handle);
        } else {
            shift_array_spec_delete(&arr_handle, to);
        }
    }

    shift_array_spec_delete(&arr_handle, len - 1);

    // Set(O, "length", len - 1, true) occurs after every indexed operation.
    // Re-read the receiver state because any getter/setter above may have
    // frozen it or replaced `length` with a non-writable descriptor.
    arr_handle.with_mut_ptr::<ArrayHeader, _>(|current| {
        let current = clean_arr_ptr_mut(current);
        if array_is_frozen(current) {
            throw_frozen_array_mutation();
        }
    });
    finish_spec_length(&arr_handle, len - 1);
    first_handle.get_nanbox_f64()
}

fn shift_array_spec_set(
    arr_handle: &gc::RuntimeHandle<'_>,
    index: u32,
    value_handle: &gc::RuntimeHandle<'_>,
) {
    let (next, post_gc) = arr_handle.across_mut::<ArrayHeader, _>(|| {
        let value = value_handle.get_nanbox_f64();
        // The mutators specify `Set(O, …, true)` regardless of the calling
        // code's strictness (#9394).
        arr_handle.with_mut_ptr(|current| crate::array::array_spec_set(current, index, value, true))
    });
    let next = clean_arr_ptr_mut(next);
    let current = if next.is_null() {
        clean_arr_ptr_mut(post_gc)
    } else {
        next
    };
    arr_handle.set_raw_mut_ptr(current);
}

fn shift_array_spec_delete(arr_handle: &gc::RuntimeHandle<'_>, index: u32) {
    let (deleted, _) = arr_handle.across_mut::<ArrayHeader, _>(|| {
        arr_handle.with_mut_ptr(|current| crate::array::js_array_delete(current, index))
    });
    if deleted == 0 {
        throw_cannot_delete_array_index(index);
    }
}

/// Unshift an element to the beginning of an array, growing if needed
/// Returns a pointer to the (possibly reallocated) array
#[unsafe(no_mangle)]
pub extern "C" fn js_array_unshift_f64(arr: *mut ArrayHeader, value: f64) -> *mut ArrayHeader {
    let recv = arr;
    let arr = clean_arr_ptr_mut(arr);
    if arr.is_null() {
        return unshift_non_array_receiver(recv, &[value]);
    }
    if let Some(boxed) = super::generic_object::restricted_array_value(arr) {
        // Accessors on the receiver may collect: return it from its root (#15217).
        let scope = gc::RuntimeHandleScope::new();
        let receiver = scope.root_raw_mut_ptr(arr);
        let (_, arr) =
            receiver.across_mut(|| super::generic_object::object_unshift(boxed, &value, 1));
        return arr;
    }
    if crate::array::array_iteration_is_exotic(arr) {
        return unshift_array_spec_path(arr, &[value]);
    }
    if array_is_frozen(arr) {
        throw_frozen_array_mutation();
    }
    guard_writable_length(arr);
    if array_is_sealed_or_no_extend(arr) {
        return arr;
    }
    let scope = gc::RuntimeHandleScope::new();
    let _arr_handle = scope.root_raw_mut_ptr(arr);
    let value_handle = scope.root_nanbox_f64(value);
    unsafe {
        let length = (*arr).length;
        let capacity = (*arr).capacity;

        let arr = if length >= capacity {
            js_array_grow(arr, length + 1)
        } else {
            arr
        };
        let flags = array_object_flags_resolved(arr);
        let value =
            canonicalize_array_numeric_store_value_from_flags(flags, value_handle.get_nanbox_f64());

        let elements_ptr = crate::array::array_elements_ptr(arr as *const ArrayHeader) as *mut f64;

        // Shift all elements up
        // GC_STORE_AUDIT(BARRIERED): the dense-move finisher translates
        // survivor dirty pages and barriers the inserted slot below.
        ptr::copy(elements_ptr, elements_ptr.add(1), length as usize);
        // Write new element at beginning
        ptr::write(elements_ptr, value);
        (*arr).length = length + 1;
        // EK §3.1 `unshift`: old [0, P) lands at [1, P + 1) and slot 0 holds
        // the value, so the prefix grows by one (descriptor clamp inside).
        let prefix = (*arr).ek_prefix;
        crate::array::ek_set_prefix(arr, prefix, prefix + 1);
        finish_array_dense_move_layout(
            arr,
            elements_ptr.cast(),
            elements_ptr.add(1).cast(),
            length as usize,
            elements_ptr.cast(),
            1,
        );
        arr
    }
}

/// Unshift an element as raw JSValue bits (u64), for object/pointer values
/// Returns a pointer to the (possibly reallocated) array
#[unsafe(no_mangle)]
pub extern "C" fn js_array_unshift_jsvalue(arr: *mut ArrayHeader, value: u64) -> *mut ArrayHeader {
    let bits_as_f64 = f64::from_bits(value);
    js_array_unshift_f64(arr, bits_as_f64)
}

/// `arr.unshift(...items)` (#2814) — insert zero or more elements at the front
/// in source order, growing the array if needed. Returns the (possibly
/// reallocated) array header so the caller can read the new length / write the
/// new pointer back. With `count == 0` the array is returned unchanged.
#[unsafe(no_mangle)]
pub extern "C" fn js_array_unshift_variadic(
    arr: *mut ArrayHeader,
    items: *const f64,
    count: u32,
) -> *mut ArrayHeader {
    let recv = arr;
    let arr = clean_arr_ptr_mut(arr);
    if arr.is_null() {
        let values = unsafe {
            if items.is_null() {
                &[][..]
            } else {
                std::slice::from_raw_parts(items, count as usize)
            }
        };
        return unshift_non_array_receiver(recv, values);
    }
    if let Some(boxed) = super::generic_object::restricted_array_value(arr) {
        // Accessors on the receiver may collect: return it from its root (#15217).
        let scope = gc::RuntimeHandleScope::new();
        let receiver = scope.root_raw_mut_ptr(arr);
        let (_, arr) = receiver
            .across_mut(|| super::generic_object::object_unshift(boxed, items, count as usize));
        return arr;
    }
    // `unshift` always performs `Set(O, "length", …)` (even zero-arg), so both
    // a frozen array and a non-writable `length` throw before the no-op early
    // return. Frozen check must come first because freeze doesn't record "length"
    // attrs, so `guard_writable_length` alone wouldn't catch it.
    if count != 0 && crate::array::array_iteration_is_exotic(arr) {
        let values = unsafe {
            if items.is_null() {
                &[][..]
            } else {
                std::slice::from_raw_parts(items, count as usize)
            }
        };
        return unshift_array_spec_path(arr, values);
    }
    if array_is_frozen(arr) {
        throw_frozen_array_mutation();
    }
    guard_writable_length(arr);
    if count == 0 {
        return arr;
    }
    if array_is_sealed_or_no_extend(arr) {
        return arr;
    }
    let scope = gc::RuntimeHandleScope::new();
    let arr_handle = scope.root_raw_mut_ptr(arr);
    // The caller-owned alloca itself is stable, but a copying collection can
    // move any pointer values stored in it without rewriting those raw words.
    // Give every item a mutable runtime root before growth can allocate.
    let item_handles = unsafe {
        if items.is_null() {
            Vec::new()
        } else {
            scope.root_nanbox_f64_slice(std::slice::from_raw_parts(items, count as usize))
        }
    };
    let n = item_handles.len();
    let (length, capacity) = arr_handle.with_mut_ptr::<ArrayHeader, _>(|current| unsafe {
        ((*current).length, (*current).capacity)
    });
    if length + n as u32 > capacity {
        let grown = arr_handle
            .with_mut_ptr::<ArrayHeader, _>(|current| js_array_grow(current, length + n as u32));
        arr_handle.set_raw_mut_ptr(grown);
    }
    arr_handle.with_mut_ptr::<ArrayHeader, _>(|arr| unsafe {
        let flags = array_object_flags_resolved(arr);
        let elements_ptr = crate::array::array_elements_ptr(arr as *const ArrayHeader) as *mut f64;
        // Shift existing elements up by `n`.
        // GC_STORE_AUDIT(BARRIERED): the dense-move finisher translates
        // survivor dirty pages and barriers the inserted slots below.
        ptr::copy(elements_ptr, elements_ptr.add(n), length as usize);
        // Write items in source order at the front. #5552: demote each
        // uniquely-owned string before it aliases its slot (no-op for SSO /
        // non-string).
        for (i, value) in item_handles.iter().enumerate() {
            let v = value.get_nanbox_f64();
            let v = canonicalize_array_numeric_store_value_from_flags(flags, v);
            // GC_STORE_AUDIT(BARRIERED): inserted slots are covered by the
            // dense-move finisher below.
            ptr::write(elements_ptr.add(i), v);
        }
        (*arr).length = length + n as u32;
        // EK §3.1 `unshift`: old [0, P) lands at [n, P + n) and [0, n) holds
        // the items, so the prefix grows by n (descriptor clamp inside).
        let prefix = (*arr).ek_prefix;
        crate::array::ek_set_prefix(arr, prefix, prefix + n as u32);
        finish_array_dense_move_layout(
            arr,
            elements_ptr.cast(),
            elements_ptr.add(n).cast(),
            length as usize,
            elements_ptr.cast(),
            n,
        );
        arr
    })
}

/// `ArrayUnshift` is folded from the binding's DECLARED type, and a declared
/// type is a hint, not a layout fact: `let a = [9]; a = Object.create(p)`
/// reaches here with an object. Run the spec-generic `Array.prototype.unshift`
/// on it (it reads `length` and the indices through the real chain) and return
/// the ORIGINAL receiver, so codegen's realloc write-back keeps the binding on
/// the object and its length read sees the new `length`. Same rule as the
/// #7574 arm of [`js_array_push_f64`]; the fresh empty array returned here
/// before replaced the binding and dropped the call.
fn unshift_non_array_receiver(recv: *mut ArrayHeader, items: &[f64]) -> *mut ArrayHeader {
    match crate::array::subclass::array_object_receiver(object_word(recv)) {
        Some(obj) => array_like_method(recv, obj, "unshift", items),
        None => js_array_alloc(0),
    }
}

/// Run a growing method on the array-like object `obj` and return `recv`, the
/// same receiver as the caller passed it. Accessors on the receiver may
/// collect, so it is returned from its root; `recv` is a tagged value or a raw
/// address, and each is rooted as what it is.
#[cold]
#[inline(never)]
fn array_like_method(
    recv: *mut ArrayHeader,
    obj: f64,
    method: &str,
    items: &[f64],
) -> *mut ArrayHeader {
    let scope = gc::RuntimeHandleScope::new();
    let run = || crate::array::subclass::array_object_method(obj, method, items);
    if recv as u64 & !value::POINTER_MASK == 0 {
        scope.root_raw_mut_ptr(recv).across_mut(run).1
    } else {
        let receiver = scope.root_nanbox_f64(f64::from_bits(recv as u64));
        receiver.across_nanbox(run).1.to_bits() as *mut ArrayHeader
    }
}

/// The receiver word of the array-like arms: null for a value whose kind is no
/// object.
fn object_word(recv: *mut ArrayHeader) -> *const ArrayHeader {
    crate::array::array_receiver_addr(recv) as *const ArrayHeader
}

fn unshift_array_spec_path(arr: *mut ArrayHeader, items: &[f64]) -> *mut ArrayHeader {
    let scope = gc::RuntimeHandleScope::new();
    let arr_handle = scope.root_raw_mut_ptr(arr);
    let item_handles: Vec<_> = items
        .iter()
        .map(|value| scope.root_nanbox_f64(*value))
        .collect();
    let length = unsafe { (*arr_handle.get_raw_mut_ptr::<ArrayHeader>()).length };
    let count = u32::try_from(item_handles.len()).unwrap_or_else(|_| {
        crate::array::array_length_range_error();
    });
    let new_length = length.checked_add(count).unwrap_or_else(|| {
        crate::array::array_length_range_error();
    });

    let mut k = length;
    while k > 0 {
        let from = k - 1;
        let to = from + count;
        if crate::array::array_spec_has_index(arr_handle.get_raw_mut_ptr::<ArrayHeader>(), from) {
            let iteration_scope = gc::RuntimeHandleScope::new();
            let value =
                crate::array::array_spec_get(arr_handle.get_raw_mut_ptr::<ArrayHeader>(), from);
            let value_handle = iteration_scope.root_nanbox_f64(value);
            shift_array_spec_set(&arr_handle, to, &value_handle);
        } else {
            shift_array_spec_delete(&arr_handle, to);
        }
        k -= 1;
    }
    for (index, value) in item_handles.iter().enumerate() {
        shift_array_spec_set(&arr_handle, index as u32, value);
    }

    unsafe {
        let current = clean_arr_ptr_mut(arr_handle.get_raw_mut_ptr::<ArrayHeader>());
        arr_handle.set_raw_mut_ptr(current);
        // Getters/setters in the indexed moves may have changed this state.
        if array_is_frozen(current) {
            throw_frozen_array_mutation();
        }
    }
    finish_spec_length(&arr_handle, new_length)
}

/// The final `Set(O, "length", n, true)` of `push` / `shift` / `unshift` on
/// the spec path. A getter or setter that ran during the indexed steps may
/// have made the array longer than `n`, moved it or replaced its store, so
/// this is the ordinary length store: it deletes what lies past `n`, also
/// past the store, and keeps `ek_prefix <= length`.
pub(super) fn finish_spec_length(arr_handle: &gc::RuntimeHandle<'_>, n: u32) -> *mut ArrayHeader {
    arr_handle.with_mut_ptr(|arr| js_array_set_length_strict(arr, f64::from(n)));
    let current = arr_handle.with_mut_ptr(clean_arr_ptr_mut);
    // SAFETY: the resolved live head of the rooted array.
    unsafe { rebuild_array_layout(current) };
    current
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_UNSHIFT_VARIADIC: extern "C" fn(*mut ArrayHeader, *const f64, u32) -> *mut ArrayHeader =
    js_array_unshift_variadic;

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_PUSH_VARIADIC: extern "C" fn(*mut ArrayHeader, *const f64, u32) -> *mut ArrayHeader =
    js_array_push_variadic;

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_PUSH_LIST: extern "C" fn(*mut ArrayHeader, *const ArrayHeader) -> *mut ArrayHeader =
    js_array_push_list;
