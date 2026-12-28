//! #7274 — `fs.readdir`'s options object must survive the allocation that the
//! `withFileTypes` lookup performs.
//!
//! `fs/dirent.rs::options_field_value` roots the options value before `options_get`
//! allocates the key, and decodes the refreshed value afterwards. Without that handle a
//! minor landing on the key allocation either sweeps the object or evacuates it and leaves the decoded pointer naming
//! retired from-space.
//!
//! `{ withFileTypes: true }` is a fresh object literal at every call site, so
//! it is a nursery object — precisely the generation the minor triggered by the
//! next allocation relocates.
//!
//! ## Why this lives in a Rust unit test rather than a `.ts` witness
//!
//! `scripts/gc_root_dominance_check.py` reads emitted LLVM IR and this
//! function is hand-written Rust the compiler never sees, so the static gate is
//! structurally blind to it (CLAUDE.md, "a runtime-side cache of a raw heap
//! pointer is a GC root, and the static checker cannot see it"). A `.ts`
//! reproducer would additionally need a real filesystem, a real `readdir`, and
//! GC pressure landing inside one 3-instruction window. Driving the collection
//! from the test is deterministic and needs no knob.
//!
//! ## Which configuration this bites in — stated precisely
//!
//! `gc_check_trigger`'s alloc-point arm engages
//! `ManualGcScanGuard::force_full_scan(NurseryChurnSlackValve)` (unconditional
//! since #7682). When that guard *engages*, the conservative native-stack scan
//! both retains the raw local and makes the copying minor ineligible
//! (`CopiedMinorFallbackReason::ConservativeStack`), so the pre-fix code
//! survives — the address neither dies nor moves.
//!
//! It does not always engage. `force_full_scan` is a no-op whenever
//! `CONSERVATIVE_STACK_SCAN_OVERRIDE` is already set, and
//! `conservative_stack_scan_mode` lets an explicit
//! `PERRY_CONSERVATIVE_STACK_SCAN` env value beat any pin. So
//! `PERRY_CONSERVATIVE_STACK_SCAN=off` — the arm every issue in this family
//! reproduces on — removes the valve and the alloc-point minor evacuates.
//!
//! These tests run in exactly that configuration and say so out loud rather
//! than inheriting it: `CopyingNurseryTestGuard` pins the mode to `Auto`, which
//! `conservative_stack_scan_decision_for` resolves to `SkipDisabled` — the same
//! decision `PERRY_CONSERVATIVE_STACK_SCAN=off` produces. So the honest claim
//! is not "this crashed a shipped default build"; it is "the valve masking it
//! is a bounded valve #7148 documents as such, and with the valve off the
//! read lands on retired from-space, deterministically."
//!
//! ## What makes it able to fail
//!
//! The options object is held by NOTHING except the function under test: the
//! test never installs it in a shadow slot and it is not reachable from any
//! registered root. So the only thing that can keep it alive and correct
//! across the key allocation is the `RuntimeHandleScope` inside
//! `options_field_value` itself.
//!
//! And the collection is asserted to have MOVED something — a separately
//! rooted sentinel allocated in the same nursery must come back at a different
//! address. Without that, a cycle that collected nothing would let this file
//! pass while proving nothing (CLAUDE.md, "a gate must assert its subject was
//! live"). Pacing is left at the shipped default deliberately: pinning
//! `force_legacy_gc_pacing` (scavenge off, polls off) routes the trigger to the
//! budgeted stepper, which is non-moving by construction — under that guard the
//! sentinel never moves and the file certifies nothing. That was observed, not
//! assumed.
//!
//! SABOTAGE RECORD: changing `options_field_value` to decode, then allocate, then
//! dereference fails `readdir_options_object_survives_the_with_file_types_key_allocation` and
//! leaves the negative test green — the negative one is a regression guard, not
//! a discriminator, and is labelled as such below.

use super::*;

/// Build an options object that inherits `withFileTypes: true` in the nursery and
/// return it NaN-boxed. An own data property is read from its slot and allocates
/// nothing; an inherited one goes through the key allocation this file is about.
///
/// Runs under suppressed triggers: `js_object_set_field_by_name` allocates the
/// keys array, and a collection there would move `obj` — which this function
/// holds as a bare local — out from under the setup, failing the test for a
/// reason that has nothing to do with the subject.
fn with_file_types_options_object(_trigger_guard: &GcTriggerThresholdTestGuard) -> (f64, usize) {
    let proto = crate::object::js_object_alloc(0, 1);
    let key = crate::string::js_string_from_bytes(b"withFileTypes".as_ptr(), 13);
    crate::object::js_object_set_field_by_name(proto, key, f64::from_bits(crate::value::TAG_TRUE));
    let created = crate::object::js_object_create(f64::from_bits(ptr_bits(proto as usize)));
    let obj = crate::value::js_nanbox_get_pointer(created) as *mut crate::object::ObjectHeader;
    assert!(
        crate::arena::pointer_in_nursery(obj as usize),
        "the options object must be a movable nursery object or the test \
         exercises nothing"
    );
    (f64::from_bits(ptr_bits(obj as usize)), obj as usize)
}
