use super::WEAK_HOLDERS;

/// Record `record`'s job as a weak pass that found its target dead would:
/// the cell becomes `Queued` and its registry is recorded under `domain`.
fn seed_recorded_cell(
    registry: f64,
    record: f64,
    domain: Option<crate::async_context::JobDomainToken>,
) {
    use super::*;
    let record_ptr = js_nanbox_get_pointer(record) as *mut ObjectHeader;
    unsafe {
        write_object_field_bits_raw(
            record_ptr,
            FINREG_RECORD_STATE_FIELD,
            FinregCellState::Queued.bits(),
        );
    }
    record_registry_job(registry, domain);
}

#[test]
fn cancellation_releases_finalization_records_without_delivering_cleanup_callbacks() {
    use super::*;
    let _nursery = crate::gc::CopyingNurseryTestGuard::new(0);
    let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    crate::gc::gc_init();
    extern "C" fn forbidden(
        _: *const crate::closure::ClosureHeader,
        _: crate::closure::JsThis,
        _: f64,
    ) -> f64 {
        panic!("cancelled finalization callback ran");
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let callback = scope.root_raw_mut_ptr(crate::closure::js_closure_alloc(
        crate::fn_info!(forbidden, 1),
        0,
    ));
    let callback = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(
        callback.get_raw_mut_ptr::<crate::closure::ClosureHeader>() as i64,
    ));
    let registry = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(js_finreg_new(
        callback.get_nanbox_f64(),
    ) as i64));
    let owner = crate::async_context::job_domain::JobDomain::new();
    // The targets stay alive: only the seeded records are pending.
    let mut targets = crate::gc::RootedSlice::new();
    for held in [41.0, 42.0] {
        let target = scope
            .root_raw_mut_ptr(crate::object::js_object_alloc(0, 0))
            .held(&mut targets);
        js_finreg_register(
            registry.get_nanbox_f64(),
            crate::value::js_nanbox_pointer(target.get_raw_mut_ptr::<ObjectHeader>() as i64),
            held,
            f64::from_bits(TAG_UNDEFINED),
        );
        let reg = js_nanbox_get_pointer(registry.get_nanbox_f64()) as *mut ObjectHeader;
        let entries = unsafe { object_field_bits(reg, FINREG_ENTRIES_FIELD) };
        let entries = (entries & POINTER_MASK) as *mut ArrayHeader;
        let record = js_array_get_f64(entries, js_array_length(entries) - 1);
        seed_recorded_cell(registry.get_nanbox_f64(), record, Some(owner.token()));
    }
    // One job per registry: both cells ride on it.
    assert_eq!(pending_finalization_jobs_count(), 1);
    let before = registry.get_nanbox_f64().to_bits();
    crate::gc::gc_collect_minor();
    assert!(
        crate::gc::kept_in_place(before, registry.get_nanbox_f64().to_bits()),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    owner.cancel();
    discard_cancelled_finalization_jobs();
    assert_eq!(pending_finalization_jobs_count(), 0);
    let reg = js_nanbox_get_pointer(registry.get_nanbox_f64()) as *mut ObjectHeader;
    let entries = unsafe { object_field_bits(reg, FINREG_ENTRIES_FIELD) };
    assert_eq!(
        js_array_length((entries & POINTER_MASK) as *mut ArrayHeader),
        0
    );
    assert_eq!(queue_pending_finalization_callbacks_after_gc(), 0);
    crate::promise::microtasks::js_promise_run_microtasks_checkpoint();
}

