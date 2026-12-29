//! The young-pin latch that lets the copying minor skip its eligibility
//! preflight (#7645).
//!
//! Two things need proving here, and the second is the one that matters.
//!
//! 1. **The optimisation happens.** A cycle with no young pin reports
//!    `preflight_skipped` and still copies objects. A gate that passes having
//!    run zero copying minors proves nothing (#7024/#7025), so every assertion
//!    below is paired with a liveness assertion on the same trace.
//! 2. **The guard it replaced still refuses.** A pin planted through
//!    `gc::pin_object` — the sanctioned path — still forces
//!    `PinnedYoungRoot`/`PinnedYoungDirtySlot`/`PinnedYoungTransitive`, and it
//!    does so *because the latch was armed*. Deleting the arming in
//!    `pin_object` turns `young_pin_via_pin_object_restores_the_walk` (and the
//!    three `test_copying_minor_falls_back_for_pinned_*` cases in
//!    `survival_and_malloc.rs`) red, which is what makes them worth having.
//!
//! Plus a third, cheaper line of defence, exercised by
//! [`raw_young_pin_that_bypasses_pin_object_aborts_the_copier`]: the collector
//! itself checks the pinned bit at the instant it is about to relocate an
//! object on a preflight-skipped cycle. That is the moment an incomplete latch
//! becomes a use-after-move, and the child process below plants exactly the
//! bug the static gate exists to prevent and asserts the collector dies rather
//! than corrupts.

use super::super::super::*;
use super::super::support::*;

/// Env var that unlocks the abort-child body. Belt and braces on top of
/// `#[ignore]`, so even `cargo test -- --include-ignored` cannot abort a
/// normal run.
const SABOTAGE_ENV: &str = "PERRY_TEST_PIN_LATCH_SABOTAGE";

fn preflight_skipped(trace: &GcCycleTrace) -> bool {
    trace.copying_nursery.preflight_skipped
}

/// Child body for [`raw_young_pin_that_bypasses_pin_object_aborts_the_copier`].
/// Never runs in a normal `cargo test`: it is `#[ignore]`d *and* gated on
/// [`SABOTAGE_ENV`].
#[test]
#[ignore = "aborts the process on purpose; driven by raw_young_pin_that_bypasses_pin_object_aborts_the_copier"]
fn pin_latch_sabotage_child() {
    if std::env::var_os(SABOTAGE_ENV).is_none() {
        return;
    }
    let _guard = CopyingNurseryTestGuard::new(1);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let child = young_leaf();
    js_shadow_slot_set(0, ptr_bits(child));
    unsafe {
        // The bug, planted verbatim: a young pin that never arms the latch.
        // Allowlisted in scripts/check/gc_pin_sites.py by this binding's name — it
        // must stay a raw write or the sabotage tests nothing.
        let sabotage_plant_7645 = header_from_user_ptr(child as *const u8);
        (*sabotage_plant_7645).gc_flags |= GC_FLAG_PINNED;
    }
    let _ = collect_minor_trace(GcTriggerKind::Direct);
    panic!("copying minor relocated a pinned young object without aborting");
}

