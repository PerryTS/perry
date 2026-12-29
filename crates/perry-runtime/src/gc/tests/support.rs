use super::super::*;
use crate::codegen_abi::LayoutWord;
use std::sync::atomic::{AtomicUsize, Ordering};

static YOUNG_LEAF_COUNTER: AtomicUsize = AtomicUsize::new(0);

pub(super) fn reset_shadow_stack() {
    SHADOW.with(|cell| unsafe {
        let s = &mut *cell.get();
        s.clear_slots_for_reset();
        s.frame_top = usize::MAX;
    });
}

pub(super) fn reset_global_roots() {
    GLOBAL_ROOTS.with(|roots| roots.borrow_mut().clear());
}

pub(super) struct ShadowAndGlobalRootResetGuard;

impl Drop for ShadowAndGlobalRootResetGuard {
    fn drop(&mut self) {
        reset_shadow_stack();
        reset_global_roots();
    }
}

/// Model what every relocation caller does before `layout_transfer`: make the
/// destination header a copy of the source's, which is the funnel's contract
/// (#10362, `gc/layout/transfer.rs`). A test that calls the funnel directly
/// has to do it for the same reason `move_young` and `js_array_grow` do —
/// every header-carried layout fact rides this word.
pub(super) unsafe fn model_relocation_header_copy(src_user: usize, dst_user: usize) {
    let src = header_from_user_ptr(src_user as *const u8);
    let dst = header_from_user_ptr(dst_user as *const u8);
    (*dst)._reserved = (*src)._reserved;
}

pub(super) unsafe fn test_heap_child_slots_for_user(user_ptr: *mut u8) -> Vec<HeapChildSlot> {
    let header = header_from_user_ptr(user_ptr as *const u8);
    gc_child_slots(header).collect()
}

pub(super) fn test_heap_child_slot_count(user_ptr: *mut u8) -> usize {
    unsafe {
        test_heap_child_slots_for_user(user_ptr)
            .into_iter()
            .filter(|slot| matches!(slot, HeapChildSlot::Child(_, _)))
            .count()
    }
}

pub(super) fn assert_marked_user_ptr(ptr: usize, label: &str) {
    unsafe {
        let header = header_from_user_ptr(ptr as *const u8);
        assert_ne!(
            u8::from(crate::gc::mark_state::is_marked(header)),
            0,
            "{label} should be marked"
        );
    }
}

pub(super) fn malloc_user_ptr_tracked(ptr: *mut u8) -> bool {
    let header = unsafe { header_from_user_ptr(ptr) };
    MALLOC_STATE.with(|s| s.borrow().objects.iter().any(|&tracked| tracked == header))
}

pub(super) unsafe fn alloc_old_test_promise() -> *mut crate::promise::Promise {
    let ptr = crate::arena::arena_alloc_gc_old(
        std::mem::size_of::<crate::promise::Promise>(),
        std::mem::align_of::<crate::promise::Promise>(),
        GC_TYPE_PROMISE,
    ) as *mut crate::promise::Promise;
    std::ptr::write(
        ptr,
        crate::promise::Promise {
            native_pinned: 0,
            internally_handled: 0,
            vf_payload: 0,
            _shape_word_pad: [0; 4],
            state: crate::promise::PromiseState::Pending,
            value: 0.0,
            reason: 0.0,
            on_fulfilled: std::ptr::null(),
            on_rejected: std::ptr::null(),
            next: std::ptr::null_mut(),
            async_id: 0,
            trigger_async_id: 0,
            meta: std::ptr::null_mut(),
            callback_context: std::ptr::null_mut(),
        },
    );
    ptr
}

pub(super) unsafe fn alloc_old_test_error() -> *mut crate::error::ErrorHeader {
    let ptr = crate::arena::arena_alloc_gc_old(
        std::mem::size_of::<crate::error::ErrorHeader>(),
        std::mem::align_of::<crate::error::ErrorHeader>(),
        GC_TYPE_ERROR,
    ) as *mut crate::error::ErrorHeader;
    std::ptr::write(
        ptr,
        crate::error::ErrorHeader {
            object_type: crate::error::OBJECT_TYPE_ERROR,
            error_kind: crate::error::ERROR_KIND_ERROR,
            flags: 0,
            message: std::ptr::null_mut(),
            name: std::ptr::null_mut(),
            stack: std::ptr::null_mut(),
            cause: f64::from_bits(crate::value::TAG_UNDEFINED),
            errors: std::ptr::null_mut(),
            meta: std::ptr::null_mut(),
            frames: std::ptr::null_mut(),
        },
    );
    ptr
}

pub(super) unsafe fn alloc_old_test_set(
    capacity: u32,
) -> (*mut crate::set::SetHeader, *mut u64, std::alloc::Layout) {
    let set = crate::arena::arena_alloc_gc_old(
        std::mem::size_of::<crate::set::SetHeader>(),
        8,
        GC_TYPE_SET,
    ) as *mut crate::set::SetHeader;
    let layout = std::alloc::Layout::from_size_align((capacity as usize * 8).max(8), 8)
        .expect("valid set elements layout");
    // #11362: the arena does not zero recycled holes; leaving `meta` (a
    // traced edge) or `used` (the scanned extent) as residue is the same bug
    // as the Map fixture's `store`. Zero the whole payload first.
    std::ptr::write_bytes(
        set as *mut u8,
        0,
        std::mem::size_of::<crate::set::SetHeader>(),
    );
    (*set).capacity = capacity;
    let elements = crate::set::test_init_owned_set_store(set, capacity as usize);
    (set, elements, layout)
}

pub(super) unsafe fn retire_old_test_set(
    set: *mut crate::set::SetHeader,
    elements: *mut u64,
    layout: std::alloc::Layout,
) {
    let _ = (elements, layout);
    crate::set::finalize_set_side_allocation_for_gc(set);
}

/// Return this thread's malloc registry to the lazy, inactive state of a
/// thread that never asked for exact malloc-pointer validation.
pub(super) fn deactivate_malloc_registry_for_tests() {
    MALLOC_STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.set = crate::fast_hash::new_ptr_hash_set();
        s.registry_state = crate::gc::malloc::MallocRegistryState::Inactive;
    });
}

pub(super) fn activate_malloc_registry_for_tests() {
    MALLOC_STATE.with(|s| {
        let mut s = s.borrow_mut();
        ensure_set_built(&mut s);
    });
}

pub(super) fn gc_collection_count() -> u64 {
    GC_STATS.with(|s| s.borrow().collection_count)
}

pub(super) fn complete_budgeted_gc_cycle() -> JsGcStepResult {
    let mut result = JsGcStepResult::default();
    for _ in 0..500_000 {
        js_gc_step_work_units(1, &mut result);
        match result.status {
            JS_GC_STEP_STATUS_ACTIVE => continue,
            JS_GC_STEP_STATUS_COMPLETED => return result,
            other => panic!("budgeted GC cycle stopped before completion: status {other}"),
        }
    }
    panic!("budgeted GC cycle did not complete within step limit");
}

/// Helper for write-barrier tests: clear the remembered set
/// to a known-empty state.
pub(super) fn reset_remembered_set() {
    remembered_set_clear();
    // Recorded old slots persist across `remembered_set_clear` (it empties the
    // owner form only); a fixture that starts from nothing drops them too.
    crate::arena::remembered_clear_all();
    // The old-page index describes retained heap objects, not roots. Clearing
    // it strands old key-list children when a second fixture collects.
}

pub(super) struct IncrementalMarkBarrierTestGuard<'a> {
    _valid_ptrs: &'a ValidPointerSet,
}

