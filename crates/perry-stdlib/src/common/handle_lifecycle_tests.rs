//! The shared-band lifecycle (`perry_ffi::handle_lifecycle`) driven by the
//! common registry's reclaimable and retired ids, on a real collector.
use super::handle::{
    Handle, REGISTRATIONS, common_handle_registry_domain, drop_handle, handle_exists,
    parked_handle_count, register_handle, register_reclaimable_handle, retain_strongly,
    with_handle,
};
use perry_ffi::handle_lifecycle::{BAND_RESERVE, is_parked};
use perry_runtime::gc::RuntimeHandleScope;

fn full_traces() -> usize {
    perry_ffi::handle_lifecycle::finished_full_traces()
}

fn phase(phase: u32) -> bool {
    perry_ffi::handle_lifecycle::trace_phase_for_tests(phase)
}

const UNDEFINED: u64 = 0x7FFC_0000_0000_0001;

fn boxed(id: Handle) -> u64 {
    0x7FFD_0000_0000_0000 | id as u64
}

/// Two full collections: the first ages every parked id past its young
/// epoch, the second decides by reachability alone. The ids in this test's own
/// frames do not count: what must keep an id is a root or a heap edge.
fn collect() {
    perry_runtime::gc::testing::collect_rooted_only(2);
}

/// Each test runs on its own mutator: the GC, its roots and the parked set
/// are per-thread, so unrelated fixtures' unrooted locals stay out of it.
fn on_mutator(f: impl FnOnce() + Send + 'static) {
    let _serial = super::handle::REGISTRATION_TEST_LOCK
        .lock()
        .unwrap_or_else(|p| p.into_inner());
    std::thread::spawn(move || {
        perry_runtime::gc::gc_init();
        f();
    })
    .join()
    .unwrap();
}

#[test]
fn an_unreachable_reclaimable_payload_is_dropped_and_its_id_recycled() {
    on_mutator(|| {
        let traces = full_traces();
        let id = register_reclaimable_handle(11_u64);
        assert!(is_parked(id));
        collect();
        assert!(full_traces() >= traces + 2, "no full trace ran");
        assert!(
            !handle_exists(id),
            "nothing names the id, so its payload must go"
        );
        // Orphans adopted from earlier test threads may still be parked here.
        assert!(!is_parked(id));
        assert!(
            REGISTRATIONS.identity(id).is_none(),
            "the old registration must be gone"
        );
    });
}

#[test]
fn a_rooted_reclaimable_payload_survives_until_its_last_holder_dies() {
    on_mutator(|| {
        let scope = RuntimeHandleScope::new();
        let id = register_reclaimable_handle(String::from("held"));
        let root = scope.root_nanbox_u64(boxed(id));
        collect();
        collect();
        assert_eq!(
            with_handle::<String, _, _>(id, |s| s.clone()).as_deref(),
            Some("held")
        );
        root.set_nanbox_u64(UNDEFINED);
        collect();
        assert!(!handle_exists(id));
    });
}

#[test]
fn a_reclaimable_id_held_in_a_heap_array_is_kept() {
    on_mutator(|| {
        let scope = RuntimeHandleScope::new();
        let id = register_reclaimable_handle(5_u32);
        let array = scope.root_raw_mut_ptr(perry_runtime::js_array_alloc(1));
        let ptr =
            perry_runtime::js_array_push_f64(array.get_raw_mut_ptr(), f64::from_bits(boxed(id)));
        array.set_raw_mut_ptr(ptr);
        collect();
        assert!(handle_exists(id), "an array element names the id");
        array.set_raw_mut_ptr(std::ptr::null_mut::<perry_runtime::ArrayHeader>());
        collect();
        assert!(!handle_exists(id));
    });
}

/// #11453's safety requirement: a dropped handle's id must never resolve to
/// a new object while any JS value still holds the old number — however many
/// registrations and collections pass in between.
#[test]
fn a_dropped_id_still_held_by_js_is_never_reissued() {
    on_mutator(|| {
        let scope = RuntimeHandleScope::new();
        let stale = register_handle(1_u64);
        let holder = scope.root_nanbox_u64(boxed(stale));
        assert!(drop_handle(stale));
        for n in 0..20_000_u64 {
            let fresh = register_reclaimable_handle(n);
            assert_ne!(
                fresh, stale,
                "a held stale id was reissued after {n} registrations"
            );
            if n % 2_000 == 0 {
                collect();
            }
        }
        assert!(!handle_exists(stale));
        // Once nothing names it, the id returns to the pool.
        holder.set_nanbox_u64(UNDEFINED);
        collect();
        let identity = REGISTRATIONS
            .begin_registration_with_id_in_domain(
                common_handle_registry_domain(),
                stale,
                perry_ffi::NativeRegistrationKind::Payload,
            )
            .expect("an unreferenced retired id must become reusable");
        assert!(REGISTRATIONS.publish(identity));
        assert!(REGISTRATIONS.begin_retirement_of(identity));
        assert!(REGISTRATIONS.finish_retirement_reusable(identity));
    });
}

