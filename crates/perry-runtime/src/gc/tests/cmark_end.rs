//! The end of a full marking cycle (`pheap::cmark::begin_end`) judges old cells
//! only: what it owes the young cells it does not read, the remembered list it
//! keeps, and the baseline it leaves. Each fixture is wrong with its
//! `PHEAP_SABOTAGE` word.
use super::super::*;
use super::support::*;
use crate::object::shapes;
use crate::pheap::cmark;

/// Shadow slots: an old object, and two places of the fixture.
const KEEP: u32 = 0;
const A: u32 = 1;
const B: u32 = 2;
const UNDEFINED: u64 = crate::value::TAG_UNDEFINED;
const MIB: usize = 1024 * 1024;

fn old_bits() -> u64 {
    ptr_bits(unsafe { alloc_old_test_object(1).0 } as usize)
}
fn young(width: u32) -> u64 {
    ptr_bits(crate::object::js_object_alloc(0, width) as usize)
}
fn object(bits: u64) -> *mut crate::ObjectHeader {
    (bits & POINTER_MASK) as *mut crate::ObjectHeader
}
fn header(bits: u64) -> usize {
    (bits & POINTER_MASK) as usize - GC_HEADER_SIZE
}
fn alive(bits: u64) -> bool {
    crate::pheap::is_cell_start(header(bits))
}
fn is_old(bits: u64) -> bool {
    crate::pheap::is_old(header(bits) as *mut u8)
}
fn row_lives(id: u32) -> bool {
    shapes::shape_record_of_receiver(id).is_some()
}
fn fixture() -> impl Sized {
    let guard = CopyingNurseryTestGuard::new(3);
    let triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let scan = ConservativeScanDisabledGuard::new();
    js_shadow_slot_set(KEEP, old_bits());
    (scan, triggers, guard)
}
fn start(sab: u32) {
    cmark::configure(true, 0, sab);
    cmark::end_by_row_in_tests();
    assert!(cmark::request_start());
    let _ = gc_collect_minor();
    assert!(cmark::phase() == cmark::Phase::Marking, "the cycle started");
}
/// The end alone; the sweep and the words stay for the fixture.
fn end() {
    cmark::run_to_end(0);
    let _ = gc_collect_old_reclaim(GcTriggerSnapshot::capture(GcTriggerKind::OldGenBytes));
    assert!(cmark::phase() == cmark::Phase::Idle);
}
fn swept() {
    pheap_cycle::finish_pending_sweep();
    cmark::configure(false, 0, 0);
}
fn bites(word: &str, sab: u32, right: fn(u32) -> bool) {
    assert!(right(0), "{word}: wrong without the word");
    assert!(!right(sab), "{word}: the fixture does not depend on it");
}

/// A WeakMap grows in the cycle: its new table is young and has the old one's keys,
/// one of them an old object that is dead at t0. The sweep frees that key before the
/// table's own collection, so the end drops the entry. (A key that is set in the
/// cycle is a strong argument of the call and lives.)
#[test]
fn noyoungholders_leaves_a_weak_word_onto_a_swept_cell() {
    bites("noyoungholders", cmark::SAB_NOYOUNGHOLDERS, |sab| {
        let _fixture = fixture();
        let target = old_bits();
        let map = crate::weakref::js_weakmap_new();
        js_shadow_slot_set(A, ptr_bits(map as usize));
        let set = |key: u64| {
            let map = f64::from_bits(js_shadow_slot_get(A));
            crate::weakref::js_weakmap_set(map, f64::from_bits(key), 1.0);
        };
        // SAFETY: a live WeakMap that was written to.
        let table = || unsafe { crate::weakref::storage::owned_storage(map) };
        set(target);
        start(sab);
        let first = table();
        while table() == first {
            set(young(1));
        }
        let table = table();
        end();
        assert!(!is_old(ptr_bits(table as usize)), "the holder is young");
        swept();
        assert!(!alive(target), "the target is dead");
        !crate::weakref::test_support::raw_entry_keys(map).contains(&target)
    });
}

