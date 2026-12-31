//! R-LEAF (`pheap::cmark::plain`): a cell that holds no reference is scanned where the
//! marker marks it. A reference missed there is a use after free, so each fixture puts
//! one store before, between and after the marker's steps, at every step.
//!
//! KEEP names an old holder, its field 0 an old array of the fixture (so the marker's
//! word loop meets the array, not the start). `A` names a second old object, whose field
//! 0 is the only name of an old child where the fixture says so.
use super::super::*;
use super::support::*;
use crate::pheap::cmark;

const KEEP: u32 = 0;
const A: u32 = 1;
const UNDEFINED: u64 = crate::value::TAG_UNDEFINED;
/// More steps than a fixture's cells have words.
const STEPS: usize = 40;

fn old_object() -> u64 {
    ptr_bits(unsafe { alloc_old_test_object(1).0 } as usize)
}
fn raw(bits: u64) -> usize {
    (bits & POINTER_MASK) as usize
}
fn set_field(slot: u32, word: u64) {
    let object = raw(js_shadow_slot_get(slot)) as *mut crate::ObjectHeader;
    crate::object::js_object_set_field(object, 0, crate::JSValue::from_bits(word));
}
fn alive(bits: u64) -> bool {
    crate::pheap::is_cell_start(raw(bits) - GC_HEADER_SIZE)
}
fn array() -> *mut crate::array::ArrayHeader {
    let holder = raw(js_shadow_slot_get(KEEP)) as *mut crate::ObjectHeader;
    let word = crate::object::js_object_get_field(holder, 0).bits();
    raw(word) as *mut crate::array::ArrayHeader
}
fn leaf(array: *mut crate::array::ArrayHeader) -> bool {
    unsafe { gc_object_yields_no_child_slots(header_from_user_ptr(array as *const u8)) }
}
fn store(index: u32, word: u64) {
    crate::array::js_array_set_f64(array(), index, f64::from_bits(word));
}

/// An old array of `n` numbers in the holder's field.
fn fixture(n: u32) -> impl Sized {
    let guard = CopyingNurseryTestGuard::new(2);
    let triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let scan = ConservativeScanDisabledGuard::new();
    js_shadow_slot_set(KEEP, old_object());
    js_shadow_slot_set(A, old_object());
    let made = unsafe { alloc_old_test_array(n).0 };
    unsafe { layout_init_pointer_free(made as *mut u8) };
    set_field(KEEP, ptr_bits(made as usize));
    (scan, triggers, guard)
}
/// t0 has passed; the marker has scanned nothing yet. `check`: the exact end compares.
fn start(check: u8, sab: u32, word: u32) {
    cmark::configure(true, check, sab);
    cmark::sabotage2_in_tests(word);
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

/// What the program does between two steps of the marker.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Act {
    /// The array names the child at t0 and nothing is stored.
    Nothing,
    /// The array of numbers takes the child over from `A`.
    TakesOver,
    /// As `TakesOver`, by a push that grows the array into a new cell.
    Grows,
    /// The array names the child at t0 and gives it to `A`; numbers are left.
    GivesAway,
}
/// Is the child there after a cycle with `act` after `k` words?
fn kept(act: Act, k: usize, check: u8, sab: u32, word: u32) -> bool {
    let _fixture = fixture(4);
    assert!(leaf(array()), "SUBJECT: an array of numbers");
    let child = old_object();
    let in_array = matches!(act, Act::Nothing | Act::GivesAway);
    if in_array {
        store(1, child);
        assert!(!leaf(array()), "SUBJECT: an array of references");
    } else {
        set_field(A, child);
    }
    start(check, sab, word);
    cmark::step_words(k);
    match act {
        Act::Nothing => {}
        Act::TakesOver => {
            store(1, child);
            set_field(A, UNDEFINED);
        }
        Act::Grows => {
            let old = array();
            let grown = crate::array::js_array_push_f64(old, f64::from_bits(child));
            assert!(grown != old, "SUBJECT: a new cell");
            set_field(KEEP, ptr_bits(grown as usize));
            set_field(A, UNDEFINED);
        }
        Act::GivesAway => {
            set_field(A, child);
            store(1, 1f64.to_bits());
        }
    }
    cmark::step_words(k);
    end();
    alive(child)
}
const ACTS: [Act; 4] = [Act::Nothing, Act::TakesOver, Act::Grows, Act::GivesAway];

/// Both word loops: the plain one (check 0) and the other, whose cycle ends in the
/// comparison with an exact trace (check 1; a missed cell panics).
#[test]
fn a_store_at_any_step_leaves_the_child_marked() {
    for act in ACTS {
        for k in 0..STEPS {
            for check in [0, 1] {
                assert!(
                    kept(act, k, check, 0, 0),
                    "{act:?} after {k}, check {check}"
                );
            }
        }
    }
}

/// The layout is what is asked: an array of references taken for a leaf loses them.
#[test]
fn leafarrays_loses_the_child_of_an_array() {
    let word = cmark::S2_LEAFARRAYS;
    assert!(!kept(Act::Nothing, 0, 0, 0, word), "the plain loop");
    // Another word turns the plain loop off and changes nothing here.
    let other = cmark::SAB_NOPAY;
    assert!(kept(Act::Nothing, 0, 0, other, 0));
    assert!(!kept(Act::Nothing, 0, 0, other, word), "the other loop");
}

/// The log is what makes the answer hold for the whole cycle.
#[test]
fn nolog_loses_a_child_a_marked_leaf_took_over() {
    for act in [Act::TakesOver, Act::Grows] {
        let lost = (0..STEPS).any(|k| !kept(act, k, 0, cmark::SAB_NOLOG, 0));
        assert!(lost, "{act:?}: no step at which the log is needed");
    }
}

/// A leaf is not pushed, and is counted as a scanned cell is: the marker's sums are the
/// same whether it was met by the word loop or pushed by the start.
#[test]
fn a_leaf_counts_as_scanned() {
    let sums = |by_root: bool| {
        let _fixture = fixture(4);
        if by_root {
            js_shadow_slot_set(A, ptr_bits(array() as usize));
        } else {
            js_shadow_slot_set(A, js_shadow_slot_get(KEEP));
        }
        start(0, 0, 0);
        let before = cmark::sums_in_tests().2;
        assert!(cmark::step_words(usize::MAX));
        let (live, scanned, cells) = cmark::sums_in_tests();
        end();
        (live, scanned, cells - before)
    };
    let (met, pushed) = (sums(false), sums(true));
    assert!(met.0 > 0 && met.1 > 0 && met.2 > 0);
    assert_eq!(met, pushed);
}

/// No type that owes the marker more than its words is pointer-free.
#[test]
fn a_cell_that_names_a_row_or_is_weak_is_no_leaf() {
    for ty in [GC_TYPE_OBJECT, GC_TYPE_OBJECT_META, GC_TYPE_WEAK_STORAGE] {
        assert!(!gc_type_info(ty).unwrap().pointer_free, "{ty}");
    }
    // Nor one whose references lie outside its words (R-WORDS): a leaf is never popped,
    // and the walk of its slots is asked for at the pop.
    let outside = (0..=GC_TYPE_MAX).filter(|ty| gc_type_has_outside_slots(*ty));
    let outside: Vec<u8> = outside.collect();
    assert_eq!(
        outside,
        [GC_TYPE_ASYNC_SNAPSHOT, GC_TYPE_ASYNC_RESOURCE_STATE]
    );
    for ty in outside {
        assert!(!gc_type_info(ty).unwrap().pointer_free, "{ty}");
        assert!(crate::gc_type_is_not_array!(ty), "{ty}");
    }
}
