//! Handle ids inside a full marking cycle (`pheap::cmark`).
//!
//! An id is a number; its provider releases the record when a full trace met
//! no word that names it. The trace that ends a cycle by the marker's row does
//! not read the old cells the marker has, so it must be told the ids the
//! marker and the starting collection met. With the sabotage word `noids` the
//! provider sees nothing and would release a record the program still holds.
use super::super::*;
use super::support::*;
use crate::pheap::cmark;
use std::cell::{Cell, RefCell};
use std::ffi::c_void;

/// Shadow slots: the old object that ends up with the id, and another place.
const KEEP: u32 = 0;
const OTHER: u32 = 1;
const ID: u64 = 7;
/// Another id, of a record of its own.
const NEXT: u64 = 0x2C71;
const BOXED: u64 = crate::value::HANDLE_TAG | ID;
const UNDEFINED: u64 = crate::value::TAG_UNDEFINED;

thread_local! {
    static SEEN: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
    static ARMED: Cell<bool> = const { Cell::new(false) };
    /// What the record of `ID` names.
    static EDGE: Cell<u64> = const { Cell::new(0) };
    /// What a scanner of values reports.
    static REPORTED: Cell<u64> = const { Cell::new(0) };
    /// What the record of `NEXT` names.
    static NEXT_EDGE: Cell<u64> = const { Cell::new(0) };
}
extern "C" fn phase(phase: u32) -> bool {
    if phase == 0 {
        SEEN.with(|seen| seen.borrow_mut().clear());
    }
    ARMED.with(Cell::get)
}
extern "C" fn observe(bits: u64, mark: extern "C" fn(u64, *mut c_void), ctx: *mut c_void) -> bool {
    SEEN.with(|seen| seen.borrow_mut().push(bits & POINTER_MASK));
    if bits & POINTER_MASK == ID && EDGE.with(Cell::get) != 0 {
        mark(EDGE.with(Cell::get), ctx);
    }
    if bits & POINTER_MASK == NEXT && NEXT_EDGE.with(Cell::get) != 0 {
        mark(NEXT_EDGE.with(Cell::get), ctx);
    }
    true
}

/// The verdict on a weak key: did a word of this trace name the id?
extern "C" fn is_live(bits: u64) -> bool {
    SEEN.with(|seen| seen.borrow().contains(&(bits & POINTER_MASK)))
}

fn old_bits() -> u64 {
    ptr_bits(unsafe { alloc_old_test_object(1).0 } as usize)
}
fn store(slot: u32, word: u64) {
    let owner = (js_shadow_slot_get(slot) & POINTER_MASK) as *mut crate::ObjectHeader;
    crate::object::js_object_set_field(owner, 0, crate::JSValue::from_bits(word));
}

/// One cycle: `before` runs before its start, `open` right after it, `drained` once the marker has
/// scanned everything. Did the provider see the id in the trace that ended it?
fn seen(sab: u32, before: &dyn Fn(), open: &dyn Fn(), drained: &dyn Fn()) -> bool {
    seen_with(sab, 0, before, open, drained)
}
fn seen_with(sab: u32, word: u32, before: &dyn Fn(), open: &dyn Fn(), drained: &dyn Fn()) -> bool {
    let _guard = CopyingNurseryTestGuard::new(2);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _scan = ConservativeScanDisabledGuard::new();
    perry_ffi_gc_register_pool_handle_trace(phase, observe);
    super::super::full_trace::perry_ffi_gc_register_pool_handle_liveness(is_live);
    ARMED.with(|armed| armed.set(true));
    js_shadow_slot_set(KEEP, old_bits());
    before();
    cmark::configure(true, 0, sab);
    cmark::sabotage2_in_tests(word);
    cmark::end_by_row_in_tests();
    assert!(cmark::request_start());
    let _ = gc_collect_minor();
    assert!(cmark::phase() == cmark::Phase::Marking, "the cycle started");
    open();
    cmark::run_to_end(0);
    drained();
    assert!(cmark::ends_by_row());
    let _ = gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot {
        kind: GcTriggerKind::Direct,
        steps_before: Some(GcStepSnapshot::current()),
    });
    pheap_cycle::finish_pending_sweep();
    cmark::configure(false, 0, 0);
    ARMED.with(|armed| armed.set(false));
    SEEN.with(|seen| seen.borrow().contains(&ID))
}
fn check(before: &dyn Fn(), open: &dyn Fn(), drained: &dyn Fn()) {
    check_with(cmark::SAB_NOIDS, before, open, drained);
}
fn check_with(sab: u32, before: &dyn Fn(), open: &dyn Fn(), drained: &dyn Fn()) {
    assert!(
        seen(0, before, open, drained),
        "the provider missed a held id"
    );
    assert!(
        !seen(sab, before, open, drained),
        "the fixture does not depend on the marker's ids"
    );
}

