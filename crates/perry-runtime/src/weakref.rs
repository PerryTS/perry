//! WeakRef and FinalizationRegistry runtime support.
//!
//! Weak target slots are skipped by the GC's strong-edge scanners. A pre-sweep
//! weak pass clears collected WeakRef targets and records pending
//! FinalizationRegistry cleanup jobs after EVERY collection cycle (automatic
//! or explicit `gc()`, so delivery does not wait on the manual trigger). A job
//! belongs to a registry, not to a cell (spec
//! HostEnqueueFinalizationRegistryCleanupJob): the pending list names each
//! registry with recorded cells once, roots it
//! (`scan_pending_finalization_jobs_roots_mut`), and each microtask-pump drain
//! queues one registry's job as one tick, which runs that registry's recorded
//! cells one at a time (`run_finalization_cleanup_job`).
//!
//! Whether a cell is still in its registry's [[Cells]] is the cell record's
//! own state (`FinregCellState`), not its position in the registry's array:
//! delivery, `unregister` and a cancelled job domain each remove a cell with
//! one O(1) state write, and the array drops removed cells in a rebuild that
//! runs only once they are at least half of it. The registry's job removes a
//! recorded cell right before its callback (spec CleanupFinalizationRegistry),
//! so an `unregister` before then, also from an earlier cleanup callback,
//! cancels it.

use crate::array::{
    ArrayHeader, js_array_alloc, js_array_get_f64, js_array_length, js_array_push_f64,
};
use crate::object::{
    ObjectHeader, js_object_alloc, js_object_alloc_with_shape, js_object_get_field,
    js_object_set_field, shaped_symbols::define_internal_slot,
};
use crate::value::{JSValue, POINTER_MASK, POINTER_TAG, TAG_MASK, js_nanbox_get_pointer};
use std::cell::RefCell;

pub(crate) mod operations;
/// #7900: weak-to-strong READ barrier. See the module for the full argument.
pub(crate) mod read_barrier;
pub(crate) mod storage;
mod token_index;
pub use operations::{js_weakmap_delete, js_weakmap_get, js_weakmap_has, js_weakmap_set};
/// Weak holders (WeakRef, finalization record and registry) on a host heap.
#[cfg(feature = "external-gc")]
pub(crate) mod host_holders;
pub(crate) mod sliced;
#[cfg(test)]
pub(crate) mod test_support;
#[cfg(test)]
mod trace_slot_tests;
#[cfg(test)]
mod weak_holder_slot_tests;

const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
const TAG_TRUE: u64 = 0x7FFC_0000_0000_0004;
const TAG_FALSE: u64 = 0x7FFC_0000_0000_0003;

const FINREG_RECORD_SHAPE_ID: u32 = 0x7FFF_FE14;
/// Instance ids of `WeakRef` / `FinalizationRegistry`. They double as the ids
/// `x instanceof WeakRef` compiles to (perry-codegen/src/expr/instance_misc1.rs),
/// so they must not equal another type's probe id (`Request` is 0xFFFF_0029, `Headers` 0xFFFF_002A).
pub const CLASS_ID_WEAKREF: u32 = 0xFFFF_0064;
pub const CLASS_ID_FINALIZATION_REGISTRY: u32 = 0xFFFF_0065;
pub const CLASS_ID_FINALIZATION_RECORD: u32 = 0xFFFF_0097;

// Internal slots (ECMA-262 26.1.3 [[WeakRefTarget]], 26.2.3
// [[CleanupCallback]] / [[Cells]]) are entries of the object's own layout
// under PRIVATE runtime-symbol keys, the representation of every runtime
// internal slot (`[[NativePayload]]`): a private entry is never a property,
// so no property operation (keys, for-in, JSON, [[Get]], getOwnPropertyNames
// / Symbols, copy, clone) sees it, while the layout keeps its storage slot. A
// WeakRef and a FinalizationRegistry therefore own no property, as the
// whole-program model assumes. They are the first keys of a newborn, so their
// storage slots are the inline fields below, which the GC weak pass reads.
const WEAKREF_TARGET_FIELD: usize = 0;
const FINREG_CALLBACK_FIELD: usize = 0;
const FINREG_ENTRIES_FIELD: usize = 1;

const FINREG_RECORD_TARGET_FIELD: usize = 0;
const FINREG_RECORD_TOKEN_FIELD: usize = 1;
const FINREG_RECORD_HELD_FIELD: usize = 2;
const FINREG_RECORD_STATE_FIELD: usize = 3;

/// A finalization cell's membership in its registry, stored in the record's
/// state slot as a plain number (never a pointer, so tracing ignores it).
///
/// `Live` → `Collected` (the weak pass found the target dead) → `Queued` (a
/// pass that enqueues recorded the cleanup job) → `Removed` (the job's tick
/// ran). `unregister` and a cancelled job domain move any state to `Removed`.
/// A `Removed` record holds no target, token or held value, and every reader
/// skips it until the next rebuild drops it from the registry's array.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum FinregCellState {
    Live,
    Collected,
    Queued,
    Removed,
}

impl FinregCellState {
    const fn bits(self) -> u64 {
        match self {
            Self::Live => 1.0f64.to_bits(),
            Self::Collected => 2.0f64.to_bits(),
            Self::Queued => 3.0f64.to_bits(),
            Self::Removed => 4.0f64.to_bits(),
        }
    }

    fn from_bits(bits: u64) -> Self {
        if bits == Self::Collected.bits() {
            Self::Collected
        } else if bits == Self::Queued.bits() {
            Self::Queued
        } else if bits == Self::Removed.bits() {
            Self::Removed
        } else {
            Self::Live
        }
    }
}

/// # Safety
/// `record` is a live `CLASS_ID_FINALIZATION_RECORD` object.
unsafe fn finreg_cell_state(record: *mut ObjectHeader) -> FinregCellState {
    FinregCellState::from_bits(object_field_bits(record, FINREG_RECORD_STATE_FIELD))
}

/// A registry with cells whose job is recorded (`Queued`): spec
/// HostEnqueueFinalizationRegistryCleanupJob(registry). The cells themselves
/// are found by their state in the registry's own array, not listed here.
#[derive(Clone)]
struct PendingFinalizationJob {
    registry: f64,
    domain: Option<crate::async_context::JobDomainToken>,
}

thread_local! {
    static PENDING_FINALIZATION_JOBS: RefCell<std::collections::VecDeque<PendingFinalizationJob>> =
        const { RefCell::new(std::collections::VecDeque::new()) };
    /// Registry of every live weak-target HOLDER object on this thread — a
    /// WeakRef (`CLASS_ID_WEAKREF`) or FinalizationRegistry
    /// (`CLASS_ID_FINALIZATION_REGISTRY`) — keyed by the holder's `ObjectHeader` USER
    /// address (the same address the copied-minor pointer classifier and the
    /// arena walk observe). Replaces the old one-way `bool` latch (#6182):
    ///
    /// * `weak_target_holders_allocated()` = "registry non-empty", so a program whose
    ///   weak wrappers died stops paying this cost after they are pruned.
    /// * `process_weak_targets_from_registry` iterates ONLY these holders
    ///   instead of walking every object in the arena, and classifies weak
    ///   targets with the copy's O(1) page-metadata classifier instead of a
    ///   full-heap `build_valid_pointer_set()` BTreeSet.
    ///
    /// Currency + pruning: `scan_weak_holders_roots_mut` rewrites stored
    /// addresses through evacuation without rooting them; the copied-minor
    /// pass follows forwarding and drops dead holders; the full/fallback
    /// cycles drop dead holders via `prune_dead_weak_holders`.
    static WEAK_HOLDERS: RefCell<crate::fast_hash::PtrHashSet<usize>> =
        const { RefCell::new(crate::fast_hash::new_ptr_hash_set()) };
}

/// True while at least one live weak-target holder is registered on this
/// thread. Gates the copied-minor weak-processing pass (see `WEAK_HOLDERS`).
pub(crate) fn weak_target_holders_allocated() -> bool {
    WEAK_HOLDERS.with(|holders| !holders.borrow().is_empty())
}

/// Register a freshly-allocated weak-target holder by its `ObjectHeader` user
/// address (called at WeakRef / FinalizationRegistry allocation sites).
fn weak_holder_register(holder: *const ObjectHeader) {
    #[cfg(feature = "external-gc")]
    if crate::gc::host_active() {
        return;
    }
    WEAK_HOLDERS.with(|holders| {
        holders.borrow_mut().insert(holder as usize);
    });
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum WeakWrapperKind {
    WeakRef,
    FinalizationRegistry,
    WeakMap,
    WeakSet,
}

pub(crate) fn weak_wrapper_kind(obj: *const ObjectHeader) -> Option<WeakWrapperKind> {
    if obj.is_null() {
        return None;
    }
    match unsafe { (*obj).class_id } {
        CLASS_ID_WEAKREF => Some(WeakWrapperKind::WeakRef),
        CLASS_ID_FINALIZATION_REGISTRY => Some(WeakWrapperKind::FinalizationRegistry),
        CLASS_ID_WEAKMAP if unsafe { storage::collection_brand(obj) } == Some(CLASS_ID_WEAKMAP) => {
            Some(WeakWrapperKind::WeakMap)
        }
        CLASS_ID_WEAKSET if unsafe { storage::collection_brand(obj) } == Some(CLASS_ID_WEAKSET) => {
            Some(WeakWrapperKind::WeakSet)
        }
        _ => None,
    }
}

/// The full `util.inspect` body for a weak-collection wrapper, or `None` if
/// `obj` isn't one. Returning the complete string (not just the class name)
/// lets WeakMap/WeakSet print Node's `{ <items unknown> }` placeholder — their
/// contents are intentionally not enumerable — while WeakRef /
/// FinalizationRegistry stay `{}`. Without this, WeakMap/WeakSet leaked their
/// `__perry_wk_entries` storage field (e.g. `{ __perry_wk_entries: [] }`).
pub(crate) fn weak_wrapper_inspect_label(obj: *const ObjectHeader) -> Option<&'static str> {
    match weak_wrapper_kind(obj)? {
        WeakWrapperKind::WeakRef => Some("WeakRef {}"),
        WeakWrapperKind::FinalizationRegistry => Some("FinalizationRegistry {}"),
        WeakWrapperKind::WeakMap => Some("WeakMap { <items unknown> }"),
        WeakWrapperKind::WeakSet => Some("WeakSet { <items unknown> }"),
    }
}

pub(crate) fn weak_collection_entries(obj: *const ObjectHeader) -> Vec<(f64, f64)> {
    match weak_wrapper_kind(obj) {
        Some(WeakWrapperKind::WeakMap | WeakWrapperKind::WeakSet) => {}
        _ => return Vec::new(),
    }

    unsafe {
        let store = storage::owned_storage(obj);
        if store.is_null() {
            return Vec::new();
        }
        (0..(*store).len)
            .filter_map(|i| {
                let entry = &*(*store).entries().add(i as usize);
                (entry.key != TAG_UNDEFINED)
                    .then(|| (f64::from_bits(entry.key), f64::from_bits(entry.value)))
            })
            .collect()
    }
}

fn weakref_type_error(message: &str) -> ! {
    let msg = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg))
}

