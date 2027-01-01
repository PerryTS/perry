//! Runtime witnesses for CALLBACK-DESIGN T1–T12. Tiny C-shaped calls keep the
//! runtime contract independent of the later sqlite/net conversion lanes.
use super::super::*;
use super::support::*;
use crate::native_payload::{
    self as np, CallEnd, CloseOutcome, NativePayloadFamily, OwnerLink, PayloadMiss,
};
use crate::value::TAG_UNDEFINED;
use std::sync::atomic::{AtomicUsize, Ordering};

per_test_global! {
    static DROPS: AtomicUsize = AtomicUsize::new(0);
}
per_test_global! {
    static CALLS: AtomicUsize = AtomicUsize::new(0);
}
per_test_global! {
    static FINAL_JS: AtomicUsize = AtomicUsize::new(0);
}

#[derive(Default)]
struct Probe {
    link: Option<OwnerLink>,
    worker_observations: Option<std::sync::Arc<[AtomicUsize; 2]>>,
}
/// A fixture whose drop reports to shared counters.
impl crate::native_payload::Payload for Probe {
    const RELEASE: crate::native_payload::ReleaseKind = crate::native_payload::ReleaseKind::Foreign;
}
impl Drop for Probe {
    fn drop(&mut self) {
        DROPS.fetch_add(1, Ordering::SeqCst);
        let mut final_js = false;
        if let Some(link) = self.link {
            // Simulate a C xFinal called by native resource destruction.
            if unsafe { np::link_owner(link) }.is_some() {
                FINAL_JS.fetch_add(1, Ordering::SeqCst);
                final_js = true;
            }
        }
        if let Some(observations) = &self.worker_observations {
            observations[0].fetch_add(1, Ordering::SeqCst);
            if final_js {
                observations[1].fetch_add(1, Ordering::SeqCst);
            }
        }
    }
}
fn install(_: &mut np::PayloadPrototype) {}
static FAMILY: NativePayloadFamily = NativePayloadFamily {
    class_id: crate::native_class_ids::CRYPTO_HASH,
    name: "CallbackProbe",
    constructor_export: None,
    constructor_length: 0,
    links_owner: true,
    install_prototype: install,
};
struct Reset;
impl Reset {
    fn new() -> Self {
        np::reset_payload_prototypes_for_tests();
        gc_register_mutable_root_scanner(np::scan_payload_prototype_roots_mut);
        register_runtime_handle_root_scanner_for_tests();
        gc_register_named_mutable_root_scanner(
            "shape_table",
            crate::object::shapes::scan_shape_table_rekey_mut,
        );
        gc_register_named_mutable_root_scanner(
            "pinned",
            crate::gc::pin::scan_pinned_object_roots_mut,
        );
        DROPS.store(0, Ordering::SeqCst);
        CALLS.store(0, Ordering::SeqCst);
        FINAL_JS.store(0, Ordering::SeqCst);
        Self
    }
}
impl Drop for Reset {
    fn drop(&mut self) {
        np::reset_payload_prototypes_for_tests();
    }
}
fn owner() -> f64 {
    np::alloc(&FAMILY, Probe::default(), 0, &[])
}
fn cell(link: OwnerLink) -> *mut crate::native_handle::NativeHandleHeader {
    link.as_raw() as *mut crate::native_handle::NativeHandleHeader
}
fn full() {
    // Manual GC uses complete precise roots and skips register-conservative
    // block persistence. Direct automatic cycles may retain unrooted neighbors
    // of a live prototype; that must not mask a missing trace in these tests.
    let before = crate::gc::block_persist_force_mark_count();
    gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(GcTriggerKind::Manual));
    run_owed_releases();
    assert_eq!(crate::gc::block_persist_force_mark_count(), before);
}

fn closure(info: *const crate::closure::JsFunctionInfo) -> f64 {
    crate::value::js_nanbox_pointer(crate::closure::js_closure_alloc(info, 0) as i64)
}
extern "C" fn throws(
    _: *const crate::closure::ClosureHeader,
    _: crate::closure::JsThis,
    err: f64,
) -> f64 {
    CALLS.fetch_add(1, Ordering::SeqCst);
    crate::exception::test_throw(err)
}
extern "C" fn returns(_: *const crate::closure::ClosureHeader, _: crate::closure::JsThis) -> f64 {
    CALLS.fetch_add(1, Ordering::SeqCst);
    19.0
}

#[test]
fn t1_owner_moves_during_native_call() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _reset = Reset::new();
    let _trigger = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let value = owner();
    js_shadow_slot_set(0, value.to_bits());
    let link = np::owner_link(value, &FAMILY).unwrap();
    let mut sites = np::CallbackSites::new();
    let userdata = sites.site(link, 7);
    for i in 0..4096 {
        sites.site(link, i);
    }
    let site = unsafe { &*(userdata as *const np::CallbackSite) };
    assert_eq!(site.index, 7, "growing sites must preserve C userdata");
    assert_eq!(site.link, link);
    let guard = np::enter(value, &FAMILY).unwrap();
    collect_minor_trace(GcTriggerKind::MallocCount);
    let moved = f64::from_bits(js_shadow_slot_get(0));
    assert!(
        crate::gc::kept_in_place(value.to_bits(), moved.to_bits()),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert_eq!(
        unsafe { np::link_owner(link) }.unwrap().to_bits(),
        moved.to_bits()
    );
    assert_eq!(guard.finish(), Ok(()));
    assert_eq!(unsafe { (*cell(link)).busy }, 0);
}

