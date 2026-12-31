//! What the young collection that starts a marking cycle (`pheap::cmark`) may give
//! the marker: the cells a root or a traced cell names, and none that a weak table
//! only asks about. A dead old cell given at every start is never freed. Each fixture
//! is wrong with its `PHEAP_SABOTAGE` word.
use super::super::*;
use super::support::*;
use crate::pheap::cmark;

/// Shadow slots: an old object the marker has, and two places of the fixture.
pub(super) const KEEP: u32 = 0;
pub(super) const A: u32 = 1;
pub(super) const B: u32 = 2;
pub(super) const UNDEFINED: u64 = crate::value::TAG_UNDEFINED;

pub(super) fn object(width: u32) -> u64 {
    ptr_bits(crate::object::js_object_alloc(0, width) as usize)
}
pub(super) fn set_field(parent: u64, value: u64) {
    let parent = (parent & POINTER_MASK) as *mut crate::ObjectHeader;
    crate::object::js_object_set_field(parent, 0, crate::JSValue::from_bits(value));
}
pub(super) fn value(slot: u32) -> f64 {
    f64::from_bits(js_shadow_slot_get(slot))
}
pub(super) fn alive(bits: u64) -> bool {
    crate::pheap::is_cell_start((bits & POINTER_MASK) as usize - GC_HEADER_SIZE)
}
pub(super) fn is_old(bits: u64) -> bool {
    crate::pheap::is_old(((bits & POINTER_MASK) as usize - GC_HEADER_SIZE) as *mut u8)
}
pub(super) fn grow_old() {
    for _ in 0..4 {
        let _ = gc_collect_minor();
    }
}
pub(super) fn fixture() -> impl Sized {
    let guard = CopyingNurseryTestGuard::new(3);
    let triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let scan = ConservativeScanDisabledGuard::new();
    js_shadow_slot_set(KEEP, object(1));
    (scan, triggers, guard)
}
pub(super) fn start(word: u32) {
    cmark::configure(true, 0, 0);
    cmark::sabotage2_in_tests(word);
    cmark::end_by_row_in_tests();
    assert!(cmark::request_start());
    let _ = gc_collect_minor();
    assert!(cmark::phase() == cmark::Phase::Marking, "the cycle started");
}
pub(super) fn end() {
    cmark::run_to_end(0);
    let _ = gc_collect_old_reclaim(GcTriggerSnapshot::capture(GcTriggerKind::OldGenBytes));
    assert!(cmark::phase() == cmark::Phase::Idle);
    pheap_cycle::finish_pending_sweep();
    cmark::configure(false, 0, 0);
}
fn bites(name: &str, word: u32, right: fn(u32) -> bool) {
    assert!(right(0), "{name}: wrong without the word");
    assert!(!right(word), "{name}: the fixture does not depend on it");
}

/// The weak pass asks every registered holder whether it is live. The WeakRef is old
/// and dead at t0: the cycle frees it.
#[test]
fn a_dead_old_weak_ref_dies_in_the_next_cycle() {
    bites("askgives", cmark::S2_ASKGIVES, |word| {
        let _fixture = fixture();
        js_shadow_slot_set(B, object(1));
        let holder = ptr_bits(crate::weakref::js_weakref_new(value(B)) as usize);
        js_shadow_slot_set(A, holder);
        grow_old();
        assert!(is_old(holder), "SUBJECT: an old holder");
        js_shadow_slot_set(A, UNDEFINED);
        start(word);
        end();
        !alive(holder)
    });
}

/// A remembered WeakMap in the starting collection. The value of a dead old key names
/// the key, as an entry that describes its key often does.
fn pair_dies(word: u32) -> bool {
    let _fixture = fixture();
    js_shadow_slot_set(A, ptr_bits(crate::weakref::js_weakmap_new() as usize));
    let key = object(1);
    js_shadow_slot_set(B, key);
    let entry = object(1);
    set_field(entry, key);
    crate::weakref::js_weakmap_set(value(A), value(B), f64::from_bits(entry));
    grow_old();
    assert!(is_old(key) && is_old(entry), "SUBJECT: an old pair");
    // A young pair puts the table on the remembered list.
    js_shadow_slot_set(B, object(1));
    crate::weakref::js_weakmap_set(value(A), value(B), f64::from_bits(object(1)));
    start(word);
    end();
    !alive(key) && !alive(entry)
}
#[test]
fn a_remembered_weak_map_drops_a_pair_whose_value_names_its_key() {
    bites("pairgives", cmark::S2_PAIRGIVES, pair_dies);
}