impl<'a> IncrementalMarkBarrierTestGuard<'a> {
    pub(super) fn new(valid_ptrs: &'a ValidPointerSet) -> Self {
        incremental_mark_barrier_enable(valid_ptrs, /* minor_only = */ false);
        Self {
            _valid_ptrs: valid_ptrs,
        }
    }
}

impl Drop for IncrementalMarkBarrierTestGuard<'_> {
    fn drop(&mut self) {
        incremental_mark_barrier_disable();
        clear_mark_seeds();
    }
}

static COPYING_NURSERY_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Serializes every test that mutates PROCESS-GLOBAL runtime side tables.
/// The guards' state reset clears global stores (e.g. `CLOSURE_PROPS` via
/// `test_clear_closure_side_tables`) from whatever test thread runs it, so a
/// test elsewhere in the crate that populates-then-asserts one of those
/// globals under only its own private lock races the reset (observed:
/// `closure::dynamic_props::tests_1802` losing its parked entry mid-test).
/// Such tests must take this lock too — reachable crate-wide as
/// `crate::gc::global_side_table_test_lock()`.
pub(crate) fn copying_nursery_isolation_lock() -> std::sync::MutexGuard<'static, ()> {
    // Fixtures under the bare lock (old-generation and trace accounting) count
    // exact bytes and reads on a pristine thread; keep the implicit bootstrap
    // off for them. `global_side_table_test_lock` seeds explicitly instead.
    crate::test_support::opt_out_of_thread_bootstrap();
    COPYING_NURSERY_TEST_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The crate-wide test lock (`crate::gc::global_side_table_test_lock`): the
/// isolation lock plus an explicit per-thread runtime bootstrap
/// (`crate::test_support::bootstrap_test_thread` covers lock-less fixtures).
pub(crate) fn global_side_table_test_lock() -> std::sync::MutexGuard<'static, ()> {
    let guard = copying_nursery_isolation_lock();
    let _ = crate::state::state();
    guard
}

pub(super) fn root_scanner_registry_counts() -> (usize, usize, usize, usize) {
    let rust_roots = ROOT_SCANNERS.with(|scanners| scanners.borrow().len());
    let mutable_roots = MUTABLE_ROOT_SCANNERS.with(|scanners| scanners.borrow().len());
    let ffi_roots = FFI_ROOT_SCANNERS.with(|scanners| scanners.borrow().len());
    let ffi_mutable_roots = FFI_MUTABLE_ROOT_SCANNERS.with(|scanners| scanners.borrow().len());
    (rust_roots, mutable_roots, ffi_roots, ffi_mutable_roots)
}

// Tests needing the conservative scan *provably* off should pin
// `ConservativeScanDisabledGuard`, which asserts the stronger property.

/// Put the runtime-handle mutable-root scanner back into this thread's
/// registry.
///
/// REQUIRED before a `RuntimeHandleScope` roots anything inside
/// `ScopedRootScannerRegistryGuard` / `GcTestIsolationGuard` /
/// `CopyingNurseryTestGuard`: those guards `mem::take` the thread's
/// `MUTABLE_ROOT_SCANNERS` so a collection sees exactly the roots the test
/// installs, and the runtime-handle scanner goes with it. Without this call a
/// `RuntimeHandleScope` inside such a test is decorative — its handles are
/// neither marked nor rewritten, so a raw pointer held across a GC-capable
/// call is silently unrooted and the test can pass for the wrong reason.
pub(crate) fn register_runtime_handle_root_scanner_for_tests() {
    gc_register_budgeted_mutable_root_scanner_with_source(
        scan_runtime_handle_roots_mut,
        scan_runtime_handle_roots_mut_step,
        new_runtime_handle_root_scan_state,
        MutableRootScannerSource::RuntimeHandles,
    );
}

/// Pin this thread's conservative-scan mode to `Disabled` for the guard's
/// lifetime, restoring the prior override on drop.
///
/// `Auto` and `Disabled` both resolve to
/// `ConservativeStackScanDecision::SkipDisabled`, but `Disabled` says so
/// unconditionally and cannot be re-interpreted by a future `Auto` policy
/// change. Tests that assert an object survives *only* because a precise
/// root marked it (#6910) must use this: under the test build's `Full`
/// default the native-stack scan accepts bare addresses and would rescue the
/// object, hiding a missing precise mark.
pub(super) struct ConservativeScanDisabledGuard {
    prev: Option<crate::gc::ConservativeStackScanMode>,
    _no_stack: crate::pheap::scan::NoStackGuard,
}

impl ConservativeScanDisabledGuard {
    pub(super) fn new() -> Self {
        Self {
            prev: crate::gc::set_conservative_stack_scan_override(Some(
                crate::gc::ConservativeStackScanMode::Disabled,
            )),
            _no_stack: crate::pheap::scan::NoStackGuard::new(),
        }
    }
}

impl Drop for ConservativeScanDisabledGuard {
    fn drop(&mut self) {
        crate::gc::set_conservative_stack_scan_override(self.prev);
    }
}

pub(super) struct ScopedRootScannerRegistryGuard {
    rust_roots_len: usize,
    /// The thread's mutable scanner registry is taken whole (not just length-
    /// recorded) so a prior test's lazy `ensure_gc_initialized` registration
    /// can't leak into this test's controlled root set. Restored on drop.
    saved_mutable_roots: crate::gc::roots::MutableRootScannerList,
    ffi_roots_len: usize,
    ffi_mutable_roots_len: usize,
    prev_auto_init_suppressed: bool,
    prev_gc_init_done: bool,
    prev_conservative_override: Option<crate::gc::ConservativeStackScanMode>,
}

impl ScopedRootScannerRegistryGuard {
    pub(super) fn new() -> Self {
        let (rust_roots_len, _mutable_roots_len, ffi_roots_len, ffi_mutable_roots_len) =
            root_scanner_registry_counts();
        // Take control of the thread's mutable scanner registry: snapshot it,
        // clear it so the test starts from a known-empty set, and suppress the
        // runtime's lazy auto-init (`ensure_gc_initialized`) for the guard's
        // lifetime so collections see exactly the roots the test installs.
        let saved_mutable_roots =
            MUTABLE_ROOT_SCANNERS.with(|scanners| std::mem::take(&mut *scanners.borrow_mut()));
        // The one runtime cache a lazy realm build fills inside any window:
        // the memoized intrinsic prototype addresses. Without its scanner a
        // copying minor moves `Object.prototype` and the cache keeps the old
        // address; once the nursery reuses it (for a string, say), every
        // inherited read walks a cell that is not an object. That is runtime
        // state, not a root the test chose, so every window heals it exactly
        // as `gc_init` does.
        crate::gc::register_prototype_addr_cache_scanner();
        // The property atom table is the same kind of runtime state: weak,
        // address-keyed, filled by any key interned inside the window.
        crate::gc::register_property_atom_scanner();
        // An explicit gc_init inside the fixture must install the production
        // scanner set into the newly empty registry. Restore the matching
        // initialization state together with the saved registry on drop.
        let prev_gc_init_done = GC_INIT_DONE.with(|done| done.replace(false));
        let prev_auto_init_suppressed = crate::gc::set_auto_gc_init_suppressed(true);
        // Opt out of the test build's full-conservative-scan default (see
        // `conservative_stack_scan_mode`): GC tests verify collection of objects
        // they hold only as native-stack locals, so they need the native scan
        // *skipped* — exactly the production `Auto` behavior.
        let prev_conservative_override = crate::gc::set_conservative_stack_scan_override(Some(
            crate::gc::ConservativeStackScanMode::Auto,
        ));
        Self {
            rust_roots_len,
            saved_mutable_roots,
            ffi_roots_len,
            ffi_mutable_roots_len,
            prev_auto_init_suppressed,
            prev_gc_init_done,
            prev_conservative_override,
        }
    }
}