#[test]
fn t2_cell_ref_keeps_owner_and_callback_through_full_gc() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _reset = Reset::new();
    let _no_stack = ConservativeScanDisabledGuard::new();
    let (link, owner_addr) = {
        let scope = RuntimeHandleScope::new();
        let value = scope.root_nanbox_f64(owner());
        let callback = closure(crate::fn_info!(returns, 0));
        np::set_callback(value.get_nanbox_f64(), &FAMILY, 127, callback);
        let link = np::owner_link(value.get_nanbox_f64(), &FAMILY).unwrap();
        unsafe {
            np::link_ref(link);
            np::link_ref(link);
        }
        let owner_addr = (value.get_nanbox_f64().to_bits() & POINTER_MASK) as usize;
        (link, owner_addr)
    };
    // Prove marking itself reaches the owner. Reading stale-but-not-reused
    // bytes after a sweep would otherwise let a missing mark look green.
    clear_marks();
    clear_mark_seeds();
    let valid_ptrs = ValidPointerSet::new();
    mark_mutable_registered_roots(&valid_ptrs);
    drain_incremental_mark_barrier_seeds(&valid_ptrs);
    assert_ne!(
        unsafe { crate::gc::mark_state::flags(header_from_user_ptr(owner_addr as *const u8)) }
            & GC_FLAG_MARKED,
        0,
        "a ref'ed cell must mark its otherwise unreferenced owner"
    );
    clear_marks();
    clear_mark_seeds();
    full();
    assert_eq!(
        DROPS.load(Ordering::SeqCst),
        0,
        "the pinned cell must trace its owner"
    );
    // A missing mark can leave an apparently valid stale owner word. Prove its
    // allocation survived before reading it.
    let value = unsafe { np::link_owner(link) }.unwrap();
    {
        let scope = RuntimeHandleScope::new();
        let value = scope.root_nanbox_f64(value);
        let array = np::callbacks(value.get_nanbox_f64(), &FAMILY);
        let cb = crate::array::js_array_get_f64(
            (array.to_bits() & POINTER_MASK) as *const crate::array::ArrayHeader,
            127,
        );
        let guard = np::enter(value.get_nanbox_f64(), &FAMILY).unwrap();
        assert_eq!(
            unsafe {
                np::call_from_native(
                    value.get_nanbox_f64(),
                    cb,
                    f64::from_bits(TAG_UNDEFINED),
                    &[],
                )
            },
            Ok(19.0)
        );
        assert_eq!(guard.finish(), Ok(()));
        unsafe {
            np::link_unref(link);
        }
    }
    full();
    assert_eq!(DROPS.load(Ordering::SeqCst), 0, "one ref still remains");
    unsafe {
        np::link_unref(link);
    }
    full();
    assert_eq!(
        DROPS.load(Ordering::SeqCst),
        1,
        "last unref releases the cycle"
    );
}

#[test]
fn t3_owner_store_has_a_remembered_barrier() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _reset = Reset::new();
    let _trigger = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _no_stack = ConservativeScanDisabledGuard::new();
    // No root names the young owner: the payload cell's owner word is its only
    // edge, and the cell is outside the young space, so a young collection
    // follows that word only if the store remembered the cell.
    let value = owner();
    let link = np::owner_link(value, &FAMILY).unwrap();
    let owner_addr = (value.to_bits() & POINTER_MASK) as usize;
    assert!(
        matches!(cell_generation(owner_addr), Some(crate::pheap::Gen::New)),
        "premise: the owner is new before the collection"
    );
    let _ = gc_collect_minor();
    assert!(
        collection_reached(owner_addr),
        "malloc -> young owner must be remembered: the young collection freed the owner"
    );
    assert_eq!(
        unsafe { np::link_owner(link) }.unwrap().to_bits(),
        value.to_bits()
    );
}

#[test]
fn t4_t5_throw_identity_first_throw_wins_and_c_returns() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _reset = Reset::new();
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(owner());
    let cb = scope.root_nanbox_f64(closure(crate::fn_info!(throws, 1)));
    let err = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 0));
    let err_value = err.with_mut_ptr::<crate::object::ObjectHeader, _>(|p| {
        crate::value::js_nanbox_pointer(p as i64)
    });
    let link = np::owner_link(value.get_nanbox_f64(), &FAMILY).unwrap();
    let handles = crate::gc::runtime_handle_stack_len();
    let guard = np::enter(value.get_nanbox_f64(), &FAMILY).unwrap();
    let returned = crate::exception::catch_js_throw(|| unsafe {
        assert_eq!(
            np::call_from_native(
                value.get_nanbox_f64(),
                cb.get_nanbox_f64(),
                f64::from_bits(TAG_UNDEFINED),
                &[err_value]
            ),
            Err(crate::native_payload::CallRefused)
        );
        assert_eq!(
            np::call_from_native(
                value.get_nanbox_f64(),
                cb.get_nanbox_f64(),
                f64::from_bits(TAG_UNDEFINED),
                &[87.0]
            ),
            Err(crate::native_payload::CallRefused)
        );
        true // C regained control, including after the second callback.
    });
    assert_eq!(returned, Ok(true), "throw must never cross C");
    assert_eq!(CALLS.load(Ordering::SeqCst), 1);
    assert_eq!(thrown(guard.finish()).to_bits(), err_value.to_bits());
    assert_eq!(crate::gc::runtime_handle_stack_len(), handles);
    assert_eq!(unsafe { (*cell(link)).busy }, 0);
    let guard = np::enter(value.get_nanbox_f64(), &FAMILY).unwrap();
    let cb = closure(crate::fn_info!(returns, 0));
    assert_eq!(
        unsafe {
            np::call_from_native(
                value.get_nanbox_f64(),
                cb,
                f64::from_bits(TAG_UNDEFINED),
                &[],
            )
        },
        Ok(19.0)
    );
    assert_eq!(
        guard.finish(),
        Ok(()),
        "owner is reusable after consuming the throw"
    );
}