thread_local! {
    static WEAK_ENTRY_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static FULL_WEAK_PROCESSING_WORK_UNITS: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
    /// #7900: how many white objects the weak-READ barrier actually shaded.
    /// Tests assert this is non-zero so a green run cannot mean "the read
    /// happened to return an already-marked target" (CLAUDE.md: a gate must
    /// assert its subject was live).
    static WEAK_READ_BARRIER_SHADES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub(crate) fn weak_read_barrier_shades() -> usize {
    WEAK_READ_BARRIER_SHADES.with(std::cell::Cell::get)
}

pub(crate) fn reset_weak_read_barrier_shades() {
    WEAK_READ_BARRIER_SHADES.with(|shades| shades.set(0));
}

pub(crate) fn note_weak_read_barrier_shade() {
    WEAK_READ_BARRIER_SHADES.with(|shades| shades.set(shades.get().saturating_add(1)));
}

pub(crate) fn full_weak_processing_work_units() -> usize {
    FULL_WEAK_PROCESSING_WORK_UNITS.with(std::cell::Cell::get)
}

pub(crate) fn reset_full_weak_processing_work_units() {
    FULL_WEAK_PROCESSING_WORK_UNITS.with(|units| units.set(0));
}

pub(crate) fn note_full_weak_processing_work_unit() {
    FULL_WEAK_PROCESSING_WORK_UNITS.with(|units| units.set(units.get().saturating_add(1)));
}

pub(crate) fn clear_weak_holders() {
    WEAK_HOLDERS.with(|holders| holders.borrow_mut().clear());
}

pub(crate) fn weak_holder_addresses() -> Vec<usize> {
    let mut addresses =
        WEAK_HOLDERS.with(|holders| holders.borrow().iter().copied().collect::<Vec<_>>());
    addresses.sort_unstable();
    addresses
}

/// `js_weakref_new` without the `%WeakRef.prototype%` read: a WeakRef holder
/// for a fixture that must not touch globalThis, whose first touch births every
/// intrinsic family (`function_birth_satb.rs` needs Function unborn).
pub(crate) fn weakref_without_realm(target: f64) -> *mut crate::object::ObjectHeader {
    use super::*;
    let scope = crate::gc::RuntimeHandleScope::new();
    let target_handle = scope.root_nanbox_f64(target);
    let obj = scope.root_raw_mut_ptr(js_object_alloc(CLASS_ID_WEAKREF, 0));
    obj.with_mut_ptr::<ObjectHeader, _>(|obj| unsafe {
        define_internal_slot(
            obj,
            &crate::object::runtime_layouts::NP_SYMBOL_WEAK_REF_TARGET,
            target_handle.get_nanbox_u64(),
        );
    });
    obj.with_mut_ptr(|obj| weak_holder_register(obj));
    obj.with_mut_ptr(|obj| obj)
}

pub(crate) fn register_weak_holder_address(addr: usize) {
    WEAK_HOLDERS.with(|holders| {
        holders.borrow_mut().insert(addr);
    });
}

pub(crate) fn note_weak_entry_visit() {
    WEAK_ENTRY_VISITS.with(|visits| visits.set(visits.get() + 1));
}

pub(crate) fn reset_weak_entry_visits() {
    WEAK_ENTRY_VISITS.with(|visits| visits.set(0));
}

pub(crate) fn weak_entry_visits() -> usize {
    WEAK_ENTRY_VISITS.with(std::cell::Cell::get)
}

pub(crate) fn weak_entry_extent(map: f64) -> u32 {
    unsafe {
        let map = super::js_nanbox_get_pointer(map) as *mut super::ObjectHeader;
        let store = super::storage::owned_storage(map);
        if store.is_null() { 0 } else { (*store).len }
    }
}

pub(crate) fn reserve_weak_storage_for_tests(map: f64, capacity: u32) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let map = scope.root_nanbox_f64(map);
    loop {
        unsafe {
            let owner =
                super::js_nanbox_get_pointer(map.get_nanbox_f64()) as *mut super::ObjectHeader;
            let table = super::storage::owned_storage(owner);
            if !table.is_null() && (*table).capacity >= capacity {
                break;
            }
            super::storage::grow(&map);
        }
    }
}

#[test]
fn empty_checkpoint_delivers_recorded_finalization_job() {
    let result = std::thread::spawn(|| {
        use super::*;
        use std::sync::atomic::{AtomicU64, Ordering};
        static DELIVERED: AtomicU64 = AtomicU64::new(0);
        extern "C" fn cleanup(
            _: *const crate::closure::ClosureHeader,
            _this: crate::closure::JsThis,
            held: f64,
        ) -> f64 {
            DELIVERED.store(held.to_bits(), Ordering::Relaxed);
            0.0
        }
        crate::gc::js_gc_init();
        let closure =
            crate::closure::js_closure_alloc(crate::fn_info!(cleanup, 1; with_declared(1)), 0);
        let scope = crate::gc::RuntimeHandleScope::new();
        let callback = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(closure as i64));
        let registry = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(js_finreg_new(
            callback.get_nanbox_f64(),
        ) as i64));
        let target = crate::object::js_object_alloc(0, 0);
        js_finreg_register(
            registry.get_nanbox_f64(),
            crate::value::js_nanbox_pointer(target as i64),
            41.0,
            f64::from_bits(TAG_UNDEFINED),
        );
        // Seed the post-collection delivery boundary with a real registry
        // record. Collection/weak liveness itself is covered by the weak-GC
        // tests; here no Promise or nextTick has been queued yet.
        let registry_ptr = js_nanbox_get_pointer(registry.get_nanbox_f64()) as *mut ObjectHeader;
        let entries = unsafe { object_field_bits(registry_ptr, FINREG_ENTRIES_FIELD) };
        let record = js_array_get_f64((entries & POINTER_MASK) as *mut ArrayHeader, 0);
        let owner = crate::async_context::job_domain::JobDomain::new();
        let sibling = crate::async_context::job_domain::JobDomain::new();
        seed_recorded_cell(registry.get_nanbox_f64(), record, Some(owner.token()));
        assert!(!crate::promise::microtasks::empty_checkpoint_eligible_for_test());
        sibling.run(|| {
            assert!(!eligible_finalization_jobs_pending());
            crate::promise::microtasks::js_promise_run_microtasks_checkpoint();
            assert_eq!(DELIVERED.load(Ordering::Relaxed), 0);
            assert_eq!(pending_finalization_jobs_count(), 1);
        });
        owner.run(|| {
            assert!(eligible_finalization_jobs_pending());
            assert!(crate::promise::js_promise_run_microtasks_event_loop() > 0);
        });
        assert_eq!(DELIVERED.load(Ordering::Relaxed), 41.0f64.to_bits());
        assert_eq!(pending_finalization_jobs_count(), 0);
    })
    .join();
    // `js_gc_init` disables the process-wide class-field inline gate in test
    // builds; the spawned thread does not isolate that, so restore it.

    result.unwrap();
}