#[inline]
pub(crate) fn is_valid_weak_target(value: f64) -> bool {
    // A host that clears weak entries admits only keys its weak pass can
    // classify: a host-owned cell or an immortal non-Symbol.for symbol.
    #[cfg(feature = "external-gc")]
    if crate::gc::host_weak_collections_enabled() {
        return crate::gc::host_weak_key_is_valid(value.to_bits());
    }
    // Every pointer identity is weakly holdable except a registered Symbol.
    // Class references need their registry proof only in the immediate lane.
    let bits = value.to_bits();
    if bits & TAG_MASK == POINTER_TAG {
        let ptr = (bits & POINTER_MASK) as usize;
        return ptr != 0 && !crate::symbol::value_is_global_registered_symbol(value);
    }
    if crate::value::is_js_handle(value) || bits & TAG_MASK == crate::value::HANDLE_TAG {
        return true;
    }

    // A class constructor (e.g. an imported `class Foo {}` passed as a value) is
    // a function and therefore "CanBeHeldWeakly" (ES2023) — a valid
    // WeakMap/WeakSet/WeakRef key. NestJS relies on this:
    // `InitializeOnPreviewAllowlist.add(InternalCoreModule)` does
    // `weakmap.set(InternalCoreModule, true)`, and module-token factories key a
    // WeakMap by the module class. Without this branch cross-module class
    // imports were rejected with "Invalid value used as weak map key" only
    // inside a full module graph.
    if crate::object::class_ref_id(value).is_some() {
        return true;
    }

    false
}

fn is_undefined_value(value: f64) -> bool {
    JSValue::from_bits(value.to_bits()).is_undefined()
}

fn is_callable_value(value: f64) -> bool {
    if crate::value::is_js_handle(value) && crate::value::js_handle_is_function(value) {
        return true;
    }

    let jv = JSValue::from_bits(value.to_bits());
    if !jv.is_pointer() {
        return false;
    }

    !crate::closure::extract_closure_ptr(value).is_null()
}

#[inline]
unsafe fn object_field_slot(obj: *mut ObjectHeader, field_index: usize) -> *mut u64 {
    crate::meta_slots_of!(crate::meta_obj_runtime_born!(obj as *mut _))
        .cast::<u64>()
        .add(field_index)
}

#[inline]
unsafe fn object_field_bits(obj: *mut ObjectHeader, field_index: usize) -> u64 {
    *object_field_slot(obj, field_index)
}

#[inline]
unsafe fn write_object_field_bits_raw(obj: *mut ObjectHeader, field_index: usize, bits: u64) {
    *object_field_slot(obj, field_index) = bits;
}

#[inline]
fn heap_ptr_from_tagged_bits(bits: u64) -> Option<usize> {
    if !crate::value::is_heap_ref_bits(bits) {
        return None;
    }
    let ptr = crate::value::heap_ref_addr(bits);
    (ptr >= 0x1000).then_some(ptr)
}

#[inline]
unsafe fn header_from_user_addr(addr: usize) -> *mut crate::gc::GcHeader {
    (addr as *mut u8).sub(crate::gc::GC_HEADER_SIZE) as *mut crate::gc::GcHeader
}

#[inline]
unsafe fn value_points_to_object(
    bits: u64,
    valid_ptrs: &crate::gc::ValidPointerSet,
) -> Option<usize> {
    let ptr = heap_ptr_from_tagged_bits(bits)?;
    if !valid_ptrs.contains(&ptr) {
        return None;
    }
    let header = header_from_user_addr(ptr);
    crate::gc_type_is_object!((*header).obj_type).then_some(ptr)
}

#[inline]
unsafe fn value_points_to_gc_type(
    bits: u64,
    valid_ptrs: &crate::gc::ValidPointerSet,
    obj_type: u8,
) -> Option<usize> {
    let ptr = heap_ptr_from_tagged_bits(bits)?;
    if !valid_ptrs.contains(&ptr) {
        return None;
    }
    let header = header_from_user_addr(ptr);
    ((*header).obj_type == obj_type).then_some(ptr)
}

#[inline]
unsafe fn object_value_with_class(
    bits: u64,
    valid_ptrs: &crate::gc::ValidPointerSet,
    class_id: u32,
) -> Option<*mut ObjectHeader> {
    let ptr = value_points_to_object(bits, valid_ptrs)?;
    let obj = ptr as *mut ObjectHeader;
    ((*obj).class_id == class_id).then_some(obj)
}

#[inline]
unsafe fn object_value_to_array(
    bits: u64,
    valid_ptrs: &crate::gc::ValidPointerSet,
) -> Option<*mut ArrayHeader> {
    value_points_to_gc_type(bits, valid_ptrs, crate::gc_array_type_pat!())
        .map(|ptr| ptr as *mut ArrayHeader)
}

#[inline]
unsafe fn header_is_live(header: *mut crate::gc::GcHeader) -> bool {
    crate::gc::mark_state::is_marked_or_pinned(header)
}

/// Is `ptr` an immortal cell: one no collector owns and none ever frees, so a
/// weak reference to it is never cleared and its finalizer never runs? A
/// cell of the realm image (`value::addr_class::realm`) or of the process
/// immortal symbol space (every well-known, Intl and runtime symbol). Both are
/// address-range proofs that read no memory. A full collection's valid-pointer
/// set holds neither, and the copying minor's classifier answers neither, so
/// this is the full's (and the ephemeron key test's) half of the answer the
/// minor already gives.
#[inline]
pub(crate) fn weak_target_is_immortal(ptr: usize) -> bool {
    #[cfg(test)]
    if crate::gc::image_cells::sabotage::knocked(crate::gc::image_cells::sabotage::WEAK) {
        // The old predicate: only a well-known symbol was kept.
        return crate::symbol::is_well_known_symbol(ptr);
    }
    crate::gc::image_cells::is_image_cell(ptr) || crate::symbol::in_symbol_space(ptr)
}

#[cfg(test)]
thread_local! {
    /// Test twin: a weak target that is a growth stub is judged at the stub
    /// and its slot keeps naming it, as before the rule.
    pub(crate) static GROWTH_STUB_JUDGED_AT_ITSELF: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
}

#[inline]
pub(crate) fn growth_stub_judged_at_itself() -> bool {
    #[cfg(test)]
    {
        GROWTH_STUB_JUDGED_AT_ITSELF.with(std::cell::Cell::get)
    }
    #[cfg(not(test))]
    {
        false
    }
}

/// The array a weak target is now, for a full or fallback cycle. An array that
/// grew left a stub at its old address, and a weak slot written before the
/// growth still names the stub; once every strong holder names the array, no
/// trace reaches the stub and the cycle reclaims it. So the target is judged
/// at the end of the stub chain, and a kept slot is rewritten to it
/// ([`weak_target_current`]). A stub the trace reached is live at its own
/// address (it marked its array) and is the answer; so is a stub whose word
/// names nothing this heap holds, which is dead where it stands.
fn weak_target_array(ptr: usize, valid_ptrs: &crate::gc::ValidPointerSet) -> usize {
    if growth_stub_judged_at_itself() {
        return ptr;
    }
    let mut current = ptr;
    for _ in 0..64 {
        unsafe {
            let header = header_from_user_addr(current);
            if crate::gc_type_is_not_array!((*header).obj_type)
                || (*header).gc_flags & crate::gc::GC_FLAG_FORWARDED == 0
                || header_is_live(header)
            {
                break;
            }
            let next = crate::gc::forwarding_address(header) as usize;
            if next == 0 || next == current || !valid_ptrs.contains(&next) {
                break;
            }
            current = next;
        }
    }
    current
}

/// `target_bits` with a growth stub replaced by the array it leads to
/// ([`weak_target_array`]): the word a kept weak slot holds after the cycle.
pub(crate) fn weak_target_current(
    target_bits: u64,
    valid_ptrs: &crate::gc::ValidPointerSet,
) -> u64 {
    if target_bits == TAG_UNDEFINED
        || crate::gc::handle_key_is_dead(target_bits).is_some()
        || crate::value::is_js_handle(f64::from_bits(target_bits))
    {
        return target_bits;
    }
    match heap_ptr_from_tagged_bits(target_bits) {
        Some(ptr) if valid_ptrs.contains(&ptr) => {
            crate::value::with_heap_ref_addr(target_bits, weak_target_array(ptr, valid_ptrs))
        }
        _ => target_bits,
    }
}

/// [`weak_target_array`] for a copying minor: the end of `ptr`'s forwarding
/// chain (`CopyingPointerSet::classify_current`).
#[inline]
fn weak_target_array_copied<T>(
    ptr: usize,
    ptrs: &crate::gc::CopyingPointerSet,
    judge: impl FnOnce(usize, bool) -> T,
) -> Option<T> {
    if growth_stub_judged_at_itself() {
        let cp = ptrs.classify(ptr)?;
        return Some(judge(ptr, ptrs.weak_target_died(cp)));
    }
    let (current, cp) = ptrs.classify_current(ptr)?;
    // A chain that ends at a stub names no array any more: dead, the full's
    // answer (`died_in_this_minor` is "not dead" for every stub).
    let lost = unsafe { (*cp.header).gc_flags } & crate::gc::GC_FLAG_FORWARDED != 0;
    Some(judge(current, lost || ptrs.weak_target_died(cp)))
}

/// Copied-minor twin of [`weak_target_current`].
pub(crate) fn weak_target_current_copied(
    target_bits: u64,
    ptrs: &crate::gc::CopyingPointerSet,
) -> u64 {
    if target_bits == TAG_UNDEFINED || crate::value::is_js_handle(f64::from_bits(target_bits)) {
        return target_bits;
    }
    heap_ptr_from_tagged_bits(target_bits)
        .and_then(|ptr| weak_target_array_copied(ptr, ptrs, |current, _| current))
        .map_or(target_bits, |current| {
            crate::value::with_heap_ref_addr(target_bits, current)
        })
}

pub(crate) fn weak_target_should_clear(
    target_bits: u64,
    valid_ptrs: &crate::gc::ValidPointerSet,
    minor_only: bool,
) -> bool {
    if target_bits == TAG_UNDEFINED {
        return false;
    }
    // A handle id is not a heap address: the registry that owns it decides, and
    // only a full trace can release one (minors keep it).
    if let Some(dead) = crate::gc::handle_key_is_dead(target_bits) {
        return dead && !minor_only;
    }
    let target = f64::from_bits(target_bits);
    if crate::value::is_js_handle(target) {
        return false;
    }
    let Some(ptr) = heap_ptr_from_tagged_bits(target_bits) else {
        return false;
    };
    if !valid_ptrs.contains(&ptr) {
        return !weak_target_is_immortal(ptr);
    }
    // An array that grew is judged where it is now.
    let ptr = weak_target_array(ptr, valid_ptrs);
    let header = unsafe { header_from_user_addr(ptr) };
    // Old / longlived target in a minor: unmarked != dead, keep. A malloc
    // target is judged by the malloc sweep's rule when this minor sweeps
    // malloc: the sweep frees it (WEAKKEY3, as the copied minor does).
    if minor_only && !crate::arena::pointer_in_nursery(ptr) {
        return valid_ptrs.sweeps_malloc()
            && unsafe {
                (*header).gc_flags & crate::gc::GC_FLAG_ARENA == 0
                    && crate::gc::malloc_sweep_frees(header)
            };
    }
    unsafe { !header_is_live(header) }
}

/// Parent-only half of [`is_weak_target_trace_slot`]: can `header` own a weak
/// target slot at all?
///
/// Exactly the classes and owned storage the slot predicate recognises. A `false` here
/// proves `is_weak_target_trace_slot` is `false` for EVERY slot of this
/// object, which lets a scan that walks hundreds of slots per parent decide it
/// once instead of per slot.
#[inline]
pub(crate) unsafe fn header_may_hold_weak_target_slots(header: *mut crate::gc::GcHeader) -> bool {
    if !header.is_null() && (*header).obj_type == crate::gc::GC_TYPE_WEAK_STORAGE {
        return true;
    }
    if header.is_null() || crate::gc_type_is_not_object!((*header).obj_type) {
        return false;
    }
    let obj = (header as *mut u8).add(crate::gc::GC_HEADER_SIZE) as *mut ObjectHeader;
    matches!(
        (*obj).class_id,
        CLASS_ID_WEAKREF | CLASS_ID_FINALIZATION_RECORD
    )
}