#[test]
fn t4_native_validation_parks_typeerror_without_a_throw() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _reset = Reset::new();
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(owner());
    let guard = np::enter(value.get_nanbox_f64(), &FAMILY).unwrap();
    let message =
        crate::string::js_string_from_bytes(b"callback must return an integer".as_ptr(), 31);
    let error = scope.root_raw_mut_ptr(crate::error::js_typeerror_new(message));
    let error_bits = error.with_mut_ptr::<crate::error::ErrorHeader, _>(|p| {
        crate::value::js_nanbox_pointer(p as i64)
    });
    assert_eq!(
        np::set_pending_exception(value.get_nanbox_f64(), error_bits),
        Ok(())
    );
    assert_eq!(
        np::set_pending_exception(value.get_nanbox_f64(), 99.0),
        Err(crate::native_payload::CallRefused)
    );
    assert_eq!(thrown(guard.finish()).to_bits(), error_bits.to_bits());
}

#[test]
fn t6_t11_finalization_callbacks_stay_out_of_js() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _reset = Reset::new();
    let _no_stack = ConservativeScanDisabledGuard::new();
    let value = owner();
    let link = np::owner_link(value, &FAMILY).unwrap();
    unsafe {
        np::payload_mut::<Probe>(value, &FAMILY).unwrap().link = Some(link);
    }
    assert_eq!(np::close(value, &FAMILY), CloseOutcome::Closed);
    assert_eq!(unsafe { np::link_owner(link) }, None);
    assert_eq!(FINAL_JS.load(Ordering::SeqCst), 0);
    let value = owner();
    let link = np::owner_link(value, &FAMILY).unwrap();
    unsafe {
        np::payload_mut::<Probe>(value, &FAMILY).unwrap().link = Some(link);
    }
    full(); // owner and cell die together; drop must not dereference the owner.
    assert_eq!(DROPS.load(Ordering::SeqCst), 2);
    assert_eq!(FINAL_JS.load(Ordering::SeqCst), 0);
    // Exercise the actual worker cell teardown entry without destroying the
    // test harness's unrelated TLS roots.
    let value = owner();
    let link = np::owner_link(value, &FAMILY).unwrap();
    unsafe {
        np::payload_mut::<Probe>(value, &FAMILY).unwrap().link = Some(link);
        crate::native_handle::finalize_native_handle_at_teardown(cell(link));
    }
    assert_eq!(DROPS.load(Ordering::SeqCst), 3);
    assert_eq!(FINAL_JS.load(Ordering::SeqCst), 0);
    // The worker's payload owns its observations, so TLS teardown can report
    // to this test without turning the per-thread sinks into shared globals.
    let observations = std::sync::Arc::new([AtomicUsize::new(0), AtomicUsize::new(0)]);
    let worker_observations = observations.clone();
    std::thread::spawn(move || {
        let value = np::alloc(
            &FAMILY,
            Probe {
                worker_observations: Some(worker_observations),
                ..Default::default()
            },
            0,
            &[],
        );
        let link = np::owner_link(value, &FAMILY).unwrap();
        unsafe {
            np::payload_mut::<Probe>(value, &FAMILY).unwrap().link = Some(link);
        }
        // Leave the payload open: the thread's end point owns cleanup.
        crate::native_handle::release_thread_handles();
    })
    .join()
    .unwrap();
    assert_eq!(DROPS.load(Ordering::SeqCst), 3);
    assert_eq!(observations[0].load(Ordering::SeqCst), 1);
    assert_eq!(observations[1].load(Ordering::SeqCst), 0);
    assert_eq!(FINAL_JS.load(Ordering::SeqCst), 0);
}

#[test]
fn t7_t8_close_defers_until_reentrant_calls_return() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _reset = Reset::new();
    let value = owner();
    let link = np::owner_link(value, &FAMILY).unwrap();
    let outer = np::enter(value, &FAMILY).unwrap();
    let inner = np::enter(value, &FAMILY).unwrap();
    assert_eq!(unsafe { (*cell(link)).busy }, 2);
    assert_eq!(np::close(value, &FAMILY), CloseOutcome::Deferred);
    assert_eq!(
        unsafe { np::payload_mut::<Probe>(value, &FAMILY) }.err(),
        Some(PayloadMiss::Closed)
    );
    assert_eq!(unsafe { np::link_owner(link) }, None);
    assert_eq!(np::close(value, &FAMILY), CloseOutcome::AlreadyClosed);
    assert_eq!(DROPS.load(Ordering::SeqCst), 0);
    assert_eq!(inner.finish(), Err(CallEnd::Closed));
    assert_eq!(DROPS.load(Ordering::SeqCst), 0);
    assert_eq!(outer.finish(), Err(CallEnd::Closed));
    assert_eq!(DROPS.load(Ordering::SeqCst), 1);
    assert_eq!(unsafe { (*cell(link)).busy }, 0);
}

#[test]
fn t9_wrong_thread_link_owner_never_throws() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _reset = Reset::new();
    let value = owner();
    let link = np::owner_link(value, &FAMILY).unwrap();
    let result = std::thread::spawn(move || {
        crate::exception::catch_js_throw(|| unsafe {
            (np::link_owner(link), np::enter_link(link).err())
        })
    })
    .join()
    .unwrap();
    assert_eq!(result, Ok((None, Some(PayloadMiss::Closed))));
    assert_eq!(
        unsafe { np::link_owner(link) }.map(f64::to_bits),
        Some(value.to_bits())
    );
}

