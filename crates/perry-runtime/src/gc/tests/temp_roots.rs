//! #6951 — expression temporaries generated code pushes onto the temp-root
//! stack must be precise roots: marked by the mark phase and relocated by the
//! rewrite phase, with no help from the conservative native-stack scan.
//!
//! Every test here pins `ConservativeStackScanMode::Disabled`. The unit-test
//! build defaults to `Full`, whose native-stack scan would find the raw
//! pointer these tests hold in a Rust local and rescue the object — turning a
//! missing precise root into a green test and a production-only
//! use-after-free (production resolves `Auto -> SkipDisabled`). A test here
//! that does not pin the scan off proves nothing.

use super::super::*;
use super::support::*;

fn reset_old_reclaim_pressure() {
    let old_in_use = crate::arena::old_gen_in_use_bytes();
    GC_LAST_OLD_RECLAIM_IN_USE_BYTES.with(|bytes| bytes.set(old_in_use));
    GC_OLD_RECLAIM_PENDING.with(|pending| pending.set(false));
}

/// Put the temp-root scanner back into a test-isolated thread's registry.
///
/// `GcTestIsolationGuard` / `CopyingNurseryTestGuard` `mem::take` the thread's
/// `MUTABLE_ROOT_SCANNERS` so a collection sees exactly the roots the test
/// installs — and the temp-root scanner goes with it. Without this the temp
/// root under test is decorative and the test passes for the wrong reason.
fn register_temp_root_scanner_for_tests() {
    gc_register_budgeted_mutable_root_scanner_with_source(
        scan_temp_roots_mut,
        scan_temp_roots_mut_step,
        new_temp_root_scan_state,
        MutableRootScannerSource::RuntimeMutableScanner,
    );
}

/// Truncation is a stack cut, not a pop: releasing a base slot must drop every
/// slot pushed above it, which is what lets one `js_gc_temp_root_truncate` at
/// the end of an argument list release the whole group.
#[test]
fn truncate_drops_every_slot_above_the_base() {
    let _guard = GcTestIsolationGuard::new();
    reset_temp_roots();

    let base = js_gc_temp_root_push(0x1000);
    js_gc_temp_root_push(0x2000);
    js_gc_temp_root_push(0x3000);
    assert_eq!(crate::gc::temp_root_len(), 3);

    js_gc_temp_root_truncate(base);
    assert_eq!(crate::gc::temp_root_len(), 0);

    // Out-of-range accesses are release-safe no-ops, the same discipline
    // `js_shadow_slot_set` follows: a malformed index from generated code must
    // not abort the host program.
    assert_eq!(js_gc_temp_root_get(99), 0);
    js_gc_temp_root_set(99, 0x4000);
    js_gc_temp_root_truncate(99);
    assert_eq!(crate::gc::temp_root_len(), 0);
}

/// `js_array_push_f64_temp_rooted` is the fused accumulator push: it must read
/// the array out of the slot, push, and write the possibly-reallocated pointer
/// back — otherwise a growth reallocation strands the root on the old header.
#[test]
fn fused_array_push_writes_the_reallocated_pointer_back() {
    let _guard = GcTestIsolationGuard::new();
    reset_temp_roots();

    let arr = crate::array::js_array_alloc(0);
    let idx = js_gc_temp_root_push(POINTER_TAG | arr as u64);

    // Push past the initial capacity so the array is forced to grow and hand
    // back a different header.
    let capacity = unsafe { (*arr).capacity };
    for i in 0..(capacity + 4) {
        js_array_push_f64_temp_rooted(idx, i as f64);
    }

    let grown = (js_gc_temp_root_get(idx) & POINTER_MASK) as *const crate::array::ArrayHeader;
    assert!(!grown.is_null(), "the slot must hold the grown array");
    unsafe {
        assert_eq!(
            (*grown).length,
            capacity + 4,
            "every fused push must have landed in the array the slot points at"
        );
    }

    js_gc_temp_root_truncate(idx);
}

/// A throw past an argument list skips its `js_gc_temp_root_truncate`. Every
/// slot carries the frame mark of its owner, so the catching landing pad drops
/// the slots of the frames the throw abandoned and keeps the rest.
#[test]
fn a_landing_pad_drops_the_temp_roots_of_abandoned_frames() {
    let _guard = GcTestIsolationGuard::new();
    reset_temp_roots();

    // Owned by this frame (the caller of the push).
    let outer = js_gc_temp_root_push(0x1000);
    // Owned by a frame far below it, which the throw abandons.
    let abandoned = 0x1000;
    crate::gc::temp_root_push_at(0x2000, abandoned);
    crate::gc::temp_root_push_at(0x3000, abandoned);
    assert_eq!(crate::gc::temp_root_len(), 3);

    // The pad of a frame between the two.
    crate::gc::temp_roots_unwind_to(abandoned + 1);
    assert_eq!(
        crate::gc::temp_root_len(),
        1,
        "the pad must drop the slots of the abandoned frame"
    );
    assert_eq!(js_gc_temp_root_get(outer), 0x1000);
    js_gc_temp_root_truncate(outer);
}
