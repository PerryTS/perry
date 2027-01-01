//! #7480 element-shape invariant: set / keep / clear across the whole
//! invalidation matrix.
//!
//! Every conjunct of the invariant gets its own named test, so a regression
//! names the rule it broke rather than "an assert failed". The GC-survival
//! half (the bit and the record riding a real copying minor) lives with the
//! other layout-trace tests, in `gc/tests/layout_trace/element_shape.rs` —
//! that is where the copying-nursery guards are.
//!
//! **Both files serialize on `element_shape::ELEMENT_SHAPE_TEST_LOCK`**, taken
//! as the FIRST statement of every test so unwind order drops the
//! state-restoring `…TestGuard`s while it is still held. `ELEMENT_SHAPES` is
//! thread-local and therefore already isolated per test thread, but
//! `ELEMENT_SHAPE_EPOCH` / `CLASS_SHAPE_GENERATION` / `ELEMENT_SHAPE_PROOF_SEQ`
//! are process-wide, so without the lock one test's clear is another test's
//! observation. The lock is poison-tolerant: a panicking test must not
//! cascade into every other one (#7490's ENV_LOCK, #7492's fix).

use super::*;
use crate::array::{
    js_array_alloc, js_array_delete, js_array_get_f64, js_array_push_f64, js_array_set_f64,
    js_array_set_length,
};
use crate::codegen_abi::LayoutWord;

/// Two distinct shaped classes, chosen well clear of the ids the runtime
/// registers for itself.
const CLASS_A: u32 = 0x0007_4801;
const CLASS_B: u32 = 0x0007_4802;
const CLASS_SAME_CLASS_VARIANT: u32 = 0x0007_4803;

fn instance(class_id: u32) -> f64 {
    let obj = crate::object::js_object_alloc(class_id, 2);
    crate::value::js_nanbox_pointer(obj as i64)
}

fn push(arr: *mut ArrayHeader, value: f64) -> *mut ArrayHeader {
    js_array_push_f64(arr, value)
}

/// Build the construction shape admitted by the compile-time collector, then
/// request the proof its generated preheader would consume. Most tests below
/// need a proven fixture; the demand-driven lifecycle itself has a dedicated
/// test.
fn built_from_pushes(class_id: u32, count: usize) -> *mut ArrayHeader {
    let mut arr = js_array_alloc(count as u32);
    for _ in 0..count {
        arr = push(arr, instance(class_id));
    }
    if count != 0 {
        let established = unsafe { ensure_element_shape(arr) }
            .expect("the homogeneous fixture must prove on demand");
        assert_eq!(established.class_id, class_id);
    }
    arr
}

fn proof(arr: *mut ArrayHeader) -> Option<ElementShapeProof> {
    unsafe { element_shape_proof(arr) }
}

// ---------------------------------------------------------------------------
// SET
// ---------------------------------------------------------------------------

#[test]
fn element_shape_record_keeps_the_hot_table_footprint() {
    assert_eq!(std::mem::size_of::<ElementShapeRecord>(), 24);
}

#[test]
fn pushes_do_not_create_an_unrequested_element_shape_proof() {
    let _serialized = test_serialize();
    let mut arr = js_array_alloc(8);
    for _ in 0..8 {
        arr = push(arr, instance(CLASS_A));
    }
    assert!(
        proof(arr).is_none(),
        "stores must not create an unused proof"
    );
    unsafe { assert!(!test_element_shape_bit_set(arr)) };
    assert!(!test_element_shape_record_exists(arr as usize));

    let requested = unsafe { ensure_element_shape(arr) }
        .expect("a consumer must still be able to prove the homogeneous array");
    assert_eq!(requested.class_id, CLASS_A);
    assert_eq!(requested.verified_len, 8);
    unsafe { assert!(test_element_shape_bit_set(arr)) };
    assert!(test_element_shape_record_exists(arr as usize));
}

#[test]
fn matching_pushes_extend_the_verified_prefix() {
    let _serialized = test_serialize();
    let mut arr = built_from_pushes(CLASS_A, 1);
    for _ in 1..8 {
        arr = push(arr, instance(CLASS_A));
    }
    let proof = proof(arr).expect("homogeneous pushes must keep the invariant");
    assert_eq!(proof.class_id, CLASS_A);
    assert_eq!(proof.verified_len, 8);
    assert_eq!(unsafe { (*arr).length }, 8);
}

