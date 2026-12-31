//! Cells outside the page heap inside a full marking cycle (`pheap::cmark`).
//!
//! Each kind is held through an old object the marker has: before the cycle
//! starts, from a birth inside it, or moved there from another old slot. The
//! cycle ends by the marker's row, which reads no slot of an old object again,
//! so only the marker's own mark keeps the cell. With the sabotage word
//! `nomalloc` it is freed while the old object names it. Once nothing names it,
//! the next cycle frees it.
use super::super::*;
use super::support::*;
use crate::closure::ClosureHeader;
use crate::pheap::cmark;

/// Shadow slots: the old object that keeps the cell, and another old one.
const KEEP: u32 = 0;
const OTHER: u32 = 1;
const UNDEFINED: u64 = crate::value::TAG_UNDEFINED;

fn old_bits() -> u64 {
    ptr_bits(unsafe { alloc_old_test_object(1).0 } as usize)
}
fn address(bits: u64) -> usize {
    (bits & POINTER_MASK) as usize
}
fn store(slot: u32, word: u64) {
    let owner = address(js_shadow_slot_get(slot)) as *mut crate::ObjectHeader;
    crate::object::js_object_set_field(owner, 0, crate::JSValue::from_bits(word));
}
fn tracked(bits: u64) -> bool {
    malloc_user_ptr_tracked(address(bits) as *mut u8)
}
fn page_cell(bits: u64) -> bool {
    crate::pheap::is_cell_start(address(bits) - GC_HEADER_SIZE)
}

unsafe extern "C" fn release(_: *mut std::ffi::c_void, _: *mut std::ffi::c_void) {}

fn native_handle() -> u64 {
    let name = b"Test.Cmark";
    crate::native_handle::js_native_handle_new_owned(
        0x1234,
        0x51,
        0,
        0,
        release as *mut std::ffi::c_void,
        name.as_ptr(),
        name.len() as i64,
    )
    .to_bits()
}
/// The cell of a promise born under hooks, without the hooks themselves.
fn promise() -> u64 {
    let promise = crate::promise::js_promise_new_cross_thread();
    unsafe { unpin_user_ptr(promise.cast()) };
    ptr_bits(promise as usize)
}
fn closure_over(first: u64) -> u64 {
    let mut captures = vec![UNDEFINED; LARGE_OBJECT_THRESHOLD_BYTES / 8 + 64];
    captures[0] = first;
    let count = captures.len() as u32;
    let closure = crate::closure::js_closure_alloc_init(std::ptr::null(), count, captures.as_ptr());
    ptr_bits(closure as usize)
}
fn large_closure() -> u64 {
    closure_over(UNDEFINED)
}
fn large_string() -> u64 {
    let size = 600_000;
    let string = malloc_flat_string_no_collect(size);
    unsafe { std::ptr::write_bytes(string, 0, size) };
    string_bits(string as usize)
}
#[cfg(feature = "dyn-eval")]
fn interpreter_function() -> u64 {
    use crate::dyn_eval::{InterpFn, register_fn};
    register_fn(InterpFn::default()).to_bits()
}

/// A cycle has started; the marker has scanned nothing yet.
fn start(sab: u32) {
    cmark::configure(true, 0, sab);
    cmark::end_by_row_in_tests();
    assert!(cmark::request_start());
    let _ = gc_collect_minor();
    assert!(cmark::phase() == cmark::Phase::Marking, "the cycle started");
}
fn end() {
    cmark::run_to_end(0);
    assert!(cmark::ends_by_row());
    let _ = gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot {
        kind: GcTriggerKind::Direct,
        steps_before: Some(GcStepSnapshot::current()),
    });
    pheap_cycle::finish_pending_sweep();
    assert!(cmark::phase() == cmark::Phase::Idle);
    cmark::configure(false, 0, 0);
}

/// Everything the marker has is scanned; the cycle stays open, so the next
/// young collection is not its end.
fn marker_runs_dry() {
    assert!(cmark::step_words(usize::MAX));
}
/// A stored malloc cell puts its old parent on the remembered list, and the
/// end of a cycle scans every parent on it, so the marker's mark of the cell
/// would decide nothing. One young collection takes the parent off the list.
fn parents_leave_the_list() {
    let _ = gc_collect_minor();
    let parents = crate::pheap::listed_parents();
    for slot in [KEEP, OTHER] {
        let parent = address(js_shadow_slot_get(slot)) - GC_HEADER_SIZE;
        assert!(!parents.contains(&parent), "the parent is still listed");
    }
}

/// The guards of one fixture, with its two old objects in place.
fn fixture() -> impl Sized {
    let guard = CopyingNurseryTestGuard::new(2);
    let triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let scan = ConservativeScanDisabledGuard::new();
    js_shadow_slot_set(KEEP, old_bits());
    js_shadow_slot_set(OTHER, old_bits());
    (scan, triggers, guard)
}

fn held(sab: u32, make: fn() -> u64) -> u64 {
    let cell = make();
    store(KEEP, cell);
    start(sab);
    cell
}
fn born(sab: u32, make: fn() -> u64) -> u64 {
    start(sab);
    marker_runs_dry();
    let cell = make();
    store(KEEP, cell);
    parents_leave_the_list();
    cell
}
/// The other object gives the cell up before the marker reads it, and the
/// keeping one gets it after the marker is done with it.
fn moved(sab: u32, make: fn() -> u64) -> u64 {
    let cell = make();
    store(OTHER, cell);
    parents_leave_the_list();
    start(sab);
    store(OTHER, UNDEFINED);
    marker_runs_dry();
    store(KEEP, cell);
    parents_leave_the_list();
    cell
}