#[test]
fn t10_two_hundred_thousand_owner_cycles_have_flat_rss() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _reset = Reset::new();
    let _no_stack = ConservativeScanDisabledGuard::new();
    #[cfg_attr(not(target_os = "linux"), allow(unused_mut))]
    let mut rss: Vec<usize> = Vec::new();
    for batch in 0..20 {
        for _ in 0..10_000 {
            let scope = RuntimeHandleScope::new();
            let value = scope.root_nanbox_f64(owner());
            let state = np::js_state(value.get_nanbox_f64(), &FAMILY, true);
            let key = crate::string::intern_ascii_literal(b"capturedOwner");
            // Model a closure capturing the owner: the same strong GC cycle.
            crate::object::js_object_set_field_by_name(
                (state.to_bits() & POINTER_MASK) as *mut crate::object::ObjectHeader,
                key,
                value.get_nanbox_f64(),
            );
            if np::callback_sabotage("churn") {
                unsafe {
                    np::link_ref(np::owner_link(value.get_nanbox_f64(), &FAMILY).unwrap());
                }
            }
        }
        full();
        assert_eq!(DROPS.load(Ordering::SeqCst), (batch + 1) * 10_000);
        #[cfg(target_os = "linux")]
        {
            let stat = std::fs::read_to_string("/proc/self/statm").unwrap();
            let pages: usize = stat.split_whitespace().nth(1).unwrap().parse().unwrap();
            rss.push(pages * 4096);
        }
    }
    if rss.len() == 20 {
        let warm = rss[4..].iter().copied().min().unwrap();
        let peak = rss[4..].iter().copied().max().unwrap();
        eprintln!(
            "callback churn: created=200000 finalized={} warm_rss={} peak_rss={} delta={}",
            DROPS.load(Ordering::SeqCst),
            warm,
            peak,
            peak - warm
        );
        assert!(
            peak - warm < 16 * 1024 * 1024,
            "RSS must plateau after warmup"
        );
    }
}

extern "C" fn nested(_: *const crate::closure::ClosureHeader, this: crate::closure::JsThis) -> f64 {
    let value = this.as_f64();
    let caught = crate::exception::catch_js_throw(|| {
        let guard = np::enter(value, &FAMILY).unwrap();
        let cb = closure(crate::fn_info!(throws, 1));
        assert_eq!(
            unsafe { np::call_from_native(value, cb, f64::from_bits(TAG_UNDEFINED), &[43.0]) },
            Err(crate::native_payload::CallRefused)
        );
        // Planted conversion throw inside the span: finish is skipped.
        if np::callback_sabotage("conversion") {
            crate::exception::test_throw(43.0);
        }
        if let Err(CallEnd::Threw(err)) = guard.finish() {
            crate::exception::test_throw(err);
        }
    });
    assert_eq!(caught, Err(43.0));
    23.0
}
#[test]
fn t12_caught_nested_throw_leaves_busy_zero() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _reset = Reset::new();
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(owner());
    let link = np::owner_link(value.get_nanbox_f64(), &FAMILY).unwrap();
    let cb = closure(crate::fn_info!(nested, 0));
    let handles = crate::gc::runtime_handle_stack_len();
    let guard = np::enter(value.get_nanbox_f64(), &FAMILY).unwrap();
    assert_eq!(
        unsafe { np::call_from_native(value.get_nanbox_f64(), cb, value.get_nanbox_f64(), &[]) },
        Ok(23.0)
    );
    assert_eq!(guard.finish(), Ok(()));
    assert_eq!(unsafe { (*cell(link)).busy }, 0);
    assert_eq!(crate::gc::runtime_handle_stack_len(), handles);
}

#[test]
fn callback_cell_slot_moves_grows_replaces_and_clears() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _reset = Reset::new();
    let _trigger = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(owner());
    let cb = scope.root_nanbox_f64(closure(crate::fn_info!(returns, 0)));
    np::set_callback(value.get_nanbox_f64(), &FAMILY, 0, cb.get_nanbox_f64());
    let link = np::owner_link(value.get_nanbox_f64(), &FAMILY).unwrap();
    let before = unsafe { *np::callback_slot_address(cell(link)).unwrap() };
    collect_minor_trace(GcTriggerKind::MallocCount);
    let after = np::callbacks(value.get_nanbox_f64(), &FAMILY).to_bits();
    assert!(
        crate::gc::kept_in_place(before, after),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert_eq!(
        unsafe { *np::callback_slot_address(cell(link)).unwrap() },
        after
    );
    assert_eq!(
        unsafe { np::callback_from_link(link, 0) }.to_bits(),
        cb.get_nanbox_f64().to_bits()
    );
    np::set_callback(value.get_nanbox_f64(), &FAMILY, 4096, cb.get_nanbox_f64());
    assert_eq!(
        unsafe { np::callback_from_link(link, 4096) }.to_bits(),
        cb.get_nanbox_f64().to_bits()
    );
    let replacement = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(
        crate::array::js_array_alloc(0) as i64,
    ));
    np::state_set(
        value.get_nanbox_f64(),
        &FAMILY,
        b"callbacks",
        replacement.get_nanbox_f64(),
    );
    assert_eq!(
        unsafe { np::callback_from_link(link, 0) }.to_bits(),
        TAG_UNDEFINED
    );
    np::set_callback(value.get_nanbox_f64(), &FAMILY, 0, cb.get_nanbox_f64());
    np::state_set(
        value.get_nanbox_f64(),
        &FAMILY,
        b"callbacks",
        f64::from_bits(TAG_UNDEFINED),
    );
    assert_eq!(
        unsafe { np::callback_from_link(link, 0) }.to_bits(),
        TAG_UNDEFINED
    );
}