/// True when `slot` is a weak target edge and must not be treated as a
/// strong child during mark/remembered-set scans. Rewrite/copy passes should
/// still visit these slots so live weak targets get moved addresses repaired.
/// Is `header` an object of a class whose weak slots
/// [`is_weak_target_trace_slot`] can name? When false, that function answers
/// false for every slot of the object (#10182: the trace asks this once per
/// object instead of asking the slot question for every slot).
///
/// # Safety
/// `header` is null or a readable GC header.
#[inline]
pub(crate) unsafe fn is_weak_holder_header(header: *mut crate::gc::GcHeader) -> bool {
    if !header.is_null() && (*header).obj_type == crate::gc::GC_TYPE_WEAK_STORAGE {
        return true;
    }
    if header.is_null() || crate::gc_type_is_not_object!((*header).obj_type) {
        return false;
    }
    let obj = (header as *mut u8).add(crate::gc::GC_HEADER_SIZE) as *mut ObjectHeader;
    matches!(
        (*obj).class_id,
        CLASS_ID_WEAKREF | CLASS_ID_FINALIZATION_RECORD
    )
}

#[inline]
pub(crate) unsafe fn is_weak_target_trace_slot(
    header: *mut crate::gc::GcHeader,
    slot: *mut u64,
) -> bool {
    if !header.is_null() && (*header).obj_type == crate::gc::GC_TYPE_WEAK_STORAGE {
        let table = (header as *mut u8)
            .add(crate::gc::GC_HEADER_SIZE)
            .cast::<storage::WeakStorage>();
        let offset = (slot as usize).wrapping_sub((*table).entries() as usize);
        return offset < (*table).len as usize * std::mem::size_of::<storage::Entry>()
            && offset.is_multiple_of(std::mem::size_of::<u64>())
            && (*(*table)
                .entries()
                .add(offset / std::mem::size_of::<storage::Entry>()))
            .key != TAG_UNDEFINED;
    }
    if header.is_null() || crate::gc_type_is_not_object!((*header).obj_type) {
        return false;
    }
    let obj = (header as *mut u8).add(crate::gc::GC_HEADER_SIZE) as *mut ObjectHeader;
    let class_id = (*obj).class_id;
    if !matches!(class_id, CLASS_ID_WEAKREF | CLASS_ID_FINALIZATION_RECORD) {
        return false;
    }
    is_weak_branded_target_trace_slot(obj, class_id, slot)
}

/// Bound and target-slot handling after the caller has checked the weak brand.
/// Keep this shape lookup out of the common per-slot GC callback body.
///
/// # Safety
/// `obj` is the readable object payload of the checked GC header, and
/// `class_id` is its checked weak-holder class. This helper does not collect.
#[cold]
#[inline(never)]
unsafe fn is_weak_branded_target_trace_slot(
    obj: *mut ObjectHeader,
    class_id: u32,
    slot: *mut u64,
) -> bool {
    // #8113: ONE bound lookup. This runs per traced slot, and the bound is a
    // shape-table probe rather than a header word, so each arm below reuses this one lookup.
    let live_slots = crate::object::object_live_slot_count(obj);
    match class_id {
        // Field 0 is the WeakRef referent.
        CLASS_ID_WEAKREF => live_slots > 0 && slot == object_field_slot(obj, 0),
        // A finalization record's target (field 0) AND its unregister token
        // (field 1) are both weak. The spec's [[UnregisterToken]] is an
        // ephemeron-style weak slot; tracing it strongly would make the canonical
        // `registry.register(obj, held, obj)` pin the target immortal.
        CLASS_ID_FINALIZATION_RECORD => {
            (live_slots > 0 && slot == object_field_slot(obj, 0))
                || (live_slots > 1 && slot == object_field_slot(obj, 1))
        }
        _ => false,
    }
}

/// Link the newborn weak holder `obj` to its realm's intrinsic prototype
/// `proto` (%WeakRef.prototype% / %FinalizationRegistry.prototype%), as
/// OrdinaryCreateFromConstructor does. The link is a recorded prototype word
/// on the shape, so [[Get]], [[HasProperty]] and getPrototypeOf all walk the
/// same chain: an instance linked only through its class id resolved an
/// inherited `Object.prototype.toString` in [[HasProperty]] but not in
/// [[Get]], and OrdinaryToPrimitive threw.
fn link_realm_prototype(obj: &crate::gc::RuntimeHandle<'_>, proto: &crate::gc::RuntimeHandle<'_>) {
    obj.with_mut_ptr::<ObjectHeader, _>(|ptr| {
        crate::object::prototype_chain::object_link_class_default_prototype(
            ptr as usize,
            proto.get_nanbox_u64(),
        )
    });
}

/// Allocate a `WeakRef` wrapper object. The target is the internal slot
/// [[WeakRefTarget]], storage slot `WEAKREF_TARGET_FIELD`: an inline field for
/// relocation, which GC mark/remembered-set scans skip
/// (`is_weak_branded_target_trace_slot`).
#[unsafe(no_mangle)]
pub extern "C" fn js_weakref_new(target: f64) -> *mut ObjectHeader {
    if !is_valid_weak_target(target) {
        weakref_type_error("WeakRef: invalid target");
    }

    let scope = crate::gc::RuntimeHandleScope::new();
    let target_handle = scope.root_nanbox_f64(target);
    let proto = scope.root_nanbox_f64(crate::object::builtin_prototype_value("WeakRef"));
    let obj = scope.root_raw_mut_ptr(js_object_alloc(CLASS_ID_WEAKREF, 0));
    obj.with_mut_ptr::<ObjectHeader, _>(|obj| unsafe {
        define_internal_slot(
            obj,
            &crate::object::runtime_layouts::NP_SYMBOL_WEAK_REF_TARGET,
            target_handle.get_nanbox_u64(),
        );
    });
    link_realm_prototype(&obj, &proto);
    obj.with_mut_ptr::<ObjectHeader, _>(|obj| unsafe {
        debug_assert_eq!(
            object_field_bits(obj, WEAKREF_TARGET_FIELD),
            target_handle.get_nanbox_u64(),
            "[[WeakRefTarget]] is the first storage slot"
        );
    });
    obj.with_mut_ptr(|obj| weak_holder_register(obj));
    obj.with_mut_ptr(|obj| obj)
}

/// Return the wrapped value, or `undefined` after the weak target has been
/// cleared by GC.
#[unsafe(no_mangle)]
pub extern "C" fn js_weakref_deref(weakref: f64) -> f64 {
    // #7948: the HIR fold that reaches here is keyed by BARE LOCAL NAME with no
    // scope discrimination, so a module holding `const r = new WeakRef(x)`
    // anywhere folds EVERY `r.deref()` onto this helper — including an `r` that
    // is a user class instance, an object literal or a function parameter.
    // Reading the internal slot by name off a foreign object answered
    // `undefined`: a wrong answer with exit code 0. Brand-check first and hand
    // a foreign receiver back to ordinary dynamic dispatch, which resolves the
    // receiver's own `deref` (or throws `deref is not a function` like node).
    if !crate::object::is_weak_wrapper(weakref, CLASS_ID_WEAKREF) {
        return crate::object::dispatch_foreign_weak_receiver(weakref, "deref", &[]);
    }
    let ptr = js_nanbox_get_pointer(weakref) as *mut ObjectHeader;
    if ptr.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let val = js_object_get_field(ptr, WEAKREF_TARGET_FIELD as u32);
    if val.is_undefined() {
        f64::from_bits(TAG_UNDEFINED)
    } else {
        // #7900: a white target becomes a STRONG mutator local here, through a
        // read the store barrier cannot see. Shade it before handing it over.
        read_barrier::weak_read_barrier_f64(val.bits())
    }
}

/// Whether the collector cleared `weakref`, without keeping its target alive.
#[cfg(any(test, all(target_os = "wasi", target_env = "p1")))]
pub(crate) fn weakref_is_cleared(weakref: f64) -> bool {
    let ptr = js_nanbox_get_pointer(weakref) as *mut ObjectHeader;
    js_object_get_field(ptr, WEAKREF_TARGET_FIELD as u32).is_undefined()
}

/// Allocate a `FinalizationRegistry` wrapper. The first field stores the cleanup
/// callback, the second field stores finalization record objects.
#[unsafe(no_mangle)]
pub extern "C" fn js_finreg_new(callback: f64) -> *mut ObjectHeader {
    if !is_callable_value(callback) {
        weakref_type_error("FinalizationRegistry: cleanup must be callable");
    }

    let scope = crate::gc::RuntimeHandleScope::new();
    let callback_handle = scope.root_nanbox_f64(callback);
    // #1766: internal slots, so `(fr as any).callback` / `.entries` are
    // `undefined` and the registry owns no property, like Node.
    let proto = scope.root_nanbox_f64(crate::object::builtin_prototype_value(
        "FinalizationRegistry",
    ));
    let entries = scope.root_nanbox_u64(JSValue::array_ptr(js_array_alloc(0)).bits());
    let obj = scope.root_raw_mut_ptr(js_object_alloc(CLASS_ID_FINALIZATION_REGISTRY, 0));
    obj.with_mut_ptr::<ObjectHeader, _>(|obj| unsafe {
        define_internal_slot(
            obj,
            &crate::object::runtime_layouts::NP_SYMBOL_CLEANUP_CALLBACK,
            callback_handle.get_nanbox_u64(),
        );
    });
    obj.with_mut_ptr::<ObjectHeader, _>(|obj| unsafe {
        define_internal_slot(
            obj,
            &crate::object::runtime_layouts::NP_SYMBOL_FINALIZATION_CELLS,
            entries.get_nanbox_u64(),
        );
    });
    link_realm_prototype(&obj, &proto);
    obj.with_mut_ptr::<ObjectHeader, _>(|obj| unsafe {
        debug_assert_eq!(
            object_field_bits(obj, FINREG_CALLBACK_FIELD),
            callback_handle.get_nanbox_u64(),
            "[[CleanupCallback]] is the first storage slot"
        );
        debug_assert_eq!(
            object_field_bits(obj, FINREG_ENTRIES_FIELD),
            entries.get_nanbox_u64(),
            "[[Cells]] is the second storage slot"
        );
    });
    // #6182: the FinalizationRegistry itself is the registered holder (not its
    // per-`register()` records). The copied-minor weak pass dispatches on
    // `CLASS_ID_FINALIZATION_REGISTRY` and walks the registry's entries array
    // to reach records — the record has no back-reference to its registry or
    // cleanup callback, so a record-keyed dispatch could not enqueue the
    // cleanup job (the #6192 automatic-cycle behavior). A registry that is
    // created but never `.register()`ed processes an empty entries array (a
    // cheap no-op) and is pruned when it dies.
    obj.with_mut_ptr(|obj| weak_holder_register(obj));
    obj.with_mut_ptr(|obj| obj)
}

/// The registry's [[Cells]] list: the entries array in its internal slot,
/// storage slot `FINREG_ENTRIES_FIELD` (null when the slot holds no array).
///
/// `registry` is a live `CLASS_ID_FINALIZATION_REGISTRY` object (brand-checked
/// by the caller). Does not collect.
fn finreg_entries_array(registry: *mut ObjectHeader) -> *mut ArrayHeader {
    let entries = js_object_get_field(registry, FINREG_ENTRIES_FIELD as u32);
    if !entries.is_pointer() {
        return std::ptr::null_mut();
    }
    (entries.bits() & 0x0000_FFFF_FFFF_FFFF) as *mut ArrayHeader
}

