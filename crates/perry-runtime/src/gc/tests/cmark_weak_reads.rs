//! Weak reads inside a full marking cycle (`pheap::cmark`).
//!
//! Each fixture: at the cycle's start only a weak place names an old object;
//! the marker runs dry; the program reads the object from that place and
//! stores it into an old object the marker has; the cycle ends by the marker's
//! row and the sweep is finished. The object must be there. With the sabotage
//! word `noweakread` the same read is not handed to the marker, and the object
//! is freed while the old one names it.
use super::super::*;
use super::support::*;
use crate::pheap::cmark;

/// Shadow slots: the old object stored into, and up to two weak places.
const KEEP: u32 = 0;
const A: u32 = 1;
const B: u32 = 2;

fn old_bits() -> u64 {
    ptr_bits(unsafe { alloc_old_test_object(1).0 } as usize)
}
fn value(slot: u32) -> f64 {
    f64::from_bits(js_shadow_slot_get(slot))
}
fn alive(bits: u64) -> bool {
    crate::pheap::is_cell_start((bits & POINTER_MASK) as usize - GC_HEADER_SIZE)
}

/// Run one cycle. `seed` fills the weak place and returns nothing it holds;
/// `read` returns the word it read. True when the word's cell is allocated
/// after the sweep.
fn survives(sab: u16, seed: &mut dyn FnMut(), read: &mut dyn FnMut() -> u64) -> bool {
    let _guard = CopyingNurseryTestGuard::new(3);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    js_shadow_slot_set(KEEP, old_bits());
    seed();
    cmark::configure(true, 0, sab);
    cmark::end_by_row_in_tests();
    assert!(cmark::request_start());
    let _ = gc_collect_minor();
    assert!(cmark::phase() == cmark::Phase::Marking, "the cycle started");
    cmark::run_to_end();
    let word = read();
    assert!(
        word & POINTER_MASK != 0,
        "the weak place still held its object"
    );
    let keep = (js_shadow_slot_get(KEEP) & POINTER_MASK) as *mut crate::ObjectHeader;
    crate::object::js_object_set_field(keep, 0, crate::JSValue::from_bits(word));
    assert!(cmark::ends_by_row());
    let _ = gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot {
        kind: GcTriggerKind::Direct,
        steps_before: Some(GcStepSnapshot::current()),
    });
    pheap_cycle::finish_pending_sweep();
    assert!(cmark::phase() == cmark::Phase::Idle);
    cmark::configure(false, 0, 0);
    alive(word)
}

fn check(seed: &mut dyn FnMut(), read: &mut dyn FnMut() -> u64) {
    assert!(survives(0, seed, read), "a weakly read object was freed");
    assert!(
        !survives(cmark::SAB_NOWEAKLOG, seed, read),
        "noweakread: the fixture does not depend on the weak read"
    );
}

fn weak_ref_to(bits: u64) -> u64 {
    ptr_bits(crate::weakref::js_weakref_new(f64::from_bits(bits)) as usize)
}

#[test]
fn weakref_deref_in_a_cycle() {
    check(
        &mut || js_shadow_slot_set(A, weak_ref_to(old_bits())),
        &mut || crate::weakref::js_weakref_deref(value(A)).to_bits(),
    );
}

/// The key too is only weakly reachable: a value whose key the marker has is
/// kept by the ephemeron rule at the end.
#[test]
fn weakmap_get_in_a_cycle() {
    check(
        &mut || {
            js_shadow_slot_set(B, ptr_bits(crate::weakref::js_weakmap_new() as usize));
            let key = old_bits();
            crate::weakref::js_weakmap_set(
                value(B),
                f64::from_bits(key),
                f64::from_bits(old_bits()),
            );
            js_shadow_slot_set(A, weak_ref_to(key));
        },
        &mut || {
            let key = crate::weakref::js_weakref_deref(value(A));
            crate::weakref::js_weakmap_get(value(B), key).to_bits()
        },
    );
}

#[test]
fn weak_collection_listing_in_a_cycle() {
    check(
        &mut || {
            js_shadow_slot_set(B, ptr_bits(crate::weakref::js_weakmap_new() as usize));
            crate::weakref::js_weakmap_set(
                value(B),
                f64::from_bits(old_bits()),
                f64::from_bits(old_bits()),
            );
        },
        &mut || {
            let map = (js_shadow_slot_get(B) & POINTER_MASK) as *const crate::ObjectHeader;
            crate::weakref::weak_collection_entries(map)[0].1.to_bits()
        },
    );
}

#[test]
fn atom_lookup_in_a_cycle() {
    let name = b"cmark_weak_read_atom";
    let atom = || crate::value::STRING_TAG | crate::string::intern_ascii_literal(name) as u64;
    check(
        &mut || {
            atom();
        },
        &mut || atom(),
    );
}

/// A class identity's word names its prototype weakly.
#[test]
fn class_identity_word_in_a_cycle() {
    let id = crate::object::shapes::PROTO_ID_CLASS | 0x7_3a51;
    check(
        &mut || crate::object::shapes::write_identity_word(id, old_bits()),
        &mut || crate::object::shapes::identity_prototype_word(id),
    );
}

/// A layout found again in the shape tables becomes the shape of an object the
/// marker has. Its only carrier died young before the cycle.
#[test]
fn shape_found_again_in_a_cycle() {
    fn shaped(obj: *mut crate::ObjectHeader) -> u64 {
        for name in [&b"cmark_weak_shape_a"[..], b"cmark_weak_shape_b"] {
            let key = crate::string::intern_ascii_literal(name);
            crate::object::js_object_set_field_by_name(obj, key, 1.0);
        }
        ptr_bits(unsafe { crate::object::object_keys(obj) }.arr() as usize)
    }
    let fresh = || crate::object::js_object_alloc(0, 0);
    check(
        &mut || {
            js_shadow_slot_set(A, ptr_bits(fresh() as usize));
            js_shadow_slot_set(B, 0);
            for _ in 0..4 {
                let _ = gc_collect_minor();
            }
            shaped(fresh());
        },
        &mut || shaped((js_shadow_slot_get(A) & POINTER_MASK) as *mut crate::ObjectHeader),
    );
}

/// No weak read: a weak holder promoted inside the cycle is born marked, and
/// the marker never scans it. Its value lives by its key at the end.
#[test]
fn a_weak_map_promoted_in_a_cycle_keeps_its_value() {
    let mut value_bits = 0;
    let kept = survives(
        0,
        &mut || {
            js_shadow_slot_set(B, ptr_bits(crate::weakref::js_weakmap_new() as usize));
            js_shadow_slot_set(A, old_bits());
            value_bits = !old_bits();
            crate::weakref::js_weakmap_set(value(B), value(A), f64::from_bits(!value_bits));
        },
        &mut || {
            for _ in 0..4 {
                let _ = gc_collect_minor();
            }
            js_shadow_slot_get(A)
        },
    );
    assert!(kept);
    assert!(alive(!value_bits), "the map's value was freed");
}