impl Drop for ScopedRootScannerRegistryGuard {
    fn drop(&mut self) {
        ROOT_SCANNERS.with(|scanners| scanners.borrow_mut().truncate(self.rust_roots_len));
        MUTABLE_ROOT_SCANNERS.with(|scanners| {
            *scanners.borrow_mut() = std::mem::take(&mut self.saved_mutable_roots);
        });
        FFI_ROOT_SCANNERS.with(|scanners| scanners.borrow_mut().truncate(self.ffi_roots_len));
        FFI_MUTABLE_ROOT_SCANNERS.with(|scanners| {
            scanners.borrow_mut().truncate(self.ffi_mutable_roots_len);
        });
        crate::gc::set_conservative_stack_scan_override(self.prev_conservative_override);
        crate::gc::set_auto_gc_init_suppressed(self.prev_auto_init_suppressed);
        GC_INIT_DONE.with(|done| done.set(self.prev_gc_init_done));
    }
}

pub(super) struct GcTestIsolationGuard {
    _scanner_guard: ScopedRootScannerRegistryGuard,
    _lock: std::sync::MutexGuard<'static, ()>,
}

/// Keep runtime startup metadata outside controlled GC page fixtures.
/// The whole page is a valid initialized object, not opaque padding.
fn isolate_runtime_layout_pages() {
    let _ = crate::state::state();
    unsafe {
        let page = crate::arena::GENERATION_PAGE_SIZE;
        let minimum = GC_HEADER_SIZE + std::mem::size_of::<crate::array::ArrayHeader>();
        let total = crate::arena::OLD_ARENA.with(|cell| {
            let arena = &*cell.get();
            let block = &arena.blocks[arena.current];
            let mut remaining = page - ((block.data as usize + block.offset) % page);
            if remaining < minimum {
                remaining += page;
            }
            remaining
        });
        // Consume the tail with a real object. Over-aligning an allocation
        // leaves an unregistered gap and makes the sequential arena walk stop.
        let raw = crate::arena::arena_alloc_gc_old(total - GC_HEADER_SIZE, 8, GC_TYPE_ARRAY);
        let gc = crate::gc::header_from_trusted_user_ptr(raw).cast_mut();
        let payload = (*gc).size as usize - GC_HEADER_SIZE;
        std::ptr::write_bytes(raw, 0, payload);
        let arr = raw.cast::<crate::array::ArrayHeader>();
        (*arr).length = 0;
        (*arr).capacity = 0;
        (*arr).named = std::ptr::null_mut();
        crate::gc::layout_init_pointer_free(raw);
    }
}

/// Compaction fixtures separate their objects from stationary metadata
/// at block granularity because evacuation moves a whole source block.
pub(super) fn isolate_runtime_layout_blocks() {
    let _ = crate::state::state();
    // The promotion allocator searches every old block with spare bump
    // space. Merely opening another block still lets it return to the
    // stationary metadata block after the fixture fills its current block.
    // Close that tail with a real walkable object, not an alignment gap.
    let remaining = crate::arena::OLD_ARENA.with(|cell| unsafe {
        let arena = &*cell.get();
        let block = &arena.blocks[arena.current];
        block.size - block.offset
    });
    if remaining != 0 {
        assert!(remaining >= GC_HEADER_SIZE + std::mem::size_of::<crate::array::ArrayHeader>());
        let raw = crate::arena::arena_alloc_gc_old(remaining - GC_HEADER_SIZE, 8, GC_TYPE_ARRAY);
        unsafe {
            std::ptr::write_bytes(raw, 0, remaining - GC_HEADER_SIZE);
            crate::gc::layout_init_pointer_free(raw);
        }
    }
    crate::arena::OLD_ARENA.with(|cell| unsafe {
        (&mut *cell.get()).install_fresh_block(crate::arena::BLOCK_SIZE);
    });
}

impl GcTestIsolationGuard {
    pub(super) fn new() -> Self {
        Self::build(RealmBootstrap::LeaveLazy)
    }

    /// [`GcTestIsolationGuard::new`] plus: run the lazy `globalThis` realm
    /// bootstrap BEFORE the measured window opens (#7975).
    ///
    /// REQUIRED by any test that asserts an unrooted object is DEAD at a
    /// collection and reaches the runtime through an API that can resolve the
    /// realm. Two facts compose into a scheduling-dependent false failure:
    ///
    /// 1. `object::set_property_attrs` and `js_object_set_field_by_name` both
    ///    consult the **process-global** memoized `Object.prototype` address
    ///    (`array::prototype_addr`), and a MISS runs the whole lazy
    ///    `globalThis` bootstrap — ~1.15 MB allocated, ~410 KB of it live,
    ///    rooted for the life of the thread — inside the caller. The cache
    ///    misses exactly once per PROCESS, so WHICH libtest thread pays is a
    ///    scheduling accident.
    /// 2. Arena block reset is all-or-nothing, so
    ///    `gc::mark::mark_block_persisting_arena_objects` force-MARKS every
    ///    object in a block that holds one reachable object. A test owner that
    ///    shares its block with a freshly-bootstrapped realm is therefore NOT
    ///    dead — and the death prune *correctly* declines to drop its
    ///    side-table entry, because a block that persists cannot recycle the
    ///    owner's address.
    ///
    /// Measured on `origin/main` before this existed: the two affected cases in
    /// `dead_owner_side_tables` failed **200/200** runs when scheduled first and
    /// **0/200** when any sibling resolved the cache first — 10/200 at
    /// `--test-threads=10` over the whole module (#7975).
    ///
    /// Bootstrapping here — inside the isolation lock, but before
    /// [`ScopedRootScannerRegistryGuard`] takes the thread's scanners and
    /// before `reset_global_roots` — puts the realm graph OUTSIDE the window:
    /// the guard then un-roots it, so it cannot keep the test's own block
    /// alive.
    pub(super) fn with_realm_bootstrapped() -> Self {
        Self::build(RealmBootstrap::RunItNow)
    }

    fn build(realm: RealmBootstrap) -> Self {
        let lock = copying_nursery_isolation_lock();
        if matches!(realm, RealmBootstrap::RunItNow) {
            let global = crate::object::js_get_global_this();
            assert!(
                crate::value::JSValue::from_bits(global.to_bits()).is_pointer(),
                "the realm bootstrap must have produced a singleton — otherwise \
                 it did not run here, and the confounder this guard exists to \
                 move out of the window is still inside it"
            );
        }
        isolate_runtime_layout_pages();
        let scanner_guard = ScopedRootScannerRegistryGuard::new();
        reset_copying_nursery_runtime_test_state();
        reset_shadow_stack();
        reset_global_roots();
        reset_remembered_set();
        super::super::remembered::rebuild_minor_old_to_young_remembered_set::<{ cfg!(test) }>()
            .restore();
        Self {
            _scanner_guard: scanner_guard,
            _lock: lock,
        }
    }
}

/// Whether [`GcTestIsolationGuard::build`] forces the lazy `globalThis`
/// bootstrap before opening the window. See
/// [`GcTestIsolationGuard::with_realm_bootstrapped`].
enum RealmBootstrap {
    LeaveLazy,
    RunItNow,
}

impl Drop for GcTestIsolationGuard {
    fn drop(&mut self) {
        reset_copying_nursery_runtime_test_state();
        reset_shadow_stack();
        reset_global_roots();
        reset_remembered_set();
        super::super::remembered::rebuild_minor_old_to_young_remembered_set::<{ cfg!(test) }>()
            .restore();
    }
}