fn js_finreg_record_new(target: f64, held: f64, token: f64) -> *mut ObjectHeader {
    let packed = b"__perry_fr_target\0__perry_fr_token\0__perry_fr_held\0__perry_fr_state\0";
    let record = js_object_alloc_with_shape(
        FINREG_RECORD_SHAPE_ID,
        4,
        packed.as_ptr(),
        packed.len() as u32,
    );
    js_object_set_field(
        record,
        FINREG_RECORD_TARGET_FIELD as u32,
        JSValue::from_bits(target.to_bits()),
    );
    js_object_set_field(
        record,
        FINREG_RECORD_TOKEN_FIELD as u32,
        JSValue::from_bits(token.to_bits()),
    );
    js_object_set_field(
        record,
        FINREG_RECORD_HELD_FIELD as u32,
        JSValue::from_bits(held.to_bits()),
    );
    js_object_set_field(
        record,
        FINREG_RECORD_STATE_FIELD as u32,
        JSValue::from_bits(FinregCellState::Live.bits()),
    );
    unsafe {
        (*record).class_id = CLASS_ID_FINALIZATION_RECORD;
        crate::object::shapes::restamp_object_proto_id(record);
    }
    record
}

/// Register a (target, held value, optional token) triple. Returns undefined.
/// The record's target AND token slots are weak (spec: [[UnregisterToken]] is
/// held weakly); only the held value is traced strongly so cleanup delivery
/// remains deterministic. A collected token simply makes a later
/// `unregister(token)` miss, which is spec-correct — the caller can no longer
/// produce that token value anyway.
#[unsafe(no_mangle)]
pub extern "C" fn js_finreg_register(registry: f64, target: f64, held: f64, token: f64) -> f64 {
    // #7948: brand-check the receiver BEFORE the argument checks — the fold
    // that reaches here is name-keyed (see `js_weakref_deref`), so `registry`
    // may be an unrelated object whose own `register` the program meant.
    if !crate::object::is_weak_wrapper(registry, CLASS_ID_FINALIZATION_REGISTRY) {
        return crate::object::dispatch_foreign_weak_receiver(
            registry,
            "register",
            &[target, held, token],
        );
    }
    if !is_valid_weak_target(target) {
        weakref_type_error("FinalizationRegistry.prototype.register: invalid target");
    }
    if target.to_bits() == held.to_bits() {
        weakref_type_error(
            "FinalizationRegistry.prototype.register: target and holdings must not be same",
        );
    }
    if !is_undefined_value(token) && !is_valid_weak_target(token) {
        weakref_type_error("Invalid unregisterToken");
    }

    let scope = crate::gc::RuntimeHandleScope::new();
    let registry_handle = scope.root_nanbox_f64(registry);
    let target_handle = scope.root_nanbox_f64(target);
    let held_handle = scope.root_nanbox_f64(held);
    let token_handle = scope.root_nanbox_f64(token);

    let reg_ptr = js_nanbox_get_pointer(registry_handle.get_nanbox_f64()) as *mut ObjectHeader;
    if reg_ptr.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let record = js_finreg_record_new(
        target_handle.get_nanbox_f64(),
        held_handle.get_nanbox_f64(),
        token_handle.get_nanbox_f64(),
    );
    let record_val = f64::from_bits(JSValue::pointer(record as *const u8).bits());
    let record_handle = scope.root_nanbox_f64(record_val);
    let reg_ptr = js_nanbox_get_pointer(registry_handle.get_nanbox_f64()) as *mut ObjectHeader;
    let entries_ptr = finreg_entries_array(reg_ptr);
    if entries_ptr.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let entries_ptr = js_array_push_f64(entries_ptr, record_handle.get_nanbox_f64());
    let reg_ptr = js_nanbox_get_pointer(registry_handle.get_nanbox_f64()) as *mut ObjectHeader;
    js_object_set_field(
        reg_ptr,
        FINREG_ENTRIES_FIELD as u32,
        JSValue::array_ptr(entries_ptr),
    );
    let cells = js_array_length(entries_ptr) as usize;
    if token_index::wanted(cells) && !is_undefined_value(token_handle.get_nanbox_f64()) {
        token_index::note_registered(&registry_handle, &token_handle, &record_handle);
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// Unregister all cells registered with the given token. Returns `true` if at
/// least one cell was found and removed, `false` otherwise. Token comparison
/// uses strict equality (raw NaN-box bit comparison) which is correct for
/// object references — both sides are stored as POINTER_TAG-tagged f64 values.
///
/// A large registry finds the cells through its token index
/// ([`token_index`]); a small one in one read-only pass over its array. Each
/// match is removed by its state write, and the array is rebuilt only when
/// removed cells make up half of it.
#[unsafe(no_mangle)]
pub extern "C" fn js_finreg_unregister(registry: f64, token: f64) -> f64 {
    // #7948: brand-check the receiver before the token check (see
    // `js_finreg_register`).
    if !crate::object::is_weak_wrapper(registry, CLASS_ID_FINALIZATION_REGISTRY) {
        return crate::object::dispatch_foreign_weak_receiver(registry, "unregister", &[token]);
    }
    if !is_valid_weak_target(token) {
        weakref_type_error("Invalid unregisterToken");
    }

    let scope = crate::gc::RuntimeHandleScope::new();
    let registry_handle = scope.root_nanbox_f64(registry);
    let token_handle = scope.root_nanbox_f64(token);

    let reg_ptr = js_nanbox_get_pointer(registry_handle.get_nanbox_f64()) as *mut ObjectHeader;
    if reg_ptr.is_null() {
        return f64::from_bits(TAG_FALSE);
    }
    let entries_ptr = finreg_entries_array(reg_ptr);
    if entries_ptr.is_null() {
        return f64::from_bits(TAG_FALSE);
    }
    let len = js_array_length(entries_ptr) as usize;
    if token_index::wanted(len) {
        let found = token_index::unregister(&registry_handle, &token_handle);
        return f64::from_bits(if found { TAG_TRUE } else { TAG_FALSE });
    }
    let mut found = false;
    let mut removed = 0usize;
    let token_bits = token_handle.get_nanbox_u64();
    // A token array may have grown since `register` stored it (#13792): only
    // an array token can have a second name, so a non-array token compares by
    // its bits alone.
    let token_is_array = crate::array::arrays_share_identity(token_bits, token_bits);
    // Nothing in this pass allocates, so `entries_ptr` stays valid.
    for i in 0..len {
        let record_val = js_array_get_f64(entries_ptr, i as u32);
        let record_ptr = (record_val.to_bits() & 0x0000_FFFF_FFFF_FFFF) as *mut ObjectHeader;
        if record_ptr.is_null() {
            continue;
        }
        if unsafe { finreg_cell_state(record_ptr) } == FinregCellState::Removed {
            removed += 1;
            continue;
        }
        let stored_token = unsafe { object_field_bits(record_ptr, FINREG_RECORD_TOKEN_FIELD) };
        if stored_token == token_bits
            || (token_is_array && crate::array::arrays_share_identity(stored_token, token_bits))
        {
            remove_finreg_cell(record_ptr);
            removed += 1;
            found = true;
        }
    }
    if finreg_cells_sparse(removed, len) {
        rebuild_finreg_cells(registry_handle.get_nanbox_f64());
    }
    if found {
        f64::from_bits(TAG_TRUE)
    } else {
        f64::from_bits(TAG_FALSE)
    }
}

/// Number of recorded-but-undelivered FinalizationRegistry cleanup jobs on
/// this thread: one per registry with recorded cells (a registry recorded
/// again by a later collection may hold a second, empty one). Non-zero
/// between a collection's weak pass and the delivery of the last of them,
/// one per microtask-pump drain.
pub(crate) fn pending_finalization_jobs_count() -> usize {
    PENDING_FINALIZATION_JOBS.with(|jobs| jobs.borrow().len())
}

pub(crate) fn eligible_finalization_jobs_pending() -> bool {
    PENDING_FINALIZATION_JOBS.with(|jobs| {
        jobs.borrow()
            .iter()
            .any(|job| crate::async_context::job_domain::eligible(&job.domain))
    })
}

/// Microtask-pump drain: deliver the oldest eligible registry job as one tick.
/// Returns the number of ticks queued (0 or 1) so the pump counts it as work;
/// the next registry waits for the next drain, after this one's callbacks and
/// the ticks and microtasks they queued (Node runs one task per registry).
pub(crate) fn drain_pending_finalization_jobs() -> i32 {
    queue_pending_finalization_callbacks_after_gc() as i32
}

pub(crate) fn scan_pending_finalization_jobs_roots_mut(
    visitor: &mut crate::gc::RuntimeRootVisitor<'_>,
) {
    PENDING_FINALIZATION_JOBS.with(|jobs| {
        for job in jobs.borrow_mut().iter_mut() {
            visitor.visit_nanbox_f64_slot(&mut job.registry);
        }
    });
}

// =============================================================================
// Weak-target liveness abstraction (#6182)
// =============================================================================
//
// The per-holder tombstone helpers (`process_weakref_after_mark` et al.) are
// shared between two passes that decide "was this weak target collected?"
// differently:
//
// * The FULL / fallback cycle (`FullWeakProcessingState`, driven from cycle.rs
//   `WeakProcessing`) probes the `ValidPointerSet` it already built for its
//   main trace. See `weak_target_should_clear`.
// * The copied-minor fast path (`process_weak_targets_from_registry`) probes
//   the copy's O(1) page-metadata classifier (`CopyingPointerSet`), avoiding
//   both the full-heap BTreeSet build and the whole-arena walk. See
//   `weak_target_should_clear_copied`.
//
// The helpers are parameterized over `&dyn WeakLiveness` so neither pass's
// liveness logic can drift from the other's tombstone/enqueue/token semantics.

pub(crate) trait WeakLiveness {
    /// True when the weak target denoted by `target_bits` was collected and
    /// its slot must be tombstoned to `undefined`.
    fn target_should_clear(&self, target_bits: u64) -> bool;
    /// `target_bits` as a kept slot must hold it after this cycle: an array
    /// that grew is named at its current address, not at its stub.
    fn current_target(&self, target_bits: u64) -> u64;
    /// Resolve `bits` to a LIVE `GC_TYPE_ARRAY` header (a FinalizationRegistry
    /// entries array), or `None` if dead/not-an-array.
    ///
    /// # Safety
    /// `bits` must be a value word read from a live holder's field.
    unsafe fn as_live_array(&self, bits: u64) -> Option<*mut ArrayHeader>;
    /// Resolve `bits` to a LIVE `GC_TYPE_OBJECT` of `class_id` (a
    /// FinalizationRegistry record), or `None`.
    ///
    /// # Safety
    /// `bits` must be a value word read from a live holder's field.
    unsafe fn as_live_object_with_class(
        &self,
        bits: u64,
        class_id: u32,
    ) -> Option<*mut ObjectHeader>;
}

/// Full / fallback-cycle liveness: the existing `ValidPointerSet`-based
/// predicates (#6182).
struct FullCycleLiveness<'a> {
    valid_ptrs: &'a crate::gc::ValidPointerSet,
    minor_only: bool,
}

impl WeakLiveness for FullCycleLiveness<'_> {
    fn target_should_clear(&self, target_bits: u64) -> bool {
        weak_target_should_clear(target_bits, self.valid_ptrs, self.minor_only)
    }
    fn current_target(&self, target_bits: u64) -> u64 {
        weak_target_current(target_bits, self.valid_ptrs)
    }
    unsafe fn as_live_array(&self, bits: u64) -> Option<*mut ArrayHeader> {
        object_value_to_array(bits, self.valid_ptrs)
    }
    unsafe fn as_live_object_with_class(
        &self,
        bits: u64,
        class_id: u32,
    ) -> Option<*mut ObjectHeader> {
        object_value_with_class(bits, self.valid_ptrs, class_id)
    }
}

/// Copied-minor liveness: probe the copy's page-metadata classifier. Callers
/// pass value words that have ALREADY been made current — weak target slots by
/// `repair_weak_slots`, holder strong fields (entries array, records) by the
/// collector's evacuation rewrite — so this does not itself follow forwarding.
struct CopiedMinorLiveness<'a> {
    ptrs: &'a crate::gc::CopyingPointerSet,
}