/// The other side of the rule: the value of a live old key, which the start gives
/// nobody, and the value of a young key are there after the cycle.
#[test]
fn a_remembered_weak_map_keeps_the_pairs_of_live_keys() {
    let _fixture = fixture();
    js_shadow_slot_set(A, ptr_bits(crate::weakref::js_weakmap_new() as usize));
    set_field(js_shadow_slot_get(KEEP), object(1));
    let keep = (js_shadow_slot_get(KEEP) & POINTER_MASK) as *mut crate::ObjectHeader;
    let old_key = || crate::object::js_object_get_field(keep, 0).bits();
    let old_value = object(1);
    crate::weakref::js_weakmap_set(
        value(A),
        f64::from_bits(old_key()),
        f64::from_bits(old_value),
    );
    grow_old();
    assert!(
        is_old(old_key()) && is_old(old_value),
        "SUBJECT: an old pair"
    );
    js_shadow_slot_set(B, object(1));
    let young_value = object(1);
    crate::weakref::js_weakmap_set(value(A), value(B), f64::from_bits(young_value));
    start(0);
    end();
    let get = |key: f64| crate::weakref::js_weakmap_get(value(A), key).to_bits();
    assert!(alive(old_value) && get(f64::from_bits(old_key())) == old_value);
    assert!(alive(young_value) && get(value(B)) == young_value);
}

/// A dead old registry's young target dies: the weak pass records a cleanup job, a
/// root the snapshot does not have. The program takes the registry from there and
/// stores it into an old object the marker is done with.
fn job_keeps_registry(word: u32, in_cycle: bool) -> bool {
    extern "C" fn cleanup(
        _: *const crate::closure::ClosureHeader,
        _this: crate::closure::JsThis,
        _held: f64,
    ) -> f64 {
        0.0
    }
    let _fixture = fixture();
    let callback = crate::closure::js_closure_alloc(crate::fn_info!(cleanup, 1), 0);
    js_shadow_slot_set(B, ptr_bits(callback as usize));
    let registry = ptr_bits(crate::weakref::js_finreg_new(value(B)) as usize);
    js_shadow_slot_set(A, registry);
    grow_old();
    assert!(is_old(registry), "SUBJECT: an old registry");
    if in_cycle {
        start(word);
    }
    crate::weakref::js_finreg_register(
        value(A),
        f64::from_bits(object(1)),
        1.0,
        f64::from_bits(UNDEFINED),
    );
    js_shadow_slot_set(A, UNDEFINED);
    js_shadow_slot_set(B, UNDEFINED);
    if in_cycle {
        let _ = gc_collect_minor();
    } else {
        start(word);
    }
    // The births of the fixture may have paid for the whole marking already.
    let drained = match cmark::phase() {
        cmark::Phase::Marking => cmark::step_words(usize::MAX),
        phase => phase == cmark::Phase::Done,
    };
    assert!(drained, "SUBJECT: the marker is done with the old object");
    let taken = crate::weakref::test_support::take_recorded_registry();
    assert_eq!(taken, Some(registry), "SUBJECT: the job was recorded");
    set_field(js_shadow_slot_get(KEEP), registry);
    end();
    alive(registry)
}
#[test]
fn a_cleanup_job_recorded_by_the_start_keeps_its_registry() {
    bites("jobsilent", cmark::S2_JOBSILENT, |word| {
        job_keeps_registry(word, false)
    });
}
/// Live at t0 here, so the marker has the registry with the word too.
#[test]
fn a_cleanup_job_recorded_in_a_cycle_keeps_its_registry() {
    assert!(job_keeps_registry(0, true));
}