#[test]
fn a_stream_used_payload_is_retained_strongly() {
    on_mutator(|| {
        let id = register_reclaimable_handle(3_u8);
        assert!(retain_strongly(id));
        collect();
        assert!(
            handle_exists(id),
            "a strongly retained payload is not GC-owned"
        );
        assert!(drop_handle(id));
    });
}

#[test]
fn an_aborted_trace_releases_nothing() {
    on_mutator(|| {
        let id = register_reclaimable_handle(9_u16);
        assert!(phase(0), "a parked id arms the trace");
        assert!(phase(2));
        assert!(handle_exists(id));
        collect();
        assert!(!handle_exists(id));
    });
}

/// Steady-state churn across both registries sharing the band: more than a
/// million allocate/drop cycles of common (GC-reclaimed) and FFI (tick
/// quarantined) handles, with at most a handful live at once. Without
/// reclamation the 262k-id band runs out within the first quarter.
#[test]
fn a_million_mixed_common_and_ffi_cycles_never_exhaust_the_band() {
    on_mutator(|| {
        for n in 0..1_050_000_u64 {
            register_reclaimable_handle(n);
            if n % 4 == 0 {
                let ffi = perry_ffi::register_handle(n);
                assert!(perry_ffi::drop_handle(ffi));
                if n % 1024 == 0 {
                    perry_ffi::drain_quarantined_handles();
                }
            }
            if n % 3 == 0 {
                let strong = register_handle(n);
                assert!(drop_handle(strong));
            }
            // What every exported constructor of such a payload runs first.
            perry_runtime::gc::handle_birth_point();
        }
        collect();
        assert_eq!(parked_handle_count(), 0, "every parked id must be decided");
        assert!(
            REGISTRATIONS.available_ids() > BAND_RESERVE,
            "the band must not have drained"
        );
    });
}

#[test]
fn native_property_bag_follows_a_reachable_reclaimable_payload() {
    on_mutator(|| {
        unsafe {
            crate::common::dispatch::js_stdlib_init_dispatch();
        }
        let id = register_reclaimable_handle(73_u64);
        let roots = RuntimeHandleScope::new();
        let owner = roots.root_nanbox_u64(boxed(id));
        let value = perry_runtime::object::js_object_alloc(0, 1);
        {
            perry_runtime::object::js_object_set_field_f64(value, 0, 73.0);
        }
        let boxed_value = perry_runtime::value::js_nanbox_pointer(value as i64);
        perry_runtime::object::handle_expando::handle_expando_set(id, "payload", boxed_value);
        collect();
        let stored =
            perry_runtime::object::handle_expando::handle_expando_get(id, "payload").unwrap();
        {
            assert_eq!(
                perry_runtime::object::js_object_get_field_f64(
                    perry_runtime::value::js_nanbox_get_pointer(stored)
                        as *mut perry_runtime::ObjectHeader,
                    0
                ),
                73.0
            );
        }
        owner.set_nanbox_u64(UNDEFINED);
        collect();
        assert!(
            !handle_exists(id),
            "property bag must not become an independent owner"
        );
    });
}

#[test]
fn native_property_bag_to_handle_cycle_dies_with_its_last_js_owner() {
    on_mutator(|| {
        unsafe {
            crate::common::dispatch::js_stdlib_init_dispatch();
        }
        let id = register_reclaimable_handle(41_u64);
        perry_runtime::object::handle_expando::handle_expando_set(
            id,
            "self",
            f64::from_bits(boxed(id)),
        );
        collect();
        assert!(
            !handle_exists(id),
            "an unreachable record/bag cycle is not a C-frame owner"
        );
    });
}

#[test]
fn ffi_payload_record_owns_and_releases_its_property_bag() {
    on_mutator(|| {
        unsafe {
            crate::common::dispatch::js_stdlib_init_dispatch();
        }
        let id = perry_ffi::register_handle(29_u64);
        perry_runtime::object::handle_expando::handle_expando_set(id, "payload", 73.0);
        collect();
        assert_eq!(
            perry_runtime::object::handle_expando::handle_expando_get(id, "payload"),
            Some(73.0)
        );
        perry_ffi::drop_handle(id);
        assert!(perry_ffi::native_handle_props(id).is_none());
        assert!(perry_runtime::object::handle_expando::handle_expando_get(id, "payload").is_none());
    });
}