#[test]
fn an_id_in_an_old_object_reaches_its_provider() {
    check(&|| store(KEEP, BOXED), &|| {}, &|| {});
}

#[test]
fn an_id_dropped_from_an_old_slot_reaches_its_provider() {
    check(
        &|| {
            js_shadow_slot_set(OTHER, old_bits());
            store(OTHER, BOXED);
        },
        // Before the marker reads the slot: only the log has the word.
        &|| store(OTHER, UNDEFINED),
        &|| store(KEEP, BOXED),
    );
}

#[test]
fn an_id_only_a_root_names_at_the_start_reaches_its_provider() {
    check(
        &|| js_shadow_slot_set(OTHER, BOXED),
        &|| js_shadow_slot_set(OTHER, UNDEFINED),
        &|| store(KEEP, BOXED),
    );
}

#[test]
fn an_id_in_a_young_object_at_the_start_reaches_its_provider() {
    check(
        &|| {
            let young = crate::object::js_object_alloc(0, 1);
            crate::object::js_object_set_field(young, 0, crate::JSValue::from_bits(BOXED));
            js_shadow_slot_set(OTHER, ptr_bits(young as usize));
        },
        &|| js_shadow_slot_set(OTHER, UNDEFINED),
        &|| store(KEEP, BOXED),
    );
}

/// At t0 only a list on the Rust heap names the id: an argument list, say, while a getter of
/// a later argument runs. Its owner stores the value into an old object the marker is done
/// with and drops the list, so neither names the id when the cycle ends.
#[test]
fn an_id_only_a_held_list_names_at_the_start_reaches_its_provider() {
    let list = RefCell::new(HeldValues::new());
    check(
        &|| {
            // The guard of the cycle took the scanner that reads the lists.
            register_runtime_handle_root_scanner_for_tests();
            list.borrow_mut().push(f64::from_bits(BOXED));
        },
        &|| {},
        &|| {
            let value = list.borrow_mut().pop().expect("the list held the id");
            store(KEEP, value.to_bits());
        },
    );
}

/// The same for the older kind of root scanner, which reports values and no slots.
#[test]
fn an_id_only_a_value_scanner_names_at_the_start_reaches_its_provider() {
    gc_register_root_scanner(|mark| {
        let reported = REPORTED.with(Cell::get);
        if reported != 0 {
            mark(f64::from_bits(reported));
        }
    });
    check(
        &|| REPORTED.with(|reported| reported.set(BOXED)),
        &|| {},
        &|| {
            store(KEEP, REPORTED.with(|reported| reported.replace(0)));
        },
    );
}

/// R-HANDED-ID. No scanned place names the id at t0: a field of native memory does. Native code
/// gives it to the program, which stores it into an old object the marker is done with and
/// returns, so no stack names it when the cycle ends.
#[test]
fn an_id_native_code_hands_out_inside_the_cycle_reaches_its_provider() {
    check_with(cmark::SAB_NOWEAKLOG, &|| {}, &|| {}, &|| {
        store(KEEP, crate::JSValue::handle(ID as usize).bits());
    });
}