#[test]
fn a_scan_establishes_the_invariant_for_an_array_built_outside_the_funnels() {
    let _serialized = test_serialize();
    // Direct slot writes, the way an inline array literal's codegen fills a
    // fresh allocation: nothing establishes the invariant on the way in.
    let arr = js_array_alloc(4);
    unsafe {
        let elements = crate::array::array_elements_ptr(arr as *const ArrayHeader);
        for i in 0..4 {
            // GC_STORE_AUDIT(INIT): fresh `js_array_alloc(4)` slots, filled the
            // way an inline array literal's codegen fills them — the point of
            // this test is that NO funnel runs, so a barriered helper would
            // defeat it. The array is nursery-fresh and never escapes this
            // test, and `ensure_element_shape` below is what must self-heal.
            std::ptr::write(elements.add(i), instance(CLASS_A).to_bits());
        }
        (*arr).length = 4;
        clear_element_shape(arr);
        assert!(proof(arr).is_none(), "no funnel ran, so no proof yet");
        let healed = ensure_element_shape(arr).expect("a homogeneous array must self-heal");
        assert_eq!(healed.class_id, CLASS_A);
        assert_eq!(healed.verified_len, 4);
    }
}

#[test]
fn ensure_declines_an_empty_array() {
    let _serialized = test_serialize();
    let arr = js_array_alloc(0);
    assert!(
        unsafe { ensure_element_shape(arr) }.is_none(),
        "an empty array's element shape is vacuous and must not be claimed"
    );
    unsafe { assert!(!test_element_shape_bit_set(arr)) };
}

#[test]
fn ensure_declines_a_mixed_array() {
    let _serialized = test_serialize();
    let mut arr = js_array_alloc(2);
    arr = push(arr, instance(CLASS_A));
    arr = push(arr, instance(CLASS_B));
    assert!(unsafe { ensure_element_shape(arr) }.is_none());
}

#[test]
fn ensure_is_idempotent_and_does_not_rescan_a_live_proof() {
    let _serialized = test_serialize();
    let arr = built_from_pushes(CLASS_A, 3);
    let first = unsafe { ensure_element_shape(arr) }.expect("already proven");
    let second = unsafe { ensure_element_shape(arr) }.expect("still proven");
    assert_eq!(first, second);
}

// ---------------------------------------------------------------------------
// CLEAR — value-shaped
// ---------------------------------------------------------------------------

#[test]
fn a_push_of_a_different_class_clears_the_invariant() {
    let _serialized = test_serialize();
    let mut arr = built_from_pushes(CLASS_A, 3);
    assert!(proof(arr).is_some());
    arr = push(arr, instance(CLASS_B));
    assert!(
        proof(arr).is_none(),
        "a mismatched element must retire the proof"
    );
    unsafe { assert!(!test_element_shape_bit_set(arr)) };
}

#[test]
fn a_push_of_a_non_pointer_clears_the_invariant() {
    let _serialized = test_serialize();
    let mut arr = built_from_pushes(CLASS_A, 3);
    arr = push(arr, 42.0);
    assert!(proof(arr).is_none());
}

#[test]
fn an_in_bounds_overwrite_with_a_matching_shape_keeps_the_invariant() {
    let _serialized = test_serialize();
    let arr = built_from_pushes(CLASS_A, 4);
    let before = proof(arr).expect("proven");
    let exact_hits_before = test_exact_shape_store_hits();
    js_array_set_f64(arr, 2, instance(CLASS_A));
    let after = proof(arr).expect("a same-class overwrite must keep the proof");
    assert_eq!(after.class_id, CLASS_A);
    assert_eq!(after.verified_len, 4);
    assert_eq!(after.epoch, before.epoch, "the proof itself is unchanged");
    assert!(
        test_exact_shape_store_hits() > exact_hits_before,
        "the already-validated exact shape should avoid another descriptor-table probe"
    );
}

#[test]
fn resolved_dense_pointer_overwrite_keeps_or_retires_element_shape_exactly() {
    let _serialized = test_serialize();
    let arr = built_from_pushes(CLASS_A, 3);
    let before = proof(arr).expect("proven");
    let fast_hits_before = crate::array::indexing::test_strict_dense_pointer_overwrite_hits();

    assert_eq!(
        crate::array::indexing::try_strict_dense_index_set(arr, 1, instance(CLASS_A)),
        Some(arr)
    );
    assert!(
        crate::array::indexing::test_strict_dense_pointer_overwrite_hits() > fast_hits_before,
        "an existing object-over-object slot must take the resolved pointer path"
    );
    let after = proof(arr).expect("a same-class resolved overwrite must keep the proof");
    assert_eq!(after, before);

    assert_eq!(
        crate::array::indexing::try_strict_dense_index_set(arr, 1, instance(CLASS_B)),
        Some(arr)
    );
    assert!(
        proof(arr).is_none(),
        "the pointer-over-pointer layout shortcut must still retire a mismatched element shape"
    );
}