/// The row of an old keyed object that is about to die.
fn dying_keyed_row() -> u32 {
    js_shadow_slot_set(A, young(2));
    for name in [&b"cmark_end_a"[..], b"cmark_end_b"] {
        let key = crate::string::intern_ascii_literal(name);
        crate::object::js_object_set_field_by_name(object(js_shadow_slot_get(A)), key, 1.0);
    }
    for _ in 0..4 {
        let _ = gc_collect_minor();
    }
    // SAFETY: a live object of this heap.
    let id = unsafe { shapes::object_shape_stamp(object(js_shadow_slot_get(A))) }.0;
    js_shadow_slot_set(A, UNDEFINED);
    id
}
/// A birth as compiled code makes it: the values and the shape word are stored, nothing noted.
/// The row says that both slots hold doubles.
fn raw_birth(slot: u32, id: u32) {
    let born = young(2);
    // SAFETY: a young newborn of two slots.
    unsafe {
        let slots = object(born).add(1).cast::<u64>();
        *slots = 1.0f64.to_bits();
        *slots.add(1) = 1.0f64.to_bits();
        (*object(born)).parent_class_id = id;
    }
    js_shadow_slot_set(slot, born);
}

/// Does the row of a dying object live when `name_it` leaves it to one young cell in the cycle?
fn row_kept_by(name_it: fn(u32), sab2: u32) -> bool {
    let _fixture = fixture();
    let id = dying_keyed_row();
    start(0);
    cmark::sabotage2_in_tests(sab2);
    name_it(id);
    end();
    cmark::sabotage2_in_tests(0);
    let kept = row_lives(id);
    js_shadow_slot_set(B, UNDEFINED);
    swept();
    kept
}
fn the_end_reads_the_row_of(name_it: fn(u32)) {
    assert!(row_kept_by(name_it, 0), "endunread: wrong without the word");
    assert!(
        !row_kept_by(name_it, cmark::S2_ENDUNREAD),
        "endunread: the fixture does not depend on it"
    );
}

/// A young cell no collection has read names a row no other cell names. The end asks it
/// for the row (R-END-READS-YOUNG), whoever made the birth: compiled code, a copied layout,
/// a constructor's layout.
#[test]
fn the_end_keeps_the_row_only_an_unread_young_cell_names() {
    the_end_reads_the_row_of(|id| raw_birth(B, id));
}

/// The same of a survivor: it was read under another row, and is on no page the window
/// was born into alone.
#[test]
fn the_end_keeps_the_row_only_a_survivor_names() {
    the_end_reads_the_row_of(|id| {
        js_shadow_slot_set(B, young(2));
        let _ = gc_collect_minor();
        let held = js_shadow_slot_get(B);
        assert!(alive(held) && !is_old(held), "a survivor");
        // SAFETY: a live object of two slots; the row says that both hold doubles.
        unsafe {
            let slots = object(held).add(1).cast::<u64>();
            *slots = 1.0f64.to_bits();
            *slots.add(1) = 1.0f64.to_bits();
            (*object(held)).parent_class_id = id;
        }
    });
}

/// The same of a young cell with pages of its own.
#[test]
fn the_end_keeps_the_row_only_a_large_young_cell_names() {
    the_end_reads_the_row_of(|id| {
        let born = young(1000);
        assert!(crate::pheap::is_large_cell(header(born) as *mut u8));
        // SAFETY: a young newborn; the row counts its first two slots, which hold doubles.
        unsafe {
            let slots = object(born).add(1).cast::<u64>();
            *slots = 1.0f64.to_bits();
            *slots.add(1) = 1.0f64.to_bits();
            (*object(born)).parent_class_id = id;
        }
        js_shadow_slot_set(B, born);
    });
}

/// A cell born old in the cycle is read by no collection: its row is noted at the birth.
#[test]
fn a_birth_in_the_old_space_notes_its_row() {
    let kept: fn(u32) -> bool = |sab2| {
        let _fixture = fixture();
        let id = dying_keyed_row();
        start(0);
        cmark::sabotage2_in_tests(sab2);
        // SAFETY: an old object of two slots, stamped as an old layout birth stamps it.
        unsafe {
            let (born, _) = alloc_old_test_object(2);
            (*born).parent_class_id = id;
            shapes::note_carrier_born_old(crate::codegen_abi::LayoutWord(id));
            js_shadow_slot_set(B, ptr_bits(born as usize));
        }
        // The object is known to the marker, as every old birth is, and never scanned.
        end();
        cmark::sabotage2_in_tests(0);
        let kept = row_lives(id);
        js_shadow_slot_set(B, UNDEFINED);
        swept();
        kept
    };
    assert!(kept(0), "oldunnoted: wrong without the word");
    assert!(
        !kept(cmark::S2_OLDUNNOTED),
        "oldunnoted: the fixture does not depend on it"
    );
}

