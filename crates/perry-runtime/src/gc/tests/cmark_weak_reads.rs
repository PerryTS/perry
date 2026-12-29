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

/// The young objects of a fixture become old. The young collection that starts
/// a cycle reports what a young holder or table entry names, so only an old one
/// holds its object by nothing but the weak place.
fn grow_old() {
    for _ in 0..4 {
        let _ = gc_collect_minor();
    }
}

/// Run one cycle. `seed` fills the weak place and returns nothing it holds;
/// `read` returns the word it read. True when the word's cell is allocated
/// after the sweep.
fn survives(sab: u32, seed: &mut dyn FnMut(), read: &mut dyn FnMut() -> u64) -> bool {
    let _guard = CopyingNurseryTestGuard::new(3);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    js_shadow_slot_set(KEEP, old_bits());
    seed();
    cmark::configure(true, 0, sab);
    cmark::end_by_row_in_tests();
    assert!(cmark::request_start());
    let _ = gc_collect_minor();
    assert!(cmark::phase() == cmark::Phase::Marking, "the cycle started");
    // Dry, but open: a young collection inside `read` is not the cycle's end.
    assert!(cmark::step_words(usize::MAX));
    let word = read();
    assert!(
        word & POINTER_MASK != 0,
        "the weak place still held its object"
    );
    let keep = (js_shadow_slot_get(KEEP) & POINTER_MASK) as *mut crate::ObjectHeader;
    crate::object::js_object_set_field(keep, 0, crate::JSValue::from_bits(word));
    cmark::run_to_end(0);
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

fn atom_of(name: &[u8]) -> *const crate::StringHeader {
    // SAFETY: called on the thread that owns the atom table, outside a collection.
    unsafe { crate::string::property_atom_from_bytes(name) }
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
            grow_old();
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
            grow_old();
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
    // A property atom: the atom table holds it weakly, across the start too. A
    // name only the intern cache holds is forgotten at the start of a cycle,
    // and its next lookup makes a new string.
    let atom = Cell::new(std::ptr::null());
    check(&mut || atom.set(atom_of(name)), &mut || {
        let found = crate::string::intern_ascii_literal(name);
        assert_eq!(found, atom.get(), "premise: the lookup finds the atom");
        crate::value::STRING_TAG | found as u64
    });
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
            grow_old();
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
            grow_old();
            js_shadow_slot_get(A)
        },
    );
    assert!(kept);
    assert!(alive(!value_bits), "the map's value was freed");
}

/// The atom table in image storage hands out names by the same path.
#[test]
fn atom_lookup_in_image_storage_in_a_cycle() {
    let atom = || crate::value::STRING_TAG | atom_of(b"zz_cmark_image_weak") as u64;
    check(
        &mut || {
            let (_, _, len) = crate::string::test_atom_storage();
            crate::string::test_move_atoms_to_image_storage(
                crate::codegen_abi::atom_slot_capacity(len + 64),
            );
            atom();
        },
        &mut || {
            assert!(crate::string::test_atom_storage().0, "image storage");
            atom()
        },
    );
}

/// The table outgrows its image storage while a cycle is open. Names of
/// before the growth are weak until the program looks them up; every name
/// looked up in the cycle is found again after its sweep.
#[test]
fn image_atom_storage_grows_in_a_cycle() {
    let text = |i: usize| format!("zz_cmark_grow_{i}").into_bytes();
    let capacity = std::cell::Cell::new(0);
    let names = std::cell::RefCell::new(Vec::new());
    let first = survives(
        0,
        &mut || {
            let (_, _, len) = crate::string::test_atom_storage();
            capacity.set(crate::codegen_abi::atom_slot_capacity(len + 8));
            crate::string::test_move_atoms_to_image_storage(capacity.get());
            for i in 0..4 {
                atom_of(&text(i));
            }
        },
        &mut || {
            for i in 0..capacity.get() / 2 + 64 {
                let name = atom_of(&text(i));
                names.borrow_mut().push(name as usize);
            }
            let (image, grown, _) = crate::string::test_atom_storage();
            assert!(!image && grown > capacity.get(), "the table grew");
            string_bits(names.borrow()[0])
        },
    );
    assert!(first);
    for (i, &name) in names.borrow().iter().enumerate().take(4) {
        assert!(alive(ptr_bits(name)), "name {i} was freed");
        assert_eq!(atom_of(&text(i)) as usize, name);
    }
}

/// A full collection arrives before the marker is done: the cycle is dropped,
/// its log is closed, and the atom table answers as before.
#[test]
fn an_abandoned_cycle_gives_the_atom_table_back() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let text = b"zz_cmark_abandoned";
    let name = atom_of(text) as usize;
    js_shadow_slot_set(KEEP, string_bits(name));
    cmark::configure(true, 0, 0);
    cmark::end_by_row_in_tests();
    assert!(cmark::request_start());
    let _ = gc_collect_minor();
    assert!(cmark::phase() == cmark::Phase::Marking && satb_marking());
    // Not through the entry that first lets the marker finish.
    let _ = GcCycleState::new_full(GcTriggerSnapshot {
        kind: GcTriggerKind::Direct,
        steps_before: Some(GcStepSnapshot::current()),
    })
    .run_to_completion();
    assert!(cmark::phase() == cmark::Phase::Idle && !satb_marking());
    cmark::configure(false, 0, 0);
    assert_eq!(atom_of(text) as usize, name);
}
