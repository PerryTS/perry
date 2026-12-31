//! R-LEAF (`pheap::cmark::plain`): a cell that holds no reference is scanned where the
//! marker marks it. A reference missed there is a use after free, so each fixture puts
//! one store before, between and after the marker's steps, at every step.
//!
//! One slot names an old holder, its field 0 an old array of the fixture (so the marker's
//! word loop meets the array, not the start). The other names an old giver, whose field 0
//! is the only name of an old child where the fixture says so. The marker takes the object
//! pushed last first, so each fixture runs with the holder in either slot.
use super::super::*;
use super::support::*;
use crate::pheap::cmark;

/// The holder's slot and the giver's.
type Slots = (u32, u32);
const ORDERS: [Slots; 2] = [(0, 1), (1, 0)];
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
fn array(holder: u32) -> *mut crate::array::ArrayHeader {
    let holder = raw(js_shadow_slot_get(holder)) as *mut crate::ObjectHeader;
    let word = crate::object::js_object_get_field(holder, 0).bits();
    raw(word) as *mut crate::array::ArrayHeader
}
fn leaf(array: *mut crate::array::ArrayHeader) -> bool {
    unsafe { gc_object_yields_no_child_slots(header_from_user_ptr(array as *const u8)) }
}
fn store(holder: u32, index: u32, word: u64) {
    crate::array::js_array_set_f64(array(holder), index, f64::from_bits(word));
}

/// An old array of `n` numbers in the holder's field.
fn fixture(holder: u32, n: u32) -> impl Sized {
    let guard = CopyingNurseryTestGuard::new(2);
    let triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let scan = ConservativeScanDisabledGuard::new();
    js_shadow_slot_set(0, old_object());
    js_shadow_slot_set(1, old_object());
    let made = unsafe { alloc_old_test_array(n).0 };
    unsafe { layout_init_pointer_free(made as *mut u8) };
    set_field(holder, ptr_bits(made as usize));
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
    /// The array of numbers takes the child over from the giver.
    TakesOver,
    /// As `TakesOver`, by a push that grows the array into a new cell.
    Grows,
    /// The array names the child at t0 and gives it to the giver; numbers are left.
    GivesAway,
}
/// Is the child there after a cycle with `act` after `k` words?
fn kept(slots: Slots, act: Act, k: usize, check: u8, sab: u32, word: u32) -> bool {
    kept_if(true, slots, act, k, check, sab, word)
}
/// `pay`: births pay for slices. The cell a growing array is copied to is a birth: its
/// slice runs inside the push, while the giver still names the child, and reads all of
/// this small heap. In a larger one it ends before the giver; without `pay` it does here.
fn kept_if(pay: bool, slots: Slots, act: Act, k: usize, check: u8, sab: u32, word: u32) -> bool {
    let (holder, giver) = slots;
    let _fixture = fixture(holder, 4);
    assert!(leaf(array(holder)), "SUBJECT: an array of numbers");
    let child = old_object();
    let in_array = matches!(act, Act::Nothing | Act::GivesAway);
    if in_array {
        store(holder, 1, child);
        assert!(!leaf(array(holder)), "SUBJECT: an array of references");
    } else {
        set_field(giver, child);
    }
    start(check, sab, word);
    if !pay {
        cmark::births_pay_nothing_in_tests();
    }
    cmark::step_words(k);
    match act {
        Act::Nothing => {}
        Act::TakesOver => {
            store(holder, 1, child);
            set_field(giver, UNDEFINED);
        }
        Act::Grows => {
            let old = array(holder);
            let grown = crate::array::js_array_push_f64(old, f64::from_bits(child));
            assert!(grown != old, "SUBJECT: a new cell");
            set_field(holder, ptr_bits(grown as usize));
            set_field(giver, UNDEFINED);
        }
        Act::GivesAway => {
            set_field(giver, child);
            store(holder, 1, 1f64.to_bits());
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
    for slots in ORDERS {
        for act in ACTS {
            for k in 0..STEPS {
                for (check, pay) in [(0, true), (0, false), (1, true), (1, false)] {
                    let kept = kept_if(pay, slots, act, k, check, 0, 0);
                    assert!(
                        kept,
                        "{act:?} after {k}, check {check}, slots {slots:?}, births pay {pay}"
                    );
                }
            }
        }
    }
}

/// The layout is what is asked: an array of references taken for a leaf loses them.
#[test]
fn leafarrays_loses_the_child_of_an_array() {
    let word = cmark::S2_LEAFARRAYS;
    assert!(
        !kept(ORDERS[0], Act::Nothing, 0, 0, 0, word),
        "the plain loop"
    );
    // Another word turns the plain loop off and changes nothing here.
    let other = cmark::SAB_NOPAY;
    assert!(kept(ORDERS[0], Act::Nothing, 0, 0, other, 0));
    assert!(
        !kept(ORDERS[0], Act::Nothing, 0, 0, other, word),
        "the other loop"
    );
}

/// The log is what makes the answer hold for the whole cycle. That includes the array that
/// grows: the marker never reads the cell it is copied to, which is born in the cycle, so
/// once the giver has let go the child is named by the log alone.
#[test]
fn nolog_loses_a_child_a_marked_leaf_took_over() {
    for act in [Act::TakesOver, Act::Grows] {
        let lost = ORDERS.iter().any(|&slots| {
            (0..STEPS).any(|k| !kept_if(false, slots, act, k, 0, cmark::SAB_NOLOG, 0))
        });
        assert!(lost, "{act:?}: no step at which the log is needed");
    }
}

/// A leaf is not pushed, and is counted as a scanned cell is: the marker's sums are the
/// same whether it was met by the word loop or pushed by the start.
#[test]
fn a_leaf_counts_as_scanned() {
    let sums = |by_root: bool| {
        let _fixture = fixture(0, 4);
        if by_root {
            js_shadow_slot_set(1, ptr_bits(array(0) as usize));
        } else {
            js_shadow_slot_set(1, js_shadow_slot_get(0));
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