/// A property set on a native handle from another thread lands in that
/// thread's own bag on the record, the way the former per-thread tables kept
/// it: it neither throws nor touches the publishing thread's properties.
#[test]
fn another_thread_sets_its_own_property_bag_on_a_shared_handle() {
    on_mutator(|| {
        unsafe {
            crate::common::dispatch::js_stdlib_init_dispatch();
        }
        let id = register_handle(17_u64);
        perry_runtime::object::handle_expando::handle_expando_set(id, "a", 1.0);
        std::thread::spawn(move || {
            perry_runtime::gc::gc_init();
            unsafe {
                crate::common::dispatch::js_stdlib_init_dispatch();
            }
            assert_eq!(
                perry_runtime::object::handle_expando::handle_expando_get(id, "a"),
                None,
                "the publishing thread's bag is not this thread's"
            );
            perry_runtime::object::handle_expando::handle_expando_set(id, "b", 2.0);
            perry_runtime::gc::js_gc_collect();
            assert_eq!(
                perry_runtime::object::handle_expando::handle_expando_get(id, "b"),
                Some(2.0)
            );
        })
        .join()
        .unwrap();
        collect();
        assert_eq!(
            perry_runtime::object::handle_expando::handle_expando_get(id, "a"),
            Some(1.0)
        );
        assert_eq!(
            perry_runtime::object::handle_expando::handle_expando_get(id, "b"),
            None
        );
        drop_handle(id);
    });
}

fn handle_boxed(id: Handle) -> u64 {
    0xFFF9_0000_0000_0000 | id as u64
}

const TRUE: u64 = 0x7FFC_0000_0000_0004;

/// Whether `id` can be registered in the shared band right now; registers
/// and retires it reusably when it can, leaving the pool as it found it.
fn ffi_reissuable(id: Handle) -> bool {
    let Ok(identity) = REGISTRATIONS.begin_registration_with_id_in_domain(
        perry_ffi::handle_registry_domain(),
        id,
        perry_ffi::NativeRegistrationKind::Payload,
    ) else {
        return false;
    };
    assert!(REGISTRATIONS.publish(identity));
    assert!(REGISTRATIONS.begin_retirement_of(identity));
    assert!(REGISTRATIONS.finish_retirement_reusable(identity));
    true
}

/// A perry-ffi payload id copied into a heap array outlives its payload:
/// while the array holds the number no trace reissues the id, and the first
/// traces after the array lets go do.
#[test]
fn an_ffi_id_held_in_a_heap_array_is_never_reissued() {
    on_mutator(|| {
        let scope = RuntimeHandleScope::new();
        let id = perry_ffi::register_handle(7_u64);
        let array = scope.root_raw_mut_ptr(perry_runtime::js_array_alloc(1));
        let ptr = perry_runtime::js_array_push_f64(
            array.get_raw_mut_ptr(),
            f64::from_bits(handle_boxed(id)),
        );
        array.set_raw_mut_ptr(ptr);
        assert!(perry_ffi::drop_handle(id));
        for _ in 0..3 {
            perry_ffi::drain_quarantined_handles();
            collect();
            assert!(!ffi_reissuable(id), "an array element still names the id");
        }
        array.set_raw_mut_ptr(std::ptr::null_mut::<perry_runtime::ArrayHeader>());
        collect();
        assert!(ffi_reissuable(id), "nothing names the id any more");
    });
}

#[test]
fn an_unreached_ffi_id_is_reissued_only_after_collection() {
    on_mutator(|| {
        let id = perry_ffi::register_handle(8_u64);
        assert!(perry_ffi::drop_handle(id));
        assert!(is_parked(id));
        perry_ffi::drain_quarantined_handles();
        assert!(!ffi_reissuable(id), "a tick drain proves nothing");
        collect();
        assert!(!is_parked(id));
        assert!(ffi_reissuable(id));
    });
}

