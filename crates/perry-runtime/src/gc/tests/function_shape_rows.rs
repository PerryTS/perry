//! A function carries the shape row it names (`shapes::closure_shape_record`), as an object
//! does: the row, its keys list and its [[Prototype]] live exactly as long as a live
//! function names them. Each fixture is right as built and loses its object or its row with
//! the function taken for no carrier.
use super::super::*;
use super::support::*;
use crate::closure::ClosureHeader;
use crate::codegen_abi::LayoutWord;
use crate::object::shapes::{self, FUNCTION_ROWS_DROPPED};
use crate::pheap::cmark;

const KEEP: u32 = 0;
const FUNCTION: u32 = 1;
const PROTOTYPE: u32 = 2;
const UNDEFINED: u64 = crate::value::TAG_UNDEFINED;

extern "C" fn body(_: *const ClosureHeader, _this: crate::closure::JsThis) -> f64 {
    0.0
}
fn old_bits() -> u64 {
    ptr_bits(unsafe { alloc_old_test_object(1).0 } as usize)
}
fn function() -> *mut ClosureHeader {
    (js_shadow_slot_get(FUNCTION) & POINTER_MASK) as *mut ClosureHeader
}
fn new_function() {
    let made = crate::closure::js_closure_alloc(crate::fn_info!(body, 0), 0);
    js_shadow_slot_set(FUNCTION, ptr_bits(made as usize));
}
fn link(prototype: u64) {
    crate::closure::closure_set_static_prototype(function() as usize, prototype);
}
fn row() -> LayoutWord {
    // SAFETY: a live function.
    let word = unsafe { (*function()).shape_id };
    assert!(
        !perry_abi::layouts::is_function_family_word(word.0),
        "premise: a row of its own"
    );
    word
}
fn present(row: LayoutWord) -> bool {
    shapes::shape_record_of_receiver(row.0).is_some()
}
fn alive(bits: u64) -> bool {
    crate::pheap::is_cell_start((bits & POINTER_MASK) as usize - GC_HEADER_SIZE)
}
/// Does the function still name `prototype`?
fn linked_to(prototype: u64) -> bool {
    // SAFETY: a live function.
    unsafe { crate::closure::shape::described_link_bits(function()) == Some(prototype) }
}
fn grow_old() {
    for _ in 0..4 {
        let _ = gc_collect_minor();
    }
}
fn full() {
    let _ = gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot {
        kind: GcTriggerKind::Direct,
        steps_before: Some(GcStepSnapshot::current()),
    });
    pheap_cycle::finish_pending_sweep();
}
fn start(word: u32) {
    cmark::configure(true, 0, 0);
    cmark::end_by_row_in_tests();
    cmark::sabotage2_in_tests(word);
    assert!(cmark::request_start());
    let _ = gc_collect_minor();
    assert!(cmark::phase() == cmark::Phase::Marking, "the cycle started");
}
fn end() {
    cmark::run_to_end(0);
    full();
    assert!(cmark::phase() == cmark::Phase::Idle);
    cmark::configure(false, 0, 0);
}
fn fixture() -> impl Sized {
    let guard = CopyingNurseryTestGuard::new(3);
    let triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let scan = ConservativeScanDisabledGuard::new();
    js_shadow_slot_set(KEEP, old_bits());
    new_function();
    (scan, triggers, guard)
}
/// Rows dropped for as long as it lives.
struct Dropped;
impl Dropped {
    fn when(dropped: bool) -> Self {
        FUNCTION_ROWS_DROPPED.set(dropped);
        Self
    }
}
impl Drop for Dropped {
    fn drop(&mut self) {
        FUNCTION_ROWS_DROPPED.set(false);
    }
}
fn bites(kept: fn(bool) -> bool) {
    assert!(kept(false), "lost although a live function names it");
    assert!(!kept(true), "the fixture does not depend on the function");
}

#[test]
fn a_full_collection_keeps_the_prototype_of_a_function() {
    bites(|dropped| {
        let _fixture = fixture();
        let prototype = old_bits();
        link(prototype);
        let row = row();
        let _dropped = Dropped::when(dropped);
        full();
        full();
        alive(prototype) && present(row) && linked_to(prototype)
    });
}