#[test]
fn a_same_class_different_exact_shape_keeps_the_class_level_invariant() {
    let _serialized = test_serialize();
    let arr = built_from_pushes(CLASS_SAME_CLASS_VARIANT, 4);
    let before = proof(arr).expect("proven");
    let variant = instance(CLASS_SAME_CLASS_VARIANT);
    let obj = (variant.to_bits() & crate::value::POINTER_MASK) as *mut crate::object::ObjectHeader;
    let original_shape = unsafe { (*obj).shape_word() };
    unsafe { crate::object::shapes::transition_object_shape_semantics(obj) };
    assert_ne!(unsafe { (*obj).shape_word() }, original_shape);
    assert_eq!(
        element_identity_of_bits(variant.to_bits()).map(|identity| identity.0),
        Some(CLASS_SAME_CLASS_VARIANT),
        "the complete fallback classifier must retain same-class ordinary objects"
    );
    let record = record_for(arr as usize).expect("live class proof record");
    assert!(
        element_matches_record(variant.to_bits(), record),
        "a different exact shape must fall back to the class-level classifier"
    );

    js_array_set_f64(arr, 2, variant);
    unsafe {
        assert!(
            test_element_shape_bit_set(arr),
            "store must not clear the authority bit"
        )
    };
    let retained = record_for(arr as usize).expect("store must retain the class proof record");
    assert_eq!(retained.verified_len, unsafe { (*arr).length });
    assert_eq!(u64::from(retained.generation), class_shape_generation());
    let after = proof(arr).expect("same class with a different shape remains class-homogeneous");
    assert_eq!(after.class_id, CLASS_SAME_CLASS_VARIANT);
    assert_eq!(after.verified_len, 4);
    assert_eq!(after.epoch, before.epoch);
}

#[test]
fn an_in_bounds_overwrite_with_a_different_shape_clears_the_invariant() {
    let _serialized = test_serialize();
    let arr = built_from_pushes(CLASS_A, 4);
    js_array_set_f64(arr, 1, instance(CLASS_B));
    assert!(proof(arr).is_none());
}

#[test]
fn an_in_bounds_overwrite_with_a_number_clears_the_invariant() {
    let _serialized = test_serialize();
    let arr = built_from_pushes(CLASS_A, 4);
    js_array_set_f64(arr, 1, 7.0);
    assert!(proof(arr).is_none());
}

#[test]
fn re_establishing_after_a_clear_draws_a_fresh_proof_identity() {
    let _serialized = test_serialize();
    let mut arr = built_from_pushes(CLASS_A, 2);
    let before = proof(arr).expect("proven").epoch;
    js_array_set_f64(arr, 0, 1.0);
    assert!(proof(arr).is_none());
    // Rebuild a homogeneous array at the same address and re-prove it.
    js_array_set_f64(arr, 0, instance(CLASS_A));
    js_array_set_f64(arr, 1, instance(CLASS_A));
    arr = crate::array::header::clean_arr_ptr_mut(arr);
    let after = unsafe { ensure_element_shape(arr) }.expect("homogeneous again");
    assert_ne!(
        after.epoch, before,
        "a consumer must be able to tell a re-established proof from the retired one"
    );
}

// ---------------------------------------------------------------------------
// CLEAR — structural (holes, length)
// ---------------------------------------------------------------------------

#[test]
fn deleting_an_element_clears_the_invariant() {
    let _serialized = test_serialize();
    let arr = built_from_pushes(CLASS_A, 4);
    assert_eq!(js_array_delete(arr, 1), 1);
    assert!(
        proof(arr).is_none(),
        "a hole breaks 'every element is an object of class C'"
    );
}

#[test]
fn truncating_the_length_clears_the_invariant() {
    let _serialized = test_serialize();
    let arr = built_from_pushes(CLASS_A, 4);
    js_array_set_length(arr, 2.0);
    assert!(proof(arr).is_none());
}

#[test]
fn extending_the_length_with_holes_clears_the_invariant() {
    let _serialized = test_serialize();
    let arr = built_from_pushes(CLASS_A, 2);
    js_array_set_length(arr, 6.0);
    assert!(proof(arr).is_none());
}

#[test]
fn a_length_change_behind_the_runtimes_back_fails_the_proof_closed() {
    let _serialized = test_serialize();
    // The structural half of the matrix: nothing calls a funnel here, the
    // record's pinned `verified_len` is what catches it. This is what makes
    // `pop` and codegen's inline append safe without call sites of their own.
    let arr = built_from_pushes(CLASS_A, 4);
    assert!(proof(arr).is_some());
    // No funnel: the length word and the hole past it, written by hand.
    unsafe {
        // GC_STORE_AUDIT(POINTER_FREE): `TAG_HOLE` names nothing.
        crate::array::array_elements_ptr(arr)
            .add(3)
            .write(crate::value::TAG_HOLE);
        (*arr).length = 3;
    }
    assert!(
        proof(arr).is_none(),
        "a length that no longer matches the verified prefix must fail closed"
    );
}