#[test]
fn callback_cell_slot_alone_keeps_its_array_through_a_full_collection() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _reset = Reset::new();
    gc_register_named_mutable_root_scanner(
        "object_cache",
        crate::object::scan_object_cache_roots_mut,
    );
    let _no_stack = ConservativeScanDisabledGuard::new();
    let _trigger = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(owner());
    np::set_callback(
        value.get_nanbox_f64(),
        &FAMILY,
        0,
        closure(crate::fn_info!(returns, 0)),
    );
    let link = np::owner_link(value.get_nanbox_f64(), &FAMILY).unwrap();
    let array_bits = unsafe { *np::callback_slot_address(cell(link)).unwrap() };
    let array_addr = (array_bits & POINTER_MASK) as usize;
    // Only the cell slot may keep the array: drop the state object's edge
    // without the synchronizing API.
    let state = np::js_state(value.get_nanbox_f64(), &FAMILY, false);
    let key = crate::string::intern_ascii_literal(b"callbacks");
    crate::object::js_object_set_field_by_name(
        (state.to_bits() & POINTER_MASK) as *mut crate::object::ObjectHeader,
        key,
        f64::from_bits(TAG_UNDEFINED),
    );
    full();
    assert!(
        collection_reached(array_addr),
        "the full collection freed the callbacks array only the cell slot names"
    );
    assert_eq!(
        unsafe { *np::callback_slot_address(cell(link)).unwrap() },
        array_bits
    );
}

#[test]
fn callback_cell_slot_marks_its_array_without_another_edge() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _reset = Reset::new();
    // The guard isolates scanner registration, but realm towers from earlier
    // libtest cases still live on this thread. Preserve their production
    // roots during this mark walk; none points at this callbacks array.
    gc_register_named_mutable_root_scanner(
        "object_cache",
        crate::object::scan_object_cache_roots_mut,
    );
    let _no_stack = ConservativeScanDisabledGuard::new();
    let _trigger = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let scope = RuntimeHandleScope::new();
    // This walk reads the registered roots, not the stack.
    register_runtime_handle_root_scanner_for_tests();
    let mut held = crate::gc::RootedSlice::new();
    held.push(scope.root_nanbox_f64(owner()));
    let value = &held[0];
    np::set_callback(
        value.get_nanbox_f64(),
        &FAMILY,
        0,
        closure(crate::fn_info!(returns, 0)),
    );
    let link = np::owner_link(value.get_nanbox_f64(), &FAMILY).unwrap();
    let array_addr =
        unsafe { *np::callback_slot_address(cell(link)).unwrap() } as usize & POINTER_MASK as usize;
    // Remove the duplicate state edge without using the synchronizing API:
    // only the cell slot may keep this array alive in this fixture.
    let state = np::js_state(value.get_nanbox_f64(), &FAMILY, false);
    let key = crate::string::intern_ascii_literal(b"callbacks");
    crate::object::js_object_set_field_by_name(
        (state.to_bits() & POINTER_MASK) as *mut crate::object::ObjectHeader,
        key,
        f64::from_bits(TAG_UNDEFINED),
    );
    clear_marks();
    clear_mark_seeds();
    let valid_ptrs = ValidPointerSet::new();
    mark_mutable_registered_roots(&valid_ptrs);
    // A held word names a cell only inside a collection; this walk is none.
    mark_precise_root(PreciseRoot::JSValue(value.get_nanbox_u64()), &valid_ptrs);
    drain_incremental_mark_barrier_seeds(&valid_ptrs);
    assert_ne!(
        unsafe { crate::gc::mark_state::flags(header_from_user_ptr(array_addr as *const u8)) }
            & GC_FLAG_MARKED,
        0,
        "the cell's callback slot must mark the array"
    );
}

#[test]
fn callback_cell_slot_barrier_is_exact_for_malloc_parent() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _reset = Reset::new();
    let _trigger = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _no_stack = ConservativeScanDisabledGuard::new();
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(owner());
    let cb = closure(crate::fn_info!(returns, 0));
    np::set_callback(value.get_nanbox_f64(), &FAMILY, 0, cb);
    let link = np::owner_link(value.get_nanbox_f64(), &FAMILY).unwrap();
    // The owner and its state age first, so the young collection below does
    // not reach the cell's slot by tracing them.
    let _ = gc_collect_minor();
    let _ = gc_collect_minor();
    let replacement = crate::value::js_nanbox_pointer(crate::array::js_array_alloc(0) as i64);
    np::state_set(value.get_nanbox_f64(), &FAMILY, b"callbacks", replacement);
    // Drop the state object's own edge without the synchronizing API: only
    // the cell slot names the young array now.
    let state = np::js_state(value.get_nanbox_f64(), &FAMILY, false);
    let key = crate::string::intern_ascii_literal(b"callbacks");
    crate::object::js_object_set_field_by_name(
        (state.to_bits() & POINTER_MASK) as *mut crate::object::ObjectHeader,
        key,
        f64::from_bits(TAG_UNDEFINED),
    );
    let array_addr = (replacement.to_bits() & POINTER_MASK) as usize;
    assert_eq!(
        unsafe { *np::callback_slot_address(cell(link)).unwrap() },
        replacement.to_bits(),
        "premise: the cell slot names the replacement"
    );
    assert!(
        matches!(cell_generation(array_addr), Some(crate::pheap::Gen::New)),
        "premise: the array is new before the collection"
    );
    let _ = gc_collect_minor();
    assert!(
        collection_reached(array_addr),
        "callback slot must remember its malloc parent: the young collection freed the array"
    );
}

