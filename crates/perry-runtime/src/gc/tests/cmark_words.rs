//! Sabotage words of the full marker (`pheap::cmark`) that no other test uses:
//! each fixture is right without the word and loses an object, a shape row or
//! the equality check with it.
use super::super::*;
use super::support::*;
use crate::pheap::cmark;
use std::cell::Cell;

/// Shadow slots: an old object the marker has, and two of the fixture's own.
const KEEP: u32 = 0;
const A: u32 = 1;
const B: u32 = 2;
const UNDEFINED: u64 = crate::value::TAG_UNDEFINED;

fn old_bits() -> u64 {
    ptr_bits(unsafe { alloc_old_test_object(1).0 } as usize)
}
fn object(slot: u32) -> *mut crate::ObjectHeader {
    (js_shadow_slot_get(slot) & POINTER_MASK) as *mut crate::ObjectHeader
}
fn store(slot: u32, word: u64) {
    crate::object::js_object_set_field(object(slot), 0, crate::JSValue::from_bits(word));
}
fn header(bits: u64) -> usize {
    (bits & POINTER_MASK) as usize - GC_HEADER_SIZE
}
fn alive(bits: u64) -> bool {
    crate::pheap::is_cell_start(header(bits))
}
fn is_old(bits: u64) -> bool {
    crate::pheap::cell_of(header(bits)).map(|cell| cell.generation) == Some(crate::pheap::Gen::Old)
}
fn grow_old() {
    for _ in 0..4 {
        let _ = gc_collect_minor();
    }
}

fn fixture() -> impl Sized {
    let guard = CopyingNurseryTestGuard::new(3);
    let triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let scan = ConservativeScanDisabledGuard::new();
    js_shadow_slot_set(KEEP, old_bits());
    (scan, triggers, guard)
}
/// t0 has passed; the marker has scanned nothing yet.
fn start(check: u8, sab: u32) {
    cmark::configure(true, check, sab);
    if check == 0 {
        cmark::end_by_row_in_tests();
    }
    assert!(cmark::request_start());
    let _ = gc_collect_minor();
    assert!(cmark::phase() == cmark::Phase::Marking, "the cycle started");
}
fn end() {
    cmark::run_to_end(0);
    let _ = gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot {
        kind: GcTriggerKind::Direct,
        steps_before: Some(GcStepSnapshot::current()),
    });
    pheap_cycle::finish_pending_sweep();
    assert!(cmark::phase() == cmark::Phase::Idle);
    cmark::configure(false, 0, 0);
}
fn bites(word: &str, sab: u32, kept: fn(u32) -> bool) {
    assert!(kept(0), "{word}: lost without the word");
    assert!(
        !kept(sab),
        "{word}: the fixture does not depend on what the word takes away"
    );
}

#[test]
fn every_marker_word_is_a_known_word() {
    let second = cmark::WORDS2.map(|(word, _)| word);
    for word in cmark::WORDS.map(|(word, _)| word).into_iter().chain(second) {
        assert!(
            crate::pheap::scan::SABOTAGE_WORDS.contains(&word),
            "PHEAP_SABOTAGE={word} would end the process"
        );
    }
}

thread_local! {
    static TABLE: Cell<u64> = const { Cell::new(0) };
}
/// A logged table: a young collection visits what was entered since the last
/// one, and this word was not.
fn scan_table(visitor: &mut RuntimeRootVisitor<'_>) {
    if visitor.young_scope() {
        return;
    }
    let mut word = TABLE.with(Cell::get);
    if word != 0 {
        visitor.visit_nanbox_u64_slot(&mut word);
        TABLE.with(|table| table.set(word));
    }
}