/// The same, and the program keeps only what the record named at t0: a listener, say.
#[test]
fn what_a_handed_out_record_names_outlives_the_cycle() {
    let lives = |sab| {
        let alive = Cell::new(false);
        with_record(|| {
            let cell = Cell::new(0u64);
            seen_with(
                sab,
                0,
                &|| {
                    cell.set(old_bits());
                    EDGE.with(|edge| edge.set(cell.get()));
                },
                &|| {},
                &|| {
                    let _ = crate::JSValue::handle(ID as usize);
                    EDGE.with(|edge| edge.set(0));
                    store(KEEP, cell.get());
                },
            );
            let header = (cell.get() & POINTER_MASK) as usize - GC_HEADER_SIZE;
            alive.set(crate::pheap::is_cell_start(header));
            true
        });
        alive.get()
    };
    assert!(lives(0), "the record's edge of t0");
    assert!(!lives(cmark::SAB_NOWEAKLOG), "noweakread");
}

#[test]
fn an_id_nobody_names_is_not_offered() {
    assert!(!seen(0, &|| {}, &|| {}, &|| {}));
}

/// The registry's root scanner: a young collection takes the record of `ID` for live and
/// is told whose edge it reports; a full mark leaves it to [`observe`].
extern "C" fn scan_record(
    _: usize,
    visit: extern "C" fn(u32, *mut c_void, *mut c_void) -> bool,
    ctx: *mut c_void,
) {
    if !unsafe { perry_ffi_gc_root_visitor_is_full_mark(ctx) } {
        const NANBOX_U64: u32 = 5;
        for (id, edge) in [(ID, &EDGE), (NEXT, &NEXT_EDGE)] {
            let mut slot = edge.with(Cell::get);
            if slot == 0 {
                continue;
            }
            let _edges = HandleRecordEdges::of(id as usize, || true);
            visit(NANBOX_U64, (&mut slot as *mut u64).cast(), ctx);
        }
    }
}
fn with_record(run: impl FnOnce() -> bool) -> bool {
    let name = b"test:record";
    perry_ffi_gc_register_mutable_root_scanner_named(name.as_ptr(), name.len(), 0, scan_record);
    let result = run();
    EDGE.with(|edge| edge.set(0));
    NEXT_EDGE.with(|edge| edge.set(0));
    result
}

/// R-RECORD-EDGES. The old bag of a record names the record's own id, and nothing else
/// does: the provider must not see it.
#[test]
fn a_record_whose_bag_names_it_is_not_offered() {
    let offered = |word| {
        with_record(|| {
            let bag = || {
                let bag = old_bits();
                EDGE.with(|edge| edge.set(bag));
                let bag = (bag & POINTER_MASK) as *mut crate::ObjectHeader;
                crate::object::js_object_set_field(bag, 0, crate::JSValue::from_bits(BOXED));
                for _ in 0..3 {
                    let _ = gc_collect_minor();
                }
            };
            seen_with(0, word, &bag, &|| {}, &|| {})
        })
    };
    assert!(!offered(0), "a record keeps itself");
    assert!(offered(cmark::S2_RECORDGIVES), "recordgives");
}

/// The other side: a word names the id at t0, so what the record named then is in the
/// snapshot. The program takes the cell out of the record while the marker is at work and
/// stores it into an old object the marker is done with.
#[test]
fn what_a_named_record_named_at_the_start_outlives_the_cycle() {
    let lives = |word| {
        let mut alive = false;
        let result = std::cell::Cell::new(false);
        with_record(|| {
            let cell = std::cell::Cell::new(0u64);
            seen_with(
                0,
                word,
                &|| {
                    js_shadow_slot_set(OTHER, old_bits());
                    store(OTHER, BOXED);
                    cell.set(old_bits());
                    EDGE.with(|edge| edge.set(cell.get()));
                },
                &|| {},
                &|| {
                    EDGE.with(|edge| edge.set(0));
                    store(KEEP, cell.get());
                },
            );
            result.set(crate::pheap::is_cell_start(
                (cell.get() & POINTER_MASK) as usize - GC_HEADER_SIZE,
            ));
            true
        });
        alive |= result.get();
        alive
    };
    assert!(lives(0), "the snapshot has the record's edge");
    assert!(!lives(cmark::S2_NOIDEDGES), "noidedges");
}