#[test]
fn runtime_callback_slots_never_call_an_accessor() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _reset = Reset::new();
    let _trigger = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(owner());
    let cb = scope.root_nanbox_f64(closure(crate::fn_info!(returns, 0)));
    np::set_callback(value.get_nanbox_f64(), &FAMILY, 1, cb.get_nanbox_f64());
    let arr = scope.root_nanbox_f64(np::callbacks(value.get_nanbox_f64(), &FAMILY));
    let desc = scope.root_raw_mut_ptr(crate::object::js_object_alloc_null_proto(0, 1));
    let get = crate::string::intern_ascii_literal(b"get");
    crate::object::js_object_set_field_by_name(desc.get_raw_mut_ptr(), get, cb.get_nanbox_f64());
    let key = scope.root_string_ptr(crate::string::intern_ascii_literal(b"0"));
    crate::object::js_object_define_property(
        arr.get_nanbox_f64(),
        crate::value::js_nanbox_string(key.get_raw_const_ptr::<crate::StringHeader>() as i64),
        crate::value::js_nanbox_pointer(
            desc.get_raw_mut_ptr::<crate::object::ObjectHeader>() as i64
        ),
    );
    let link = np::owner_link(value.get_nanbox_f64(), &FAMILY).unwrap();
    CALLS.store(0, Ordering::SeqCst);
    let result = crate::exception::catch_js_throw(|| unsafe { np::callback_from_link(link, 0) });
    assert_eq!(result.map(f64::to_bits), Ok(TAG_UNDEFINED));
    assert_eq!(
        CALLS.load(Ordering::SeqCst),
        0,
        "callback lookup must never run JS"
    );
    np::state_set(
        value.get_nanbox_f64(),
        &FAMILY,
        b"callbacks",
        crate::value::js_nanbox_pointer(
            desc.get_raw_mut_ptr::<crate::object::ObjectHeader>() as i64
        ),
    );
    assert_eq!(
        unsafe { np::callback_from_link(link, 0) }.to_bits(),
        TAG_UNDEFINED,
        "non-array storage is not a callback array"
    );
}

extern "C" fn clears_new_target_and_throws(
    _: *const crate::closure::ClosureHeader,
    _: crate::closure::JsThis,
) -> f64 {
    // An abandoned new.target save: the displaced (moved) target is a GC
    // root on the handle stack until the callback trap's pad puts it back.
    crate::object::js_new_target_enter(f64::from_bits(TAG_UNDEFINED));
    collect_minor_trace(GcTriggerKind::MallocCount);
    crate::exception::test_throw(43.0)
}

#[test]
fn native_call_callback_throw_keeps_the_roots_of_live_frames() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _reset = Reset::new();
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(owner());
    let returns = scope.root_nanbox_f64(closure(crate::fn_info!(returns, 0)));
    let throws = scope.root_nanbox_f64(closure(crate::fn_info!(throws, 1)));
    let link = np::owner_link(value.get_nanbox_f64(), &FAMILY).unwrap();
    let guard = unsafe { np::enter_link(link) }.unwrap();
    let ((), end) = unsafe {
        guard.call(|| {
            assert_eq!(
                np::call_from_link(link, returns.get_nanbox_f64(), &[]),
                Ok(19.0)
            );
            // Roots the native frame pushed between callbacks belong to it:
            // the throwing callback's trap pad must keep them and drop only
            // what the callback's own frames pushed. Two roots: one would
            // coincide with the first callback's capture slot.
            let extra = RuntimeHandleScope::new();
            let object = extra.root_raw_mut_ptr(crate::object::js_object_alloc(0, 0));
            let _second = extra.root_raw_mut_ptr(crate::object::js_object_alloc(0, 0));
            let handles = crate::gc::runtime_handle_stack_len();
            assert_eq!(
                np::call_from_link(link, throws.get_nanbox_f64(), &[43.0]),
                Err(crate::native_payload::CallRefused)
            );
            assert_eq!(crate::gc::runtime_handle_stack_len(), handles);
            assert!(
                !object
                    .get_raw_mut_ptr::<crate::object::ObjectHeader>()
                    .is_null()
            );
        })
    };
    assert_eq!(end, Err(CallEnd::Threw(43.0)));
    assert_eq!(unsafe { (*cell(link)).busy }, 0);
}

#[test]
fn native_call_cached_new_target_is_kept_by_the_bridges_save() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _reset = Reset::new();
    let _trigger = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _no_stack = ConservativeScanDisabledGuard::new();
    gc_register_named_mutable_root_scanner("exception", crate::exception::scan_exception_roots_mut);
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(owner());
    let returns = scope.root_nanbox_f64(closure(crate::fn_info!(returns, 0)));
    let throws = scope.root_nanbox_f64(closure(crate::fn_info!(clears_new_target_and_throws, 0)));
    // No handle names the target: while the callback collects, the bridge's
    // save of the displaced new.target is its only root.
    let before = crate::value::js_nanbox_pointer(crate::object::js_object_alloc(0, 0) as i64);
    let target = (before.to_bits() & POINTER_MASK) as usize;
    let old_target = scope.root_nanbox_f64(crate::object::js_new_target_set(before));
    let link = np::owner_link(value.get_nanbox_f64(), &FAMILY).unwrap();
    let guard = unsafe { np::enter_link(link) }.unwrap();
    let (_, end) = unsafe {
        guard.call(|| {
            assert_eq!(
                np::call_from_link(link, returns.get_nanbox_f64(), &[]),
                Ok(19.0)
            );
            // The live new.target cell need not be registered in this
            // fixture; the bridge's save is a runtime handle, which the
            // collector scans like every handle.
            gc_register_mutable_root_scanner(crate::object::scan_dispatch_binding_roots_mut);
            assert!(
                matches!(cell_generation(target), Some(crate::pheap::Gen::New)),
                "premise: the target is new before the callback collects"
            );
            assert_eq!(
                np::call_from_link(link, throws.get_nanbox_f64(), &[]),
                Err(crate::native_payload::CallRefused)
            );
            assert!(
                collection_reached(target),
                "the young collection in the callback freed the new.target the bridge saved"
            );
            assert_eq!(
                crate::object::js_new_target_get().to_bits(),
                before.to_bits(),
                "the pad must restore the bridge's displaced value"
            );
        })
    };
    crate::object::js_new_target_set(old_target.get_nanbox_f64());
    assert_eq!(end, Err(CallEnd::Threw(43.0)));
}