/// The exact trace after a complete cycle follows every row itself: it does not take the
/// marker's notes for its own.
#[test]
fn the_exact_trace_after_a_cycle_follows_the_rows_itself() {
    let kept: fn(u32) -> bool = |sab2| {
        let _fixture = fixture();
        // An old object without references, alone on a row whose prototype only the row names.
        js_shadow_slot_set(A, old_bits());
        let proto = crate::object::js_object_create(f64::from_bits(js_shadow_slot_get(A)));
        js_shadow_slot_set(B, proto.to_bits());
        for _ in 0..4 {
            let _ = gc_collect_minor();
        }
        let held = js_shadow_slot_get(A);
        // Named by an object, not by a root: a root is always scanned.
        let child = crate::JSValue::from_bits(js_shadow_slot_get(B));
        crate::object::js_object_set_field(object(js_shadow_slot_get(KEEP)), 0, child);
        js_shadow_slot_set(A, UNDEFINED);
        js_shadow_slot_set(B, UNDEFINED);
        cmark::configure(true, 0, 0);
        assert!(cmark::request_start());
        let _ = gc_collect_minor();
        cmark::run_to_end(0);
        cmark::sabotage2_in_tests(sab2);
        let _ = gc_collect_old_reclaim(GcTriggerSnapshot::capture(GcTriggerKind::OldGenBytes));
        cmark::sabotage2_in_tests(0);
        pheap_cycle::finish_pending_sweep();
        cmark::configure(false, 0, 0);
        alive(held)
    };
    assert!(kept(0), "exactnotes: wrong without the word");
    assert!(
        !kept(cmark::S2_EXACTNOTES),
        "exactnotes: the fixture does not depend on it"
    );
}

#[test]
fn a_large_young_run_crosses_the_end() {
    bites("noyounglarge", cmark::SAB_NOYOUNGLARGE, |sab| {
        let _fixture = fixture();
        start(sab);
        let run = young((LARGE_OBJECT_THRESHOLD_BYTES / 8 + 64) as u32);
        js_shadow_slot_set(B, run);
        end();
        assert!(crate::pheap::is_large_cell(header(run) as *mut u8) && !is_old(run));
        swept();
        js_shadow_slot_set(B, UNDEFINED);
        if !alive(run) {
            // The word freed it, and its pages may be freed once only.
            return false;
        }
        let _ = gc_collect_minor();
        assert!(!alive(run), "its own collection judges it");
        true
    });
}

/// `parent` gets a young child inside the cycle; is the child there after the
/// end and the next young collection?
fn child_kept(sab: u32, parent: fn(u64) -> u64) -> bool {
    let _fixture = fixture();
    start(sab);
    cmark::run_to_end(0);
    let child = young(1);
    js_shadow_slot_set(B, child);
    let holder = parent(child);
    assert!(
        crate::pheap::listed_parents().contains(&header(holder)),
        "SUBJECT: a remembered parent"
    );
    // Only the list leads a young collection to the child from here on.
    js_shadow_slot_set(B, UNDEFINED);
    end();
    assert!(alive(child));
    let _ = gc_collect_minor();
    let kept = alive(child);
    swept();
    kept
}

#[test]
fn the_remembered_list_crosses_the_end() {
    bites("noendlist", cmark::SAB_NOENDLIST, |sab| {
        child_kept(sab, |child| {
            let keep = js_shadow_slot_get(KEEP);
            crate::object::js_object_set_field(object(keep), 0, crate::JSValue::from_bits(child));
            keep
        })
    });
}

/// The malloc sweep of the same collection clears the marks of its live cells
/// before the list is read. The parent is born in the cycle and dropped there: it
/// lives to the next one, and no root names it.
#[test]
fn a_remembered_malloc_parent_crosses_the_end() {
    bites("noendlist", cmark::SAB_NOENDLIST, |sab| {
        child_kept(sab, |child| {
            let mut captures = vec![UNDEFINED; LARGE_OBJECT_THRESHOLD_BYTES / 8 + 64];
            captures[0] = child;
            let count = captures.len() as u32;
            let closure =
                crate::closure::js_closure_alloc_init(std::ptr::null(), count, captures.as_ptr());
            let parent = ptr_bits(closure as usize);
            assert!(!crate::pheap::contains(header(parent)), "SUBJECT: malloc");
            parent
        })
    });
}