pub(crate) struct CopyingNurseryTestGuard {
    frame: u64,
    _scanner_guard: ScopedRootScannerRegistryGuard,
    _lock: std::sync::MutexGuard<'static, ()>,
}

pub(super) fn reset_copying_nursery_runtime_test_state() {
    // Restore the adaptive policy to its power-on floor. Tests of mechanisms
    // that require a particular promotion age pin it explicitly with
    // `tenuring::set_survivals_for_test`, so a power-on policy change cannot
    // silently change the mechanism they exercise.
    crate::gc::tenuring::reset_for_test();
    // #7645: the young-pin latch is process-wide and monotone, so one
    // earlier pinning test would otherwise leave every later copying test
    // running the preflight — masking the skip path entirely. Callers hold
    // the copying-nursery isolation lock, so this reset is not racy.
    crate::gc::test_reset_young_pin_latch();
    activate_malloc_registry_for_tests();
    crate::object::test_clear_transition_cache_root();
    crate::object::test_clear_object_cache_roots();
    crate::object::test_clear_class_side_table_roots();
    crate::object::test_clear_arguments_object_roots();
    crate::json::test_clear_parse_roots();
    crate::string::prune_dead_utf16_indexes(&|_| true);
    crate::string::trim_cache::test_clear_trim_cache();
    #[cfg(feature = "regex-engine")]
    crate::regex::perex_cache::clear_for_tests();
    #[cfg(feature = "regex-engine")]
    crate::regex::perex_cache::reset_registration_for_tests();
    crate::os::test_clear_process_event_listeners();
    crate::promise::test_clear_promise_scanner_roots();
    crate::timer::test_clear_all_timer_scanner_roots();
    crate::closure::test_clear_singleton_closure_caches();
    crate::builtins::test_set_console_log_singleton(0);
    crate::geisterhand_registry::test_clear_geisterhand_roots();
    crate::ui_text_registry::test_clear_ui_text_registry_roots();
    #[cfg(feature = "full")]
    {
        let _plugin_registry_guard = crate::plugin::PLUGIN_REGISTRY_TEST_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        crate::plugin::test_clear_plugin_roots();
    }
}

impl CopyingNurseryTestGuard {
    pub(crate) fn new(slot_count: u32) -> Self {
        let lock = copying_nursery_isolation_lock();
        isolate_runtime_layout_pages();
        let scanner_guard = ScopedRootScannerRegistryGuard::new();
        reset_copying_nursery_runtime_test_state();
        reset_shadow_stack();
        reset_global_roots();
        reset_remembered_set();
        super::super::remembered::rebuild_minor_old_to_young_remembered_set::<{ cfg!(test) }>()
            .restore();
        js_gc_write_barriers_emitted(1);
        let frame = js_shadow_frame_push(slot_count);
        Self {
            frame,
            _scanner_guard: scanner_guard,
            _lock: lock,
        }
    }
}

impl Drop for CopyingNurseryTestGuard {
    fn drop(&mut self) {
        js_shadow_frame_pop(self.frame);
        reset_copying_nursery_runtime_test_state();
        reset_shadow_stack();
        reset_global_roots();
        reset_remembered_set();
        super::super::remembered::rebuild_minor_old_to_young_remembered_set::<{ cfg!(test) }>()
            .restore();
        js_gc_write_barriers_emitted(0);
    }
}

pub(crate) struct GcTriggerThresholdTestGuard {
    next_arena_trigger: usize,
    next_malloc_trigger: usize,
    malloc_step: usize,
}

impl GcTriggerThresholdTestGuard {
    pub(crate) fn suppress_automatic_triggers() -> Self {
        let next_arena_trigger = GC_NEXT_TRIGGER_BYTES.with(|trigger| {
            let previous = trigger.get();
            trigger.set(usize::MAX);
            previous
        });
        let next_malloc_trigger = GC_NEXT_MALLOC_TRIGGER.with(|trigger| {
            let previous = trigger.get();
            trigger.set(usize::MAX);
            previous
        });
        let malloc_step = GC_MALLOC_COUNT_STEP.with(|step| step.get());
        Self {
            next_arena_trigger,
            next_malloc_trigger,
            malloc_step,
        }
    }

    pub(super) fn make_malloc_sweep_due(&self) {
        let current = malloc_object_count();
        GC_NEXT_MALLOC_TRIGGER.with(|trigger| trigger.set(current));
    }

    pub(super) fn make_arena_trigger_due(&self) {
        crate::arena::fill_one_young_block();
        // Just-due against the compared quantity (copying capacity: gross arena
        // bytes minus dedicated-leaf capacity), not zero: with debt-proportional assist pacing
        // (`gc_mutator_assist_scaled_work_units`), trigger=0 would read the
        // ENTIRE arena as debt and scale the first assist into a monolithic
        // collection — these tests want "trigger due, collector keeping up"
        // (debt ≈ 1 byte). Pacing-specific tests inflate debt explicitly.
        let just_due = crate::arena::copying_capacity_bytes().saturating_sub(1);
        GC_NEXT_TRIGGER_BYTES.with(|trigger| trigger.set(just_due));
    }
}

impl Drop for GcTriggerThresholdTestGuard {
    fn drop(&mut self) {
        GC_NEXT_TRIGGER_BYTES.with(|trigger| trigger.set(self.next_arena_trigger));
        GC_NEXT_MALLOC_TRIGGER.with(|trigger| trigger.set(self.next_malloc_trigger));
        GC_MALLOC_COUNT_STEP.with(|step| step.set(self.malloc_step));
    }
}

pub(super) fn collect_minor_trace(trigger_kind: GcTriggerKind) -> GcCycleTrace {
    gc_collect_minor_with_trigger(GcTriggerSnapshot {
        kind: trigger_kind,
        steps_before: Some(GcStepSnapshot::current()),
    })
    .trace
    .expect("test requested GC trace capture")
}

pub(super) fn assert_copied_minor_trace(
    trace: &GcCycleTrace,
    eligible: bool,
    fallback_reason: CopiedMinorFallbackReason,
    malloc_sweep_due: bool,
) {
    assert_eq!(trace.copying_nursery.eligible, eligible);
    assert_eq!(trace.copying_nursery.fallback_reason, fallback_reason);
    assert_eq!(trace.copying_nursery.malloc_sweep_due, malloc_sweep_due);
}

/// The minor request was answered by a young collection, not by a full.
#[track_caller]
pub(crate) fn assert_young_collection(trace: &GcCycleTrace) {
    assert!(
        matches!(trace.collection_kind, GcCollectionKind::Minor),
        "the minor request must be answered by a young collection, not by a full"
    );
}

// Tests never set a `PERRY_GC_*` knob through the process environment: it is shared by
// every libtest thread, so a set in one test races every other test's read
// (`PERRY_GC_FORCE_EVACUATE=1` turns in-place promotion off under
// `gc::tests::promote_in_place`'s policy cases, #7946).
//
// Knobs a test needs to move have a PER-THREAD override next to the reader that consults
// them, the shape `barrier_arming`'s `TEST_ARMED_OVERRIDE`, `oldgen_defrag`'s
// `OLD_DEFRAG_TEST_OVERRIDE` and `roots`'s `CONSERVATIVE_STACK_SCAN_OVERRIDE` use. A knob
// whose *parse* or *precedence* is the subject gets a pure function taking the value, the
// way `parse_promote_in_place` does.
pub(super) use crate::gc::knob_overrides::{ForcedEvacuationTestGuard, VerifyEvacuationTestGuard};

static GENERATED_BARRIER_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub(super) struct GeneratedWriteBarrierTestGuard {
    previous: usize,
    _lock: std::sync::MutexGuard<'static, ()>,
}