fn check(make: fn() -> u64) {
    let ways: [(&str, fn(u32, fn() -> u64) -> u64); 3] =
        [("held", held), ("born", born), ("moved", moved)];
    for (way, run) in ways {
        {
            let _fixture = fixture();
            let cell = run(0, make);
            assert!(tracked(cell), "{way}: a malloc cell in the fixture");
            end();
            assert!(tracked(cell), "{way}: a live malloc cell was freed");
            // The next cycle judges it anew: held again, then dead.
            start(0);
            end();
            assert!(tracked(cell), "{way}: freed by the second cycle");
            store(KEEP, UNDEFINED);
            start(0);
            end();
            assert!(!tracked(cell), "{way}: a dead malloc cell was kept");
        }
        let _fixture = fixture();
        let cell = run(cmark::SAB_NOMALLOC, make);
        end();
        let kept = tracked(cell);
        store(KEEP, UNDEFINED);
        assert!(!kept, "{way}: nomalloc did not free the cell");
    }
}

#[test]
fn a_native_handle_in_a_cycle() {
    check(native_handle);
}
#[test]
fn a_hooked_promise_in_a_cycle() {
    check(promise);
}
#[test]
fn a_large_closure_in_a_cycle() {
    check(large_closure);
}
#[test]
fn a_large_string_in_a_cycle() {
    check(large_string);
}
#[cfg(feature = "dyn-eval")]
#[test]
fn an_interpreter_function_in_a_cycle() {
    check(interpreter_function);
}

/// The marker scans a malloc cell it marked: an old object that only a malloc
/// closure names is kept.
#[test]
fn an_old_child_of_a_malloc_cell_in_a_cycle() {
    for sab in [0, cmark::SAB_NOMALLOC] {
        let _fixture = fixture();
        let child = old_bits();
        let closure = closure_over(child);
        store(KEEP, closure);
        parents_leave_the_list();
        start(sab);
        end();
        assert_eq!(page_cell(child), sab == 0, "sabotage {sab}");
        store(KEEP, UNDEFINED);
    }
}

/// A slot of a malloc cell that is overwritten inside the cycle is logged as
/// one of an old object is.
#[test]
fn a_child_moved_out_of_a_malloc_cell_in_a_cycle() {
    let _fixture = fixture();
    let child = old_bits();
    let closure = closure_over(child);
    store(KEEP, closure);
    start(0);
    let cell = address(closure) as *mut ClosureHeader;
    crate::closure::js_closure_set_capture_f64(cell, 0, f64::from_bits(UNDEFINED));
    cmark::run_to_end(0);
    store(OTHER, child);
    end();
    assert!(page_cell(child), "the overwritten word was not logged");
}

/// A young object stored into a malloc cell that was born in the cycle lives
/// through the ending collection: the cell is on the remembered list.
#[test]
fn a_young_child_of_a_malloc_birth_in_a_cycle() {
    let _fixture = fixture();
    start(0);
    cmark::run_to_end(0);
    let child = crate::string::js_string_from_str("a young child, not a short string");
    let closure = closure_over(string_bits(child as usize));
    store(KEEP, closure);
    end();
    assert!(tracked(closure) && page_cell(string_bits(child as usize)));
}

/// A growing string's word stores its cell address shifted.
#[test]
fn an_old_growing_string_in_a_cycle() {
    let _fixture = fixture();
    let part =
        |text: &str| f64::from_bits(string_bits(crate::string::js_string_from_str(text) as usize));
    let (left, right) = (part("held by an old "), part("object alone"));
    let word = crate::string::growing::append(left, right)
        .expect("a growing string")
        .to_bits();
    store(KEEP, word);
    let cell = crate::value::heap_ref_addr(word);
    let generation = || crate::pheap::cell_of(cell).map(|c| c.generation);
    for _ in 0..8 {
        let _ = gc_collect_minor();
    }
    assert_eq!(generation(), Some(crate::pheap::Gen::Old));
    start(0);
    end();
    assert!(generation().is_some(), "a live growing string was freed");
}

/// At the cycle's start nothing names a large closure over an old object; when it ends a
/// register does, as a stack word left over from an earlier call would. Is the object there
/// after the cycle, and how many cells did the check miss? `row`: the end by the marker's
/// row, which has no check; else the exact end under the check.
fn named_by_the_end_only(row: bool, word: u32) -> (bool, u64) {
    let _fixture = fixture();
    let child = old_bits();
    let closure = closure_over(child);
    store(KEEP, closure);
    parents_leave_the_list();
    store(KEEP, UNDEFINED);
    cmark::configure(true, if row { 0 } else { 2 }, 0);
    cmark::sabotage2_in_tests(word);
    if row {
        cmark::end_by_row_in_tests();
    }
    assert!(cmark::request_start());
    let _ = gc_collect_minor();
    cmark::run_to_end(0);
    assert!(cmark::phase() == cmark::Phase::Done && cmark::ends_by_row() == row);
    let before = cmark::checked_in_tests().0;
    crate::pheap::scan::test_with_registers(&[address(closure) as u64], || {
        let _ = gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot {
            kind: GcTriggerKind::Direct,
            steps_before: Some(GcStepSnapshot::current()),
        });
    });
    let missed = cmark::checked_in_tests().0 - before;
    pheap_cycle::finish_pending_sweep();
    cmark::configure(false, 0, 0);
    assert!(tracked(closure), "the end names the closure");
    (page_cell(child), missed)
}

/// The end by the row reads a malloc cell its own scan finds; the check has to know that.
#[test]
fn a_malloc_cell_only_the_end_names() {
    assert_eq!(named_by_the_end_only(true, 0), (true, 0));
    assert_eq!(named_by_the_end_only(false, 0), (true, 0));
    let (alive, missed) = named_by_the_end_only(false, cmark::S2_CLOSESTACKONLY);
    assert!(alive && missed != 0, "closestackonly");
}