/// #7650 follow-up: every `pin_object_non_young` call site must really be
/// non-young, because that variant deliberately skips the space classifier and
/// therefore leaves the latch disarmed.
///
/// The variant exists for a LINK reason, not a GC one — `pin_object` reaches
/// `arena::classify_heap_space`, and that edge kept a reference chain alive
/// that `-Wl,-dead_strip` had been removing, breaking five `perry-ext-*` crates
/// with `Undefined symbols: _js_blob_new, _js_fetch_with_options, …` (#7650,
/// bisected). The full workspace test is tag/nightly-only, so a per-PR run
/// cannot see it. The safety property is therefore asserted here rather than at
/// the call, and it is only as good as this list: **add a case when you add a
/// caller.**
///
/// Callers as of this change:
/// * `string/format.rs` — the interned format buffer, allocated long-lived.
/// * `thread.rs` (x2) — the spawn promise and its handle, malloc-resident, so
///   they carry no `GC_FLAG_ARENA` and the predicate short-circuits.
#[test]
fn pin_object_non_young_call_sites_are_never_young() {
    let _guard = CopyingNurseryTestGuard::new(1);

    unsafe {
        // `string/format.rs` pins a LONG-LIVED allocation.
        let longlived = crate::string::js_string_from_bytes_longlived(b"x".as_ptr(), 1);
        let ll_header = header_from_user_ptr(longlived as *const u8) as *mut GcHeader;
        assert!(
            !crate::gc::pin::pin_constrains_copying_minor_for_tests(ll_header),
            "format.rs pins a long-lived string; if that allocation ever moved \
             to Eden, pin_object_non_young there would become memory corruption"
        );

        // `string/intern.rs` pins every code-image literal at birth.
        let bytes = b"image-pin-site";
        let hash = crate::object::key_bytes_hash(bytes.as_ptr(), bytes.len());
        let image = crate::string::js_string_pool_atom(bytes.as_ptr(), bytes.len() as u32, hash, 0);
        let image_header = header_from_user_ptr(image as *const u8) as *mut GcHeader;
        assert!(!crate::gc::pin::pin_constrains_copying_minor_for_tests(
            image_header
        ));
        assert_ne!((*image_header).gc_flags & GC_FLAG_PINNED, 0);

        // `thread.rs` pins MALLOC-resident promise state: no GC_FLAG_ARENA, so
        // the predicate short-circuits before any space classification.
        let mut synthetic = std::ptr::read(ll_header);
        synthetic.gc_flags &= !crate::gc::GC_FLAG_ARENA;
        assert!(
            !crate::gc::pin::pin_constrains_copying_minor_for_tests(&mut synthetic),
            "a header without GC_FLAG_ARENA is malloc space and can never be \
             Eden/FromSurvivor"
        );

        // `shared_sab.rs` pins the SAB backing block: a process-global
        // `alloc_zeroed` with no `GC_FLAG_ARENA`, so it is malloc space by
        // construction and the latch must stay disarmed for it (#10925).
        let sab = crate::shared_sab::alloc_shared_sab(64);
        let sab_header = (sab as usize - crate::gc::GC_HEADER_SIZE) as *mut GcHeader;
        assert!(
            !crate::gc::pin::pin_constrains_copying_minor_for_tests(sab_header),
            "the SAB backing block is a process-global alloc_zeroed; if it were \
             ever young, pin_object_non_young there would be memory corruption"
        );

        // `object/class_value.rs` pins each class function object, which it
        // allocates born-tenured in the OLD arena.
        let class_fn = crate::object::class_value::class_value_ptr(0x7A11);
        let cf_header = header_from_user_ptr(class_fn as *const u8) as *mut GcHeader;
        assert!(
            !crate::gc::pin::pin_constrains_copying_minor_for_tests(cf_header),
            "a class function object is born in the old arena; if it were ever \
             young, pin_object_non_young there would be memory corruption"
        );

        // native_payload::link_ref pins the CELL, allocated by gc_malloc.
        // Its owner is young, but the pin itself must never arm the latch.
        let cell = crate::native_handle::native_handle_new_rust_payload(
            Box::into_raw(Box::new(1u8)) as *mut std::ffi::c_void,
            0x11919,
            &LATCH_PROBE_VTABLE,
            "latch callback probe",
            false,
        );
        let cell_header = header_from_user_ptr(cell as *const u8);
        assert_eq!((*cell_header).gc_flags & GC_FLAG_ARENA, 0);
        assert!(!crate::gc::pin::pin_constrains_copying_minor_for_tests(
            cell_header
        ));
        crate::gc::pin_object_non_young(cell_header);
        crate::gc::unpin_object(cell_header);
        crate::native_handle::native_handle_release_rust_payload(cell);

        // Control: a plain nursery object IS young, so the predicate the two
        // assertions above rely on is not vacuously false for everything.
        let young = young_leaf();
        let y_header = header_from_user_ptr(young as *const u8) as *mut GcHeader;
        assert!(
            crate::gc::pin::pin_constrains_copying_minor_for_tests(y_header),
            "control: a nursery object must be reported young, or this test \
             proves nothing about the two assertions above"
        );
    }
}

unsafe extern "C" fn drop_latch_probe(resource: *mut std::ffi::c_void, _: *mut std::ffi::c_void) {
    drop(Box::from_raw(resource as *mut u8));
}

static LATCH_PROBE_VTABLE: crate::native_payload::PayloadVTable =
    crate::native_payload::PayloadVTable {
        drop: drop_latch_probe,
        stream: None,
        release: crate::native_payload::ReleaseKind::Leaf,
    };