#[test]
fn a_bulk_mutator_rebuild_clears_the_invariant() {
    let _serialized = test_serialize();
    // Bulk mutators that land in `rebuild_array_layout` must revoke the proof;
    // splice/unshift have the same obligation through their dense-move helper.
    let arr = built_from_pushes(CLASS_A, 4);
    assert!(proof(arr).is_some());
    unsafe { crate::array::header::rebuild_array_layout(arr) };
    assert!(proof(arr).is_none());
}

#[test]
fn declaring_a_numeric_layout_clears_the_invariant() {
    let _serialized = test_serialize();
    let arr = built_from_pushes(CLASS_A, 2);
    assert!(proof(arr).is_some());
    unsafe {
        crate::array::header::set_array_numeric_layout(
            arr,
            crate::array::header::NumericArrayLayout::RawF64,
        )
    };
    assert!(
        proof(arr).is_none(),
        "the numeric and element-shape invariants are mutually exclusive"
    );
}

// ---------------------------------------------------------------------------
// CLEAR — class-level (prototype surgery)
// ---------------------------------------------------------------------------

#[test]
fn prototype_writes_keep_proofs_and_an_instance_relink_retires_them() {
    let _serialized = test_serialize();
    // Class registration precedes birth; the operation under test below is
    // the subsequent prototype write, not registration of a live class.
    unsafe {
        crate::object::js_register_class_name(CLASS_A, b"ElementShapeA".as_ptr(), 13);
    }
    // First materialization installs the prototype identity. Establish that
    // identity before the arrays acquire their element-field proofs.
    let prototype = crate::object::class_decl_prototype_value(CLASS_A);
    assert!(crate::value::JSValue::from_bits(prototype.to_bits()).is_pointer());
    let a = built_from_pushes(CLASS_A, 2);
    let b = built_from_pushes(CLASS_B, 2);
    assert!(proof(a).is_some());
    assert!(proof(b).is_some());

    // A proof is about the elements' own fields, which no prototype member
    // can shadow: writing a method onto the class prototype retires nothing.
    let name = b"patched";
    unsafe {
        crate::object::js_register_prototype_method(
            CLASS_A,
            name.as_ptr(),
            name.len(),
            f64::from_bits(crate::value::TAG_UNDEFINED),
        );
    }
    assert!(
        proof(a).is_some(),
        "a prototype write must not retire the patched class's proofs"
    );
    assert!(proof(b).is_some(), "nor any other class's");

    // Replacing a live instance's [[Prototype]] is what retires them, and
    // the retirement is global: conservative in the safe direction.
    let element = js_array_get_f64(a, 0);
    let replacement = crate::value::js_nanbox_pointer(crate::object::js_object_alloc(0, 0) as i64);
    crate::object::js_object_set_prototype_of(element, replacement);
    assert!(
        proof(a).is_none(),
        "an instance relink must retire the relinked class's proofs"
    );
    assert!(
        proof(b).is_none(),
        "the generation bump is global — conservative in the safe direction"
    );
    // …and an array that is still homogeneous self-heals.
    assert_eq!(
        unsafe { ensure_element_shape(b) }.map(|p| p.class_id),
        Some(CLASS_B)
    );
}

// ---------------------------------------------------------------------------
// EPOCH
// ---------------------------------------------------------------------------

#[test]
fn a_clear_advances_the_global_epoch_and_a_keep_preserves_the_proof_identity() {
    let _serialized = test_serialize();
    let arr = built_from_pushes(CLASS_A, 3);
    let quiet = element_shape_epoch();
    let pinned = proof(arr).expect("proven").epoch;

    // A matching overwrite retires nothing. The *per-array* identity is the
    // deterministic half of this assertion — it lives in the thread-local
    // record, so no concurrent test can move it. The shared lock keeps other
    // element-shape tests out, but the global counter is also bumped by
    // prototype surgery anywhere in the suite, so asserting it "held still"
    // would be asserting something this test does not control.
    js_array_set_f64(arr, 0, instance(CLASS_A));
    assert_eq!(
        proof(arr).expect("still proven").epoch,
        pinned,
        "a keep must not retire the proof a consumer pinned"
    );

    // A mismatch does retire it, and that has to be visible in the global
    // word a hoisted guard re-reads.
    js_array_set_f64(arr, 0, instance(CLASS_B));
    assert!(proof(arr).is_none());
    assert!(
        element_shape_epoch() > quiet,
        "a clear must advance the word a hoisted guard re-reads"
    );
}