extern "C" fn reenters_cached_then_closes(
    _: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(this.as_f64());
    let cb = scope.root_nanbox_f64(closure(crate::fn_info!(returns, 0)));
    let guard = np::enter(value.get_nanbox_f64(), &FAMILY).unwrap();
    let link = guard.owner_link();
    let (_, end) = unsafe {
        guard.call(|| {
            assert_eq!((*cell(link)).busy, 2);
            assert_eq!(np::call_from_link(link, cb.get_nanbox_f64(), &[]), Ok(19.0));
            assert_eq!(
                np::close(value.get_nanbox_f64(), &FAMILY),
                CloseOutcome::Deferred
            );
            assert_eq!(DROPS.load(Ordering::SeqCst), 0);
        })
    };
    assert_eq!(end, Err(CallEnd::Closed));
    assert_eq!(unsafe { (*cell(link)).busy }, 1);
    assert_eq!(DROPS.load(Ordering::SeqCst), 0);
    23.0
}

#[test]
fn native_call_reentrant_catch_restores_outer_then_defers_close() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _reset = Reset::new();
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(owner());
    let cb = scope.root_nanbox_f64(closure(crate::fn_info!(reenters_cached_then_closes, 0)));
    let guard = np::enter(value.get_nanbox_f64(), &FAMILY).unwrap();
    let link = guard.owner_link();
    let (result, end) = unsafe {
        guard.call(|| {
            np::call_from_native(
                value.get_nanbox_f64(),
                cb.get_nanbox_f64(),
                value.get_nanbox_f64(),
                &[],
            )
        })
    };
    assert_eq!(result, Ok(23.0));
    assert_eq!(end, Err(CallEnd::Closed));
    assert_eq!(unsafe { (*cell(link)).busy }, 0);
    assert_eq!(DROPS.load(Ordering::SeqCst), 1);
}

#[test]
fn callback_cell_slot_resolves_array_growth_before_gc_rewrite() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _reset = Reset::new();
    let _trigger = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(owner());
    let cb = scope.root_nanbox_f64(closure(crate::fn_info!(returns, 0)));
    np::set_callback(value.get_nanbox_f64(), &FAMILY, 0, cb.get_nanbox_f64());
    let link = np::owner_link(value.get_nanbox_f64(), &FAMILY).unwrap();
    let original = np::callbacks(value.get_nanbox_f64(), &FAMILY);
    let arr =
        crate::JSValue::from_bits(original.to_bits()).as_pointer::<crate::array::ArrayHeader>();
    // Model an array alias growing its storage without a JS-state setter.
    let grown = scope.root_raw_mut_ptr(crate::array::js_array_set_f64_extend(
        arr as *mut _,
        4096,
        cb.get_nanbox_f64(),
    ));
    assert_ne!(
        original.to_bits() & POINTER_MASK,
        grown.get_raw_mut_ptr::<crate::array::ArrayHeader>() as u64
    );
    assert_eq!(
        unsafe { *np::callback_slot_address(cell(link)).unwrap() },
        original.to_bits()
    );
    assert_eq!(
        unsafe { np::callback_from_link(link, 4096) }.to_bits(),
        cb.get_nanbox_f64().to_bits()
    );
}

#[test]
fn callback_cell_slot_reads_sparse_own_data() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _reset = Reset::new();
    let _trigger = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(owner());
    let cb = scope.root_nanbox_f64(closure(crate::fn_info!(returns, 0)));
    let index = 1_048_576;
    np::set_callback(value.get_nanbox_f64(), &FAMILY, index, cb.get_nanbox_f64());
    let link = np::owner_link(value.get_nanbox_f64(), &FAMILY).unwrap();
    let array = np::callbacks(value.get_nanbox_f64(), &FAMILY);
    let arr = crate::JSValue::from_bits(array.to_bits()).as_pointer::<crate::array::ArrayHeader>();
    assert!(
        unsafe { (*arr).capacity } <= index,
        "fixture must take the sparse path"
    );
    assert_eq!(
        unsafe { np::callback_from_link(link, index) }.to_bits(),
        cb.get_nanbox_f64().to_bits()
    );
    assert_eq!(
        unsafe { np::callback_from_link(link, index - 1) }.to_bits(),
        TAG_UNDEFINED
    );
}