/// The trace that releases a parked id deletes the WeakMap entries keyed by
/// it, so a later handle given the same number finds none of them.
#[test]
fn a_weakmap_entry_keyed_by_a_parked_ffi_id_dies_with_the_release() {
    on_mutator(|| {
        let scope = RuntimeHandleScope::new();
        let map = scope.root_raw_mut_ptr(perry_runtime::weakref::js_weakmap_new());
        let map_value = || {
            perry_runtime::value::js_nanbox_pointer(
                map.get_raw_mut_ptr::<perry_runtime::ObjectHeader>() as i64,
            )
        };
        let id = perry_ffi::register_handle(9_u64);
        let key = f64::from_bits(handle_boxed(id));
        perry_runtime::weakref::js_weakmap_set(map_value(), key, 1.0);
        assert!(perry_ffi::drop_handle(id));
        perry_runtime::gc::testing::collect_rooted_only(1);
        assert_eq!(
            perry_runtime::weakref::js_weakmap_has(map_value(), key).to_bits(),
            TRUE,
            "the trace after the drop cannot prove the id dead yet"
        );
        perry_runtime::gc::testing::collect_rooted_only(1);
        assert!(ffi_reissuable(id), "the second trace releases the id");
        assert_ne!(
            perry_runtime::weakref::js_weakmap_has(map_value(), key).to_bits(),
            TRUE,
            "the releasing trace must delete the entry keyed by the id"
        );
    });
}

/// `wm.set(d, {d})`: an entry's value naming its own key is an ephemeron
/// cycle, not an owner. The common id is reclaimed and the entry deleted.
#[test]
fn a_weakmap_self_cycle_does_not_keep_its_key_id() {
    on_mutator(|| {
        let scope = RuntimeHandleScope::new();
        let map = scope.root_raw_mut_ptr(perry_runtime::weakref::js_weakmap_new());
        let map_value = || {
            perry_runtime::value::js_nanbox_pointer(
                map.get_raw_mut_ptr::<perry_runtime::ObjectHeader>() as i64,
            )
        };
        let id = register_reclaimable_handle(10_u64);
        let key = f64::from_bits(boxed(id));
        let value = perry_runtime::object::js_object_alloc(0, 1);
        perry_runtime::object::js_object_set_field_f64(value, 0, key);
        perry_runtime::weakref::js_weakmap_set(
            map_value(),
            key,
            perry_runtime::value::js_nanbox_pointer(value as i64),
        );
        collect();
        assert!(!handle_exists(id), "the entry's value must not own its key");
        assert_ne!(
            perry_runtime::weakref::js_weakmap_has(map_value(), key).to_bits(),
            TRUE
        );
    });
}

/// A key exchange object holds a private key, so it must not outlive its last
/// reference.
#[cfg(feature = "crypto")]
#[test]
fn an_unreachable_key_exchange_object_is_dropped() {
    on_mutator(|| {
        let string = |text: &str| {
            let text = perry_runtime::js_string_from_bytes(text.as_ptr(), text.len() as u32);
            f64::from_bits(perry_runtime::JSValue::string_ptr(text).bits())
        };
        let objects = unsafe {
            [
                crate::crypto::js_crypto_create_ecdh(string("prime256v1")),
                crate::crypto::js_crypto_get_diffie_hellman(string("modp5")),
            ]
        };
        let ids = objects.map(|object| perry_runtime::js_nanbox_get_pointer(object));
        for id in ids {
            assert!(handle_exists(id));
        }
        collect();
        for id in ids {
            assert!(!handle_exists(id), "the private key outlived its object");
        }
    });
}

