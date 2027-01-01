//! The image inside a full marking cycle (`pheap::cmark`). An image cell lies in no page
//! and has no mark: the marker never scans one, and a store into one is a store into a
//! root. The marker is owed the old child an image cell holds at t0 (the start rule); a
//! child that leaves is in the log; a child that comes is read by the end, which visits
//! the image as every full does.
use super::*;
use crate::pheap::cmark;

/// Shadow slot: the object that gets the child.
const STASH: u32 = 0;

fn old_child() -> u64 {
    ptr_bits(unsafe { alloc_old_test_object(1).0 } as usize)
}
fn fixture() -> (impl Sized, u64) {
    let image = ImageFixture::take();
    let quiet = quiet();
    js_shadow_slot_set(STASH, crate::value::TAG_UNDEFINED);
    let child = old_child();
    set("done", child);
    // The key strings are on no stack word; the object that will hold the child is old.
    collect(Collector::Full);
    assert!(names_live_object(child), "premise: the image holds it");
    ((quiet, image), child)
}
/// t0: the young collection that starts the cycle has run, the marker has read nothing.
fn start(check: u8, sab: u32) {
    cmark::configure(true, check, sab);
    if check == 0 {
        cmark::end_by_row_in_tests();
    }
    assert!(cmark::request_start());
    let _ = gc_collect_minor();
    assert!(cmark::phase() == cmark::Phase::Marking, "the cycle started");
    cmark::births_pay_nothing_in_tests();
}
fn end() {
    collect(Collector::Full);
    pheap_cycle::finish_pending_sweep();
    assert!(cmark::phase() == cmark::Phase::Idle);
    cmark::configure(false, 0, 0);
}
/// The old cells the check reports as missed in a cycle in which nothing happens.
fn missed(knock: u8) -> u64 {
    let (_fixture, _) = fixture();
    let _knock = sabotage::Guard::arm(knock);
    let before = cmark::checked_in_tests().0;
    start(2, 0);
    end();
    cmark::checked_in_tests().0 - before
}
/// The child moves from the image to an old cell the marker does not read, and stays.
fn moved(knock: u8, sab: u32) -> bool {
    let (_fixture, child) = fixture();
    let _knock = sabotage::Guard::arm(knock);
    start(0, sab);
    let owner = old_child();
    js_shadow_slot_set(STASH, owner);
    let owner = (owner & POINTER_MASK) as *mut ObjectHeader;
    crate::object::js_object_set_field(owner, 0, crate::JSValue::from_bits(child));
    set("done", crate::value::TAG_UNDEFINED);
    end();
    names_live_object(child)
}
/// The child stays where it is, or comes into the image after t0 from a heap cell that gives
/// it up before the marker reads it. Nothing is logged: the end alone can keep it.
fn held(knock: u8, comes: bool) -> bool {
    let (_fixture, mut child) = fixture();
    if comes {
        let owner = old_child();
        js_shadow_slot_set(STASH, owner);
        child = old_child();
        let owner = (owner & POINTER_MASK) as *mut ObjectHeader;
        crate::object::js_object_set_field(owner, 0, crate::JSValue::from_bits(child));
    }
    start(0, cmark::SAB_NOLOG);
    let _knock = sabotage::Guard::arm(knock);
    if comes {
        set("done", child);
        let owner = (js_shadow_slot_get(STASH) & POINTER_MASK) as *mut ObjectHeader;
        let gone = crate::JSValue::from_bits(crate::value::TAG_UNDEFINED);
        crate::object::js_object_set_field(owner, 0, gone);
    }
    end();
    names_live_object(child)
}

#[test]
fn the_marker_is_given_the_old_children_of_the_image() {
    assert_eq!(missed(0), 0);
}
#[test]
fn knockout_a_start_that_reads_young_children_only_misses_them() {
    assert!(missed(sabotage::START) > 0);
}

#[test]
fn a_child_that_leaves_the_image_in_a_cycle_lives() {
    assert!(moved(0, 0));
    // The log alone keeps it: the marker need not have it from the start.
    assert!(moved(sabotage::START, 0));
}
#[test]
fn knockout_the_log_loses_a_child_that_leaves_the_image() {
    assert!(!moved(sabotage::START, cmark::SAB_NOLOG));
}

/// The end that ships reads the image itself, so a child the marker was not given lives.
#[test]
fn the_end_by_the_row_reads_the_image() {
    assert!(held(0, true));
    let start = sabotage::START;
    let (_fixture, child) = fixture();
    let _knock = sabotage::Guard::arm(start);
    self::start(0, 0);
    end();
    assert!(names_live_object(child));
}
#[test]
fn knockout_an_end_that_does_not_read_the_image_loses_what_came() {
    assert!(!held(sabotage::ROOTS, true));
}