#[test]
fn every_sabotage_makes_its_runtime_witness_red() {
    let exe = std::env::current_exe().unwrap();
    for (fault, witness) in [
        (
            "callback_sparse_key",
            "callback_cell_slot_reads_sparse_own_data",
        ),
        (
            "callback_forwarding",
            "callback_cell_slot_resolves_array_growth_before_gc_rewrite",
        ),
        (
            "new_target_bridge_trace",
            "native_call_cached_new_target_is_kept_by_the_bridges_save",
        ),
        (
            "finalized_check",
            "t6_t11_finalization_callbacks_stay_out_of_js",
        ),
        (
            "mark",
            "t2_cell_ref_keeps_owner_and_callback_through_full_gc",
        ),
        (
            "pin",
            "t2_cell_ref_keeps_owner_and_callback_through_full_gc",
        ),
        ("barrier", "t3_owner_store_has_a_remembered_barrier"),
        (
            "callback_data_read",
            "runtime_callback_slots_never_call_an_accessor",
        ),
        (
            "callback_trace",
            "callback_cell_slot_alone_keeps_its_array_through_a_full_collection",
        ),
        (
            "callback_trace",
            "callback_cell_slot_marks_its_array_without_another_edge",
        ),
        (
            "callback_sync",
            "callback_cell_slot_moves_grows_replaces_and_clears",
        ),
        (
            "callback_barrier",
            "callback_cell_slot_barrier_is_exact_for_malloc_parent",
        ),
        (
            "catch",
            "t4_t5_throw_identity_first_throw_wins_and_c_returns",
        ),
        (
            "pending",
            "t4_t5_throw_identity_first_throw_wins_and_c_returns",
        ),
        ("finalized", "t6_t11_finalization_callbacks_stay_out_of_js"),
        ("close", "t7_t8_close_defers_until_reentrant_calls_return"),
        ("reentry", "t7_t8_close_defers_until_reentrant_calls_return"),
        ("thread", "t9_wrong_thread_link_owner_never_throws"),
        (
            "churn",
            "t10_two_hundred_thousand_owner_cycles_have_flat_rss",
        ),
        ("conversion", "t12_caught_nested_throw_leaves_busy_zero"),
    ] {
        let name = if witness.starts_with("gc::") {
            witness.to_owned()
        } else {
            format!("gc::tests::native_payload_callbacks::{witness}")
        };
        let output = std::process::Command::new(&exe)
            .args(["--exact", &name, "--nocapture", "--test-threads=1"])
            .env("PERRY_TEST_CALLBACK_SABOTAGE", fault)
            .output()
            .unwrap();
        assert!(
            String::from_utf8_lossy(&output.stdout).contains("running 1 test"),
            "sabotage must execute exactly one witness: {name}"
        );
        assert!(
            !output.status.success(),
            "{fault} must make {witness} RED; stdout={} stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        eprintln!("callback sabotage {fault}: RED ({})", output.status);
    }
}

fn thrown(result: Result<(), CallEnd>) -> f64 {
    match result {
        Err(CallEnd::Threw(err)) => err,
        other => panic!("expected callback throw, got {other:?}"),
    }
}

#[path = "native_payload_callbacks/lifecycle.rs"]
mod lifecycle;

/// R-LINK-READ: at a cycle's start only a link names a payload cell. Native code follows the
/// link inside the cycle and the owner goes into an old object the marker is done with. The
/// owner must be there after the cycle; with `noweakread` it is freed while that object
/// names it.
fn owner_survives_a_followed_link(silent: bool, follow: fn(OwnerLink) -> f64) -> bool {
    use crate::pheap::cmark;
    let _guard = CopyingNurseryTestGuard::new(2);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _scan = ConservativeScanDisabledGuard::new();
    let _reset = Reset::new();
    js_shadow_slot_set(0, ptr_bits(unsafe { alloc_old_test_object(1).0 } as usize));
    let value = owner();
    js_shadow_slot_set(1, value.to_bits());
    let link = np::owner_link(value, &FAMILY).unwrap();
    for _ in 0..4 {
        let _ = gc_collect_minor();
    }
    js_shadow_slot_set(1, TAG_UNDEFINED);
    cmark::configure(true, 0, if silent { cmark::SAB_NOWEAKLOG } else { 0 });
    cmark::end_by_row_in_tests();
    assert!(cmark::request_start());
    let _ = gc_collect_minor();
    assert!(cmark::phase() == cmark::Phase::Marking, "the cycle started");
    assert!(cmark::step_words(usize::MAX));
    let owner = follow(link).to_bits();
    let keep = (js_shadow_slot_get(0) & crate::value::POINTER_MASK) as *mut crate::ObjectHeader;
    crate::object::js_object_set_field(keep, 0, crate::JSValue::from_bits(owner));
    cmark::run_to_end(0);
    assert!(cmark::ends_by_row());
    gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot {
        kind: GcTriggerKind::Direct,
        steps_before: Some(GcStepSnapshot::current()),
    });
    pheap_cycle::finish_pending_sweep();
    cmark::configure(false, 0, 0);
    let address = (owner & crate::value::POINTER_MASK) as usize;
    let alive = crate::pheap::is_cell_start(address - GC_HEADER_SIZE);
    crate::object::js_object_set_field(keep, 0, crate::JSValue::from_bits(TAG_UNDEFINED));
    run_owed_releases();
    alive
}

#[test]
fn a_followed_link_reaches_the_marker() {
    let ways: [(&str, fn(OwnerLink) -> f64); 3] = [
        ("owner", |link| unsafe { np::link_owner(link) }.unwrap()),
        ("event owner", |link| {
            unsafe { np::link_event_owner(link) }.unwrap()
        }),
        ("borrowed owner", |link| unsafe {
            np::borrowed_link_owner(link)
        }),
    ];
    for (way, follow) in ways {
        assert!(owner_survives_a_followed_link(false, follow), "{way}");
        assert!(
            !owner_survives_a_followed_link(true, follow),
            "{way}: noweakread"
        );
    }
}