#[test]
fn the_check_helper_pins_class_and_proof_identity() {
    let _serialized = test_serialize();
    let arr = built_from_pushes(CLASS_A, 3);
    let proof = proof(arr).expect("proven");
    assert_eq!(
        crate::array::js_array_element_shape_check(arr, proof.class_id as i32, proof.epoch as i64),
        1
    );
    assert_eq!(
        crate::array::js_array_element_shape_check(arr, CLASS_B as i32, proof.epoch as i64),
        0,
        "a different class must not validate"
    );
    assert_eq!(
        crate::array::js_array_element_shape_check(
            arr,
            proof.class_id as i32,
            proof.epoch as i64 + 1
        ),
        0,
        "a stale proof identity must not validate"
    );
}

#[test]
fn the_ffi_query_reports_zero_for_an_unproven_array() {
    let _serialized = test_serialize();
    let arr = js_array_alloc(0);
    assert_eq!(crate::array::js_array_element_shape_class(arr), 0);
    assert_eq!(crate::array::js_array_element_shape_version(arr), -1);
    assert_eq!(crate::array::js_array_ensure_element_shape(arr), 0);
}

// ---------------------------------------------------------------------------
// Relocation
// ---------------------------------------------------------------------------

#[test]
fn growth_forwarding_carries_the_invariant_to_the_new_backing() {
    let _serialized = test_serialize();
    // `js_array_grow` copies `_reserved` verbatim and calls `layout_transfer`,
    // which is where `transfer_element_shape` hangs.
    let arr = built_from_pushes(CLASS_A, 2);
    let before = proof(arr).expect("proven");
    let grown = crate::array::js_array_grow(arr, 512);
    assert_ne!(grown as usize, arr as usize, "the array must actually move");
    let after = proof(grown).expect("the proof must follow the storage");
    assert_eq!(after, before);
    assert!(test_element_shape_record_exists(grown as usize));
    assert!(!test_element_shape_record_exists(arr as usize));
}

#[test]
fn a_transfer_without_a_record_fails_the_destination_closed() {
    let _serialized = test_serialize();
    let src = built_from_pushes(CLASS_A, 2);
    let dst = built_from_pushes(CLASS_A, 2);
    // Simulate the hazard the bit-is-authority rule exists for: the bit rides
    // a move whose record did not.
    test_clear_element_shape_table();
    transfer_element_shape(src as usize, dst as usize);
    assert!(
        proof(dst).is_none(),
        "a bit with no record must never read as a proof"
    );
    unsafe { assert!(!test_element_shape_bit_set(dst)) };
}

#[test]
fn a_fail_closed_transfer_leaves_no_record_for_the_next_array_to_inherit() {
    // The destination of a fail-closed transfer must be left with NO record,
    // not merely a cleared bit. A survivor there is exactly what a later
    // establishment could read an identity out of, which would silently
    // continue a *different* array's proof identity — defeating the very
    // versioning a consumer guards on. Two independent defences are asserted:
    // the record is gone, AND establishing draws a fresh identity anyway.
    let _serialized = test_serialize();
    let src = built_from_pushes(CLASS_A, 2);
    let dst = built_from_pushes(CLASS_A, 2);
    let doomed = proof(dst).expect("proven").epoch;

    // `src` proves nothing, so the transfer must fail closed at `dst`.
    unsafe { clear_element_shape(src) };
    transfer_element_shape(src as usize, dst as usize);

    assert!(
        !test_element_shape_record_exists(dst as usize),
        "a fail-closed transfer must not leave an orphan record at the destination"
    );
    unsafe { assert!(!test_element_shape_bit_set(dst)) };

    // Now establish at that very address, as a recycled allocation would.
    let reproven = unsafe { ensure_element_shape(dst) }.expect("still homogeneous");
    assert_ne!(
        reproven.epoch, doomed,
        "a re-established proof must not continue the retired proof's identity"
    );
}