impl GeneratedWriteBarrierTestGuard {
    pub(super) fn active() -> Self {
        let lock = GENERATED_BARRIER_TEST_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let previous = GENERATED_WRITE_BARRIERS_EMITTED.swap(0, Ordering::AcqRel);
        js_gc_write_barriers_emitted(1);
        Self {
            previous,
            _lock: lock,
        }
    }

    pub(super) fn inactive() -> Self {
        let lock = GENERATED_BARRIER_TEST_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let previous = GENERATED_WRITE_BARRIERS_EMITTED.swap(0, Ordering::AcqRel);
        Self {
            previous,
            _lock: lock,
        }
    }
}

impl Drop for GeneratedWriteBarrierTestGuard {
    fn drop(&mut self) {
        GENERATED_WRITE_BARRIERS_EMITTED.store(self.previous, Ordering::Release);
    }
}

thread_local! {
    static TEST_COPY_ONLY_ROOTS: RefCell<Vec<f64>> = const { RefCell::new(Vec::new()) };
}

fn test_copy_only_root_scanner(mark: &mut dyn FnMut(f64)) {
    TEST_COPY_ONLY_ROOTS.with(|roots| {
        for &value in roots.borrow().iter() {
            mark(value);
        }
    });
}

extern "C" fn test_ffi_copy_only_root_scanner(mark: PerryFfiRootMarker, ctx: *mut c_void) {
    TEST_COPY_ONLY_ROOTS.with(|roots| {
        for &value in roots.borrow().iter() {
            mark(value, ctx);
        }
    });
}

enum TemporaryCopyOnlyRootScannerKind {
    Rust,
    Ffi,
}

pub(super) struct TemporaryCopyOnlyRootScanner {
    previous_rust_len: usize,
    previous_ffi_len: usize,
    previous_roots: Vec<f64>,
}

impl TemporaryCopyOnlyRootScanner {
    pub(super) fn rust_bits(bits: &[u64]) -> Self {
        Self::new(TemporaryCopyOnlyRootScannerKind::Rust, bits)
    }

    pub(super) fn ffi_bits(bits: &[u64]) -> Self {
        Self::new(TemporaryCopyOnlyRootScannerKind::Ffi, bits)
    }

    fn new(kind: TemporaryCopyOnlyRootScannerKind, bits: &[u64]) -> Self {
        let previous_roots = TEST_COPY_ONLY_ROOTS.with(|roots| {
            roots.replace(bits.iter().copied().map(f64::from_bits).collect::<Vec<_>>())
        });
        let previous_rust_len = ROOT_SCANNERS.with(|scanners| {
            let mut scanners = scanners.borrow_mut();
            let previous_rust_len = scanners.len();
            if matches!(kind, TemporaryCopyOnlyRootScannerKind::Rust) {
                scanners.push(test_copy_only_root_scanner);
            }
            previous_rust_len
        });
        let previous_ffi_len = FFI_ROOT_SCANNERS.with(|scanners| {
            let mut scanners = scanners.borrow_mut();
            let previous_ffi_len = scanners.len();
            if matches!(kind, TemporaryCopyOnlyRootScannerKind::Ffi) {
                scanners.push(test_ffi_copy_only_root_scanner);
            }
            previous_ffi_len
        });
        Self {
            previous_rust_len,
            previous_ffi_len,
            previous_roots,
        }
    }
}

impl Drop for TemporaryCopyOnlyRootScanner {
    fn drop(&mut self) {
        ROOT_SCANNERS.with(|scanners| {
            scanners.borrow_mut().truncate(self.previous_rust_len);
        });
        FFI_ROOT_SCANNERS.with(|scanners| {
            scanners.borrow_mut().truncate(self.previous_ffi_len);
        });
        TEST_COPY_ONLY_ROOTS.with(|roots| {
            roots.replace(std::mem::take(&mut self.previous_roots));
        });
    }
}

/// Placement changes can make a subject fit inside the current block. Start it
/// at a nearly full block so its first allocation must reach the slow
/// allocation path (and its trigger check), independently of its footprint.
pub(super) fn prime_current_block_near_full() {
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    for _ in 0..100_000 {
        let _ = young_leaf();
        let state = crate::arena::js_inline_arena_state();
        let remaining = unsafe { (*state).size.saturating_sub((*state).offset) };
        if remaining < 256 {
            return;
        }
    }
    panic!("fixture could not position the current block near its end");
}

pub(super) fn young_leaf() -> usize {
    let id = YOUNG_LEAF_COUNTER.fetch_add(1, Ordering::Relaxed);
    let bytes = format!("young_leaf_{id:x}");
    crate::string::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32) as usize
}

/// A large container is born young (young large storage). A fixture whose
/// subject is an OLD large parent promotes it first: one minor with the cell
/// as a global root flips it old at its unchanged address, as a surviving
/// program object is. Call it before allocating young cells the fixture
/// keeps unrooted.
pub(super) unsafe fn promote_young_large<T>(p: *mut T) -> *mut T {
    let addr = p as usize;
    assert!(
        crate::arena::is_large_storage(addr) && crate::arena::pointer_in_nursery(addr),
        "fixture: a young large cell"
    );
    let mut slot = Box::new(ptr_bits(addr));
    let root: *mut u64 = &mut *slot;
    register_global_root(root);
    let _ = collect_minor_trace(GcTriggerKind::Direct);
    GLOBAL_ROOTS.with(|roots| roots.borrow_mut().retain(|&r| r != root));
    assert_eq!(
        (*slot & POINTER_MASK) as usize,
        addr,
        "promoted at its address"
    );
    assert!(crate::arena::pointer_in_old_gen(addr));
    p
}

pub(super) fn ptr_bits(addr: usize) -> u64 {
    POINTER_TAG | (addr as u64 & POINTER_MASK)
}

pub(super) fn string_bits(addr: usize) -> u64 {
    STRING_TAG | (addr as u64 & POINTER_MASK)
}

pub(super) unsafe fn assert_string_bytes(ptr: *const crate::StringHeader, expected: &[u8]) {
    assert!(!ptr.is_null(), "expected non-null string pointer");
    assert_eq!((*ptr).byte_len as usize, expected.len());
    let data = (ptr as *const u8).add(std::mem::size_of::<crate::StringHeader>());
    let bytes = std::slice::from_raw_parts(data, expected.len());
    assert_eq!(bytes, expected);
}

/// Pages holding a recorded old slot, sorted. The remembered set is per
/// word; page-granular fixtures ask which pages its recorded slots touch.
pub(super) fn recorded_old_slot_pages() -> Vec<usize> {
    let mut cursor = crate::arena::RememberedSlotCursor::new();
    let mut pages = Vec::new();
    while let Some(slot) = cursor.next() {
        pages.push(crate::arena::generation_page_for_addr(slot));
    }
    pages.sort_unstable();
    pages.dedup();
    pages
}

/// Pages the remembered set covers: a recorded slot (bit) or an owner entry
/// (`EXTERNAL_DIRTY_SLOT_PAGES`, e.g. the opaque barrier's parent span).
pub(super) fn remembered_coverage_pages() -> Vec<usize> {
    let mut pages = recorded_old_slot_pages();
    EXTERNAL_DIRTY_SLOT_PAGES.with(|s| pages.extend(s.borrow().keys().copied()));
    pages.sort_unstable();
    pages.dedup();
    pages
}

pub(super) fn remembered_coverage_page_count() -> usize {
    remembered_coverage_pages().len()
}

/// Is `page` covered by a recorded slot or an owner entry?
pub(super) fn old_page_has_recorded_slot(page: usize) -> bool {
    remembered_coverage_pages().contains(&page)
}