/// A table names an old object at t0 and gives it up inside the cycle, which no
/// barrier logs: only the start's walk of the whole table reports it.
#[test]
fn youngscope_loses_what_a_table_named_at_the_start() {
    bites("youngscope", cmark::SAB_YOUNGSCOPE, |sab| {
        let _fixture = fixture();
        let _scanners = ScopedRootScannerRegistryGuard::new();
        gc_register_mutable_root_scanner(scan_table);
        let child = old_bits();
        TABLE.with(|table| table.set(child));
        start(0, sab);
        TABLE.with(|table| table.set(0));
        assert!(cmark::step_words(usize::MAX));
        store(KEEP, child);
        end();
        alive(child)
    });
}

/// A young collection inside the cycle leaves the log open: a word dropped
/// after it, and kept only by an object born in the cycle, is still logged.
#[test]
fn minordisarm_loses_a_word_dropped_after_a_young_collection() {
    bites("minordisarm", cmark::SAB_MINORDISARM, |sab| {
        let _fixture = fixture();
        let child = old_bits();
        store(KEEP, child);
        start(0, sab);
        let _ = gc_collect_minor();
        assert!(cmark::phase() == cmark::Phase::Marking);
        // The drop comes first: a birth advances the marker, which would read
        // the word where it still stands.
        store(KEEP, UNDEFINED);
        js_shadow_slot_set(A, old_bits());
        store(A, child);
        end();
        alive(child)
    });
}

/// The cell the starting collection promotes is born marked and the marker
/// never scans it: its slots are reported by that collection.
#[test]
fn nopromoslots_loses_the_old_child_of_a_promoted_cell() {
    bites("nopromoslots", cmark::SAB_NOPROMOSLOTS, |sab| {
        let _fixture = fixture();
        js_shadow_slot_set(A, ptr_bits(crate::object::js_object_alloc(0, 1) as usize));
        let child = old_bits();
        store(A, child);
        let _ = gc_collect_minor();
        assert!(!is_old(js_shadow_slot_get(A)), "a survivor, still young");
        start(0, sab);
        assert!(is_old(js_shadow_slot_get(A)), "promoted by the start");
        end();
        alive(child)
    });
}

/// R-START-KEEPS: a cell born before the start is old after it, as after the full
/// the cycle stands for: no later young collection traces it again. The old child
/// that only it names is given by the start; its window is read as a full reads it.
#[test]
fn startages_leaves_the_new_survivors_to_the_next_young_collection() {
    bites("startages", cmark::SAB_STARTAGES, |sab| {
        let _fixture = fixture();
        let child = old_bits();
        let new = ptr_bits(crate::object::js_object_alloc(0, 1) as usize);
        js_shadow_slot_set(A, new);
        store(A, child);
        start(0, sab);
        assert!(alive(new) && crate::pheap::young_reads()[0] != 0);
        let kept = is_old(new) && crate::pheap::survivor_bytes() == 0;
        end();
        assert!(alive(new) && alive(child));
        kept
    });
}

/// A large cell born in the cycle and promoted there, named by an old object
/// the marker has scanned already: only its promotion marks it.
#[test]
fn nobornmark_loses_a_large_cell_promoted_in_the_cycle() {
    bites("nobornmark", cmark::SAB_NOBORNMARK, |sab| {
        let _fixture = fixture();
        start(0, sab);
        assert!(cmark::step_words(usize::MAX));
        let elements = LARGE_POINTER_BEARING_OBJECT_THRESHOLD_BYTES / 8 + 64;
        let large = ptr_bits(crate::array::js_array_alloc(elements as u32) as usize);
        assert!(
            crate::pheap::is_large_cell(header(large) as *mut u8),
            "premise: large"
        );
        store(KEEP, large);
        grow_old();
        assert!(is_old(large), "promoted inside the cycle");
        // The large birth paid for a slice, which found nothing left to scan.
        assert!(cmark::marking(), "the cycle is open");
        end();
        alive(large)
    });
}