impl WeakLiveness for CopiedMinorLiveness<'_> {
    fn target_should_clear(&self, target_bits: u64) -> bool {
        weak_target_should_clear_copied(target_bits, self.ptrs)
    }
    fn current_target(&self, target_bits: u64) -> u64 {
        weak_target_current_copied(target_bits, self.ptrs)
    }
    unsafe fn as_live_array(&self, bits: u64) -> Option<*mut ArrayHeader> {
        classify_gc_type_child(bits, self.ptrs, crate::gc_array_type_pat!())
            .map(|ptr| ptr as *mut ArrayHeader)
    }
    unsafe fn as_live_object_with_class(
        &self,
        bits: u64,
        class_id: u32,
    ) -> Option<*mut ObjectHeader> {
        let ptr = classify_object_child(bits, self.ptrs)?;
        let obj = ptr as *mut ObjectHeader;
        ((*obj).class_id == class_id).then_some(obj)
    }
}

/// Copied-minor twin of `weak_target_should_clear`. A weak target is collected
/// iff the classifier attributes it to this heap and it died in this minor
/// (`gc::died_in_this_minor`), or it is a malloc object this minor's malloc
/// sweep frees.
///
/// * A classifier miss (`None`) means "not a collectible heap object" — a
///   handle-band id (Proxy / node:http / fetch / Web-Stream) or any non-heap
///   pointer — so KEEP it: treating "not in valid_ptrs" as dead would FALSE-tombstone live
///   handle-band weak keys ≥0x1000 on the first GC.
/// * A copied minor does not mark the old generation, so an old or longlived
///   target is kept whatever its mark bit says (a full collection judges it).
///   The young set the minor traces is judged by its mark bit: from-space and
///   the blocks a traced minor promotes in place. A dead object there is not
///   handed back: the same minor frees the young-large and malloc objects only
///   it held.
pub(crate) fn weak_target_should_clear_copied(
    target_bits: u64,
    ptrs: &crate::gc::CopyingPointerSet,
) -> bool {
    if target_bits == TAG_UNDEFINED {
        return false;
    }
    let target = f64::from_bits(target_bits);
    if crate::value::is_js_handle(target) {
        return false;
    }
    let Some(ptr) = heap_ptr_from_tagged_bits(target_bits) else {
        return false;
    };
    // An array that grew is judged where it is now: its stub is never marked,
    // and `died_in_this_minor` answers "not dead" for every stub.
    // Band-id handle / non-heap pointer: not collectible, keep.
    weak_target_array_copied(ptr, ptrs, |_, died| died).unwrap_or(false)
}

/// Resolve `bits` to a heap object of `obj_type` using the copied-minor
/// classifier, without following forwarding (the caller's fields are already
/// current). Returns the user address, or `None` if not a valid heap object of
/// that type.
///
/// This intentionally does NOT gate on the mark bit: it resolves a STRONG child
/// of a holder whose liveness `resolve_live_holder_copied` already established
/// (a FinalizationRegistry's entries array and records). Requiring MARKED would
/// wrongly drop an entries array or record that was PROMOTED to old-gen (a minor
/// doesn't mark old-gen), delaying finalization — the original
/// `object_value_to_array` / `object_value_with_class` resolvers only checked
/// validity + `obj_type`, never MARKED.
unsafe fn classify_object_child(bits: u64, ptrs: &crate::gc::CopyingPointerSet) -> Option<usize> {
    let ptr = heap_ptr_from_tagged_bits(bits)?;
    let cp = ptrs.classify(ptr)?;
    crate::gc_type_is_object!(unsafe { (*cp.header).obj_type }).then_some(ptr)
}

#[inline(never)]
unsafe fn classify_gc_type_child(
    bits: u64,
    ptrs: &crate::gc::CopyingPointerSet,
    obj_type: u8,
) -> Option<usize> {
    let ptr = heap_ptr_from_tagged_bits(bits)?;
    let cp = ptrs.classify(ptr)?;
    (unsafe { (*cp.header).obj_type } == obj_type).then_some(ptr)
}

/// What a registry-scoped weak pass should do with a holder address.
enum HolderDisposition {
    /// Live holder at its current address: process its weak slots.
    Process(usize),
    /// Cannot be proven dead in a minor (an unmarked OLD/longlived holder — a
    /// minor doesn't mark old-gen): clear its targets that died, queue no job,
    /// and leave it registered for a full GC.
    Keep,
    /// Provably dead (unmarked nursery holder) or unclassifiable (stale /
    /// recycled address): remove it from the registry.
    Drop,
}

/// Decide the disposition of a registered holder in a copied minor. Copied-minor
/// only: it reads pre-flip from-space headers, so the FORWARDED bit and the
/// forwarding address are still valid.
///
/// A copied minor traces its young set only (`gc::died_in_this_minor`), not
/// the old generation. So:
/// * a live young holder is evacuated (FORWARDED) or marked in place; the
///   copy or the object carries MARKED and had its weak slots repaired this
///   cycle → `Process`;
/// * a holder that died in this minor → `Drop`;
/// * an unmarked OLD/longlived holder can be neither proven dead nor live
///   here → `Keep`: the minor clears its targets that died in this minor, and
///   a full GC queues its jobs.
unsafe fn resolve_weak_holder_copied(
    ptrs: &crate::gc::CopyingPointerSet,
    addr: usize,
) -> HolderDisposition {
    let Some(cp) = ptrs.classify(addr) else {
        return HolderDisposition::Drop;
    };
    let (cur_addr, cur) = if (*cp.header).gc_flags & crate::gc::GC_FLAG_FORWARDED != 0 {
        let fwd = crate::gc::forwarding_address(cp.header) as usize;
        match ptrs.classify(fwd) {
            Some(cp2) => (fwd, cp2),
            None => return HolderDisposition::Drop,
        }
    } else {
        (addr, cp)
    };
    if header_is_live(cur.header) {
        // MARKED|PINNED ⇒ scanned this cycle ⇒ weak slots repaired ⇒ processable.
        return HolderDisposition::Process(cur_addr);
    }
    if ptrs.died_in_this_minor(cur) {
        HolderDisposition::Drop
    } else {
        HolderDisposition::Keep
    }
}

/// Resumable full/fallback weak processing. Lives in [`sliced`], which carries
/// the whole rationale for why a FinalizationRegistry's record array is now
/// cursored rather than atomic (#7903).
pub(crate) use sliced::FullWeakProcessingState;

/// Validate a registry entry before dereferencing it. Full cycles can prove
/// every unmarked holder dead. Fallback minors may only prove that for nursery
/// holders; unmarked old holders stay registered for the next full cycle.
unsafe fn resolve_weak_holder_full(
    valid_ptrs: &crate::gc::ValidPointerSet,
    addr: usize,
    minor_only: bool,
) -> HolderDisposition {
    if !valid_ptrs.contains(&addr) {
        return HolderDisposition::Drop;
    }
    let header = header_from_user_addr(addr);
    if crate::gc_type_is_not_object!((*header).obj_type) {
        return HolderDisposition::Drop;
    }
    let obj = addr as *mut ObjectHeader;
    if !matches!(
        (*obj).class_id,
        CLASS_ID_WEAKREF | CLASS_ID_FINALIZATION_REGISTRY
    ) {
        return HolderDisposition::Drop;
    }
    if header_is_live(header) {
        return HolderDisposition::Process(addr);
    }
    if minor_only && !crate::arena::pointer_in_nursery(addr) {
        HolderDisposition::Keep
    } else {
        HolderDisposition::Drop
    }
}

/// Copied-minor weak processing (#6182). Iterates ONLY the registered holders
/// — following each through evacuation and dropping dead ones — instead of
/// walking the whole arena, and tombstones dead weak targets with the O(1)
/// page-metadata classifier instead of a full-heap valid-pointer BTreeSet.
///
/// Runs at the copied-minor completion point AFTER `repair_weak_slots` and
/// BEFORE the from-space flip, so weak target slots and holder strong fields
/// are already current and dead holders' from-space headers are still intact.
pub(crate) fn process_weak_targets_from_registry(
    ptrs: &crate::gc::CopyingPointerSet,
    enqueue_callbacks: bool,
) {
    let liveness = CopiedMinorLiveness { ptrs };
    // Snapshot addresses so the registry can be mutated (rekey moved holders,
    // drop dead ones) while iterating. Holders don't allocate GC objects in
    // the helpers below, so no re-entrant `WEAK_HOLDERS` borrow occurs.
    let snapshot: Vec<usize> =
        WEAK_HOLDERS.with(|holders| holders.borrow().iter().copied().collect());
    for addr in snapshot {
        match unsafe { resolve_weak_holder_copied(ptrs, addr) } {
            HolderDisposition::Drop => {
                WEAK_HOLDERS.with(|holders| {
                    holders.borrow_mut().remove(&addr);
                });
                crate::gc::note_weak_holder_moved(addr, None);
            }
            // Old holder: a minor never marks or frees it, so it may be dead,
            // and only a full cycle may queue its jobs. Its young targets that
            // died here must still be cleared now: after the flip their slots
            // would name reused from-space, which the full can take for live.
            // A cleared cell stays `Collected` until a full queues it.
            HolderDisposition::Keep => unsafe {
                dispatch_weak_holder(addr as *mut ObjectHeader, &liveness, false);
            },
            HolderDisposition::Process(current) => {
                if current != addr {
                    WEAK_HOLDERS.with(|holders| {
                        let mut holders = holders.borrow_mut();
                        holders.remove(&addr);
                        holders.insert(current);
                    });
                    crate::gc::note_weak_holder_moved(addr, Some(current));
                }
                unsafe {
                    dispatch_weak_holder(
                        current as *mut ObjectHeader,
                        &liveness,
                        enqueue_callbacks,
                    );
                }
            }
        }
    }
}

/// Dispatch a single live weak holder (WeakRef / FinalizationRegistry /
/// FinalizationRegistry) to its tombstone helper. Shared by both passes; the
/// liveness strategy is the only thing that differs.
#[inline]
unsafe fn dispatch_weak_holder(
    obj: *mut ObjectHeader,
    liveness: &dyn WeakLiveness,
    enqueue_callbacks: bool,
) {
    match (*obj).class_id {
        CLASS_ID_WEAKREF => process_weakref_after_mark(obj, liveness),
        CLASS_ID_FINALIZATION_REGISTRY => {
            process_finreg_after_mark(obj, liveness, enqueue_callbacks)
        }
        _ => {}
    }
}

/// Mutable-root scanner keeping the `WEAK_HOLDERS` addresses current across
/// evacuation (#6182). Metadata-only: `visit_metadata_usize_slot` rewrites a
/// forwarded address in rewrite/verify phases and emits NOTHING during mark, so
/// registering this scanner never keeps a dead holder alive. Copied-minor
/// currency is handled independently by `process_weak_targets_from_registry`
/// (the GC test harness clears the scanner registry); this covers full-cycle
/// evacuation, where the registered scanners ARE the rewrite mechanism.
pub(crate) fn scan_weak_holders_roots_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    if !visitor.is_metadata_rewrite_phase() {
        return;
    }
    // Derived key bits cannot survive relocation and must never be traced.
    WEAK_HOLDERS.with(|holders| {
        let mut holders = holders.borrow_mut();
        if holders.is_empty() {
            return;
        }
        // Rebuild only when an address actually moved — a `HashSet` can't
        // rewrite keys in place. Mirrors `scan_descriptor_roots_mut`.
        let needs_rebuild = holders
            .iter()
            .any(|&addr| rewritten_holder_addr(visitor, addr) != addr);
        if needs_rebuild {
            let old = std::mem::take(&mut *holders);
            let mut rebuilt = crate::fast_hash::new_ptr_hash_set();
            for addr in old {
                rebuilt.insert(rewritten_holder_addr(visitor, addr));
            }
            *holders = rebuilt;
        }
    });
}