/// Two records, each with an old bag only its id leads to, in a cycle under the check.
/// `held`: an old object holds the id `NEXT`; `scanned`: at the end, and only there, a
/// register holds the number `ID`. Did the check report missed cells, and cells that the
/// end's own scan gives?
fn reported(word: u32, held: bool, scanned: bool) -> (bool, bool) {
    let _guard = CopyingNurseryTestGuard::new(2);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _scan = ConservativeScanDisabledGuard::new();
    perry_ffi_gc_register_pool_handle_trace(phase, observe);
    super::super::full_trace::perry_ffi_gc_register_pool_handle_liveness(is_live);
    ARMED.with(|armed| armed.set(true));
    let (mut missed, mut given) = (0, 0);
    with_record(|| {
        js_shadow_slot_set(KEEP, old_bits());
        EDGE.with(|edge| edge.set(old_bits()));
        NEXT_EDGE.with(|edge| edge.set(old_bits()));
        if held {
            store(KEEP, crate::value::HANDLE_TAG | NEXT);
        }
        // 2: the check reports and goes on.
        cmark::configure(true, 2, 0);
        cmark::sabotage2_in_tests(word);
        assert!(cmark::request_start());
        let _ = gc_collect_minor();
        cmark::run_to_end(0);
        assert!(cmark::phase() == cmark::Phase::Done, "all is marked");
        let before = cmark::checked_in_tests().0;
        let end = || {
            let _ = gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot {
                kind: GcTriggerKind::Direct,
                steps_before: Some(GcStepSnapshot::current()),
            });
        };
        if scanned {
            crate::pheap::scan::test_with_registers(&[ID], end);
        } else {
            end();
        }
        let after = cmark::checked_in_tests();
        (missed, given) = (after.0 - before, after.1);
        pheap_cycle::finish_pending_sweep();
        cmark::configure(false, 0, 0);
        ARMED.with(|armed| armed.set(false));
        true
    });
    (missed != 0, given != 0)
}

/// A number on the stack is the id of a record the marker never met. The end's own scan
/// gives the bag, so it is no missed cell; without the question it is reported as one.
#[test]
fn a_bag_the_scan_of_the_end_gives_is_not_missed() {
    assert_eq!(reported(0, false, true), (false, true));
    assert_eq!(
        reported(cmark::S2_STACKUNASKED, false, true),
        (true, false),
        "stackunasked"
    );
}

/// The control. An id in an old object is offered to the end by the marker alone: a marker
/// that loses the edges of its record is reported, also when a register names another id.
#[test]
fn a_bag_the_marker_loses_stays_missed() {
    assert_eq!(reported(0, true, false), (false, false));
    assert_eq!(reported(0, true, true), (false, true));
    let lost = cmark::S2_NOIDEDGES;
    assert_eq!(reported(lost, true, false), (true, false), "noidedges");
    assert_eq!(reported(lost, true, true), (true, true), "noidedges");
}

/// A raw number in a slot may be an id. The words of a string are none, though its header
/// holds its length: the exact trace never reads them.
#[test]
fn the_length_of_an_old_string_is_no_id() {
    let string = || {
        let text = [b'x'; ID as usize];
        let cell = crate::string::js_string_from_bytes(text.as_ptr(), ID as u32) as usize;
        js_shadow_slot_set(OTHER, crate::value::STRING_TAG | cell as u64);
        for _ in 0..3 {
            let _ = gc_collect_minor();
        }
        let word = js_shadow_slot_get(OTHER);
        let cell = (word & POINTER_MASK) as usize;
        assert!(!crate::arena::pointer_in_nursery(cell), "premise: old");
        let words = unsafe { std::slice::from_raw_parts(cell as *const u64, 3) };
        assert!(words.contains(&ID), "premise: a word is the length");
        store(KEEP, word);
    };
    assert!(!seen(0, &string, &|| {}, &|| {}), "a string gave an id");
    let raw = || store(KEEP, ID);
    assert!(seen(0, &raw, &|| {}, &|| {}), "a raw id in a slot is one");
}