/// The function is old when the cycle starts: only the marker meets it.
#[test]
fn the_marker_keeps_the_prototype_of_an_old_function() {
    bites(|dropped| {
        let _fixture = fixture();
        let prototype = old_bits();
        link(prototype);
        grow_old();
        let row = row();
        start(if dropped { cmark::S2_FNROWS } else { 0 });
        end();
        alive(prototype) && present(row) && linked_to(prototype)
    });
}

/// The function is young when the cycle starts: the young collection that starts the cycle
/// hands its row over, and the marker never scans the cell.
#[test]
fn the_start_of_a_cycle_keeps_the_prototype_of_a_young_function() {
    bites(|dropped| {
        let _fixture = fixture();
        let prototype = old_bits();
        link(prototype);
        let row = row();
        start(if dropped { cmark::S2_FNROWS } else { 0 });
        end();
        alive(prototype) && present(row) && linked_to(prototype)
    });
}

/// The function gets the row while a cycle is open and after the marker had the function:
/// the stamp notes the row.
#[test]
fn a_function_linked_in_a_cycle_keeps_its_row() {
    bites(|dropped| {
        let _fixture = fixture();
        let prototype = old_bits();
        js_shadow_slot_set(PROTOTYPE, prototype);
        grow_old();
        start(0);
        assert!(cmark::step_words(usize::MAX));
        {
            let _dropped = Dropped::when(dropped);
            link(prototype);
        }
        js_shadow_slot_set(PROTOTYPE, UNDEFINED);
        let row = row();
        end();
        alive(prototype) && present(row) && linked_to(prototype)
    });
}

/// An old function is given a young prototype and young keys: young collections, which do
/// not visit it, keep both.
#[test]
fn young_collections_keep_the_row_of_an_old_function() {
    let _fixture = fixture();
    grow_old();
    let prototype = ptr_bits(crate::object::js_object_alloc(0, 1) as usize);
    link(prototype);
    crate::closure::closure_set_dynamic_prop(function() as usize, "fn_row_key", 7.0);
    grow_old();
    full();
    // SAFETY: a live function.
    let bits = unsafe { crate::closure::shape::described_link_bits(function()) };
    assert!(bits.is_some_and(alive));
    assert!(present(row()));
    assert_eq!(
        crate::closure::closure_get_own_dynamic_prop(function() as usize, "fn_row_key"),
        Some(7.0)
    );
}

/// Own keys added and deleted after the link: the bag retires the older rows of its list,
/// but not the one the function still names, which holds the link.
#[test]
fn own_keys_keep_the_link() {
    let _fixture = fixture();
    let prototype = old_bits();
    link(prototype);
    for i in 0..12 {
        let key = format!("fn_row_{i}");
        crate::closure::closure_set_dynamic_prop(function() as usize, &key, f64::from(i));
        assert!(linked_to(prototype), "lost by the key {key}");
    }
    full();
    assert!(alive(prototype) && linked_to(prototype));
}

/// Nothing holds a row for the agent's life: with the function its row and its prototype go.
#[test]
fn the_row_of_a_dead_function_goes() {
    for marker in [false, true] {
        let _fixture = fixture();
        let prototype = old_bits();
        link(prototype);
        crate::closure::closure_set_dynamic_prop(function() as usize, "fn_row_dead", 1.0);
        let linked = row();
        new_function();
        crate::closure::closure_set_dynamic_prop(function() as usize, "fn_row_dead_too", 1.0);
        let keyed = row();
        assert!(present(linked) && present(keyed));
        js_shadow_slot_set(FUNCTION, UNDEFINED);
        crate::object::test_clear_transition_cache_root();
        for _ in 0..2 {
            if marker {
                start(0);
                end();
            } else {
                full();
            }
        }
        assert!(!alive(prototype), "marker {marker}: the prototype is held");
        assert!(!present(linked), "marker {marker}: the linked row is held");
        assert!(!present(keyed), "marker {marker}: the keyed row is held");
    }
}