#[inline]
fn rewritten_holder_addr(visitor: &mut crate::gc::RuntimeRootVisitor<'_>, addr: usize) -> usize {
    let mut a = addr;
    visitor.visit_metadata_usize_slot(&mut a);
    a
}

/// Drop dead weak holders from the registry (#6182). Used by the full /
/// fallback (non-copying) cycles via `dead_owner::prune_dead_owner_side_tables_post_trace`;
/// the copied-minor path prunes inline in `process_weak_targets_from_registry`.
/// Keeping the registry pruned lets `weak_target_holders_allocated()` return to
/// zero once its WeakRef and FinalizationRegistry holders die.
pub(crate) fn prune_dead_weak_holders(is_dead: &dyn Fn(usize) -> bool) {
    WEAK_HOLDERS.with(|holders| {
        let mut holders = holders.borrow_mut();
        if holders.is_empty() {
            return;
        }
        holders.retain(|&addr| !is_dead(addr));
    });
}

/// The weak slot `field` of `obj`, made current: a slot that names the stub
/// of an array that grew is rewritten to the array, because the cycle that
/// keeps the array reclaims the stub. A weak slot owes no remembered entry
/// (every barrier skips it): each cycle reaches it through its holder in the
/// registry, whatever the generations of holder and target.
unsafe fn current_weak_slot(
    obj: *mut ObjectHeader,
    field: usize,
    liveness: &dyn WeakLiveness,
) -> u64 {
    let bits = object_field_bits(obj, field);
    let current = liveness.current_target(bits);
    if current != bits {
        write_object_field_bits_raw(obj, field, current);
    }
    current
}

unsafe fn process_weakref_after_mark(obj: *mut ObjectHeader, liveness: &dyn WeakLiveness) {
    let target_bits = current_weak_slot(obj, WEAKREF_TARGET_FIELD, liveness);
    if liveness.target_should_clear(target_bits) {
        write_object_field_bits_raw(obj, WEAKREF_TARGET_FIELD, TAG_UNDEFINED);
    }
}

unsafe fn process_finreg_after_mark(
    registry: *mut ObjectHeader,
    liveness: &dyn WeakLiveness,
    enqueue_callbacks: bool,
) {
    let Some(identity) = finreg_entries_identity(registry, liveness) else {
        return;
    };
    process_finreg_record_range(registry, liveness, enqueue_callbacks, 0, identity.len);
}

/// The value word of a registry's `entries` field plus that array's length.
///
/// This pair is the *identity* a sliced record cursor is validated against —
/// see `sliced`'s module docs. Both mutator-side mutation paths change one of
/// the two (a rebuild installs a fresh array, `register` pushes), so a
/// match means the indices held across a mutator window still denote the same
/// records.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct FinregEntriesIdentity {
    bits: u64,
    len: usize,
}

/// # Safety
/// `registry` must be a live `CLASS_ID_FINALIZATION_REGISTRY` object.
unsafe fn finreg_entries_identity(
    registry: *mut ObjectHeader,
    liveness: &dyn WeakLiveness,
) -> Option<FinregEntriesIdentity> {
    // No registry exists where the door is not filled.
    crate::object_value_doors::object_door!(REGISTRY_IDENTITY, finreg_entries_identity_body)
        .and_then(|identity| identity(registry, liveness))
}

#[cfg(target_family = "wasm")]
pub(crate) type RegistryIdentity =
    unsafe fn(*mut ObjectHeader, &dyn WeakLiveness) -> Option<FinregEntriesIdentity>;
#[cfg(target_family = "wasm")]
pub(crate) type RegistryScan =
    unsafe fn(*mut ObjectHeader, &dyn WeakLiveness, bool, usize, usize) -> usize;

/// The body of [`finreg_entries_identity`].
///
/// # Safety
/// As [`finreg_entries_identity`].
pub(crate) unsafe fn finreg_entries_identity_body(
    registry: *mut ObjectHeader,
    liveness: &dyn WeakLiveness,
) -> Option<FinregEntriesIdentity> {
    let bits = object_field_bits(registry, FINREG_ENTRIES_FIELD);
    let entries = liveness.as_live_array(bits)?;
    Some(FinregEntriesIdentity {
        bits,
        len: js_array_length(entries) as usize,
    })
}

/// Scan `count` records starting at `start`. Returns how many indices were
/// visited — the work-unit charge, which counts skipped (dead / non-record)
/// slots too, because reading and rejecting one is the same cost as processing
/// it and a budget that only charged for hits would not bound anything.
///
/// # Safety
/// `registry` must be a live `CLASS_ID_FINALIZATION_REGISTRY` object.
unsafe fn process_finreg_record_range(
    registry: *mut ObjectHeader,
    liveness: &dyn WeakLiveness,
    enqueue_callbacks: bool,
    start: usize,
    count: usize,
) -> usize {
    crate::object_value_doors::object_door!(REGISTRY_SCAN, process_finreg_record_range_body)
        .map_or(0, |scan| {
            scan(registry, liveness, enqueue_callbacks, start, count)
        })
}

/// The body of [`process_finreg_record_range`].
///
/// # Safety
/// As [`process_finreg_record_range`].
pub(crate) unsafe fn process_finreg_record_range_body(
    registry: *mut ObjectHeader,
    liveness: &dyn WeakLiveness,
    enqueue_callbacks: bool,
    start: usize,
    count: usize,
) -> usize {
    let entries_bits = object_field_bits(registry, FINREG_ENTRIES_FIELD);
    let Some(entries) = liveness.as_live_array(entries_bits) else {
        return 0;
    };
    let len = js_array_length(entries) as usize;
    let stop = len.min(start.saturating_add(count));
    let registry_value = f64::from_bits(JSValue::pointer(registry as *const u8).bits());
    let mut scanned = 0usize;
    for i in start..stop {
        scanned += 1;
        let record_value = js_array_get_f64(entries, i as u32);
        let Some(record) = liveness
            .as_live_object_with_class(record_value.to_bits(), CLASS_ID_FINALIZATION_RECORD)
        else {
            continue;
        };
        process_finreg_record_after_mark(registry_value, record, liveness, enqueue_callbacks);
    }
    scanned
}

unsafe fn process_finreg_record_after_mark(
    registry: f64,
    record: *mut ObjectHeader,
    liveness: &dyn WeakLiveness,
    enqueue_callbacks: bool,
) {
    let mut state = finreg_cell_state(record);
    if state == FinregCellState::Removed {
        return;
    }
    let target_bits = current_weak_slot(record, FINREG_RECORD_TARGET_FIELD, liveness);
    if liveness.target_should_clear(target_bits) {
        write_object_field_bits_raw(record, FINREG_RECORD_TARGET_FIELD, TAG_UNDEFINED);
        state = FinregCellState::Collected;
        write_object_field_bits_raw(record, FINREG_RECORD_STATE_FIELD, state.bits());
    }
    // The unregister token is a weak slot too (see `is_weak_target_trace_slot`):
    // tombstone it when its referent died so `unregister(deadToken)` misses and
    // the record can't resurrect the token graph. Independent of the target —
    // spec: clearing [[UnregisterToken]] does not cancel the registration.
    let token_bits = current_weak_slot(record, FINREG_RECORD_TOKEN_FIELD, liveness);
    if liveness.target_should_clear(token_bits) {
        write_object_field_bits_raw(record, FINREG_RECORD_TOKEN_FIELD, TAG_UNDEFINED);
    }

    if enqueue_callbacks && state == FinregCellState::Collected {
        let mut domain = crate::async_context::job_domain::current();
        crate::async_context::job_domain::prepare_enqueue(&mut domain);
        record_registry_job(registry, domain);
        write_object_field_bits_raw(
            record,
            FINREG_RECORD_STATE_FIELD,
            FinregCellState::Queued.bits(),
        );
    }
}

/// Record that `registry` has a cell whose job is recorded. The weak pass
/// visits a registry's cells in a row, so an entry the last one already names
/// (same domain) is not written twice; a later collection may still add a
/// second entry, which the delivery skips once the registry has no such cell.
fn record_registry_job(registry: f64, domain: Option<crate::async_context::JobDomainToken>) {
    PENDING_FINALIZATION_JOBS.with(|jobs| {
        let mut jobs = jobs.borrow_mut();
        if jobs.back().is_some_and(|last| {
            last.registry.to_bits() == registry.to_bits()
                && crate::async_context::job_domain::same(&last.domain, &domain)
        }) {
            return;
        }
        jobs.push_back(PendingFinalizationJob { registry, domain });
    });
}

pub(crate) fn queue_pending_finalization_callbacks_after_gc() -> usize {
    discard_cancelled_finalization_jobs();
    let scope = crate::gc::RuntimeHandleScope::new();
    loop {
        let Some(registry) = PENDING_FINALIZATION_JOBS.with(|jobs| {
            let mut jobs = jobs.borrow_mut();
            let index = jobs
                .iter()
                .position(|job| crate::async_context::job_domain::eligible(&job.domain))?;
            jobs.remove(index).map(|job| job.registry)
        }) else {
            return 0;
        };
        // Recorded again by a later collection, or drained since: nothing left.
        if finreg_cells(registry)
            .and_then(|(entries, len)| queued_cell_below(entries, len))
            .is_none()
        {
            continue;
        }
        // The pending list no longer roots the registry; the tick's argument will.
        let registry = scope.root_nanbox_f64(registry);
        let runner = scope.root_raw_mut_ptr(crate::closure::js_closure_alloc(
            crate::fn_info!(run_finalization_cleanup_job, 1),
            0,
        ));
        runner.with_mut_ptr::<crate::closure::ClosureHeader, _>(|runner_ptr| {
            crate::builtins::queue_host_job_tick(runner_ptr, &[registry.get_nanbox_f64()]);
        });
        return 1;
    }
}

/// The cleanup job of one registry (spec CleanupFinalizationRegistry): while
/// the registry has a cell whose job is recorded, remove it, then call the
/// cleanup callback with its held value. Cells are taken newest first, one at
/// a time, from the registry's own array: an `unregister` from an earlier
/// callback cancels a cell, and cells that a collection inside a callback
/// records run in this same job. A callback that throws ends the job: the
/// error goes to 'uncaughtException' and the rest of the registry's cells wait
/// for a later job, behind the other registries' (Node re-posts the task).
extern "C" fn run_finalization_cleanup_job(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    registry: f64,
) -> f64 {
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let scope = crate::gc::RuntimeHandleScope::new();
    let registry = scope.root_nanbox_f64(registry);
    // Every recorded cell below `below` is still to run. A rebuild only drops
    // removed cells and a move keeps indices, so the bound stays valid across
    // callbacks; a cell recorded during the job records its registry again.
    let mut below = usize::MAX;
    let mut recorded_from = pending_finalization_jobs_count().saturating_sub(1);
    // A callback can collect: re-read the registry and its cells each time.
    while let Some((entries, len)) = finreg_cells(registry.get_nanbox_f64()) {
        let Some(index) = queued_cell_below(entries, len.min(below)) else {
            if take_registry_jobs_from(registry.get_nanbox_f64(), recorded_from) {
                below = usize::MAX;
                recorded_from = pending_finalization_jobs_count();
                continue;
            }
            break;
        };
        below = index;
        let record = js_array_get_f64(entries, index as u32);
        let record_ptr = js_nanbox_get_pointer(record) as *mut ObjectHeader;
        // One handle per cell, released before the next: the removed record
        // no longer holds the value the callback receives.
        let cell_scope = crate::gc::RuntimeHandleScope::new();
        let held = cell_scope.root_nanbox_f64(f64::from_bits(unsafe {
            object_field_bits(record_ptr, FINREG_RECORD_HELD_FIELD)
        }));
        remove_finreg_cell(record_ptr);
        let reg_ptr = js_nanbox_get_pointer(registry.get_nanbox_f64()) as *mut ObjectHeader;
        let callback = unsafe { object_field_bits(reg_ptr, FINREG_CALLBACK_FIELD) };
        let callback_ptr = (callback & POINTER_MASK) as usize;
        if callback_ptr < 0x1000 || !crate::closure::is_closure_ptr(callback_ptr) {
            continue;
        }
        let returned = crate::exception::trap(|| {
            crate::promise::host_calls::call1(
                callback_ptr as *const crate::closure::ClosureHeader,
                crate::closure::plain_call_receiver(),
                held.get_nanbox_f64(),
            )
        });
        drop(cell_scope);
        if returned.is_none() {
            let mut domain = crate::async_context::job_domain::current();
            crate::async_context::job_domain::prepare_enqueue(&mut domain);
            record_registry_job(registry.get_nanbox_f64(), domain);
            report_cleanup_exception();
            return undefined;
        }
    }
    compact_finreg_cells_if_sparse(registry.get_nanbox_f64());
    undefined
}