/// The cell state of every record in `registry`'s array, in array order.
pub(crate) fn finreg_cell_states(registry: f64) -> Vec<super::FinregCellState> {
    let reg = super::js_nanbox_get_pointer(registry) as *mut super::ObjectHeader;
    let entries = super::finreg_entries_array(reg);
    if entries.is_null() {
        return Vec::new();
    }
    (0..super::js_array_length(entries))
        .map(|i| {
            let record = super::js_array_get_f64(entries, i);
            let record = (record.to_bits() & super::POINTER_MASK) as *mut super::ObjectHeader;
            unsafe { super::finreg_cell_state(record) }
        })
        .collect()
}

/// The value word of `registry`'s array slot: changes exactly when the array
/// is rebuilt (or a push reallocates it).
pub(crate) fn finreg_cells_word(registry: f64) -> u64 {
    let reg = super::js_nanbox_get_pointer(registry) as *mut super::ObjectHeader;
    unsafe { super::object_field_bits(reg, super::FINREG_ENTRIES_FIELD) }
}

/// The unregister token the `index`th record of `registry`'s array still holds.
pub(crate) fn finreg_cell_token_bits(registry: f64, index: u32) -> u64 {
    let reg = super::js_nanbox_get_pointer(registry) as *mut super::ObjectHeader;
    let entries = super::finreg_entries_array(reg);
    let record = super::js_array_get_f64(entries, index);
    let record = (record.to_bits() & super::POINTER_MASK) as *mut super::ObjectHeader;
    unsafe { super::object_field_bits(record, super::FINREG_RECORD_TOKEN_FIELD) }
}

/// The target the `index`th record of `registry`'s array still holds.
pub(crate) fn finreg_cell_target_bits(registry: f64, index: u32) -> u64 {
    let reg = super::js_nanbox_get_pointer(registry) as *mut super::ObjectHeader;
    let entries = super::finreg_entries_array(reg);
    let record = super::js_array_get_f64(entries, index);
    let record = (record.to_bits() & super::POINTER_MASK) as *mut super::ObjectHeader;
    unsafe { super::object_field_bits(record, super::FINREG_RECORD_TARGET_FIELD) }
}

/// Point the WeakRef `holder` at `target`: the state of a tenured WeakRef
/// whose array grew, so that its slot names an array younger than itself.
pub(crate) fn set_weakref_target(holder: *mut super::ObjectHeader, target: u64) {
    unsafe { super::write_object_field_bits_raw(holder, super::WEAKREF_TARGET_FIELD, target) }
}

/// Entries of `map`'s weak table whose key is still set.
pub(crate) fn weak_occupied_entries(map: f64) -> u32 {
    unsafe {
        let map = super::js_nanbox_get_pointer(map) as *mut super::ObjectHeader;
        let store = super::storage::owned_storage(map);
        if store.is_null() {
            return 0;
        }
        (0..(*store).len)
            .filter(|&i| (*(*store).entries().add(i as usize)).key != super::TAG_UNDEFINED)
            .count() as u32
    }
}

/// The held value the `index`th record of `registry`'s array still holds.
pub(crate) fn finreg_cell_held_bits(registry: f64, index: u32) -> u64 {
    let reg = super::js_nanbox_get_pointer(registry) as *mut super::ObjectHeader;
    let entries = super::finreg_entries_array(reg);
    let record = super::js_array_get_f64(entries, index);
    let record = (record.to_bits() & super::POINTER_MASK) as *mut super::ObjectHeader;
    unsafe { super::object_field_bits(record, super::FINREG_RECORD_HELD_FIELD) }
}

/// The key words of the live entries, read without the weak read barrier.
pub(crate) fn raw_entry_keys(obj: *const crate::ObjectHeader) -> Vec<u64> {
    unsafe {
        let store = super::storage::owned_storage(obj);
        if store.is_null() {
            return Vec::new();
        }
        (0..(*store).len)
            .map(|i| (*(*store).entries().add(i as usize)).key)
            .filter(|&key| key != crate::value::TAG_UNDEFINED)
            .collect()
    }
}

/// The value word of `key`'s entry, read without the weak read barrier that
/// `weak_collection_entries` runs: a look at a word must not mark its cell.
pub(crate) fn raw_entry_value(obj: *const crate::ObjectHeader, key: u64) -> Option<u64> {
    unsafe {
        let store = super::storage::owned_storage(obj);
        if store.is_null() {
            return None;
        }
        (0..(*store).len)
            .map(|i| &*(*store).entries().add(i as usize))
            .find(|entry| entry.key == key)
            .map(|entry| entry.value)
    }
}

/// Take the oldest recorded cleanup job off the list, as its delivery does.
pub(crate) fn take_recorded_registry() -> Option<u64> {
    super::PENDING_FINALIZATION_JOBS
        .with(|jobs| jobs.borrow_mut().pop_front())
        .map(|job| job.registry.to_bits())
}