/// Drop the recorded slots of one page (a fixture premise: nothing covers it).
pub(super) fn clear_recorded_slots_on_page(page: usize) {
    crate::arena::remembered_range_clear(page << 12, crate::arena::GENERATION_PAGE_SIZE);
}

pub(super) extern "C" fn test_no_capture_singleton_func(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    0.0
}

pub(super) extern "C" fn test_captured_singleton_func(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    0.0
}

/// The body record fixture closures carry: every closure user code can reach
/// has one, and the runtime reads it without a null test.
pub(super) fn test_closure_info() -> *const crate::closure::JsFunctionInfo {
    crate::fn_info!(crate::closure::body_call::native_noop0, 0)
}

pub(super) unsafe fn init_test_closure(ptr: *mut u8) {
    let closure = ptr as *mut crate::closure::ClosureHeader;
    (*closure).info = test_closure_info();
    (*closure).capture_count = 0;
    (*closure).shape_id = crate::closure::shape::function_base_shape(
        crate::closure::shape::FunctionProtoKind::Function,
    );
    (*closure).props = std::ptr::null_mut();
}

pub(super) unsafe fn init_test_closure_with_one_capture(
    ptr: *mut u8,
    capture_bits: u64,
) -> *mut u64 {
    let closure = ptr as *mut crate::closure::ClosureHeader;
    (*closure).info = test_closure_info();
    (*closure).capture_count = 1;
    (*closure).shape_id = crate::closure::shape::function_base_shape(
        crate::closure::shape::FunctionProtoKind::Function,
    );
    (*closure).props = std::ptr::null_mut();
    let capture_slot = ptr.add(std::mem::size_of::<crate::closure::ClosureHeader>()) as *mut u64;
    *capture_slot = capture_bits;
    layout_note_slot(ptr as usize, 0, capture_bits);
    let header = header_from_user_ptr(ptr as *const u8);
    if (*header).gc_flags & GC_FLAG_ARENA == 0 {
        runtime_write_barrier_external_slot(ptr as usize, capture_slot as usize, capture_bits);
    } else {
        runtime_write_barrier_slot(ptr as usize, capture_slot as usize, capture_bits);
    }
    capture_slot
}

#[inline(never)]
pub(super) fn allocate_dead_malloc_churn_headers(per_type: usize) -> Vec<usize> {
    let mut headers = Vec::with_capacity(per_type * 3);
    for _ in 0..per_type {
        let ptr = gc_malloc(32, GC_TYPE_STRING);
        unsafe {
            std::ptr::write_bytes(ptr, 0xA5, 32);
            headers.push(header_from_user_ptr(ptr) as usize);
        }
    }
    for _ in 0..per_type {
        let ptr = gc_malloc(
            std::mem::size_of::<crate::closure::ClosureHeader>(),
            GC_TYPE_CLOSURE,
        );
        unsafe {
            init_test_closure(ptr);
            headers.push(header_from_user_ptr(ptr) as usize);
        }
    }
    for _ in 0..per_type {
        let ptr = gc_malloc(
            std::mem::size_of::<crate::promise::Promise>(),
            GC_TYPE_PROMISE,
        ) as *mut crate::promise::Promise;
        unsafe {
            std::ptr::write(
                ptr,
                crate::promise::Promise {
                    native_pinned: 0,
                    internally_handled: 0,
                    vf_payload: 0,
                    _shape_word_pad: [0; 4],
                    state: crate::promise::PromiseState::Pending,
                    value: 0.0,
                    reason: 0.0,
                    on_fulfilled: std::ptr::null(),
                    on_rejected: std::ptr::null(),
                    next: std::ptr::null_mut(),
                    async_id: 0,
                    trigger_async_id: 0,
                    meta: std::ptr::null_mut(),
                    callback_context: std::ptr::null_mut(),
                },
            );
            headers.push(header_from_user_ptr(ptr as *const u8) as usize);
        }
    }
    headers
}

pub(super) fn tracked_malloc_headers_matching(headers: &[usize]) -> usize {
    MALLOC_STATE.with(|state| {
        let state = state.borrow();
        headers
            .iter()
            .filter(|&&addr| state.objects.iter().any(|&header| header as usize == addr))
            .count()
    })
}

pub(super) unsafe fn alloc_old_test_object(
    field_count: u32,
) -> (*mut crate::object::ObjectHeader, *mut u64) {
    // #8113: the live inline-slot bound lives ONLY in the ShapeId descriptor,
    // so a raw fixture has to publish one or the collector traces zero slots.
    // Mint the id BEFORE the object exists: minting inserts into the shape
    // table and can therefore collect, and this fixture holds no handle on the
    // fresh header.
    // A zero-slot fixture needs no descriptor at all — the derived bound is 0
    // either way — and minting one would perturb the descriptor-count
    // accounting that sibling tests assert on.
    let shape_id = if field_count == 0 {
        LayoutWord(0)
    } else {
        crate::object::shapes::shape_descriptor_ensure(std::ptr::null(), 0, field_count)
            .expect("shape id range exhausted in a test fixture")
    };
    // #10941: a named-property write does not respect "the derived bound is
    // 0". The inline/overflow boundary is
    // `max(object_live_slot_count(obj), INLINE_SLOT_FLOOR)` with a floor of 2,
    // so the first two keys written to a zero-slot fixture store into inline
    // slots 0 and 1 of an object that has none — those two words belong to the
    // NEXT OBJECT. It presents as a wrong read now and a SIGSEGV somewhere
    // unrelated during the next collection. Allocate to the floor; the
    // PUBLISHED bound stays `field_count`, so the collector still traces
    // exactly `field_count` slots and the descriptor-count accounting sibling
    // tests assert on is unchanged.
    let allocated_slots = std::cmp::max(field_count as usize, crate::object::INLINE_SLOT_FLOOR);
    let payload = std::mem::size_of::<crate::object::ObjectHeader>() + allocated_slots * 8;
    let obj = crate::arena::arena_alloc_gc_old_born_tenured(payload, 8, GC_TYPE_OBJECT)
        as *mut crate::object::ObjectHeader;
    (*obj).class_id = 0;
    // The fixture uses an Ordinary ShapeId; mark its newborn store kind
    // before publishing that id, as the production plain-record allocator does.
    crate::object::shapes::store_kind::premark_plain_ordinary(obj);
    (*obj).parent_class_id = shape_id.0;
    (*obj).meta = std::ptr::null_mut();
    let fields =
        (obj as *mut u8).add(std::mem::size_of::<crate::object::ObjectHeader>()) as *mut u64;
    for i in 0..allocated_slots {
        *fields.add(i) = 0;
    }
    (obj, fields)
}