/// Hand the thrown value in the exception slot to 'uncaughtException', the
/// timers' path: a listener that throws ends the process with 7, like Node.
fn report_cleanup_exception() {
    let exception = crate::exception::js_get_exception();
    crate::exception::js_clear_exception();
    crate::os_hook_slots::emit_process_uncaught_exception(exception);
}

/// `registry`'s cells array and its length.
fn finreg_cells(registry: f64) -> Option<(*mut ArrayHeader, usize)> {
    let reg_ptr = js_nanbox_get_pointer(registry) as *mut ObjectHeader;
    if reg_ptr.is_null() {
        return None;
    }
    let entries_ptr = finreg_entries_array(reg_ptr);
    if entries_ptr.is_null() {
        return None;
    }
    Some((entries_ptr, js_array_length(entries_ptr) as usize))
}

/// The highest index below `below` whose cell's job is recorded.
fn queued_cell_below(entries: *mut ArrayHeader, below: usize) -> Option<usize> {
    (0..below).rev().find(|&i| {
        let record = js_array_get_f64(entries, i as u32);
        let record_ptr = (record.to_bits() & POINTER_MASK) as *mut ObjectHeader;
        !record_ptr.is_null() && unsafe { finreg_cell_state(record_ptr) } == FinregCellState::Queued
    })
}

/// Take the entries naming `registry` from position `from` of the pending
/// list on: a collection during its job recorded them. True if there were any.
fn take_registry_jobs_from(registry: f64, from: usize) -> bool {
    PENDING_FINALIZATION_JOBS.with(|jobs| {
        let mut jobs = jobs.borrow_mut();
        let before = jobs.len();
        let mut index = 0usize;
        jobs.retain(|job| {
            let keep = index < from || job.registry.to_bits() != registry.to_bits();
            index += 1;
            keep
        });
        jobs.len() != before
    })
}

/// Drop the pending entries whose job domain was cancelled; their registries'
/// recorded cells go to `Removed` without callbacks. The domain belongs to the
/// registry entry, not to a cell, so a cell queued under a domain that stays
/// live can lose its callback with the entry: allowed, since finalization is
/// never guaranteed, while running a callback for a cancelled task is not.
pub(crate) fn discard_cancelled_finalization_jobs() {
    let jobs: Vec<_> = PENDING_FINALIZATION_JOBS.with(|jobs| {
        let mut cancelled = Vec::new();
        jobs.borrow_mut().retain(|job| {
            let cancel = crate::async_context::job_domain::cancelled(&job.domain);
            if cancel {
                cancelled.push(job.registry);
            }
            !cancel
        });
        cancelled
    });
    if jobs.is_empty() {
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    // A rebuild allocates. Root every extracted registry before the first one,
    // then release their recorded cells' held values without callbacks.
    let rooted: Vec<_> = jobs
        .iter()
        .map(|&registry| scope.root_nanbox_f64(registry))
        .collect();
    drop(jobs);
    for registry in &rooted {
        let Some((entries, len)) = finreg_cells(registry.get_nanbox_f64()) else {
            continue;
        };
        let mut below = len;
        while let Some(index) = queued_cell_below(entries, below) {
            let record = js_array_get_f64(entries, index as u32);
            remove_finreg_cell(js_nanbox_get_pointer(record) as *mut ObjectHeader);
            below = index;
        }
    }
    for index in distinct_registry_indices(rooted.iter().map(|r| r.get_nanbox_f64().to_bits())) {
        compact_finreg_cells_if_sparse(rooted[index].get_nanbox_f64());
    }
}

/// One index per distinct registry among `registries` (their value words).
/// Read the words before anything allocates: the indices stay valid across a
/// moving collection because the handles they name are rewritten, the words
/// themselves would not.
fn distinct_registry_indices(registries: impl Iterator<Item = u64>) -> Vec<usize> {
    let mut keyed: Vec<(u64, usize)> = registries
        .enumerate()
        .map(|(index, bits)| (bits, index))
        .collect();
    keyed.sort_unstable();
    keyed.dedup_by_key(|entry| entry.0);
    keyed.into_iter().map(|(_, index)| index).collect()
}

/// Remove a cell from its registry's [[Cells]]: one state write. The record
/// also drops its target, token and held value, so a removed cell keeps
/// nothing alive and has no weak slot for a weak pass to clear.
fn remove_finreg_cell(record: *mut ObjectHeader) {
    let undefined = JSValue::from_bits(TAG_UNDEFINED);
    js_object_set_field(
        record,
        FINREG_RECORD_STATE_FIELD as u32,
        JSValue::from_bits(FinregCellState::Removed.bits()),
    );
    js_object_set_field(record, FINREG_RECORD_TARGET_FIELD as u32, undefined);
    js_object_set_field(record, FINREG_RECORD_TOKEN_FIELD as u32, undefined);
    js_object_set_field(record, FINREG_RECORD_HELD_FIELD as u32, undefined);
}

/// The rebuild rule: a registry's array is rebuilt once removed cells are at
/// least half of it, so each rebuild is paid for by as many removals as it
/// copies cells.
fn finreg_cells_sparse(removed: usize, len: usize) -> bool {
    removed > 0 && removed * 2 >= len
}

/// Count `registry`'s removed cells and rebuild its array when they are at
/// least half of it.
fn compact_finreg_cells_if_sparse(registry: f64) {
    let reg_ptr = js_nanbox_get_pointer(registry) as *mut ObjectHeader;
    if reg_ptr.is_null() {
        return;
    }
    let entries_ptr = finreg_entries_array(reg_ptr);
    if entries_ptr.is_null() {
        return;
    }
    let len = js_array_length(entries_ptr) as usize;
    let removed = (0..len)
        .filter(|&i| {
            let record = js_array_get_f64(entries_ptr, i as u32);
            let record_ptr = (record.to_bits() & POINTER_MASK) as *mut ObjectHeader;
            !record_ptr.is_null()
                && unsafe { finreg_cell_state(record_ptr) } == FinregCellState::Removed
        })
        .count();
    // Even with none left to count: a callback's `unregister` can have rebuilt
    // the array while the index still names the records the job delivered.
    token_index::discard(reg_ptr);
    if finreg_cells_sparse(removed, len) {
        rebuild_finreg_cells(registry);
    }
}

/// Install a fresh array holding `registry`'s cells that are not removed, in
/// order. A fresh array (never an in-place compaction) changes the array's
/// identity, which is what tells a sliced weak-processing cursor that its
/// indices are stale (`weakref/sliced.rs`).
fn rebuild_finreg_cells(registry: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let registry_handle = scope.root_nanbox_f64(registry);
    let live_cells = |registry: f64| -> Option<(*mut ArrayHeader, usize)> {
        let reg_ptr = js_nanbox_get_pointer(registry) as *mut ObjectHeader;
        if reg_ptr.is_null() {
            return None;
        }
        let entries_ptr = finreg_entries_array(reg_ptr);
        if entries_ptr.is_null() {
            return None;
        }
        Some((entries_ptr, js_array_length(entries_ptr) as usize))
    };
    let Some((entries_ptr, len)) = live_cells(registry_handle.get_nanbox_f64()) else {
        return;
    };
    let keep = |record: f64| {
        let record_ptr = (record.to_bits() & POINTER_MASK) as *mut ObjectHeader;
        !record_ptr.is_null()
            && unsafe { finreg_cell_state(record_ptr) } != FinregCellState::Removed
    };
    let kept = (0..len)
        .filter(|&i| keep(js_array_get_f64(entries_ptr, i as u32)))
        .count();
    // The allocation may collect: re-read the registry and its entries.
    let new_arr_handle = scope.root_raw_mut_ptr(js_array_alloc(kept as u32));
    let Some((entries_ptr, len)) = live_cells(registry_handle.get_nanbox_f64()) else {
        return;
    };
    for i in 0..len {
        let record = js_array_get_f64(entries_ptr, i as u32);
        if !keep(record) {
            continue;
        }
        let pushed = new_arr_handle.with_mut_ptr(|arr| js_array_push_f64(arr, record));
        new_arr_handle.set_raw_mut_ptr(pushed);
    }
    let reg_ptr = js_nanbox_get_pointer(registry_handle.get_nanbox_f64()) as *mut ObjectHeader;
    new_arr_handle.with_mut_ptr(|arr| {
        js_object_set_field(
            reg_ptr,
            FINREG_ENTRIES_FIELD as u32,
            JSValue::array_ptr(arr),
        )
    });
}

// =============================================================================
// WeakMap / WeakSet runtime — implemented separately from `crate::map`/`crate::set`
// because the existing `js_map_set` does *content-based* equality on string-like
// pointer keys, which incorrectly collapses two distinct empty objects (`{}`)
// onto the same slot. WeakMap/WeakSet require *reference* equality, so we use
// an object-owned GC cell with entries and identity buckets. A WeakSet
// stores an undefined value, so only its weak key represents the member.
// =============================================================================

// Reserved `ObjectHeader.class_id` markers for WeakMap/WeakSet instances.
// These follow the same `0xFFFF00xx` reserved-builtin convention as
// CLASS_ID_MAP/CLASS_ID_SET (see object/instanceof.rs). Unlike Map/Set —
// which are plain-alloc and tracked in raw-pointer registries — WeakMap/
// WeakSet objects are GcHeader-backed and movable, so a registry of raw
// pointers would dangle after a GC evacuation. The class_id travels with
// the object across GC moves, so `js_native_call_method` can recognise a
// WeakMap/WeakSet held in an `any`-typed binding (e.g. effect's
// `globalValue(() => new WeakMap())`) and dispatch .has/.get/.set/.delete/
// .add through to these helpers. Issue #1757/#1758. They must differ from
// every reserved `instanceof` id (perry-abi `builtin_records.rs`).
/// Weak storage cells exist on a host heap only when the host clears them
/// (version 3); refuse at construction rather than at the first entry.
#[cfg(feature = "external-gc")]
pub(crate) fn require_host_weak_collections() {
    assert!(
        !crate::gc::host_active() || crate::gc::host_weak_collections_enabled(),
        "external-GC foundation: weak semantics require a host weak/ephemeron adapter"
    );
}

pub const CLASS_ID_WEAKMAP: u32 = 0xFFFF_0066;
pub const CLASS_ID_WEAKSET: u32 = 0xFFFF_0067;

#[unsafe(no_mangle)]
pub extern "C" fn js_weakmap_new() -> *mut ObjectHeader {
    #[cfg(feature = "external-gc")]
    require_host_weak_collections();
    crate::object::object_alloc_branded(CLASS_ID_WEAKMAP)
}

include!("weakref/subclass.rs");

/// `WeakMap ( [ iterable ] )`'s `AddEntriesFromIterable` step. `map` is the
/// already-allocated (empty) WeakMap from `js_weakmap_new`; this only
/// populates it. #5834: only fetches/validates the `set` adder when
/// `iterable` is present (spec steps 6-7 — null/undefined return BEFORE
/// `Get(map, "set")`, so a poisoned `WeakMap.prototype.set` getter must not
/// fire for `new WeakMap()` / `new WeakMap(null)`), then drives the iterable
/// with lazy per-item stepping (`iterator_next_value`) so an abrupt
/// `Get`/adder-call closes the iterator (`IteratorClose`) before rethrowing.
/// Mirrors `js_map_from_iterable` (`map.rs`).
#[unsafe(no_mangle)]
pub extern "C" fn js_weakmap_init_iterable(map: f64, iterable: f64) -> f64 {
    use crate::collection_iter::{ConstructorIter, constructor_iter};

    if crate::collection_iter::is_null_or_undefined(iterable) {
        return map;
    }

    let scope = crate::gc::RuntimeHandleScope::new();
    let map_handle = scope.root_nanbox_f64(map);
    let iterable_handle = scope.root_nanbox_f64(iterable);

    let adder = crate::collection_iter::require_callable(
        crate::collection_iter::constructor_adder("set", map_handle.get_nanbox_f64()),
        "WeakMap.prototype.set",
    );
    let adder = crate::collection_iter::normalize_callable_value(adder);
    let adder_handle = scope.root_nanbox_f64(adder);

    fn add_entry(
        map_handle: crate::gc::RuntimeHandle<'_>,
        adder_handle: crate::gc::RuntimeHandle<'_>,
        entry: f64,
        iter_to_close: Option<crate::gc::RuntimeHandle<'_>>,
    ) {
        // The entry's "0" / "1" getters and the adder are user code: every value
        // needed after one of them is read back from its root.
        let scope = crate::gc::RuntimeHandleScope::new();
        let entry = scope.root_nanbox_f64(entry);
        if !crate::collection_iter::is_entry_object(entry.get_nanbox_f64()) {
            crate::collection_iter::close_and_throw_not_entry_object(
                iter_to_close.map(|iter| iter.get_nanbox_f64()),
                entry.get_nanbox_f64(),
            );
        }
        let result = crate::collection_iter::call_capturing_throw(|| {
            let (key, val) = crate::collection_iter::entry_key_value(entry);
            let adder = adder_handle.get_nanbox_f64();
            let map = map_handle.get_nanbox_f64();
            crate::collection_iter::call_with_this_capturing_throw(adder, map, &[key, val])
                .unwrap_or_else(|exc| crate::exception::rethrow_caught(exc))
        });
        if let Err(exc) = result {
            if let Some(iter) = iter_to_close {
                crate::collection_iter::iterator_close_and_rethrow(iter.get_nanbox_f64(), exc);
            }
            crate::exception::rethrow_caught(exc);
        }
    }

    match constructor_iter(iterable_handle.get_nanbox_f64()) {
        ConstructorIter::Empty => {}
        ConstructorIter::Array(arr_value) => {
            let arr_handle = scope.root_nanbox_f64(arr_value);
            let arr_ptr = js_nanbox_get_pointer(arr_handle.get_nanbox_f64()) as *mut ArrayHeader;
            if !arr_ptr.is_null() {
                let mut i = 0;
                while let Some(entry) = crate::collection_iter::array_step_value(arr_handle, i) {
                    add_entry(map_handle, adder_handle, entry, None);
                    i += 1;
                }
            }
        }
        ConstructorIter::Iterator(iter) => {
            let iter_handle = scope.root_nanbox_f64(iter);
            let next_handle =
                scope.root_nanbox_f64(crate::collection_iter::iterator_next_method(iter));
            loop {
                let iter = iter_handle.get_nanbox_f64();
                let Some(entry) =
                    crate::collection_iter::iterator_next_value(iter, next_handle.get_nanbox_f64())
                else {
                    break;
                };
                add_entry(map_handle, adder_handle, entry, Some(iter_handle));
            }
        }
    }

    map_handle.get_nanbox_f64()
}

/// Throw `TypeError: Invalid value used as weak map key` (WeakMap key must be
/// an object). Never returns.
fn throw_invalid_weakmap_key() -> ! {
    let msg = "Invalid value used as weak map key";
    let msg_str = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg_str))
}