fn external() -> usize {
    policy::cmark_external_bytes()
}
fn baseline() -> usize {
    policy::GC_LAST_OLD_RECLAIM_IN_USE_BYTES.with(|bytes| bytes.get())
}
/// A buffer whose bytes lie outside the heap, in `slot`.
fn buffer(slot: u32) {
    let before = external();
    let made = crate::buffer::js_buffer_alloc(4 * MIB as i32, 0);
    js_shadow_slot_set(slot, ptr_bits(made as usize));
    assert!(external() >= before + 4 * MIB, "SUBJECT: external bytes");
}
fn grow_old() {
    for _ in 0..4 {
        let _ = gc_collect_minor();
    }
}

/// An old buffer dead at t0 is in the reading at the end and leaves the
/// baseline with the sweep that releases it.
#[test]
fn a_buffer_dropped_before_a_cycle_leaves_the_baseline() {
    bites("nosweptbase", cmark::SAB_NOSWEPTBASE, |sab| {
        let _fixture = fixture();
        buffer(A);
        grow_old();
        js_shadow_slot_set(A, UNDEFINED);
        start(sab);
        end();
        let (held, before) = (external(), baseline());
        pheap_cycle::finish_pending_sweep();
        assert!(external() + 4 * MIB <= held, "the sweep releases it");
        let left = baseline();
        swept();
        left + 4 * MIB <= before
    });
}

/// Two cycles, each with a buffer born and dropped inside it: neither baseline
/// holds one.
#[test]
fn two_cycles_in_a_row_do_not_raise_the_baseline() {
    bites("nogrowth", cmark::SAB_NOGROWTH, |sab| {
        let _fixture = fixture();
        let mut left = [0; 2];
        for left in &mut left {
            start(sab);
            buffer(B);
            js_shadow_slot_set(B, UNDEFINED);
            end();
            pheap_cycle::finish_pending_sweep();
            *left = baseline();
            grow_old();
        }
        swept();
        left.iter().all(|&left| left < 2 * MIB)
    });
}

/// Buffers born after the end pay for the sweep of the dead ones at the next
/// safepoint, with no young collection between.
#[test]
fn births_after_the_end_release_dead_buffers() {
    bites("nopay", cmark::SAB_NOPAY, |sab| {
        let _fixture = fixture();
        buffer(A);
        grow_old();
        js_shadow_slot_set(A, UNDEFINED);
        start(sab);
        end();
        let held = external();
        buffer(B);
        pheap_cycle::pay_sweep_debt();
        let released = external() <= held;
        js_shadow_slot_set(B, UNDEFINED);
        swept();
        released
    });
}

/// Only the cache of closures with captures reaches an old object: the start
/// forgets the cache as a full does, so this cycle frees the object.
#[test]
fn noforget_keeps_what_a_cached_closure_captured() {
    extern "C" fn literal(
        _: *const crate::closure::ClosureHeader,
        _: crate::closure::JsThis,
    ) -> f64 {
        0.0
    }
    static LITERAL: crate::closure::JsFunctionInfo = crate::closure::JsFunctionInfo::of(
        literal as crate::codegen_abi::JsBody0<crate::closure::ClosureHeader>,
    );
    bites("noforget", cmark::SAB_NOFORGET, |sab| {
        let _fixture = fixture();
        let _scanners = ScopedRootScannerRegistryGuard::new();
        gc_register_mutable_root_scanner(crate::closure::scan_singleton_closure_roots_mut);
        let old = old_bits();
        let captures = [old];
        crate::closure::js_closure_alloc_with_captures_singleton(&LITERAL, 1, captures.as_ptr());
        start(sab);
        end();
        swept();
        !alive(old)
    });
}

/// The band is used up before the cycle starts (a young collection promoted past
/// it): the births after t0 still pay for the marking bit by bit, and the first
/// one does not mark the whole heap.
#[test]
fn a_cycle_started_past_its_band_is_not_marked_in_one_slice() {
    const CELLS: usize = 4096;
    let _fixture = fixture();
    for _ in 0..CELLS {
        let link = old_bits();
        let next = crate::object::js_object_get_field(object(js_shadow_slot_get(KEEP)), 0);
        crate::object::js_object_set_field(object(link), 0, next);
        crate::object::js_object_set_field(
            object(js_shadow_slot_get(KEEP)),
            0,
            crate::JSValue::from_bits(link),
        );
    }
    policy::GC_LAST_OLD_RECLAIM_IN_USE_BYTES.with(|bytes| bytes.set(0));
    while policy::cmark_old_bytes() < policy::old_reclaim_open_bytes(0) {
        buffer(A);
    }
    start(0);
    let _ = young(1);
    assert!(cmark::phase() == cmark::Phase::Marking, "one birth");
    let mut births = 1;
    while cmark::phase() == cmark::Phase::Marking {
        let _ = young(1);
        births += 1;
    }
    assert!(births > CELLS / 8, "marked by {births} births");
    js_shadow_slot_set(A, UNDEFINED);
    end();
    swept();
}