pub(super) unsafe fn alloc_nursery_test_object(
    field_count: u32,
) -> (*mut crate::object::ObjectHeader, *mut u64) {
    // #8113: see `alloc_old_test_object` — mint the descriptor first, then
    // stamp the fresh header with a plain store.
    // A zero-slot fixture needs no descriptor at all — the derived bound is 0
    // either way — and minting one would perturb the descriptor-count
    // accounting that sibling tests assert on.
    let shape_id = if field_count == 0 {
        LayoutWord(0)
    } else {
        crate::object::shapes::shape_descriptor_ensure(std::ptr::null(), 0, field_count)
            .expect("shape id range exhausted in a test fixture")
    };
    // #10941: a named-property write does not respect "the derived bound is
    // 0". The inline/overflow boundary is
    // `max(object_live_slot_count(obj), INLINE_SLOT_FLOOR)` with a floor of 2,
    // so the first two keys written to a zero-slot fixture store into inline
    // slots 0 and 1 of an object that has none — those two words belong to the
    // NEXT OBJECT. It presents as a wrong read now and a SIGSEGV somewhere
    // unrelated during the next collection. Allocate to the floor; the
    // PUBLISHED bound stays `field_count`, so the collector still traces
    // exactly `field_count` slots and the descriptor-count accounting sibling
    // tests assert on is unchanged.
    let allocated_slots = std::cmp::max(field_count as usize, crate::object::INLINE_SLOT_FLOOR);
    let payload = std::mem::size_of::<crate::object::ObjectHeader>() + allocated_slots * 8;
    let obj = crate::arena::arena_alloc_gc(payload, 8, GC_TYPE_OBJECT)
        as *mut crate::object::ObjectHeader;
    (*obj).class_id = 0;
    // The fixture uses an Ordinary ShapeId; mark its newborn store kind
    // before publishing that id, as the production plain-record allocator does.
    crate::object::shapes::store_kind::premark_plain_ordinary(obj);
    (*obj).parent_class_id = shape_id.0;
    (*obj).meta = std::ptr::null_mut();
    let fields =
        (obj as *mut u8).add(std::mem::size_of::<crate::object::ObjectHeader>()) as *mut u64;
    for i in 0..allocated_slots {
        *fields.add(i) = 0;
    }
    (obj, fields)
}

pub(super) unsafe fn init_test_symbol(ptr: *mut u8) {
    let id = YOUNG_LEAF_COUNTER.fetch_add(1, Ordering::Relaxed) as u64;
    let sym = ptr as *mut crate::symbol::SymbolHeader;
    (*sym).magic = crate::symbol::SYMBOL_MAGIC;
    (*sym).registered = 0;
    (*sym).description = std::ptr::null_mut();
    (*sym).id = 0x5A00_0000 | id;
}

pub(super) unsafe fn alloc_nursery_test_symbol() -> usize {
    let ptr = crate::arena::arena_alloc_gc(
        std::mem::size_of::<crate::symbol::SymbolHeader>(),
        std::mem::align_of::<crate::symbol::SymbolHeader>(),
        GC_TYPE_SYMBOL,
    );
    init_test_symbol(ptr);
    ptr as usize
}

pub(super) unsafe fn alloc_old_test_symbol() -> usize {
    let ptr = crate::arena::arena_alloc_gc_old(
        std::mem::size_of::<crate::symbol::SymbolHeader>(),
        std::mem::align_of::<crate::symbol::SymbolHeader>(),
        GC_TYPE_SYMBOL,
    );
    init_test_symbol(ptr);
    ptr as usize
}

pub(super) fn alloc_tracked_test_symbol() -> *mut crate::symbol::SymbolHeader {
    let ptr = gc_malloc(
        std::mem::size_of::<crate::symbol::SymbolHeader>(),
        GC_TYPE_SYMBOL,
    );
    unsafe {
        init_test_symbol(ptr);
    }
    ptr as *mut crate::symbol::SymbolHeader
}

pub(crate) unsafe fn alloc_old_test_array(
    length: u32,
) -> (*mut crate::array::ArrayHeader, *mut u64) {
    let payload = std::mem::size_of::<crate::array::ArrayHeader>() + length as usize * 8;
    let arr = crate::arena::arena_alloc_gc_old_born_tenured(payload, 8, GC_TYPE_ARRAY)
        as *mut crate::array::ArrayHeader;
    (*arr).length = length;
    (*arr).capacity = length;
    (*arr).named = std::ptr::null_mut();
    let elements =
        crate::array::array_elements_ptr(arr as *const crate::array::ArrayHeader) as *mut u64;
    for i in 0..length as usize {
        *elements.add(i) = 0;
    }
    (arr, elements)
}

pub(super) fn old_test_header_and_size(user: usize) -> (*mut GcHeader, usize) {
    let header = unsafe { header_from_user_ptr(user as *const u8) as *mut GcHeader };
    let total = unsafe { (*header).size as usize };
    (header, total)
}

/// Allocate an OLD-generation `MapHeader` for a remembered-set fixture, with a
/// plain zeroed malloc block as its entries buffer (the test owns it; pair
/// with [`retire_old_test_map`]).
///
/// #11362: `arena_alloc_gc_old` reuses swept same-size holes and bump space
/// WITHOUT zeroing, so every header word the fixture does not write carries
/// whatever the previous occupant left there. The old per-file copies of this
/// fixture wrote only `size`/`used`/`capacity`/`entries`, leaving the owned
/// `store` box and the traced `meta` edge as residue from an earlier test. The
/// thread-exit arena drop (`walk_block_maps` → `drop_map_store_at_thread_exit`)
/// then `Box::from_raw`'d that residue — `0x7878…`, an earlier test's `"xxx…"`
/// string bytes — and SIGSEGV'd the whole suite after the test had passed.
pub(super) unsafe fn alloc_old_test_map(
    capacity: u32,
) -> (*mut crate::map::MapHeader, *mut u64, std::alloc::Layout) {
    let map = crate::arena::arena_alloc_gc_old(
        std::mem::size_of::<crate::map::MapHeader>(),
        8,
        GC_TYPE_MAP,
    ) as *mut crate::map::MapHeader;
    let layout = std::alloc::Layout::from_size_align((capacity as usize * 16).max(8), 8)
        .expect("valid map entries layout");
    init_test_map_header(map, std::ptr::null_mut(), capacity);
    crate::map::test_init_owned_map_store(map, capacity);
    let entries = (*map).entries.cast::<u64>();
    (map, entries, layout)
}

/// Initialise EVERY word of a fixture `MapHeader`, as `js_map_alloc` does —
/// never only the fields the test happens to read (#11362). Zeroing the whole
/// payload first is what makes `store` and `meta` null regardless of what the
/// recycled arena bytes held.
pub(super) unsafe fn init_test_map_header(
    map: *mut crate::map::MapHeader,
    entries: *mut u64,
    capacity: u32,
) {
    std::ptr::write_bytes(
        map as *mut u8,
        0,
        std::mem::size_of::<crate::map::MapHeader>(),
    );
    (*map).capacity = capacity;
    (*map).entries = entries as *mut f64;
}

pub(super) unsafe fn retire_old_test_map(
    map: *mut crate::map::MapHeader,
    _entries: *mut u64,
    _layout: std::alloc::Layout,
) {
    crate::map::finalize_map_side_allocation_for_gc(map);
}

/// Charter step 5: re-stamp `obj` with the shape that has its current facts
/// and field representation `rep`. The collector traces an object by its
/// shape: every non-`Any` lane is skipped, every other slot gets the tag test.
/// Returns the new ShapeId.
pub(super) unsafe fn restamp_with_rep(obj: *mut crate::object::ObjectHeader, rep: u64) -> u32 {
    use crate::object::shapes::{
        object_shape_stamp, publish_shape_result, shape_descriptor_ensure_with_rep,
        shape_descriptor_for_word, stamp_object_shape_id_with_carrier_note,
    };
    let d = shape_descriptor_for_word(object_shape_stamp(obj)).expect("live shape");
    let id = publish_shape_result(shape_descriptor_ensure_with_rep(
        d.keys as usize as *const crate::array::ArrayHeader,
        d.logical_key_count,
        d.live_inline_slot_count,
        d.semantic_generation,
        d.object_kind,
        d.hole_count,
        d.proto_id,
        crate::object::shapes::ReceiverFacts::of_descriptor(&d, d.summary),
        rep,
        None,
    ));
    stamp_object_shape_id_with_carrier_note(obj, id);
    id.0
}

/// A field representation with an `F64` lane on each of `slots`.
pub(super) fn f64_lanes(slots: impl IntoIterator<Item = u32>) -> u64 {
    use crate::object::field_rep::{REP_ANY, REP_F64, with_slot_rep};
    slots
        .into_iter()
        .fold(REP_ANY, |rep, slot| with_slot_rep(rep, slot, REP_F64))
}