/// Throw `TypeError: Invalid value used in weak set` (WeakSet value must be an
/// object). Never returns.
fn throw_invalid_weakset_value() -> ! {
    let msg = "Invalid value used in weak set";
    let msg_str = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg_str))
}

#[unsafe(no_mangle)]
pub extern "C" fn js_weakset_new() -> *mut ObjectHeader {
    #[cfg(feature = "external-gc")]
    require_host_weak_collections();
    crate::object::object_alloc_branded(CLASS_ID_WEAKSET)
}

/// `WeakSet ( [ iterable ] )`'s iterable-consumption loop. `set` is the
/// already-allocated (empty) WeakSet from `js_weakset_new`; this only
/// populates it. See [`js_weakmap_init_iterable`] for the shared rationale
/// (adder fetched only when `iterable` is present; lazy per-item stepping
/// with `IteratorClose` on an abrupt `add` call). Mirrors `js_set_from_iterable`
/// (`set.rs`).
#[unsafe(no_mangle)]
pub extern "C" fn js_weakset_init_iterable(set: f64, iterable: f64) -> f64 {
    use crate::collection_iter::{ConstructorIter, constructor_iter};

    if crate::collection_iter::is_null_or_undefined(iterable) {
        return set;
    }

    let scope = crate::gc::RuntimeHandleScope::new();
    let set_handle = scope.root_nanbox_f64(set);
    let iterable_handle = scope.root_nanbox_f64(iterable);

    let adder = crate::collection_iter::require_callable(
        crate::collection_iter::constructor_adder("add", set_handle.get_nanbox_f64()),
        "WeakSet.prototype.add",
    );
    let adder = crate::collection_iter::normalize_callable_value(adder);
    let adder_handle = scope.root_nanbox_f64(adder);

    let add_value = |element: f64, iter_to_close: Option<crate::gc::RuntimeHandle<'_>>| {
        let adder = adder_handle.get_nanbox_f64();
        let set = set_handle.get_nanbox_f64();
        let result = crate::collection_iter::call_with_this_capturing_throw(adder, set, &[element]);
        if let Err(exc) = result {
            if let Some(iter) = iter_to_close {
                crate::collection_iter::iterator_close_and_rethrow(iter.get_nanbox_f64(), exc);
            }
            crate::exception::rethrow_caught(exc);
        }
    };

    match constructor_iter(iterable_handle.get_nanbox_f64()) {
        ConstructorIter::Empty => {}
        ConstructorIter::Array(arr_value) => {
            let arr_handle = scope.root_nanbox_f64(arr_value);
            let arr_ptr = js_nanbox_get_pointer(arr_handle.get_nanbox_f64()) as *mut ArrayHeader;
            if !arr_ptr.is_null() {
                let mut i = 0;
                while let Some(element) = crate::collection_iter::array_step_value(arr_handle, i) {
                    add_value(element, None);
                    i += 1;
                }
            }
        }
        ConstructorIter::Iterator(iter) => {
            let iter_handle = scope.root_nanbox_f64(iter);
            let next_handle =
                scope.root_nanbox_f64(crate::collection_iter::iterator_next_method(iter));
            loop {
                let iter = iter_handle.get_nanbox_f64();
                let Some(element) =
                    crate::collection_iter::iterator_next_value(iter, next_handle.get_nanbox_f64())
                else {
                    break;
                };
                add_value(element, Some(iter_handle));
            }
        }
    }

    set_handle.get_nanbox_f64()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_weakset_add(set: f64, value: f64) -> f64 {
    operations::set(
        set,
        value,
        f64::from_bits(TAG_UNDEFINED),
        operations::Receiver::Folded(CLASS_ID_WEAKSET),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn js_weakset_has(set: f64, value: f64) -> f64 {
    js_weakmap_has(set, value)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_weakset_delete(set: f64, value: f64) -> f64 {
    js_weakmap_delete(set, value)
}

/// Throw a `TypeError` for `WeakMap.set(primitive, ...)` / `WeakSet.add(primitive)`.
/// Used by codegen when the static AST key/value is a primitive literal so we can
/// match the JS spec which mandates an exception in those cases.
///
/// Marked `-> f64` for the ABI signature even though `js_throw` is `-> !`;
/// the function never actually returns.
#[unsafe(no_mangle)]
pub extern "C" fn js_weak_throw_primitive() -> f64 {
    let msg = "Invalid value used as weak collection key";
    let msg_str = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::error(msg_str))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weak_key_validity_follows_can_be_held_weakly() {
        // ES2023 CanBeHeldWeakly: objects and non-registered symbols may be
        // WeakMap keys / WeakSet members; only primitives and `Symbol.for`
        // (registered) symbols are rejected. Regression guard for the bug where
        // WeakMap/WeakSet used the Map/Set entry-object predicate and wrongly
        // rejected ALL symbol keys with "Invalid value used as weak map key".
        let obj = crate::object::js_object_alloc(0, 0);
        let obj_val = f64::from_bits(JSValue::pointer(obj as *const u8).bits());
        assert!(
            is_valid_weak_target(obj_val),
            "object must be weak-holdable"
        );

        let fresh_sym = unsafe { crate::symbol::js_symbol_new_empty() };
        assert!(
            is_valid_weak_target(fresh_sym),
            "fresh (non-registered) symbol must be weak-holdable"
        );

        let key = "weakkey";
        let key_str = crate::string::js_string_from_bytes(key.as_ptr(), key.len() as u32);
        let key_val = f64::from_bits(JSValue::string_ptr(key_str).bits());
        let reg_sym = unsafe { crate::symbol::js_symbol_for(key_val) };
        assert!(
            !is_valid_weak_target(reg_sym),
            "registered Symbol.for symbol must NOT be weak-holdable"
        );

        // Positive round-trip: a fresh symbol key stores and reads back the
        // exact value bits it was given.
        let wm = js_weakmap_new();
        let wm_val = f64::from_bits(JSValue::pointer(wm as *const u8).bits());
        let v = f64::from(42);
        js_weakmap_set(wm_val, fresh_sym, v);
        let got = js_weakmap_get(wm_val, fresh_sym);
        assert_eq!(
            got.to_bits(),
            v.to_bits(),
            "symbol-keyed WeakMap entry must round-trip"
        );

        // #5437: a plain number is NOT weak-holdable, even one whose value lies
        // in the Web Stream id band `[0x100000, 0x200000)`: streams are
        // `POINTER_TAG` handles, and a number is always a Number.
        assert!(
            !is_valid_weak_target(5.0),
            "plain number must not be weak-holdable"
        );
        assert!(
            !is_valid_weak_target(0x10_0002u64 as f64),
            "stream-band number with no live stream must not be weak-holdable"
        );
    }

    #[test]
    fn weak_collections_inspect_with_items_unknown() {
        // Declared layouts are installed at agent startup, before a JS birth.
        let _ = crate::state::state();
        // WeakMap/WeakSet contents aren't enumerable, so Node prints the
        // `<items unknown>` placeholder rather than leaking storage fields.
        let wm = js_weakmap_new();
        assert_eq!(
            weak_wrapper_inspect_label(wm),
            Some("WeakMap { <items unknown> }")
        );
        let ws = js_weakset_new();
        assert_eq!(
            weak_wrapper_inspect_label(ws),
            Some("WeakSet { <items unknown> }")
        );
        // WeakRef / FinalizationRegistry have no items placeholder.
        let target = crate::object::js_object_alloc(0, 0);
        let target_val = f64::from_bits(JSValue::pointer(target as *const u8).bits());
        let wr = js_weakref_new(target_val);
        assert_eq!(weak_wrapper_inspect_label(wr), Some("WeakRef {}"));
    }
}