/// `Object.create(prototype)`, old, with the prototype named by its shape row
/// only.
fn object_of_an_unnamed_prototype() -> u64 {
    let prototype = old_bits();
    let made = crate::object::js_object_create_with_props(
        f64::from_bits(prototype),
        f64::from_bits(UNDEFINED),
    );
    js_shadow_slot_set(A, made.to_bits());
    for name in [&b"cmark_word_a"[..], b"cmark_word_b"] {
        let key = crate::string::intern_ascii_literal(name);
        crate::object::js_object_set_field_by_name(object(A), key, 1.0);
    }
    grow_old();
    assert!(is_old(js_shadow_slot_get(A)));
    prototype
}

/// The words of a shape row are edges of the live cells that name the row.
#[test]
fn norows_loses_the_prototype_of_a_live_object() {
    bites("norows", cmark::SAB_NOROWS, |sab| {
        let _fixture = fixture();
        let prototype = object_of_an_unnamed_prototype();
        start(0, sab);
        end();
        alive(prototype)
    });
}

/// The end of a cycle retires every shape row without a carrier note, and the
/// marker is the only one that meets an old carrier.
#[test]
fn nonotes_retires_the_shape_of_a_live_object() {
    bites("nonotes", cmark::SAB_NONOTES, |sab| {
        let _fixture = fixture();
        object_of_an_unnamed_prototype();
        // SAFETY: a live object of this heap.
        let shape = unsafe { crate::object::shapes::object_shape_stamp(object(A)) };
        assert!(crate::object::shapes::shape_record_of_receiver(shape.0).is_some());
        start(0, sab);
        end();
        crate::object::shapes::shape_record_of_receiver(shape.0).is_some()
    });
}

/// The exact end compares the marker's row with an exact trace. A word that
/// was not there at t0 (a stale word of the stack: here a slot that gets the
/// address of an object dead at t0) is fed to the marker by the closing step.
fn a_word_out_of_nowhere(sab: u32) {
    let _fixture = fixture();
    let dead = old_bits();
    start(1, sab);
    cmark::owe_all_in_tests();
    assert!(cmark::step_words(usize::MAX));
    js_shadow_slot_set(B, dead);
    end();
    assert!(alive(dead));
}
#[test]
fn the_closing_step_takes_a_word_out_of_nowhere() {
    a_word_out_of_nowhere(0);
}
#[test]
#[should_panic(expected = "missed by the marker")]
fn noclose_misses_a_word_out_of_nowhere() {
    a_word_out_of_nowhere(cmark::SAB_NOCLOSE);
}

/// The end takes a young cell for live and leaves it young.
#[test]
fn the_end_leaves_young_cells_to_their_own_collection() {
    let _fixture = fixture();
    start(0, 0);
    let _ = gc_collect_minor();
    let young = crate::object::js_object_alloc(0, 1) as usize;
    js_shadow_slot_set(A, ptr_bits(young));
    cmark::run_to_end(0);
    let _ = gc_collect_old_reclaim(GcTriggerSnapshot::capture(GcTriggerKind::OldGenBytes));
    assert!(cmark::phase() == cmark::Phase::Idle);
    assert!(alive(ptr_bits(young)) && !is_old(ptr_bits(young)));
    assert_eq!(cmark::end_young_cells(), 0);
    pheap_cycle::finish_pending_sweep();
    assert!(alive(ptr_bits(young)) && !is_old(ptr_bits(young)));
    cmark::configure(false, 0, 0);
}

/// A page that holds old and young cells is swept before a young collection
/// ages it: the marker's row does not name what that collection promotes.
#[test]
fn noyoungpages_frees_a_cell_promoted_before_the_sweep() {
    bites("noyoungpages", cmark::SAB_NOYOUNGPAGES, |sab| {
        let _fixture = fixture();
        start(0, sab);
        let young = ptr_bits(crate::object::js_object_alloc(0, 1) as usize);
        js_shadow_slot_set(A, young);
        cmark::run_to_end(0);
        let _ = gc_collect_old_reclaim(GcTriggerSnapshot::capture(GcTriggerKind::OldGenBytes));
        grow_old();
        pheap_cycle::finish_pending_sweep();
        cmark::configure(false, 0, 0);
        alive(young)
    });
}