#[test]
fn a_transfer_skips_the_table_only_when_neither_address_advertises_a_proof() {
    // #9792: `transfer_element_shape` runs for every relocated array, and its
    // `had_bit` verdict is free — two header words it has already read. When
    // neither address advertises a proof it takes the side table anyway, for
    // two removes that can only remove what no reader could reach. The gate
    // that skips that has exactly ONE safe shape, and this pins both halves.
    //
    // Arm 1 — neither bit set: skipping is correct, and the record it leaves
    // behind stays unreadable and cannot donate its identity.
    // Arm 2 — the DESTINATION still advertises one: skipping would leave a
    // live proof describing storage that has just been overwritten, so the
    // gate must NOT fire on `!had_bit` alone.
    let _serialized = test_serialize();

    // Arm 1.
    let src = built_from_pushes(CLASS_A, 2);
    let dst = built_from_pushes(CLASS_A, 2);
    let survivor = proof(dst).expect("proven").epoch;
    unsafe { clear_element_shape(src) };
    unsafe { test_clear_element_shape_bit_only(dst) };
    assert!(
        test_element_shape_record_exists(dst as usize),
        "the fixture must actually leave a record behind the cleared bit"
    );

    transfer_element_shape(src as usize, dst as usize);

    assert!(
        proof(dst).is_none(),
        "the bit is the sole authority for a read, so a record behind a \
         cleared bit must not read as a proof"
    );
    let reproven = unsafe { ensure_element_shape(dst) }.expect("still homogeneous");
    assert_ne!(
        reproven.epoch, survivor,
        "establishing draws a fresh identity from ELEMENT_SHAPE_PROOF_SEQ, so \
         a survivor record can never donate its epoch"
    );

    // Arm 2: source proves nothing, destination still advertises a proof.
    let src2 = built_from_pushes(CLASS_A, 2);
    let dst2 = built_from_pushes(CLASS_A, 2);
    unsafe { clear_element_shape(src2) };
    assert!(
        unsafe { test_element_shape_bit_set(dst2) },
        "the fixture must leave the destination advertising a proof"
    );

    transfer_element_shape(src2 as usize, dst2 as usize);

    unsafe {
        assert!(
            !test_element_shape_bit_set(dst2),
            "a transfer whose source proved nothing must still fail the \
             destination closed — gating on `!had_bit` alone would leave a \
             live proof over storage the move has just replaced"
        );
    }
    assert!(
        !test_element_shape_record_exists(dst2 as usize),
        "and it must take the destination's record with it"
    );
}

// ---------------------------------------------------------------------------
// Lifecycle hooks — what stops a recycled address inheriting a stale identity
// ---------------------------------------------------------------------------

#[test]
fn forget_element_shape_removes_the_record_on_address_recycling() {
    // Reached from `gc::layout_clear_for_ptr` on object death — the only path
    // that REMOVES the record rather than clearing the bit.
    let _serialized = test_serialize();
    let arr = built_from_pushes(CLASS_A, 3);
    let retired = proof(arr).expect("proven").epoch;
    assert!(test_element_shape_record_exists(arr as usize));

    forget_element_shape(arr as usize);

    assert!(
        !test_element_shape_record_exists(arr as usize),
        "a dead allocation's record must not outlive it"
    );
    unsafe { assert!(!test_element_shape_bit_set(arr)) };
    assert!(proof(arr).is_none());

    let reused = unsafe { ensure_element_shape(arr) }.expect("still homogeneous");
    assert_ne!(
        reused.epoch, retired,
        "an address reused after a death must not inherit the dead proof's identity"
    );
}

#[test]
fn pruning_dead_owners_removes_their_records() {
    // `gc::dead_owner::fan_out` calls this with the collection's liveness
    // predicate, on the dead-owner hook every address-keyed side table shares.
    let _serialized = test_serialize();
    let dead = built_from_pushes(CLASS_A, 2);
    let live = built_from_pushes(CLASS_A, 2);
    assert!(test_element_shape_record_exists(dead as usize));
    assert!(test_element_shape_record_exists(live as usize));

    let dead_key = dead as usize;
    prune_dead_element_shape_owners(&|owner| owner == dead_key);

    assert!(
        !test_element_shape_record_exists(dead as usize),
        "a provably dead owner's record must be pruned"
    );
    assert!(
        test_element_shape_record_exists(live as usize),
        "a live owner's record must survive the prune"
    );
    assert!(
        proof(live).is_some(),
        "pruning must not disturb a live array's proof"
    );
}

// ---------------------------------------------------------------------------
// #10123 — CLASS-0 (plain-object) element arrays.
//
// A `JSON.parse`'d record has `class_id == 0` and an ordinary birth ShapeId
// (`object/json_construction.rs`), so the class-keyed invariant declined every
// parsed record array: `element_identity_of_bits` refused class 0 outright and
// no proof was ever established. The proof below is keyed on the EXACT ShapeId
// instead, which is strictly narrower than a class-level match — and it has to
// be, because "same class" is vacuous when the class is 0.
// ---------------------------------------------------------------------------

/// A keys array of heap-allocated interned property names, the shape a
/// parser's canonical keys array has.
fn keys_array(names: &[&str]) -> *mut ArrayHeader {
    let keys = crate::array::js_array_alloc_with_length(names.len() as u32);
    for (index, name) in names.iter().enumerate() {
        let string = crate::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        crate::array::js_array_set(keys, index as u32, crate::JSValue::string_ptr(string));
    }
    keys
}

/// `(keys, shape_id)` for a plain ordinary shape over `names`.
fn record_shape(names: &[&str]) -> (*mut ArrayHeader, u32) {
    let keys = keys_array(names);
    let shape_id = crate::object::shapes::layout_for_keys_ensure(keys, names.len() as u32);
    assert_ne!(
        shape_id,
        LayoutWord(0),
        "test premise: the keys must mint a shape"
    );
    (keys, shape_id.0)
}

