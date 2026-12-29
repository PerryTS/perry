//! Who may use `pin_object_non_young`.

use super::super::*;
use super::support::*;

/// #7650 follow-up: every `pin_object_non_young` call site must really be
/// non-young, because that variant deliberately skips the space classifier and
/// leaves the pin to the next full root scan.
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
        let ll_header = header_from_user_ptr(longlived as *const u8);
        assert!(
            !crate::gc::pin::pin_is_of_young_cell(ll_header),
            "format.rs pins a long-lived string; if that allocation ever moved \
             to Eden, pin_object_non_young there would become memory corruption"
        );

        // `string/intern.rs` pins every code-image literal at birth.
        let bytes = b"image-pin-site";
        let hash = crate::object::key_bytes_hash(bytes.as_ptr(), bytes.len());
        let image = crate::string::js_string_pool_atom(bytes.as_ptr(), bytes.len() as u32, hash, 0);
        let image_header = header_from_user_ptr(image as *const u8);
        assert!(!crate::gc::pin::pin_is_of_young_cell(image_header));
        assert_ne!((*image_header).gc_flags & GC_FLAG_PINNED, 0);

        // `thread.rs` pins MALLOC-resident promise state: no GC_FLAG_ARENA, so
        // the predicate short-circuits before any space classification.
        let mut synthetic = std::ptr::read(ll_header);
        synthetic.gc_flags &= !crate::gc::GC_FLAG_ARENA;
        assert!(
            !crate::gc::pin::pin_is_of_young_cell(&mut synthetic),
            "a header without GC_FLAG_ARENA is malloc space and can never be \
             Eden/FromSurvivor"
        );

        // `shared_sab.rs` pins the SAB backing block: a process-global
        // `alloc_zeroed` with no `GC_FLAG_ARENA`, so it is malloc space by
        // construction so its pin needs no young root (#10925).
        let sab = crate::shared_sab::alloc_shared_sab(64);
        let sab_header = (sab as usize - crate::gc::GC_HEADER_SIZE) as *mut GcHeader;
        assert!(
            !crate::gc::pin::pin_is_of_young_cell(sab_header),
            "the SAB backing block is a process-global alloc_zeroed; if it were \
             ever young, pin_object_non_young there would be memory corruption"
        );

        // `object/class_value.rs` pins each class function object, which it
        // allocates born-tenured in the OLD arena.
        let class_fn = crate::object::class_value::class_value_ptr(0x7A11);
        let cf_header = header_from_user_ptr(class_fn as *const u8);
        assert!(
            !crate::gc::pin::pin_is_of_young_cell(cf_header),
            "a class function object is born in the old arena; if it were ever \
             young, pin_object_non_young there would be memory corruption"
        );

        // native_payload::link_ref pins the CELL, allocated by gc_malloc.
        // Its owner is young, but the pinned cell itself is not.
        let cell = crate::native_handle::native_handle_new_rust_payload(
            Box::into_raw(Box::new(1u8)) as *mut std::ffi::c_void,
            0x11919,
            &PIN_PROBE_VTABLE,
            "pin callback probe",
            false,
        );
        let cell_header = header_from_user_ptr(cell as *const u8);
        assert_eq!((*cell_header).gc_flags & GC_FLAG_ARENA, 0);
        assert!(!crate::gc::pin::pin_is_of_young_cell(cell_header));
        crate::gc::pin_object_non_young(cell_header);
        crate::gc::unpin_object(cell_header);
        crate::native_handle::native_handle_release_rust_payload(cell);

        // Control: a plain nursery object IS young, so the predicate the two
        // assertions above rely on is not vacuously false for everything.
        let young = young_leaf();
        let y_header = header_from_user_ptr(young as *const u8);
        assert!(
            crate::gc::pin::pin_is_of_young_cell(y_header),
            "control: a nursery object must be reported young, or this test \
             proves nothing about the two assertions above"
        );
    }
}

unsafe extern "C" fn drop_pin_probe(resource: *mut std::ffi::c_void, _: *mut std::ffi::c_void) {
    drop(Box::from_raw(resource as *mut u8));
}

static PIN_PROBE_VTABLE: crate::native_payload::PayloadVTable =
    crate::native_payload::PayloadVTable {
        drop: drop_pin_probe,
        stream: None,
        release: crate::native_payload::ReleaseKind::Leaf,
    };