/// R-PAIR for a handle: a young collection keeps every id, so the start leaves the pair of
/// a remembered map to the end. The old value names the key.
#[test]
fn a_weak_pair_whose_value_names_its_handle_is_not_offered() {
    let value = |slot| f64::from_bits(js_shadow_slot_get(slot));
    let offered = |word| {
        let map = || {
            js_shadow_slot_set(OTHER, ptr_bits(crate::weakref::js_weakmap_new() as usize));
            let entry = old_bits();
            let cell = (entry & POINTER_MASK) as *mut crate::ObjectHeader;
            crate::object::js_object_set_field(cell, 0, crate::JSValue::from_bits(BOXED));
            crate::weakref::js_weakmap_set(
                value(OTHER),
                f64::from_bits(BOXED),
                f64::from_bits(entry),
            );
            for _ in 0..3 {
                let _ = gc_collect_minor();
            }
            // A young pair puts the table on the remembered list.
            let young = ptr_bits(crate::object::js_object_alloc(0, 1) as usize);
            crate::weakref::js_weakmap_set(value(OTHER), f64::from_bits(young), 1.0);
        };
        seen_with(0, word, &map, &|| {}, &|| {})
    };
    assert!(!offered(0), "the pair keeps its key");
    assert!(offered(cmark::S2_PAIRGIVES), "pairgives");
}

/// R-ID-ROOM: a registry says how many ids may be born until its trace; the births end the
/// marking within them, though none takes a byte of the heap.
#[test]
fn births_of_ids_alone_end_the_marking_within_their_room() {
    let births = |word| {
        let done = Cell::new(0usize);
        seen_with(
            0,
            word,
            &|| {
                for _ in 0..2000 {
                    let next = old_bits();
                    let cell = (next & POINTER_MASK) as *mut crate::ObjectHeader;
                    let head = crate::JSValue::from_bits(js_shadow_slot_get(OTHER));
                    crate::object::js_object_set_field(cell, 0, head);
                    js_shadow_slot_set(OTHER, next);
                }
                perry_ffi_gc_request_handle_collection(300, 1 << 20);
            },
            &|| {
                for n in 1..=1000 {
                    perry_ffi_gc_handle_born();
                    if cmark::phase() == cmark::Phase::Done {
                        return done.set(n);
                    }
                }
            },
            &|| {},
        );
        done.get()
    };
    assert!((1..=100).contains(&births(0)), "room: a third of 300");
    assert_eq!(births(cmark::S2_IDSFREE), 0, "idsfree");
}

/// A count in the header of a cell is a number, no id: here the dense prefix of an array,
/// which is a small number in a word of its own while the array holds elements of any kind.
#[test]
fn a_count_in_a_cell_is_no_id() {
    let counted = |word| {
        let before = || {
            let mut array = crate::array::js_array_alloc(ID as u32);
            for _ in 0..ID {
                array = crate::array::js_array_push(array, crate::JSValue::from_bits(UNDEFINED));
            }
            js_shadow_slot_set(OTHER, ptr_bits(array as usize));
            promote_young_space_for_tests();
            let array = (js_shadow_slot_get(OTHER) & POINTER_MASK) as usize;
            js_shadow_slot_set(OTHER, UNDEFINED);
            unsafe {
                let array = array as *mut crate::array::ArrayHeader;
                ((*array).ek_prefix, (*array).ek_kind) = (ID as u32, 0);
            }
            js_shadow_slot_set(KEEP, old_bits());
            store(KEEP, ptr_bits(array));
        };
        seen_with(0, word, &before, &|| {}, &|| {})
    };
    assert!(!counted(0), "a count was taken for an id");
    assert!(
        counted(cmark::S2_COUNTWORDS),
        "countwords: the marker reads the count"
    );
}