/// One class-0 ordinary record, birthed exactly the way
/// `object/json_construction.rs` births a parsed one: class 0, marked
/// plain-ordinary before the shape is stamped from the canonical keys array,
/// values in key order.
fn json_like_record(keys: *mut ArrayHeader, shape_id: LayoutWord, field_count: u32) -> f64 {
    let obj = crate::object::alloc_plain::alloc_plain_record_inline_keys_stamped(
        field_count,
        keys,
        shape_id,
    );
    unsafe {
        assert_eq!(
            (*obj).class_id,
            0,
            "test premise: the fixture record must be class 0"
        );
        assert_eq!(
            LayoutWord((*obj).shape_word()),
            shape_id,
            "test premise: the fixture record must carry the requested shape"
        );
    }
    crate::value::js_nanbox_pointer(obj as i64)
}

#[test]
fn a_homogeneous_class_zero_record_array_proves_on_its_shape_id() {
    let _serialized = test_serialize();
    let (keys, shape_id) = record_shape(&["id", "name"]);
    let mut arr = js_array_alloc(4);
    for _ in 0..4 {
        arr = push(arr, json_like_record(keys, LayoutWord(shape_id), 2));
    }

    let established = unsafe { ensure_element_shape(arr) }
        .expect("a homogeneous class-0 record array must prove (#10123)");
    assert_eq!(
        established.class_id, 0,
        "the proof stays class 0 — every class-keyed consumer must read it as `no class`"
    );
    assert_eq!(established.ordinary_shape_id, LayoutWord(shape_id));
    assert_eq!(established.verified_len, 4);

    // The FFI the clone's shape-keyed preheader calls.
    assert_eq!(
        js_array_ensure_element_shape_ordinary(arr),
        shape_id as i32,
        "the shape-keyed entry point must hand back the exact ShapeId"
    );
    // ... and the class-keyed one still answers 0, so a class-keyed preheader
    // comparing against its own (nonzero) class id takes the slow clone.
    assert_eq!(
        js_array_ensure_element_shape(arr),
        0,
        "a class-0 proof must never read as a class proof"
    );
}

#[test]
fn a_mixed_shape_class_zero_record_array_declines() {
    let _serialized = test_serialize();
    let (keys_a, shape_a) = record_shape(&["id", "name"]);
    let (keys_b, shape_b) = record_shape(&["id", "name", "extra"]);
    assert_ne!(shape_a, shape_b, "test premise: two distinct shapes");
    let mut arr = js_array_alloc(4);
    arr = push(arr, json_like_record(keys_a, LayoutWord(shape_a), 2));
    arr = push(arr, json_like_record(keys_a, LayoutWord(shape_a), 2));
    arr = push(arr, json_like_record(keys_b, LayoutWord(shape_b), 3));

    assert!(
        unsafe { ensure_element_shape(arr) }.is_none(),
        "a record with a DIFFERENT key set must decline the whole array — this is \
         the heterogeneous JSON case, and admitting it would licence a field read \
         at a slot the second shape does not have"
    );
    assert_eq!(js_array_ensure_element_shape_ordinary(arr), 0);
}

#[test]
fn class_zero_record_declines_a_different_shape() {
    // The load-bearing narrowing: `element_matches_record`'s class-level
    // fallbacks are vacuous for class 0 (every plain object shares it), so a
    // class-0 record is matched on its exact ShapeId and nothing else.
    let _serialized = test_serialize();
    let (keys_a, shape_a) = record_shape(&["id", "name"]);
    let (keys_b, shape_b) = record_shape(&["id", "flag"]);
    assert_ne!(shape_a, shape_b);
    let mut arr = js_array_alloc(4);
    for _ in 0..3 {
        arr = push(arr, json_like_record(keys_a, LayoutWord(shape_a), 2));
    }
    assert_eq!(
        unsafe { ensure_element_shape(arr) }
            .expect("proven")
            .ordinary_shape_id,
        LayoutWord(shape_a)
    );

    js_array_set_f64(arr, 1, json_like_record(keys_b, LayoutWord(shape_b), 2));

    assert!(
        proof(arr).is_none(),
        "a same-class (class 0) but different-SHAPE store must clear the proof"
    );
    unsafe { assert!(!test_element_shape_bit_set(arr)) };
}

#[test]
fn class_zero_proof_keeps_a_same_shape_store_and_clears_a_primitive_one() {
    let _serialized = test_serialize();
    let (keys, shape_id) = record_shape(&["id", "name"]);
    let mut arr = js_array_alloc(4);
    for _ in 0..3 {
        arr = push(arr, json_like_record(keys, LayoutWord(shape_id), 2));
    }
    let established = unsafe { ensure_element_shape(arr) }.expect("proven");

    js_array_set_f64(arr, 1, json_like_record(keys, LayoutWord(shape_id), 2));
    let kept = proof(arr).expect("a same-shape store must keep the proof");
    assert_eq!(kept.epoch, established.epoch, "the proof identity survives");
    assert_eq!(kept.ordinary_shape_id, LayoutWord(shape_id));

    js_array_set_f64(arr, 1, 42.0);
    assert!(
        proof(arr).is_none(),
        "a primitive store must clear a class-0 proof like any other"
    );
}