/// Two cycles: the row of a live object gives its words to the marker in each.
#[test]
fn oldrownote_loses_the_prototype_in_the_second_cycle() {
    bites("oldrownote", cmark::SAB_OLDROWNOTE, |sab| {
        let _fixture = fixture();
        let prototype = object_of_an_unnamed_prototype();
        for _ in 0..2 {
            start(0, sab);
            end();
            crate::gc::pheap_cycle::finish_pending_sweep();
        }
        alive(prototype)
    });
}

/// R-START-OWN-SLOTS: a starting cycle reads nothing in a remembered parent for the
/// marker. The old child of a live one is found by the marker; the child of a dead one
/// dies with it.
#[test]
fn a_remembered_parent_gives_the_start_nothing() {
    for live in [true, false] {
        let _fixture = fixture();
        let child = old_bits();
        let parent = unsafe { alloc_old_test_object(2).0 };
        crate::object::js_object_set_field(parent, 0, crate::JSValue::from_bits(child));
        // A young child lists the parent.
        let young = ptr_bits(crate::object::js_object_alloc(0, 1) as usize);
        crate::object::js_object_set_field(parent, 1, crate::JSValue::from_bits(young));
        if live {
            js_shadow_slot_set(A, ptr_bits(parent as usize));
        }
        start(0, 0);
        assert!(alive(young), "the parent was not listed");
        end();
        assert_eq!(alive(child), live);
        assert_eq!(alive(ptr_bits(parent as usize)), live);
    }
}

/// A name whose atom died in the cycle: between the end and the sweep of its
/// page a look-up answers "absent", and the name gets a new atom that lives.
#[test]
fn deadnames_hands_out_a_name_the_sweep_frees() {
    bites("deadnames", cmark::SAB_DEADNAMES, |sab| {
        let _fixture = fixture();
        // SAFETY: atoms of this heap; nothing collects between the calls.
        let atom = |name: &[u8]| unsafe { crate::string::property_atom_from_bytes(name) } as u64;
        let name = &b"cmark_dead_name_of_no_shape"[..];
        let dead = atom(name);
        assert!(is_old(dead) && atom(name) == dead);
        start(0, sab);
        cmark::run_to_end(0);
        // The program's own request: it leaves the sweep to the births.
        let _ = gc_collect_old_reclaim(GcTriggerSnapshot::capture(GcTriggerKind::OldGenBytes));
        assert!(crate::pheap::sweep::pending(), "nothing is swept yet");
        let again = atom(name);
        js_shadow_slot_set(A, crate::value::STRING_TAG | again);
        crate::gc::pheap_cycle::finish_pending_sweep();
        alive(again) && atom(name) == again
    });
}

/// Only an object and an object-meta cell name a shape row, and the plain word loop asks
/// for the row of no other cell. Here the row is named by the birth record of an old
/// object's meta cell alone, and its prototype by the row alone.
#[test]
fn metarows_loses_the_prototype_of_a_birth_record() {
    let kept = |word: u32| {
        let _fixture = fixture();
        let prototype = object_of_an_unnamed_prototype();
        // SAFETY: live objects of this heap.
        unsafe {
            let shape = crate::object::shapes::object_shape_stamp(object(A));
            let meta = crate::object::object_meta_ensure(
                crate::meta_obj_runtime_born!(object(KEEP)),
                crate::object::MetaReason::BecomesPrototype,
            );
            (*meta).instance_birth = u64::from(shape.0) << 32;
        }
        js_shadow_slot_set(A, UNDEFINED);
        grow_old();
        start(0, 0);
        cmark::sabotage2_in_tests(word);
        end();
        alive(prototype)
    };
    assert!(kept(0), "lost without the word");
    assert!(!kept(cmark::S2_METAROWS), "the sabotage word");
}