/// Observe the release precise-root path: verification off for this thread.
pub(super) struct PreciseRootVerificationOff(bool);

impl PreciseRootVerificationOff {
    pub(super) fn new() -> Self {
        Self(PRECISE_ROOT_VERIFICATION.with(|on| on.replace(false)))
    }
}

impl Drop for PreciseRootVerificationOff {
    fn drop(&mut self) {
        PRECISE_ROOT_VERIFICATION.with(|on| on.set(self.0));
    }
}

/// Run the native releases a test's collection queued, as the precise
/// safepoint after a collection does (a collection never runs them itself).
pub(super) fn run_owed_releases() {
    while crate::native_handle::drain_deferred_releases() {}
}

/// Move every live young object out of the young space (tenuring age 1, then
/// minors until no survivor stays young). A budgeted full leaves the young
/// space to the minor (TRIGFULL1, R-YOUNG-OUT), so a fixture whose subject
/// must be judged by the full's own marks makes it old with this first.
/// Raw young addresses are stale afterwards: read them back from their roots.
pub(super) fn promote_young_space_for_tests() {
    let _age = crate::gc::tenuring::set_survivals_for_test(1);
    for _ in 0..4 {
        let _ = gc_collect_minor();
    }
}

/// How many allocated page-heap cells hold an object `keep` accepts; `keep`
/// gets the header and the user address. The page heap has no blocks to walk:
/// this is the population of every object, young and old.
pub(crate) fn count_cells(mut keep: impl FnMut(*const GcHeader, usize) -> bool) -> usize {
    let mut count = 0;
    crate::pheap::for_each_cell(&mut |cell| {
        let header = cell.header as *const GcHeader;
        if keep(header, header as usize + GC_HEADER_SIZE) {
            count += 1;
        }
    });
    count
}

/// The generation of the allocated page-heap cell that holds `addr`; `None`
/// when no allocated cell does (never allocated, or freed by a collection).
pub(crate) fn cell_generation(addr: usize) -> Option<crate::pheap::Gen> {
    crate::pheap::cell_of(addr).map(|cell| cell.generation)
}

/// A collection reached the cell that holds `addr`: the page heap ages a cell
/// in place, so a reached cell is a survivor or old, never new and never free.
pub(crate) fn collection_reached(addr: usize) -> bool {
    matches!(
        cell_generation(addr),
        Some(crate::pheap::Gen::Survivor | crate::pheap::Gen::Old)
    )
}

pub(crate) use crate::gc::testing::{
    Cells as CellWords, collections as collections_run, kept as kept_in_place,
};

/// The old-to-young record of the page heap names the PARENT: a parent that took a
/// reference to a cell that is not old is on the remembered list, and its
/// header carries `pheap::REMEMBERED` while it is.
pub(crate) fn parent_remembered(parent: impl CellWords) -> bool {
    let cells = parent.cells();
    !cells.is_empty()
        && cells.iter().all(|&user| unsafe {
            (*((user - GC_HEADER_SIZE) as *const GcHeader)).gc_flags & crate::pheap::REMEMBERED != 0
        })
}

/// The subject of every old-to-young store test on the page heap: the store
/// left `parent` (an old cell, or a malloc object) remembered, and a young
/// collection, which does not trace old cells from the roots, then reaches the
/// new cell `child` through that record alone. `PHEAP_SABOTAGE=remembered`
/// (the young collection skips the list) turns it red, as does a store done by
/// a raw write.
#[track_caller]
pub(crate) fn assert_remembered_parent_keeps(
    parent: impl CellWords,
    child: impl CellWords,
    what: &str,
) {
    let (parents, children) = (parent.cells(), child.cells());
    assert!(
        !parents.is_empty() && !children.is_empty(),
        "{what}: the fixture names no cell"
    );
    for &p in &parents {
        assert!(
            !crate::pheap::is_young_cell(p),
            "{what}: premise: the parent 0x{p:x} is old or outside the page heap"
        );
    }
    for &c in &children {
        assert!(
            matches!(cell_generation(c), Some(crate::pheap::Gen::New)),
            "{what}: premise: the child 0x{c:x} is a new cell before the collection"
        );
    }
    assert!(
        parent_remembered(&parents),
        "{what}: the store did not remember its old parent"
    );
    {
        let _no_stack = ConservativeScanDisabledGuard::new();
        let _ = gc_collect_minor();
    }
    for &c in &children {
        assert!(
            collection_reached(c),
            "{what}: the young collection did not reach the child 0x{c:x} of a remembered parent"
        );
    }
}

/// The negative of the store tests: this store owes no record, so `parent` is
/// not on the remembered list.
#[track_caller]
pub(crate) fn assert_parent_not_remembered(parent: impl CellWords, what: &str) {
    assert!(
        !parent_remembered(parent),
        "{what}: a store that owes no record remembered its parent"
    );
}

/// A minor request on the page heap, judged by the precise roots alone (a
/// stale stack word must not decide whether a weak target is dead): one young
/// collection. Fails when the request was answered by a full (young
/// collections off, a malloc sweep due, barriers off).
#[track_caller]
pub(crate) fn young_collection_trace() -> GcCycleTrace {
    let trace = {
        let _no_stack = ConservativeScanDisabledGuard::new();
        collect_minor_trace(GcTriggerKind::Direct)
    };
    assert_young_collection(&trace);
    trace
}

/// A minor request the page heap answers with a full collection (barriers
/// off, or a malloc sweep due: a young collection sweeps no malloc object),
/// judged by the precise roots alone.
#[track_caller]
pub(crate) fn minor_request_answered_by_full_trace() -> GcCycleTrace {
    let trace = {
        let _no_stack = ConservativeScanDisabledGuard::new();
        collect_minor_trace(GcTriggerKind::Direct)
    };
    assert!(
        matches!(trace.collection_kind, GcCollectionKind::Full),
        "this minor request must be answered by a full collection"
    );
    trace
}

/// A full collection judged by the precise roots alone.
pub(crate) fn full_collection_precise() {
    let _no_stack = ConservativeScanDisabledGuard::new();
    gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(GcTriggerKind::Direct));
}

/// Arms a young collection inside the next birth. The open runs are closed (a
/// birth served from one asks nothing), the arena trigger is made due, and the
/// nursery budget is spent (a no-collect birth is refused and falls back to
/// its collecting entry).
pub(super) fn arm_birth_collection(triggers: &GcTriggerThresholdTestGuard) {
    crate::pheap::retire_all();
    triggers.make_arena_trigger_due();
    crate::pheap::set_young_budget(0);
}

/// A young large cell made old where it is: a cell is old after it survived two
/// young collections.
pub(super) unsafe fn age_young_large<T>(p: *mut T) -> *mut T {
    let addr = p as usize;
    assert!(
        crate::arena::is_large_storage(addr) && crate::arena::pointer_in_nursery(addr),
        "fixture: a young large cell"
    );
    let mut slot = Box::new(ptr_bits(addr));
    let root: *mut u64 = &mut *slot;
    register_global_root(root);
    let _ = collect_minor_trace(GcTriggerKind::Direct);
    let _ = collect_minor_trace(GcTriggerKind::Direct);
    GLOBAL_ROOTS.with(|roots| roots.borrow_mut().retain(|&r| r != root));
    assert_eq!((*slot & POINTER_MASK) as usize, addr, "aged at its address");
    assert_eq!(
        cell_generation(addr),
        Some(crate::pheap::Gen::Old),
        "fixture: old before the subject step"
    );
    p
}