#[test]
fn a_class_keyed_proof_reports_no_ordinary_shape_id_to_the_shape_keyed_entry() {
    // The two proofs are not interchangeable: a class-keyed record matches at
    // CLASS level, so its `ordinary_shape_id` is the first element's shape and
    // not a per-element guarantee. Handing it to the shape-keyed clone would
    // licence an exact-shape read on a proof that never checked shapes.
    let _serialized = test_serialize();
    let arr = built_from_pushes(CLASS_A, 3);
    assert_eq!(js_array_ensure_element_shape(arr), CLASS_A as i32);
    assert_eq!(
        js_array_ensure_element_shape_ordinary(arr),
        0,
        "a class-keyed proof must not hand its shape id to the shape-keyed clone"
    );
    assert_eq!(
        proof(arr).expect("proven").class_id,
        CLASS_A,
        "and the class-keyed proof itself is unchanged"
    );
}

#[test]
fn class_zero_admission_does_not_disturb_class_keyed_proofs() {
    let _serialized = test_serialize();
    let arr = built_from_pushes(CLASS_A, 4);
    let established = proof(arr).expect("proven");
    assert_eq!(established.class_id, CLASS_A);
    assert_ne!(
        established.ordinary_shape_id,
        LayoutWord(0),
        "a class instance still carries an exact ordinary shape id"
    );

    // A class-B store still clears; a class-A store with a DIFFERENT shape
    // still keeps through the class-level fallback (the behaviour #10123 must
    // not narrow for a nonzero class).
    js_array_set_f64(arr, 1, instance(CLASS_A));
    assert!(proof(arr).is_some(), "a same-class store must still keep");
    js_array_set_f64(arr, 1, instance(CLASS_B));
    assert!(proof(arr).is_none(), "a different-class store must clear");
}

// ---------------------------------------------------------------------------
// #10123 — the shape's key -> inline slot query the clone's preheader asks.
// ---------------------------------------------------------------------------

#[test]
fn the_ordinary_slot_query_answers_the_key_position() {
    let _serialized = test_serialize();
    let (_keys, shape_id) = record_shape(&["id", "name", "score"]);
    for (index, name) in ["id", "name", "score"].iter().enumerate() {
        let key = crate::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        assert_eq!(
            crate::object::shapes::js_shape_ordinary_inline_slot_for_key(
                shape_id,
                crate::JSValue::string_ptr(key).bits(),
            ),
            index as i32,
            "slot k must be key position k for a plain birth-stamped shape"
        );
    }
}

#[test]
fn the_ordinary_slot_query_declines_an_absent_key_and_an_unknown_shape() {
    let _serialized = test_serialize();
    let (_keys, shape_id) = record_shape(&["id", "name"]);
    let missing = crate::js_string_from_bytes(b"nope".as_ptr(), 4);
    assert_eq!(
        crate::object::shapes::js_shape_ordinary_inline_slot_for_key(
            shape_id,
            crate::JSValue::string_ptr(missing).bits(),
        ),
        -1
    );
    assert_eq!(
        crate::object::shapes::js_shape_ordinary_inline_slot_for_key(0, {
            let key = crate::js_string_from_bytes(b"id".as_ptr(), 2);
            crate::JSValue::string_ptr(key).bits()
        }),
        -1,
        "shape id 0 names no descriptor"
    );
}

#[test]
fn the_ordinary_slot_query_matches_an_sso_immediate_against_a_heap_key() {
    // Codegen hands the key over as the whole NaN-boxed pool value, and a
    // short property name ("id") reaches the pool as an SSO IMMEDIATE whose
    // masked low bits are packed characters, not an address. A pointer-only
    // comparison would answer -1 for exactly the key names this optimization
    // exists for.
    let _serialized = test_serialize();
    let (_keys, shape_id) = record_shape(&["id", "name"]);
    let heap = crate::js_string_from_bytes(b"id".as_ptr(), 2);
    let sso = unsafe { crate::string::short_ascii_sso_bits(heap) }
        .expect("test premise: `id` fits the SSO immediate form");
    assert_ne!(
        sso,
        crate::JSValue::string_ptr(heap).bits(),
        "test premise: the two representations really are different bits"
    );
    assert_eq!(
        crate::object::shapes::js_shape_ordinary_inline_slot_for_key(shape_id, sso),
        0
    );
}