/// Reading `raw` allocates while it borrows the certificate, so a certificate
/// that nothing else holds must outlive a full trace in that allocation.
#[cfg(feature = "crypto")]
#[test]
fn a_certificate_outlives_the_allocation_of_its_raw_bytes() {
    /// Hides the ids from the conservative scan of this test's frames.
    const HIDE: Handle = 0x5a5a_5a5a_5a5a;
    const CERTS: u32 = 60;
    // Keep only the certificate's own frame below the read.
    #[inline(never)]
    fn read_raw(hidden: Handle) -> f64 {
        unsafe { crate::crypto::dispatch_x509_property(std::hint::black_box(hidden ^ HIDE), "raw") }
    }
    #[inline(never)]
    fn create(certs: f64) -> Vec<Handle> {
        const PEM: &str = "-----BEGIN CERTIFICATE-----\n\
            MIIDQTCCAimgAwIBAgIUdM+DrVg0qioOfxnnJUQ14DHSQcAwDQYJKoZIhvcNAQEL\n\
            BQAwHjEcMBoGA1UEAwwTdW51c2VkLXN1YmplY3QudGVzdDAeFw0yNjA2MDMyMzAz\n\
            MjhaFw0yNzA2MDMyMzAzMjhaMB4xHDAaBgNVBAMME3VudXNlZC1zdWJqZWN0LnRl\n\
            c3QwggEiMA0GCSqGSIb3DQEBAQUAA4IBDwAwggEKAoIBAQCyPe7y2KXjojSt4kCi\n\
            Cw4uLwKbM4P9pfG37XfJpPkMjOloI8dTKOlw5wUokg5wDYjZg3+4etfj3RyMyweo\n\
            168rkbXZHC21v5zw34FWBthCj3bLl/B2KU76Ki0DrFSQ3XHmuMTzYieLhryewQfC\n\
            5B2u7TINIuugFWXGh/9qB3WqJn4XAJ3V4POhy9sak52Cggb8gUKVOdm1rqiXP5Xa\n\
            TioaTJqsXNrM7vJ01CioL50uBdkzrokqeZASd1/Ouo+iELPLARjmdgY1t0qsus4I\n\
            cYsHYk6SjBQspUSut6WY1bU6DjaeiD7RaIhET1RUe8OC+uagIoMimNs1xHJlJzkt\n\
            M/03AgMBAAGjdzB1MFQGA1UdEQRNMEuCDiouZXhhbXBsZS50ZXN0gg9mKi5wYXJ0\n\
            aWFsLnRlc3SCFCoubXVsdGkuZXhhbXBsZS50ZXN0ghJleGFjdC5leGFtcGxlLnRl\n\
            c3QwHQYDVR0OBBYEFMrzNiJDY7M2fpUFtLH5xvt9bHDdMA0GCSqGSIb3DQEBCwUA\n\
            A4IBAQAbV7JZllcIGWs/QZIo6f3yVyA4dzmyKEG+7PIS+SPUi5h/R9+6h5+Ess1E\n\
            7+n+IW5EP8UNq4kFJaoQRwNWRxiELUghxJKe96dsGah3NnkADTJv9hksw9x2GEtb\n\
            0r9R20cFOb6pQxL/bvNHXWUkac+OSWUeG0/7ya/lhXKwy82BP0dC7bmsPyOmc9VF\n\
            fDesTnn9TS09mCm5dIvrqx6Cv+oIyzsjm7bx4tWYGKr655r22Grmftr2hj0JQpjH\n\
            sTpZDRKnqL+RSjqPykoAaHVgEOz87TwLbtnmxbTRVjaxC2nwm+08gQnvabO4PS6z\n\
            JNYX4btmoYsWnMu+LjpBMYBf/TKz\n\
            -----END CERTIFICATE-----";
        let create = |_| unsafe {
            let text = perry_runtime::js_string_from_bytes(PEM.as_ptr(), PEM.len() as u32);
            let cert =
                crate::crypto::js_crypto_x509_new(perry_runtime::js_nanbox_string(text as i64));
            perry_runtime::js_array_push_f64(array(certs), cert);
            perry_runtime::js_nanbox_get_pointer(cert) ^ HIDE
        };
        (0..CERTS).map(create).collect()
    }
    fn array(value: f64) -> *mut perry_runtime::ArrayHeader {
        perry_runtime::js_nanbox_get_pointer(value) as *mut _
    }
    fn new_array(capacity: u32) -> f64 {
        perry_runtime::value::js_nanbox_pointer(perry_runtime::js_array_alloc(capacity) as i64)
    }
    // Collect at the allocation itself, not at a later safepoint.
    unsafe { std::env::set_var("PERRY_GC_MOVING_LOOP_POLLS", "0") };
    on_mutator(|| {
        let scope = RuntimeHandleScope::new();
        let certs = scope.root_nanbox_f64(new_array(CERTS));
        let hidden = create(certs.get_nanbox_f64());
        // Ages the ids: the next full trace decides them.
        perry_runtime::gc::js_gc_collect();
        let mut traced = 0;
        for (index, hidden) in (0..).zip(hidden) {
            perry_runtime::array::js_array_set_f64(
                array(certs.get_nanbox_f64()),
                index,
                f64::from_bits(UNDEFINED),
            );
            let scope = RuntimeHandleScope::new();
            let copies = scope.root_nanbox_f64(new_array(3000));
            if !handle_exists(hidden ^ HIDE) {
                continue;
            }
            let traces = full_traces();
            // The next allocation that reaches the slow path traces.
            perry_ffi::handle_lifecycle::request_full_trace();
            for _ in 0..3000 {
                let raw = read_raw(hidden);
                if full_traces() != traces {
                    assert!(handle_exists(hidden ^ HIDE), "freed while it was read");
                    traced += 1;
                    break;
                }
                perry_runtime::js_array_push_f64(array(copies.get_nanbox_f64()), raw);
            }
        }
        assert!(traced > 0, "no full trace ran inside a read");
    });
}