/// The stress schedule (`PHEAP_STRESS=everyalloc`) turns a young request into a
/// full. The full asks for a young collection of its own when a cycle is open or
/// starts with it, and the schedule must not turn that one into a full again.
#[test]
fn the_stress_schedule_leaves_the_young_collections_of_a_full_alone() {
    let _fixture = fixture();
    for open in [false, true] {
        cmark::configure(true, 0, 0);
        cmark::end_by_row_in_tests();
        if open {
            start(0);
        }
        let cycles = cmark::stats().0;
        cmark::test_stress_full_now(true);
        // Not `gc()`, which drops an open cycle.
        let _ = gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(
            GcTriggerKind::IdleReclaim,
        ));
        cmark::test_stress_full_now(false);
        assert_eq!(cmark::stats().0, cycles + 1);
        assert!(cmark::phase() == cmark::Phase::Idle);
        swept();
    }
}

/// R-GC-NOW: `gc()` frees what the program let go before the call, wherever an open cycle
/// is. Any other full ends the cycle, whose snapshot still names the object.
#[test]
fn an_explicit_gc_judges_what_is_reachable_at_the_call() {
    let left = |kind, open: fn()| {
        let _fixture = fixture();
        cmark::configure(true, 0, 0);
        cmark::end_by_row_in_tests();
        let target = old_bits();
        js_shadow_slot_set(A, target);
        open();
        js_shadow_slot_set(A, UNDEFINED);
        let _ = gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(kind));
        assert!(cmark::phase() == cmark::Phase::Idle);
        swept();
        assert!(alive(js_shadow_slot_get(KEEP)));
        alive(target)
    };
    let asked: fn() = || assert!(cmark::request_start());
    let marking: fn() = || start(0);
    let done: fn() = || {
        start(0);
        cmark::run_to_end(0);
        assert!(cmark::phase() == cmark::Phase::Done);
    };
    for (name, open) in [
        ("none", (|| {}) as fn()),
        ("asked", asked),
        ("marking", marking),
        ("done", done),
    ] {
        assert!(!left(GcTriggerKind::Manual, open), "{name}");
    }
    assert!(
        left(GcTriggerKind::IdleReclaim, marking),
        "the snapshot names it"
    );
}

/// The check at the end of a cycle, with one word in a buffer of handles that names an old
/// object dead since before the start: how many cells does it report as missed?
fn missed_with_a_held_word(word_of: fn(u64) -> u64) -> u64 {
    let _fixture = fixture();
    register_runtime_handle_root_scanner_for_tests();
    // A raw word is two addresses. Take an object whose other address names nothing.
    let target = loop {
        let bits = old_bits();
        let mut forms = Vec::new();
        crate::pheap::scan::named(word_of(bits), &mut |cell, form| {
            forms.push((cell.header as usize, form));
        });
        if forms.len() == 1 && forms[0].0 == header(bits) {
            break bits;
        }
    };
    // 2: the check reports and goes on.
    cmark::configure(true, 2, 0);
    assert!(cmark::request_start());
    let _ = gc_collect_minor();
    cmark::run_to_end(0);
    assert!(cmark::phase() == cmark::Phase::Done, "all is marked");
    let before = cmark::checked_in_tests().0;
    let scope = RuntimeHandleScope::new();
    let mut held = RootedSlice::new();
    held.push(scope.root_nanbox_u64(word_of(target)));
    let _ =
        gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(GcTriggerKind::Direct));
    let missed = cmark::checked_in_tests().0 - before;
    assert!(alive(target), "the end reads the word");
    drop(held);
    swept();
    missed
}

/// A word that names a cell only with the receiver offset added may do so by chance, in a
/// buffer of handles as on the stack: no missed cell. A boxed one is a reference, and an
/// address is one too: the marker should have met them.
#[test]
fn a_held_word_that_names_a_cell_by_its_offset_is_owed() {
    let biased = |bits: u64| (bits & POINTER_MASK) - perry_abi::RECEIVER_HANDLE_FLOOR as u64;
    assert_eq!(missed_with_a_held_word(biased), 0);
    assert_eq!(missed_with_a_held_word(|bits| bits), 1);
    assert_eq!(missed_with_a_held_word(|bits| bits & POINTER_MASK), 1);
}
