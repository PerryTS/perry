//! TRIGFULL1 phase 1: the young space is outside the budgeted full
//! (R-YOUNG-OUT), a large birth inside an open full is born live and does not
//! finish it (R-LARGE-BIRTH-LIVE), and the full's end drops the young blocks'
//! marks (R-YOUNG-CLEAN-END). Each fixture has a sabotage twin that must fail.

use super::super::*;
use super::support::*;

mod exact_edge;
mod refill;

const NUMBER: u64 = 0x4045_0000_0000_0000; // 42.0
/// Old objects between the rooted head and the parent the fixture cuts, so the
/// sliced mark reaches that parent long after the head.
const CHAIN: usize = 2000;

fn is_marked(user: usize) -> bool {
    unsafe { crate::gc::mark_state::is_marked(header_from_user_ptr(user as *const u8)) }
}

fn budgeted_phase() -> u32 {
    let mut out = JsGcStepResult::default();
    js_gc_step_status(&mut out);
    out.phase
}

fn budgeted_step() {
    let mut out = JsGcStepResult::default();
    js_gc_step_work_units(1, &mut out);
}

/// Open the pacer's budgeted full the way a park does (its opening minor
/// included), then slice it until the snapshot is taken.
fn open_budgeted_full_past_snapshot() {
    assert!(!gc_budgeted_cycle_active());
    policy::GC_OLD_RECLAIM_PENDING.with(|pending| pending.set(true));
    assert_eq!(policy::gc_park_try_start_old_reclaim(), Some("pending"));
    for _ in 0..1000 {
        if satb_marking() {
            break;
        }
        budgeted_step();
    }
    assert!(satb_marking(), "premise: the snapshot is taken");
}

fn young_large_array() -> *mut crate::array::ArrayHeader {
    let elements = (LARGE_POINTER_BEARING_OBJECT_THRESHOLD_BYTES / 8) + 64;
    let arr = crate::array::js_array_alloc(elements as u32);
    assert!(
        crate::arena::is_young_large_owner(arr as usize),
        "premise: a young-large container"
    );
    arr
}

/// A rooted old head `q` with two slots, then `CHAIN` old links ending at the
/// old parent `p`, whose slot 0 holds the old `x`. Returns `(q, q fields, p,
/// p fields, x, head child)`.
unsafe fn old_chain_to_x() -> (usize, *mut u64, usize, *mut u64, usize, usize) {
    let (x, _) = alloc_old_test_object(0);
    let (p, p_fields) = alloc_old_test_object(1);
    p_fields.write(ptr_bits(x as usize));
    let mut next = ptr_bits(p as usize);
    let mut first = p as usize;
    for _ in 0..CHAIN {
        let (c, c_fields) = alloc_old_test_object(1);
        c_fields.write(next);
        next = ptr_bits(c as usize);
        first = c as usize;
    }
    let (q, q_fields) = alloc_old_test_object(2);
    q_fields.write(next);
    q_fields.add(1).write(NUMBER);
    let root = Box::into_raw(Box::new(ptr_bits(q as usize)));
    js_gc_register_global_root(root as i64);
    (
        q as usize, q_fields, p as usize, p_fields, x as usize, first,
    )
}

// ---------------------------------------------------------------------------
// Fixture 1: R-LARGE-BIRTH-LIVE
// ---------------------------------------------------------------------------

struct LargeBirth {
    /// The cycle was still open, in the same phase, after the birth.
    not_drained: bool,
    tams_clean: bool,
    birth_bit: bool,
    container_kept: bool,
    x_kept: bool,
    x_in_container: bool,
}

/// An open budgeted full is marking. A young-large container `c` is born (the
/// birth used to drain the full), an old `x` reachable at the snapshot only
/// through the old parent `p` moves into it, `p`'s slot is overwritten, and
/// `c` hangs off the already-traced head `q`. At sweep entry (marks final)
/// `q`'s slot is cut raw, so the twin leaves no dangling edge.
fn large_birth_in_open_full(colour_off: bool, young_judged: bool) -> LargeBirth {
    std::thread::spawn(move || unsafe {
        let _copying = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        reset_global_roots();
        let _roots = ShadowAndGlobalRootResetGuard;
        let (q, q_fields, p, p_fields, x, head_child) = old_chain_to_x();

        open_budgeted_full_past_snapshot();
        for _ in 0..100_000 {
            if is_marked(head_child) {
                break;
            }
            budgeted_step();
        }
        assert!(is_marked(head_child), "premise: the head is traced");
        assert!(!is_marked(x), "premise: the mark has not reached `x`");
        assert!(!is_marked(p), "premise: the mark has not reached `p`");
        let phase = budgeted_phase();

        crate::arena::YOUNG_LARGE_BIRTH_COLOUR_SABOTAGED.with(|s| s.set(colour_off));
        super::super::cycle::YOUNG_JUDGED_SABOTAGED.with(|s| s.set(young_judged));
        let c = young_large_array();
        crate::arena::YOUNG_LARGE_BIRTH_COLOUR_SABOTAGED.with(|s| s.set(false));
        let not_drained = gc_budgeted_cycle_active() && budgeted_phase() == phase;
        let c_header = header_from_user_ptr(c as *const u8) as usize;
        let bits = crate::arena::MarkBits::of(c_header);
        let tams_clean = bits.tams() == 0;
        let birth_bit = bits.test(c_header);

        crate::array::js_array_set_f64_extend(c, 0, f64::from_bits(ptr_bits(x)));
        js_write_barrier_slot(ptr_bits(q), q_fields.add(1) as u64, ptr_bits(c as usize));
        q_fields.add(1).write(ptr_bits(c as usize));
        js_write_barrier_slot(ptr_bits(p), p_fields as u64, NUMBER);
        p_fields.write(NUMBER);

        for _ in 0..1_000_000 {
            if budgeted_phase() == GcCyclePhase::Sweep.ffi_code() || !gc_budgeted_cycle_active() {
                break;
            }
            budgeted_step();
        }
        q_fields.add(1).write(NUMBER);
        for _ in 0..1_000_000 {
            if !gc_budgeted_cycle_active() {
                break;
            }
            budgeted_step();
        }
        super::super::cycle::YOUNG_JUDGED_SABOTAGED.with(|s| s.set(false));
        assert!(!gc_budgeted_cycle_active(), "the full completes");
        let live = heap_objects();
        let container_kept = live.contains(&(c as usize));
        let x_kept = live.contains(&x);
        let x_in_container =
            container_kept && crate::array::js_array_get_f64(c, 0).to_bits() == ptr_bits(x);
        LargeBirth {
            not_drained,
            tams_clean,
            birth_bit,
            container_kept,
            x_kept,
            x_in_container,
        }
    })
    .join()
    .expect("R-LARGE-BIRTH-LIVE fixture thread must not panic")
}

#[test]
fn a_large_birth_inside_an_open_full_is_born_live_and_does_not_finish_it() {
    let r = large_birth_in_open_full(false, false);
    assert!(
        r.not_drained,
        "the large birth must not finish the open full"
    );
    assert!(r.tams_clean, "a published extent carries no TAMS");
    assert!(r.birth_bit, "the birth takes its colour bit");
    assert!(
        r.x_kept,
        "`x` was reachable at the snapshot: the full keeps it"
    );
    assert!(
        r.container_kept,
        "the young container is the minor's, the full keeps it"
    );
    assert!(r.x_in_container, "the container still holds `x`");
}

#[test]
fn sabotaged_large_birth_without_colour_in_a_judged_young_space_is_freed() {
    let r = large_birth_in_open_full(true, true);
    assert!(r.not_drained, "premise: the birth does not finish the full");
    assert!(!r.birth_bit, "premise: sabotaged, the birth has no colour");
    assert!(
        !r.container_kept,
        "without its colour and with the young space judged by the full, the \
         container born in the cycle is swept: the fixture must bite"
    );
}

#[test]
fn sabotaged_colour_alone_is_covered_by_the_young_space_being_out() {
    // One leg alone does not lose the container: R-YOUNG-OUT keeps an
    // uncoloured young birth, which is why the drain was not needed.
    let r = large_birth_in_open_full(true, false);
    assert!(!r.birth_bit);
    assert!(r.container_kept);
}

// ---------------------------------------------------------------------------
// Fixture 2: R-YOUNG-OUT
// ---------------------------------------------------------------------------

fn trace_snapshot() -> GcTriggerSnapshot {
    GcTriggerSnapshot {
        kind: GcTriggerKind::Manual,
        steps_before: Some(GcStepSnapshot::current()),
    }
}

struct YoungOut {
    z_kept: bool,
    z_intact: bool,
    weak_kept: bool,
    old_weak_cleared: bool,
}

/// A young `z` held only by the rooted old `p`, and a rooted WeakRef `w` whose
/// young target `t` nothing else holds, and a rooted young WeakRef `w2` whose
/// old target `o` nothing holds (the full must still clear it: a young holder
/// is outside the cycle, its dead old target is not). A budgeted full runs
/// step by step. At sweep entry (marks final) `p`'s slot is cut raw.
/// The runtime's own young objects are made old first, so the sabotaged twin
/// frees only fixture objects.
fn young_space_through_a_budgeted_full(young_judged: bool) -> YoungOut {
    std::thread::spawn(move || unsafe {
        let _copying = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        reset_global_roots();
        let _roots = ShadowAndGlobalRootResetGuard;
        crate::weakref::test_support::clear_weak_holders();
        let (warm, _) = alloc_old_test_object(0);
        let _ = crate::weakref::js_weakref_new(f64::from_bits(ptr_bits(warm as usize)));
        promote_young_space_for_tests();
        crate::weakref::test_support::clear_weak_holders();

        let (p, p_fields) = alloc_old_test_object(1);
        let (z, z_fields) = alloc_nursery_test_object(1);
        z_fields.write(NUMBER);
        js_write_barrier_slot(ptr_bits(p as usize), p_fields as u64, ptr_bits(z as usize));
        p_fields.write(ptr_bits(z as usize));
        let p_root = Box::into_raw(Box::new(ptr_bits(p as usize)));
        js_gc_register_global_root(p_root as i64);
        let (t, _) = alloc_nursery_test_object(0);
        let w = crate::weakref::js_weakref_new(f64::from_bits(ptr_bits(t as usize)));
        let w_root = Box::into_raw(Box::new(ptr_bits(w as usize)));
        js_gc_register_global_root(w_root as i64);
        let (o, _) = alloc_old_test_object(0);
        let w2 = crate::weakref::js_weakref_new(f64::from_bits(ptr_bits(o as usize)));
        let w2_root = Box::into_raw(Box::new(ptr_bits(w2 as usize)));
        js_gc_register_global_root(w2_root as i64);
        assert!(
            crate::arena::pointer_in_nursery(w2 as usize),
            "premise: `w2` is young"
        );
        assert_eq!(
            crate::arena::classify_heap_generation(z as usize),
            crate::arena::HeapGeneration::Nursery
        );

        super::super::cycle::YOUNG_JUDGED_SABOTAGED.with(|s| s.set(young_judged));
        let mut state = GcCycleState::new_full(trace_snapshot());
        state.set_progress_kind(GcProgressKind::NormalIncremental);
        for _ in 0..1_000_000 {
            if state.phase() == GcCyclePhase::Sweep {
                break;
            }
            state.step(GcWorkBudget::bounded(1));
        }
        assert_eq!(state.phase(), GcCyclePhase::Sweep);
        p_fields.write(NUMBER);
        for _ in 0..1_000_000 {
            if state.phase() == GcCyclePhase::Complete {
                break;
            }
            state.step(GcWorkBudget::bounded(1));
        }
        assert_eq!(state.phase(), GcCyclePhase::Complete);
        let _ = state.take_outcome();
        super::super::cycle::YOUNG_JUDGED_SABOTAGED.with(|s| s.set(false));

        let z_kept = heap_objects().contains(&(z as usize));
        let z_intact = z_kept && z_fields.read() == NUMBER;
        let weak_kept = crate::weakref::js_weakref_deref(f64::from_bits(ptr_bits(w as usize)))
            .to_bits()
            == ptr_bits(t as usize);
        let old_weak_cleared =
            crate::weakref::js_weakref_deref(f64::from_bits(ptr_bits(w2 as usize))).to_bits()
                == crate::value::TAG_UNDEFINED;
        crate::weakref::test_support::clear_weak_holders();
        YoungOut {
            z_kept,
            z_intact,
            weak_kept,
            old_weak_cleared,
        }
    })
    .join()
    .expect("R-YOUNG-OUT fixture thread must not panic")
}

#[test]
fn the_budgeted_full_leaves_the_young_space_to_the_minor() {
    let r = young_space_through_a_budgeted_full(false);
    assert!(
        r.z_kept && r.z_intact,
        "a young object held by an old parent stays intact"
    );
    assert!(r.weak_kept, "a weak slot whose target is young stays set");
    assert!(
        r.old_weak_cleared,
        "a young WeakRef whose old target died is cleared by the full"
    );
}

#[test]
fn sabotaged_young_space_judged_by_the_full_loses_the_young_object_and_the_weak_target() {
    let r = young_space_through_a_budgeted_full(true);
    assert!(
        !r.z_kept,
        "the trace skipped `z`; judged by the full, the sweep frees it: the fixture must bite"
    );
    assert!(
        !r.weak_kept,
        "judged by the full, the young weak target is cleared"
    );
}

// ---------------------------------------------------------------------------
// Fixture 7: R-YOUNG-CLEAN-END
// ---------------------------------------------------------------------------

/// A young-large container born inside an open budgeted full takes its birth
/// bit; the full's sweep never walks a young block. After the full, an old
/// `k` is stored into the rooted container and a synchronous full runs with no
/// minor between. Returns `(bit left after the budgeted full, k kept)`.
fn clean_end(sabotaged: bool) -> (bool, bool) {
    std::thread::spawn(move || unsafe {
        let _copying = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        reset_global_roots();
        let _roots = ShadowAndGlobalRootResetGuard;

        open_budgeted_full_past_snapshot();
        let c = young_large_array();
        let c_header = header_from_user_ptr(c as *const u8) as usize;
        assert!(
            crate::arena::MarkBits::of(c_header).test(c_header),
            "premise: the birth in the cycle takes its bit"
        );
        let c_root = Box::into_raw(Box::new(ptr_bits(c as usize)));
        js_gc_register_global_root(c_root as i64);
        crate::arena::YOUNG_CLEAN_END_SABOTAGED.with(|s| s.set(sabotaged));
        for _ in 0..1_000_000 {
            if !gc_budgeted_cycle_active() {
                break;
            }
            budgeted_step();
        }
        crate::arena::YOUNG_CLEAN_END_SABOTAGED.with(|s| s.set(false));
        assert!(!gc_budgeted_cycle_active(), "the full completes");
        assert!(
            crate::arena::is_young_large_owner(c as usize),
            "premise: the budgeted full left the container young"
        );
        let stale = crate::arena::MarkBits::of(c_header).test(c_header);

        let (k, _) = alloc_old_test_object(0);
        crate::array::js_array_set_f64_extend(c, 0, f64::from_bits(ptr_bits(k as usize)));
        let _ = gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot {
            kind: GcTriggerKind::Direct,
            steps_before: Some(GcStepSnapshot::current()),
        });
        let k_kept = heap_objects().contains(&(k as usize));
        // No dangling edge left for teardown in the sabotaged twin.
        if heap_objects().contains(&(c as usize)) {
            crate::array::js_array_set_f64_extend(c, 0, f64::from_bits(NUMBER));
        }
        (stale, k_kept)
    })
    .join()
    .expect("R-YOUNG-CLEAN-END fixture thread must not panic")
}

#[test]
fn the_full_end_drops_the_young_marks_so_the_next_full_traces_the_container() {
    let (stale, k_kept) = clean_end(false);
    assert!(
        !stale,
        "the young block's bit is dropped at the end of the full"
    );
    assert!(
        k_kept,
        "the next full traces the container and keeps its old child"
    );
}

#[test]
fn sabotaged_clean_end_leaves_a_stale_bit_and_the_next_full_frees_the_child() {
    let (stale, k_kept) = clean_end(true);
    assert!(stale, "premise: sabotaged, the bit outlives the full");
    assert!(
        !k_kept,
        "the stale bit reads 'already traced', so the next full never traces the \
         container and frees its child: the fixture must bite"
    );
}

// ---------------------------------------------------------------------------
// Fixtures 3-6 (P2): R-MINOR-IN-CYCLE. A copying minor runs inside the open
// budgeted full instead of finishing it.
// ---------------------------------------------------------------------------

fn minors_in_cycle() -> u64 {
    super::super::minor_in_cycle::MINORS_IN_CYCLE.with(std::cell::Cell::get)
}

#[derive(Debug)]
struct InCycle {
    ran_in_cycle: bool,
    not_drained: bool,
    container_kept: bool,
    x_kept: bool,
    x_in_container: bool,
    /// After the minor, the container's young slots name objects the heap holds.
    children_forwarded: bool,
    /// After the full, the promoted copy `w'` is kept and intact.
    promoted_kept: bool,
    /// After the full and one more minor, the survivor child `y` is intact.
    survivor_kept: bool,
    /// The dead young-large `d` born in the cycle is gone after the minor.
    dead_large_freed: bool,
}

#[derive(Clone, Copy, Default)]
struct InCycleSabotage {
    /// `c` (and a dead young-large `d`) are born while the full marks, so the
    /// full never marked them: only the minor's own judgement and
    /// R-ENTER-OLD-LIVE stand between them and the full's sweep.
    born_in_cycle: bool,
    enter_old: bool,
    lift: bool,
    recolour: bool,
}

unsafe fn object_holds_number(addr: usize) -> bool {
    heap_objects().contains(&addr)
        && ((addr as *const u8).add(std::mem::size_of::<crate::object::ObjectHeader>())
            as *const u64)
            .read()
            == NUMBER
}

/// The rooted old `p` is traced (black) early in a budgeted full. Its slot 0
/// holds a young-large container `c` (stored before the snapshot) with an old
/// `x`, a young `y` (stays young: survivor) and a young `w` tenured at its
/// first minor (a promoted copy). While the full marks, a copying minor runs:
/// it must run inside (no drain), forward `c`'s young slots, and promote `c`
/// (a young-large extent that survives turns old) and `w`. Nothing the full
/// traces names `c` or `w'` afterwards (`p` is black), so only R-ENTER-OLD-LIVE
/// keeps them through the full's sweep.
///
/// `born_in_cycle: false`: `c` exists at the snapshot, so the minor that opens
/// the full judges it (R-OPEN-JUDGED) and it is already old and marked when the
/// in-cycle minor runs; the full traces it. `born_in_cycle: true`: `c` and a
/// dead young-large `d` are born while the full marks (coloured, below TAMS),
/// so the full never marks them and each P2 rule is load-bearing: the lift (the
/// minor frees `d`), R-ENTER-OLD-LIVE (`c` turned old untraced) and the
/// recolour (`w'` is named only by the untraced `c`). The twins use it.
fn minor_inside_open_full(sabotage: InCycleSabotage) -> InCycle {
    std::thread::spawn(move || unsafe {
        let _copying = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        reset_global_roots();
        let _roots = ShadowAndGlobalRootResetGuard;
        promote_young_space_for_tests();

        let (x, _) = alloc_old_test_object(0);
        let (q, _) = alloc_old_test_object(0);
        let (p, p_fields) = alloc_old_test_object(2);
        let c_early = (!sabotage.born_in_cycle).then(|| young_large_array());
        let (y, y_fields) = alloc_nursery_test_object(1);
        y_fields.write(NUMBER);
        let (w, w_fields) = alloc_nursery_test_object(1);
        w_fields.write(NUMBER);
        (*header_from_user_ptr(w as *const u8)).gc_flags |= GC_FLAG_TENURED;
        let fill = |c: *mut crate::array::ArrayHeader| {
            crate::array::js_array_set_f64_extend(c, 0, f64::from_bits(ptr_bits(x as usize)));
            crate::array::js_array_set_f64_extend(c, 1, f64::from_bits(ptr_bits(y as usize)));
            crate::array::js_array_set_f64_extend(c, 2, f64::from_bits(ptr_bits(w as usize)));
            js_write_barrier_slot(ptr_bits(p as usize), p_fields as u64, ptr_bits(c as usize));
            p_fields.write(ptr_bits(c as usize));
        };
        match c_early {
            Some(c) => fill(c),
            None => {
                // `x` is reachable at the snapshot through `p`; the mutator
                // moves it into `c` later (the overwrite is logged).
                js_write_barrier_slot(ptr_bits(p as usize), p_fields as u64, ptr_bits(x as usize));
                p_fields.write(ptr_bits(x as usize));
            }
        }
        js_write_barrier_slot(
            ptr_bits(p as usize),
            p_fields.add(1) as u64,
            ptr_bits(q as usize),
        );
        p_fields.add(1).write(ptr_bits(q as usize));
        let p_root = Box::into_raw(Box::new(ptr_bits(p as usize)));
        js_gc_register_global_root(p_root as i64);

        open_budgeted_full_past_snapshot();
        for _ in 0..100_000 {
            if is_marked(q as usize) {
                break;
            }
            budgeted_step();
        }
        assert!(is_marked(q as usize), "premise: `p` is traced");
        assert!(satb_marking(), "premise: the full still marks");
        let (c, d) = match c_early {
            Some(c) => (c, None),
            None => {
                // Born while the full marks: coloured below its block's TAMS.
                let c = young_large_array();
                fill(c);
                let d = young_large_array();
                (c, Some(d))
            }
        };

        let before = minors_in_cycle();
        let mic = &super::super::minor_in_cycle::ENTER_OLD_SABOTAGED;
        mic.with(|s| s.set(sabotage.enter_old));
        super::super::minor_in_cycle::YOUNG_LIFT_SABOTAGED.with(|s| s.set(sabotage.lift));
        super::super::minor_in_cycle::RECOLOUR_SABOTAGED.with(|s| s.set(sabotage.recolour));
        let _ = gc_collect_minor();
        mic.with(|s| s.set(false));
        super::super::minor_in_cycle::YOUNG_LIFT_SABOTAGED.with(|s| s.set(false));
        super::super::minor_in_cycle::RECOLOUR_SABOTAGED.with(|s| s.set(false));
        let ran_in_cycle = minors_in_cycle() == before + 1;
        let not_drained = gc_budgeted_cycle_active();
        assert_eq!(
            crate::arena::classify_heap_generation(c as usize),
            crate::arena::HeapGeneration::Old,
            "premise: the surviving young-large container turned old"
        );
        let slot =
            |i: u32| crate::array::js_array_get_f64(c, i).to_bits() & crate::value::POINTER_MASK;
        let y2 = slot(1) as usize;
        let w2 = slot(2) as usize;
        let children_forwarded = y2 != y as usize
            && w2 != w as usize
            && object_holds_number(y2)
            && object_holds_number(w2);
        let dead_large_freed = d.is_some_and(|d| !heap_objects().contains(&(d as usize)));
        if !children_forwarded {
            // Lift twin: the slots name reset from-space; cut them raw.
            crate::array::js_array_set_f64_extend(c, 1, f64::from_bits(NUMBER));
            crate::array::js_array_set_f64_extend(c, 2, f64::from_bits(NUMBER));
        }

        for _ in 0..1_000_000 {
            if !gc_budgeted_cycle_active() {
                break;
            }
            budgeted_step();
        }
        assert!(!gc_budgeted_cycle_active(), "the full completes");
        let live = heap_objects();
        let container_kept = live.contains(&(c as usize));
        let x_kept = live.contains(&(x as usize));
        let x_in_container =
            container_kept && slot(0) == ptr_bits(x as usize) & crate::value::POINTER_MASK;
        let promoted_kept = container_kept && children_forwarded && object_holds_number(w2);
        if !container_kept {
            p_fields.write(NUMBER);
        } else if !promoted_kept {
            crate::array::js_array_set_f64_extend(c, 2, f64::from_bits(NUMBER));
        }
        let survivor_kept = if container_kept && children_forwarded {
            let _ = gc_collect_minor();
            object_holds_number(slot(1) as usize)
        } else {
            false
        };
        InCycle {
            ran_in_cycle,
            not_drained,
            container_kept,
            x_kept,
            x_in_container,
            children_forwarded,
            promoted_kept,
            survivor_kept,
            dead_large_freed,
        }
    })
    .join()
    .expect("R-MINOR-IN-CYCLE fixture thread must not panic")
}

#[test]
fn a_minor_inside_an_open_full_runs_beside_it_and_keeps_what_turned_old() {
    let r = minor_inside_open_full(InCycleSabotage::default());
    assert!(
        r.ran_in_cycle && r.not_drained,
        "the minor runs inside the open full: {r:?}"
    );
    assert!(
        r.children_forwarded,
        "the minor forwards the container's young slots: {r:?}"
    );
    assert!(r.container_kept && r.x_kept && r.x_in_container, "{r:?}");
    assert!(
        r.promoted_kept,
        "the copy promoted inside the full is live for it: {r:?}"
    );
    assert!(
        r.survivor_kept,
        "the promoted container's survivor child is remembered: {r:?}"
    );
}

/// The atom index stays hidden across a minor that runs inside the open full,
/// so a name only the index holds is still shaded by the lookup after it.
#[test]
fn a_minor_inside_an_open_full_leaves_weak_names_to_the_shading_lookup() {
    std::thread::spawn(|| unsafe {
        let _copying = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        reset_global_roots();
        let _roots = ShadowAndGlobalRootResetGuard;
        promote_young_space_for_tests();
        let text = b"zz_weak_across_a_minor";
        let name = crate::string::property_atom_from_bytes(text) as usize;

        open_budgeted_full_past_snapshot();
        assert!(!is_marked(name), "premise: only the index holds the name");
        let before = minors_in_cycle();
        let _ = gc_collect_minor();
        assert_eq!(
            minors_in_cycle(),
            before + 1,
            "premise: it ran in the cycle"
        );
        assert!(satb_marking(), "premise: the full still marks");
        assert!(!is_marked(name), "premise: the minor left the name white");

        assert_eq!(crate::string::property_atom_from_bytes(text) as usize, name);
        for _ in 0..1_000_000 {
            if !gc_budgeted_cycle_active() {
                break;
            }
            budgeted_step();
        }
        assert!(!gc_budgeted_cycle_active(), "the full completes");
        assert!(
            heap_objects().contains(&name),
            "the sweep freed a name looked up after the minor"
        );
    })
    .join()
    .expect("the fixture thread")
}

/// SEEDLINK S1, gc condition 3: the shading rule for a lookup while the full
/// marks (`AtomTable::lookup_hidden`) applies to image storage unchanged: a
/// name only the image-stored table holds, looked up after the snapshot, is
/// shaded and survives the sweep. Returns whether it survived.
fn weak_name_in_image_storage_looked_up_while_marking(
    sabotage: crate::string::ImageStorageSabotage,
) -> bool {
    std::thread::spawn(move || unsafe {
        let _copying = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        reset_global_roots();
        let _roots = ShadowAndGlobalRootResetGuard;
        promote_young_space_for_tests();
        let (_, _, len) = crate::string::test_atom_storage();
        crate::string::test_move_atoms_to_image_storage(crate::codegen_abi::atom_slot_capacity(
            len + 64,
        ));
        let text = b"zz_image_weak_while_marking";
        let name = crate::string::property_atom_from_bytes(text) as usize;
        open_budgeted_full_past_snapshot();
        assert!(!is_marked(name), "premise: only the index holds the name");
        assert!(
            crate::string::test_atom_storage().0,
            "premise: image storage"
        );
        crate::string::sabotage_image_storage(sabotage);
        assert_eq!(crate::string::property_atom_from_bytes(text) as usize, name);
        crate::string::sabotage_image_storage(crate::string::ImageStorageSabotage::None);
        for _ in 0..1_000_000 {
            if !gc_budgeted_cycle_active() {
                break;
            }
            budgeted_step();
        }
        assert!(!gc_budgeted_cycle_active(), "the full completes");
        heap_objects().contains(&name)
    })
    .join()
    .expect("the fixture thread")
}

#[test]
fn a_name_in_image_storage_looked_up_while_marking_is_shaded() {
    assert!(
        weak_name_in_image_storage_looked_up_while_marking(
            crate::string::ImageStorageSabotage::None
        ),
        "the sweep freed a name looked up while the full marked"
    );
}

/// Twin: a lookup that does not shade lets the sweep free the name it returned.
#[test]
fn sabotaged_unshaded_lookup_in_image_storage_loses_the_name() {
    assert!(
        !weak_name_in_image_storage_looked_up_while_marking(
            crate::string::ImageStorageSabotage::HiddenLookupSkipsShade
        ),
        "the twin must go red: an unshaded name is swept"
    );
}

/// SEEDLINK S1, gc condition 4: program run-time atoms past the image's
/// capacity (the archive bound) move the table from image to heap storage,
/// here while a sliced full is open: every name, the ones in the image before
/// the growth and the ones after, is found during and after the cycle, and
/// survives it. Returns (moved to the heap, names found while marking, names
/// found and live after the cycle).
fn image_storage_grows_inside_an_open_full(
    sabotage: crate::string::ImageStorageSabotage,
) -> (bool, bool, bool) {
    std::thread::spawn(move || unsafe {
        let _copying = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        reset_global_roots();
        let _roots = ShadowAndGlobalRootResetGuard;
        promote_young_space_for_tests();
        let (_, _, len) = crate::string::test_atom_storage();
        let capacity = crate::codegen_abi::atom_slot_capacity(len + 8);
        crate::string::test_move_atoms_to_image_storage(capacity);
        let texts: Vec<Vec<u8>> = (0..capacity / 2 + 64)
            .map(|i| format!("zz_grow_{i}").into_bytes())
            .collect();
        // Interned into the image before the full opens: weak, then looked up.
        let early: Vec<usize> = texts[..4]
            .iter()
            .map(|t| crate::string::property_atom_from_bytes(t) as usize)
            .collect();
        open_budgeted_full_past_snapshot();
        crate::string::sabotage_image_storage(sabotage);
        let mut names = early.clone();
        for t in &texts[4..] {
            names.push(crate::string::property_atom_from_bytes(t) as usize);
        }
        crate::string::sabotage_image_storage(crate::string::ImageStorageSabotage::None);
        let (image, grown, _) = crate::string::test_atom_storage();
        let moved = !image && grown > capacity;
        let found_marking = texts
            .iter()
            .zip(&names)
            .all(|(t, &n)| crate::string::property_atom_from_bytes(t) as usize == n);
        for _ in 0..1_000_000 {
            if !gc_budgeted_cycle_active() {
                break;
            }
            budgeted_step();
        }
        assert!(!gc_budgeted_cycle_active(), "the full completes");
        let live = heap_objects();
        let found_after = texts.iter().zip(&names).all(|(t, &n)| {
            let hash = crate::object::key_bytes_hash(t.as_ptr(), t.len());
            live.contains(&n) && crate::string::atom_lookup(t, hash) == Some(n as *const _)
        });
        (moved, found_marking, found_after)
    })
    .join()
    .expect("the fixture thread")
}

#[test]
fn image_atom_storage_grows_to_the_heap_inside_an_open_full() {
    let (moved, found_marking, found_after) =
        image_storage_grows_inside_an_open_full(crate::string::ImageStorageSabotage::None);
    assert!(
        moved,
        "past its capacity the table moves from image to heap storage"
    );
    assert!(found_marking, "every name is found while the full marks");
    assert!(found_after, "every name is found and live after the cycle");
}

/// Twin: growth that drops the image's entries loses the names it held.
#[test]
fn sabotaged_growth_dropping_image_entries_loses_names() {
    let (moved, found_marking, _) = image_storage_grows_inside_an_open_full(
        crate::string::ImageStorageSabotage::GrowthDropsImageEntries,
    );
    assert!(moved, "premise: the table grew");
    assert!(
        !found_marking,
        "the twin must go red: names held in the image are lost"
    );
}

#[test]
fn a_container_born_in_the_open_full_is_judged_by_the_minor_and_kept_once_old() {
    let r = minor_inside_open_full(InCycleSabotage {
        born_in_cycle: true,
        ..Default::default()
    });
    assert!(
        r.ran_in_cycle && r.not_drained && r.children_forwarded,
        "{r:?}"
    );
    assert!(
        r.dead_large_freed,
        "the minor frees the dead container born in the cycle: {r:?}"
    );
    assert!(r.container_kept && r.x_kept && r.x_in_container, "{r:?}");
    assert!(r.promoted_kept && r.survivor_kept, "{r:?}");
}

#[test]
fn sabotaged_block_turned_old_without_tams_is_swept_by_the_full() {
    let r = minor_inside_open_full(InCycleSabotage {
        born_in_cycle: true,
        enter_old: true,
        ..Default::default()
    });
    assert!(r.ran_in_cycle && r.children_forwarded, "premise: {r:?}");
    assert!(
        !r.container_kept,
        "without TAMS the container that turned old is unmarked and swept: the fixture must bite: {r:?}"
    );
}

#[test]
fn sabotaged_promoted_copy_without_colour_is_swept_by_the_full() {
    let r = minor_inside_open_full(InCycleSabotage {
        born_in_cycle: true,
        recolour: true,
        ..Default::default()
    });
    assert!(
        r.ran_in_cycle && r.children_forwarded && r.container_kept,
        "premise: {r:?}"
    );
    assert!(
        !r.promoted_kept,
        "without its birth colour the promoted copy is swept: the fixture must bite: {r:?}"
    );
}

#[test]
fn sabotaged_young_space_not_lifted_leaves_the_container_unscanned() {
    let r = minor_inside_open_full(InCycleSabotage {
        born_in_cycle: true,
        lift: true,
        ..Default::default()
    });
    assert!(r.ran_in_cycle, "premise: {r:?}");
    assert!(
        !r.children_forwarded,
        "judged through the full's young TAMS the container reads marked and is never \
         scanned: the fixture must bite: {r:?}"
    );
}

/// R-MINOR-DRAINS-LOG + the held seeds: an old `x` reachable at the snapshot
/// only through the deep old parent `p` is moved into a rooted young `z` and
/// `p`'s slot is overwritten (logged). The minor drains the log first, which
/// shades `x` and seeds it; the seed must survive the minor so the full traces
/// `x` and keeps its old child `k`.
fn seeds_across_a_minor(sabotaged: bool) -> (bool, bool, bool) {
    std::thread::spawn(move || unsafe {
        let _copying = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        reset_global_roots();
        let _roots = ShadowAndGlobalRootResetGuard;
        promote_young_space_for_tests();

        let (k, _) = alloc_old_test_object(0);
        let (x, x_fields) = alloc_old_test_object(1);
        x_fields.write(ptr_bits(k as usize));
        let (p, p_fields) = alloc_old_test_object(1);
        p_fields.write(ptr_bits(x as usize));
        let mut next = ptr_bits(p as usize);
        for _ in 0..CHAIN {
            let (c, c_fields) = alloc_old_test_object(1);
            c_fields.write(next);
            next = ptr_bits(c as usize);
        }
        let (h, h_fields) = alloc_old_test_object(1);
        h_fields.write(next);
        let h_root = Box::into_raw(Box::new(ptr_bits(h as usize)));
        js_gc_register_global_root(h_root as i64);

        open_budgeted_full_past_snapshot();
        budgeted_step();
        assert!(
            !is_marked(x as usize),
            "premise: the mark has not reached `x`"
        );
        let (z, z_fields) = alloc_nursery_test_object(1);
        z_fields.write(ptr_bits(x as usize));
        let z_root = Box::into_raw(Box::new(ptr_bits(z as usize)));
        js_gc_register_global_root(z_root as i64);
        js_write_barrier_slot(ptr_bits(p as usize), p_fields as u64, NUMBER);
        p_fields.write(NUMBER);
        let logged =
            super::super::barrier::satb::satb_logged_for_tests().contains(&ptr_bits(x as usize));

        let before = minors_in_cycle();
        super::super::minor_in_cycle::SEEDS_HOLD_SABOTAGED.with(|s| s.set(sabotaged));
        let _ = gc_collect_minor();
        super::super::minor_in_cycle::SEEDS_HOLD_SABOTAGED.with(|s| s.set(false));
        let ran_in_cycle = minors_in_cycle() == before + 1 && gc_budgeted_cycle_active();
        let log_empty = super::super::barrier::satb::satb_logged_for_tests().is_empty();

        for _ in 0..1_000_000 {
            if !gc_budgeted_cycle_active() {
                break;
            }
            budgeted_step();
        }
        assert!(!gc_budgeted_cycle_active(), "the full completes");
        let live = heap_objects();
        let k_kept = live.contains(&(k as usize));
        if !k_kept && live.contains(&(x as usize)) {
            x_fields.write(NUMBER);
        }
        (logged && ran_in_cycle, log_empty, k_kept)
    })
    .join()
    .expect("seeds fixture thread must not panic")
}

#[test]
fn a_minor_inside_an_open_full_drains_the_log_and_keeps_the_fulls_seeds() {
    let (premise, log_empty, k_kept) = seeds_across_a_minor(false);
    assert!(
        premise,
        "premise: `x` was logged and the minor ran inside the full"
    );
    assert!(
        log_empty,
        "the minor drains the SATB log before anything moves"
    );
    assert!(
        k_kept,
        "the seed the drain pushed survives the minor; the full traces `x`"
    );
}

#[test]
fn sabotaged_minor_dropping_the_fulls_seeds_loses_the_child() {
    let (premise, _, k_kept) = seeds_across_a_minor(true);
    assert!(
        premise,
        "premise: `x` was logged and the minor ran inside the full"
    );
    assert!(
        !k_kept,
        "`x` is marked by the drain but its seed is gone, so its child is never traced and \
         is swept: the fixture must bite"
    );
}

// ---- R-PACE-OLD (P3): minors beside the open full pay it; past the limit a reported drain ----

#[derive(Clone, Copy, Default)]
struct PaceSabotage {
    /// The open full blocks the precise safepoint again.
    block: bool,
    /// A paced minor pays no slice.
    slice: bool,
    /// No hard limit.
    limit: bool,
}

#[derive(Debug)]
struct Paced {
    /// The precise safepoint was handled and its minor ran inside the open full.
    safepoint_minor_in_cycle: bool,
    /// Pace calls it took to complete the full (None: still open after the bound).
    paces_to_complete: Option<u32>,
    /// After old grew past the limit, one pace finished the full.
    limit_drained: bool,
    limit_drains: u64,
}

fn limit_drains() -> u64 {
    policy::budgeted_test::LIMIT_DRAINS.with(std::cell::Cell::get)
}

/// A rooted chain of old objects (so the full takes several slices), an open
/// budgeted full past its snapshot, then: (1) a precise safepoint with nursery
/// pressure runs its copying minor inside the full; (2) with no old growth,
/// the pace after each minor completes the full in slices; (3) a second full:
/// old grows past the limit (one small trigger step) and the next pace is a
/// reported `by=limit` drain.
fn paced_open_full(sabotage: PaceSabotage) -> Paced {
    std::thread::spawn(move || unsafe {
        let _copying = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        reset_global_roots();
        let _roots = ShadowAndGlobalRootResetGuard;
        promote_young_space_for_tests();
        let mut next = NUMBER;
        for _ in 0..CHAIN {
            let (c, c_fields) = alloc_old_test_object(1);
            c_fields.write(next);
            next = ptr_bits(c as usize);
        }
        let root = Box::into_raw(Box::new(next));
        js_gc_register_global_root(root as i64);
        use policy::budgeted_test as sw;
        sw::SAFEPOINT_BLOCK_SABOTAGED.with(|s| s.set(sabotage.block));
        sw::PACE_SLICE_SABOTAGED.with(|s| s.set(sabotage.slice));
        sw::LIMIT_SABOTAGED.with(|s| s.set(sabotage.limit));

        // (1) the safepoint minor beside the open full.
        open_budgeted_full_past_snapshot();
        let (y, y_fields) = alloc_nursery_test_object(1);
        y_fields.write(NUMBER);
        let y_root = Box::into_raw(Box::new(ptr_bits(y as usize)));
        js_gc_register_global_root(y_root as i64);
        let before = minors_in_cycle();
        let handled =
            policy::test_safepoint_moving_minor_with(Some(policy::BudgetedGcTrigger::ArenaBytes));
        let safepoint_minor_in_cycle = handled && minors_in_cycle() == before + 1;

        // (2) paced minors finish it in slices.
        let drains_before = limit_drains();
        let mut paces_to_complete = None;
        for n in 1..=2000u32 {
            if !gc_budgeted_cycle_active() {
                paces_to_complete = Some(n - 1);
                break;
            }
            policy::pace_open_full_after_minor();
        }
        let paced_without_drain = limit_drains() == drains_before;
        for _ in 0..1_000_000 {
            if !gc_budgeted_cycle_active() {
                break;
            }
            budgeted_step();
        }

        // (3) growth past the limit: the reading past the open full's goal
        // (R-LIMIT-AT-GOAL), not the arena trigger step, however large that
        // step is.
        let step = policy::GC_STEP_BYTES.with(|c| c.replace(usize::MAX / 4));
        open_budgeted_full_past_snapshot();
        let (_, goal, _) = policy::test_open_full_goal().expect("premise: the full is open");
        // One birth past the goal: no assist in between can finish the full
        // in slices first (small births are paced and complete it).
        let past = goal.saturating_sub(policy::test_mature_reading()) + (2 << 20);
        crate::buffer::js_buffer_alloc(past as i32, 1);
        let drains = limit_drains();
        policy::pace_open_full_after_minor();
        let limit_drained = !gc_budgeted_cycle_active() && limit_drains() == drains + 1;
        for _ in 0..1_000_000 {
            if !gc_budgeted_cycle_active() {
                break;
            }
            budgeted_step();
        }
        policy::GC_STEP_BYTES.with(|c| c.set(step));
        sw::SAFEPOINT_BLOCK_SABOTAGED.with(|s| s.set(false));
        sw::PACE_SLICE_SABOTAGED.with(|s| s.set(false));
        sw::LIMIT_SABOTAGED.with(|s| s.set(false));
        Paced {
            safepoint_minor_in_cycle,
            paces_to_complete: paces_to_complete.filter(|_| paced_without_drain),
            limit_drained,
            limit_drains: limit_drains(),
        }
    })
    .join()
    .expect("pace fixture thread must not panic")
}

#[test]
fn a_safepoint_minor_runs_beside_the_open_full_and_paced_minors_finish_it() {
    let paced = paced_open_full(PaceSabotage::default());
    assert!(
        paced.safepoint_minor_in_cycle,
        "the precise safepoint runs its minor inside: {paced:?}"
    );
    let paces = paced
        .paces_to_complete
        .expect("paced minors complete the full, no drain");
    assert!(
        paces >= 2,
        "the full is paid in slices, not in one drain: {paced:?}"
    );
    assert!(
        paced.limit_drained,
        "old growth past the limit is a reported drain: {paced:?}"
    );
    assert_eq!(
        paced.limit_drains, 1,
        "exactly one `by=limit` drain: {paced:?}"
    );
}

#[test]
fn sabotaged_open_full_blocking_the_safepoint_runs_no_minor() {
    let paced = paced_open_full(PaceSabotage {
        block: true,
        ..Default::default()
    });
    assert!(
        !paced.safepoint_minor_in_cycle,
        "with the old block back the safepoint is refused: the fixture must bite"
    );
}

#[test]
fn sabotaged_pace_without_a_slice_never_finishes_the_full() {
    let paced = paced_open_full(PaceSabotage {
        slice: true,
        ..Default::default()
    });
    assert!(
        paced.paces_to_complete.is_none(),
        "no slice, no progress: the fixture must bite"
    );
}

#[test]
fn sabotaged_limit_leaves_the_full_open_past_the_growth() {
    let paced = paced_open_full(PaceSabotage {
        limit: true,
        ..Default::default()
    });
    assert!(
        !paced.limit_drained,
        "no limit, no drain: the fixture must bite"
    );
}

// ---- R-PACE-OLD D2: the pacer's share is proportional and carried past the slice cap ----

#[derive(Debug)]
struct PacerShare {
    /// Units the first paced step ran (its budget).
    first_step: usize,
    /// Work still owed after it.
    owed_after_first: usize,
    /// Owed after one more allocation assist.
    owed_after_assist: usize,
}

/// A long rooted old chain, an open full past its snapshot, a pacer estimate of
/// one byte per unit (so the remaining work is large), then old growth of a
/// small fraction of the headroom and one pace: the share exceeds the slice
/// ceiling, so the step runs the ceiling and the rest stays owed; the next
/// allocation assist pays part of it.
fn pacer_share(proportional_sabotaged: bool) -> PacerShare {
    std::thread::spawn(move || unsafe {
        let _copying = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        reset_global_roots();
        let _roots = ShadowAndGlobalRootResetGuard;
        promote_young_space_for_tests();
        let mut next = NUMBER;
        for _ in 0..(CHAIN * 40) {
            let (c, c_fields) = alloc_old_test_object(1);
            c_fields.write(next);
            next = ptr_bits(c as usize);
        }
        let root = Box::into_raw(Box::new(next));
        js_gc_register_global_root(root as i64);
        use policy::budgeted_test as sw;
        sw::PACE_PROPORTIONAL_SABOTAGED.with(|s| s.set(proportional_sabotaged));
        let rate = policy::test_set_full_bytes_per_work_unit(1);
        open_budgeted_full_past_snapshot();
        let (done0, _) = policy::test_open_full_pacer().expect("premise: the full is open");
        let mut born = Vec::new();
        for _ in 0..64 {
            born.push(alloc_old_test_object(1024).0 as usize);
        }
        policy::pace_open_full_after_minor();
        let (done1, owed1) = policy::test_open_full_pacer().expect("still open after one slice");
        policy::test_assist_step(1);
        let owed2 = policy::test_open_full_pacer().map_or(0, |(_, owed)| owed);
        for _ in 0..1_000_000 {
            if !gc_budgeted_cycle_active() {
                break;
            }
            budgeted_step();
        }
        policy::test_set_full_bytes_per_work_unit(rate);
        sw::PACE_PROPORTIONAL_SABOTAGED.with(|s| s.set(false));
        drop(born);
        PacerShare {
            first_step: done1 - done0,
            owed_after_first: owed1,
            owed_after_assist: owed2,
        }
    })
    .join()
    .expect("pacer fixture thread must not panic")
}

#[test]
fn the_pacer_share_is_capped_per_step_and_carried_to_the_next_assist() {
    let share = pacer_share(false);
    assert_eq!(
        share.first_step,
        policy::test_automatic_work_units_ceiling(),
        "a large share runs one ceiling slice, never more: {share:?}"
    );
    assert!(
        share.owed_after_first > 0,
        "the rest of the share stays owed: {share:?}"
    );
    assert!(
        share.owed_after_assist < share.owed_after_first,
        "the next assist pays the owed share: {share:?}"
    );
}

#[test]
fn sabotaged_flat_pace_runs_one_small_slice_and_owes_nothing() {
    let share = pacer_share(true);
    assert!(
        share.first_step < policy::test_automatic_work_units_ceiling()
            && share.owed_after_first == 0,
        "a flat slice ignores the growth: the fixture must bite: {share:?}"
    );
}

// ---- R-BASELINE-MARKED (P3b D3): births in the full are growth; lead 0 (v2 step 1) ----

#[derive(Debug)]
struct Baseline {
    /// Old bytes born after the snapshot.
    born: usize,
    /// The band's reading at completion minus the baseline the full left.
    growth_left: usize,
    /// `old_reclaim_open_bytes(baseline)` == band: every arm opens at its
    /// threshold (lead 0).
    open_at_band: bool,
    /// The growth arm's reading after the full minus the baseline it left.
    growth_arm_left: usize,
    /// The backoff shifts of the growth arm and of the band after a full that
    /// freed as much as was born while it ran.
    growth_arm_shift: u32,
    band_shift: u32,
}

fn baseline_after_births(sabotaged: bool) -> Baseline {
    std::thread::spawn(move || unsafe {
        let _copying = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        reset_global_roots();
        let _roots = ShadowAndGlobalRootResetGuard;
        promote_young_space_for_tests();
        // Dead old bytes, as many as are born below: a full that frees them is
        // productive, whatever was born while it ran.
        for _ in 0..256 {
            alloc_old_test_object(1024);
        }
        // Both arms score the full by the reading they take when they are due.
        policy::test_reset_major_pacing_backoff();
        let left = policy::test_set_collection_post_in_use_bytes(usize::MAX / 4);
        assert!(
            policy::arena_growth_full_escalation_due(),
            "premise: the growth arm is due"
        );
        policy::test_set_collection_post_in_use_bytes(left);
        policy::test_set_old_reclaim_backoff_shift(0);
        assert!(
            policy::old_reclaim_pressure_due(usize::MAX / 4, 0),
            "premise: the band is due"
        );
        policy::test_set_old_reclaim_last_post_in_use(policy::test_old_reclaim_pre_in_use_bytes());
        crate::gc::cycle::BASELINE_OCCUPANCY_SABOTAGED.with(|s| s.set(sabotaged));
        open_budgeted_full_past_snapshot();
        let mut born_objs = Vec::new();
        let mut born = 0usize;
        for _ in 0..256 {
            let (o, _) = alloc_old_test_object(1024);
            born += (*header_from_user_ptr(o as *const u8)).size as usize;
            born_objs.push(o as usize);
        }
        for _ in 0..1_000_000 {
            if !gc_budgeted_cycle_active() {
                break;
            }
            budgeted_step();
        }
        crate::gc::cycle::BASELINE_OCCUPANCY_SABOTAGED.with(|s| s.set(false));
        let reading = policy::old_gen_reclaimable_pressure_bytes()
            .saturating_add(policy::external_side_old_reclaim_pressure_bytes());
        let baseline = policy::GC_LAST_OLD_RECLAIM_IN_USE_BYTES.with(|b| b.get());
        let band = policy::gc_old_reclaim_growth_band_bytes(baseline);
        let open_at_band = policy::old_reclaim_open_bytes(baseline) == band;
        let (growth_arm_baseline, growth_arm_shift, _) = policy::major_pacing_snapshot();
        drop(born_objs);
        Baseline {
            born,
            growth_left: reading.saturating_sub(baseline),
            open_at_band,
            growth_arm_left: policy::pacing_escalation_reading_bytes()
                .saturating_sub(growth_arm_baseline),
            growth_arm_shift,
            band_shift: policy::test_old_reclaim_backoff_shift(),
        }
    })
    .join()
    .expect("baseline fixture thread must not panic")
}

#[test]
fn the_full_baseline_is_what_the_mark_kept_and_births_are_growth() {
    let b = baseline_after_births(false);
    assert!(
        b.growth_left >= b.born,
        "births in the full are growth toward the next band: {b:?}"
    );
    assert!(b.open_at_band, "lead 0: due at the band: {b:?}");
    assert!(
        b.growth_arm_left >= b.born,
        "and growth toward the growth arm's threshold: {b:?}"
    );
    assert_eq!(
        (b.growth_arm_shift, b.band_shift),
        (0, 0),
        "births do not make a full that freed as many bytes futile: {b:?}"
    );
}

#[test]
fn sabotaged_occupancy_baseline_holds_the_births() {
    let b = baseline_after_births(true);
    assert!(
        b.growth_left < b.born
            && b.growth_arm_left < b.born
            && (b.growth_arm_shift, b.band_shift) == (1, 1),
        "the occupancy baseline swallows the births: the fixture must bite: {b:?}"
    );
}

// ---- R-ARM-OWNS + R-LIMIT-AT-GOAL (v2 step 1): the arm that owes the full owns its goal ----

#[derive(Debug)]
struct ArmOwns {
    /// The arm that owes the full, and its headroom H.
    arm: &'static str,
    headroom: usize,
    /// R-AT-THRESHOLD-IS-SYNC: no budgeted cycle opened (none active after
    /// the safepoint, no `by=limit` drain): the safepoint ran the sync full.
    sync_full: bool,
    /// `goal - R_open` of the open full.
    goal_over_open: usize,
    /// The limit equals the goal.
    limit_is_goal: bool,
    /// Growth past the arm's own threshold: the next pace was the `by=limit` drain.
    limit_drained: bool,
    /// Diagnostics: the reading at the pace, objects born, active after the pace, drains counted.
    #[allow(dead_code)] // shown by the assertion messages
    at_pace: (usize, usize, bool, u64),
}

#[derive(Clone, Copy)]
enum Owes {
    /// A large-birth burst past the burst arm's threshold, asked at the pump's
    /// outermost boundary: the arm is at its threshold (H = 0).
    Burst,
    /// The growth band below its threshold, owed through the pending flag (a
    /// reclaim deferred where it was due: H = 0).
    BandPending,
    /// An arm that opens ahead of its threshold, with this headroom.
    Ahead(usize),
}

/// An old full owed at the precise safepoint (`Owes`). The band's baseline
/// sits at the current reading, so the band is not what owes the burst. When
/// a budgeted full opened: old growth past the goal and one pace.
fn arm_owns(owes: Owes, goal_from_band: bool) -> ArmOwns {
    std::thread::spawn(move || {
        const MIB: usize = 1024 * 1024;
        // CopyingNurseryTestGuard holds the isolation lock.
        let _placement = policy::ByteStorePolicyTestGuard::new(usize::MAX);
        let _moving = policy::force_moving_gc_pacing();
        let _copying = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        reset_global_roots();
        let _roots = ShadowAndGlobalRootResetGuard;
        promote_young_space_for_tests();
        let step = policy::GC_STEP_BYTES.with(|c| c.replace(usize::MAX / 4));
        use policy::budgeted_test as sw;
        sw::GOAL_FROM_BAND_SABOTAGED.with(|s| s.set(goal_from_band));
        crate::gc::allocation_pacing::finish_full(0, 4 * MIB, None, 0);
        let burst = matches!(owes, Owes::Burst);
        if burst {
            // Nine 4 MiB buffers, dead at once: one large-birth band (32 MiB floor).
            for _ in 0..9 {
                crate::buffer::js_buffer_alloc((4 * MIB) as i32, 1);
            }
        }
        let band_reading = policy::old_gen_reclaimable_pressure_bytes()
            .saturating_add(policy::external_side_old_reclaim_pressure_bytes());
        policy::GC_LAST_OLD_RECLAIM_IN_USE_BYTES.with(|b| b.set(band_reading));
        let _boundary = burst.then(crate::gc::allocation_pacing::BurstBoundaryGuard::enter);
        let (arm, headroom) = match owes {
            Owes::Ahead(headroom) => ("fixture", headroom),
            _ => crate::gc::allocation_pacing::owing_arm(burst).unwrap_or((
                "band",
                band_reading
                    .saturating_add(policy::gc_old_reclaim_growth_band_bytes(band_reading))
                    .saturating_sub(band_reading),
            )),
        };
        let drains_before_open = limit_drains();
        let handled = match owes {
            Owes::Ahead(headroom) => policy::test_open_old_full_at_safepoint(headroom),
            _ => {
                // The burst arm is due by itself at the boundary; the band
                // below its threshold is owed only through the pending flag.
                policy::GC_OLD_RECLAIM_PENDING.with(|pending| pending.set(!burst));
                policy::test_safepoint_moving_minor_with(Some(
                    policy::BudgetedGcTrigger::OldReclaim,
                ))
            }
        };
        if handled && !gc_budgeted_cycle_active() {
            sw::GOAL_FROM_BAND_SABOTAGED.with(|s| s.set(false));
            policy::GC_STEP_BYTES.with(|c| c.set(step));
            return ArmOwns {
                arm,
                headroom,
                sync_full: limit_drains() == drains_before_open,
                goal_over_open: 0,
                limit_is_goal: false,
                limit_drained: limit_drains() > drains_before_open,
                at_pace: (0, 0, false, limit_drains() - drains_before_open),
            };
        }
        assert!(
            handled && gc_budgeted_cycle_active(),
            "premise: the safepoint opened the full"
        );
        let (open, goal, limit) = policy::test_open_full_goal().expect("premise: open");
        let drains = limit_drains();
        let mut born = Vec::new();
        // Past the arm's own threshold (R_open + H), by one MiB.
        let owed_goal = open.saturating_add(headroom);
        // One birth past it: no assist in between can finish the full in
        // slices first (small births are paced and complete it by the goal).
        let past = owed_goal.saturating_sub(policy::test_mature_reading()) + 2 * MIB;
        born.push(crate::buffer::js_buffer_alloc(past as i32, 1) as usize);
        let reading = policy::test_mature_reading();
        policy::pace_open_full_after_minor();
        let limit_drained = !gc_budgeted_cycle_active() && limit_drains() == drains + 1;
        let at_pace = (
            reading,
            born.len(),
            gc_budgeted_cycle_active(),
            limit_drains() - drains,
        );
        for _ in 0..1_000_000 {
            if !gc_budgeted_cycle_active() {
                break;
            }
            budgeted_step();
        }
        drop(born);
        sw::GOAL_FROM_BAND_SABOTAGED.with(|s| s.set(false));
        policy::GC_STEP_BYTES.with(|c| c.set(step));
        ArmOwns {
            arm,
            headroom,
            sync_full: false,
            goal_over_open: goal.saturating_sub(open),
            limit_is_goal: limit == goal,
            limit_drained,
            at_pace,
        }
    })
    .join()
    .expect("arm-owns fixture thread must not panic")
}

/// Headroom of the fixture arm that opens ahead.
const AHEAD: usize = 8 * 1024 * 1024;

#[test]
fn each_arm_owns_its_goal_and_growth_past_it_is_the_limit_drain() {
    // At its threshold the burst arm opens nothing: the safepoint's sync full.
    let burst = arm_owns(Owes::Burst, false);
    assert!(
        burst.arm.starts_with("burst"),
        "premise: the burst arm owes it: {burst:?}"
    );
    assert_eq!(
        burst.headroom, 0,
        "premise: the burst arm is at its threshold: {burst:?}"
    );
    assert!(
        burst.sync_full,
        "H = 0: the sync full, no budgeted cycle: {burst:?}"
    );
    // The band below its threshold is owed here only through the pending
    // flag: a reclaim owed where it was deferred, so H = 0: the sync full.
    let band = arm_owns(Owes::BandPending, false);
    assert_eq!(band.arm, "band", "premise: the band owes it: {band:?}");
    assert!(
        band.headroom > 0,
        "premise: the band reading is below its threshold: {band:?}"
    );
    assert!(band.sync_full, "pending: owed now, the sync full: {band:?}");
    // Opened ahead, the full is budgeted: goal R_open + H, limit = goal.
    let ahead = arm_owns(Owes::Ahead(AHEAD), false);
    assert!(!ahead.sync_full, "premise: opened ahead: {ahead:?}");
    assert_eq!(
        ahead.goal_over_open, AHEAD,
        "the full's goal is R_open + its H: {ahead:?}"
    );
    assert!(
        ahead.limit_is_goal && ahead.limit_drained,
        "past the goal, `by=limit`: {ahead:?}"
    );
}

#[test]
fn sabotaged_goal_from_the_band_puts_the_full_far_past_its_threshold() {
    let ahead = arm_owns(Owes::Ahead(AHEAD), true);
    assert!(
        ahead.goal_over_open > ahead.headroom + (16 << 20) && !ahead.limit_drained,
        "the band's goal for the arm: the fixture must bite: {ahead:?}"
    );
}

// ---- R-AT-THRESHOLD-IS-SYNC (PR1): an arm at its threshold runs main's sync full ----

#[derive(Debug)]
struct AtThreshold {
    /// The safepoint handled the old reclaim.
    handled: bool,
    /// A budgeted cycle was open after the safepoint.
    active: bool,
    /// `by=limit` drains at the safepoint (an H = 0 open drains at its open).
    limit_drains: u64,
    /// Wholly dead old blocks reclaimed without visiting their objects: only
    /// a synchronous full does that (`synchronous_full_trace`).
    dead_blocks: u64,
    /// Bytes freed at the safepoint, and the unreachable old bytes planted.
    freed: u64,
    planted: u64,
}

/// Unreachable 64-byte old cells over several blocks (the interior ones wholly
/// dead), then the precise safepoint with the old reclaim owed at its
/// threshold (pending: H = 0).
fn at_threshold(sabotaged: bool) -> AtThreshold {
    std::thread::spawn(move || unsafe {
        let _copying = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        reset_global_roots();
        let _roots = ShadowAndGlobalRootResetGuard;
        promote_young_space_for_tests();
        let mut planted = 0u64;
        for _ in 0..(4 * 2 * MIB / 64) {
            let user = crate::arena::arena_alloc_gc_old(56, 8, GC_TYPE_STRING) as usize;
            planted += u64::from((*header_from_user_ptr(user as *const u8)).size);
        }
        use policy::budgeted_test as sw;
        sw::AT_THRESHOLD_SYNC_SABOTAGED.with(|s| s.set(sabotaged));
        let step = policy::GC_STEP_BYTES.with(|c| c.replace(usize::MAX / 4));
        policy::GC_OLD_RECLAIM_PENDING.with(|pending| pending.set(true));
        let drains = limit_drains();
        let dead_before = crate::gc::oldgen::dead_blocks::dead_blocks_reclaimed();
        let freed_before = GC_STATS.with(|stats| stats.borrow().total_freed_bytes);
        let handled =
            policy::test_safepoint_moving_minor_with(Some(policy::BudgetedGcTrigger::OldReclaim));
        let active = gc_budgeted_cycle_active();
        let out = AtThreshold {
            handled,
            active,
            limit_drains: limit_drains() - drains,
            dead_blocks: crate::gc::oldgen::dead_blocks::dead_blocks_reclaimed() - dead_before,
            freed: GC_STATS.with(|stats| stats.borrow().total_freed_bytes) - freed_before,
            planted,
        };
        for _ in 0..1_000_000 {
            if !gc_budgeted_cycle_active() {
                break;
            }
            budgeted_step();
        }
        sw::AT_THRESHOLD_SYNC_SABOTAGED.with(|s| s.set(false));
        policy::GC_STEP_BYTES.with(|c| c.set(step));
        out
    })
    .join()
    .expect("at-threshold fixture thread must not panic")
}

#[test]
fn an_arm_at_its_threshold_runs_the_synchronous_full_at_the_safepoint() {
    let a = at_threshold(false);
    assert!(
        a.handled && !a.active,
        "the old reclaim ran at the safepoint: {a:?}"
    );
    assert_eq!(
        a.limit_drains, 0,
        "no budgeted cycle opened (an H = 0 open drains at once): {a:?}"
    );
    assert!(
        a.freed >= a.planted,
        "the full's effect is visible at the safepoint: {a:?}"
    );
    assert!(
        a.dead_blocks > 0,
        "dead blocks skipped as on main (sync full): {a:?}"
    );
}

#[test]
fn sabotaged_threshold_open_drains_a_budgeted_full_that_walks_the_dead_blocks() {
    let a = at_threshold(true);
    assert!(
        a.limit_drains == 1 && a.dead_blocks == 0,
        "H = 0 opened a budgeted cycle: the fixture must bite: {a:?}"
    );
}

// ---- R-ESCALATION-IS-SYNC: a minor whose arena-growth arm is due runs the sync full ----

#[derive(Debug)]
struct Escalated {
    /// The old-reclaim band's headroom when the minor escalated (not the arm
    /// that owes the full).
    band_headroom: usize,
    /// A budgeted cycle was open after the minor.
    active: bool,
    /// Bytes freed by the collection, and the unreachable old bytes planted.
    #[allow(dead_code)] // shown by the assertion messages
    freed: u64,
    planted: u64,
    /// The old reading before and after it.
    old_before: usize,
    old_after: usize,
}

/// Unreachable old cells, the growth arm at its threshold and the old-reclaim
/// band far below its own, then one minor that may escalate.
fn escalated_minor(sabotaged: bool) -> Escalated {
    std::thread::spawn(move || unsafe {
        let _copying = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        reset_global_roots();
        let _roots = ShadowAndGlobalRootResetGuard;
        promote_young_space_for_tests();
        let mut planted = 0u64;
        for _ in 0..(4 * 2 * MIB / 64) {
            let user = crate::arena::arena_alloc_gc_old(56, 8, GC_TYPE_STRING) as usize;
            planted += u64::from((*header_from_user_ptr(user as *const u8)).size);
        }
        let old_before = policy::old_gen_reclaimable_pressure_bytes();
        let band_reading = old_before + policy::external_side_old_reclaim_pressure_bytes();
        policy::GC_LAST_OLD_RECLAIM_IN_USE_BYTES.with(|b| b.set(band_reading));
        policy::test_reset_major_pacing_backoff();
        policy::test_set_major_pacing_baseline(0);
        policy::test_set_collection_post_in_use_bytes(policy::major_pacing_config().0);
        use policy::budgeted_test as sw;
        sw::ESCALATION_OPENS_SABOTAGED.with(|s| s.set(sabotaged));
        let step = policy::GC_STEP_BYTES.with(|c| c.replace(usize::MAX / 4));
        let freed_before = GC_STATS.with(|stats| stats.borrow().total_freed_bytes);
        let _ =
            gc_collect_minor_with_trigger(GcTriggerSnapshot::capture(GcTriggerKind::ArenaBytes));
        let out = Escalated {
            band_headroom: policy::gc_old_reclaim_growth_band_bytes(band_reading),
            active: gc_budgeted_cycle_active(),
            freed: GC_STATS.with(|stats| stats.borrow().total_freed_bytes) - freed_before,
            planted,
            old_before,
            old_after: policy::old_gen_reclaimable_pressure_bytes(),
        };
        sw::ESCALATION_OPENS_SABOTAGED.with(|s| s.set(false));
        for _ in 0..1_000_000 {
            if !gc_budgeted_cycle_active() {
                break;
            }
            budgeted_step();
        }
        policy::GC_STEP_BYTES.with(|c| c.set(step));
        out
    })
    .join()
    .expect("escalated-minor fixture thread must not panic")
}

#[test]
fn an_escalated_minor_runs_the_synchronous_full() {
    let e = escalated_minor(false);
    assert!(
        e.band_headroom > 0,
        "premise: the band has headroom, the growth arm none: {e:?}"
    );
    assert!(
        !e.active,
        "the arm is at its threshold: no budgeted full: {e:?}"
    );
    assert!(
        e.old_after as u64 + e.planted <= e.old_before as u64,
        "the dead old bytes are free when the minor returns: {e:?}"
    );
}

#[test]
fn sabotaged_escalation_open_holds_the_dead_bytes_past_the_minor() {
    let e = escalated_minor(true);
    assert!(
        e.active && e.old_after >= e.old_before,
        "a full opened with the band's headroom: the fixture must bite: {e:?}"
    );
}

// ---- R-ARM-OWNS for the stepper: a growth full's goal is the growth arm's ----

#[derive(Debug)]
struct GrowthGoal {
    /// The band's headroom at the open.
    band_headroom: usize,
    /// `goal - R_open` of the growth full the step started.
    goal_over_open: usize,
}

/// The arena trigger and the growth arm due, the band far below its threshold,
/// then one explicit step: it starts the growth full.
fn stepped_growth_full(goal_from_band: bool) -> GrowthGoal {
    std::thread::spawn(move || {
        let _moving = policy::force_moving_gc_pacing();
        let _copying = CopyingNurseryTestGuard::new(1);
        let triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        reset_global_roots();
        let _roots = ShadowAndGlobalRootResetGuard;
        promote_young_space_for_tests();
        let band_reading = policy::old_gen_reclaimable_pressure_bytes()
            + policy::external_side_old_reclaim_pressure_bytes();
        policy::GC_LAST_OLD_RECLAIM_IN_USE_BYTES.with(|b| b.set(band_reading));
        policy::test_reset_major_pacing_backoff();
        policy::test_set_major_pacing_baseline(0);
        // Injected: the opening minor leaves the arm's reading where it is.
        let reading = policy::test_set_pacing_arena_in_use(Some(policy::major_pacing_config().0));
        use policy::budgeted_test as sw;
        sw::GOAL_FROM_BAND_SABOTAGED.with(|s| s.set(goal_from_band));
        triggers.make_arena_trigger_due();
        budgeted_step();
        // At its threshold the full owes its end at once; the limit ask of this
        // step leaves that to the next precise safepoint (#11873).
        let (open, goal, _) = policy::test_open_full_goal().expect("premise: the step opened it");
        sw::GOAL_FROM_BAND_SABOTAGED.with(|s| s.set(false));
        policy::test_set_pacing_arena_in_use(reading);
        for _ in 0..1_000_000 {
            if !gc_budgeted_cycle_active() {
                break;
            }
            budgeted_step();
        }
        GrowthGoal {
            band_headroom: policy::gc_old_reclaim_growth_band_bytes(band_reading),
            goal_over_open: goal.saturating_sub(open),
        }
    })
    .join()
    .expect("growth-goal fixture thread must not panic")
}

#[test]
fn the_growth_arm_owns_its_goal() {
    let g = stepped_growth_full(false);
    assert!(g.band_headroom > 0, "premise: the band has headroom: {g:?}");
    assert_eq!(
        g.goal_over_open, 0,
        "the growth arm is at its threshold, so its goal is R_open: {g:?}"
    );
}

#[test]
fn sabotaged_growth_goal_from_the_band_is_a_band_away() {
    let g = stepped_growth_full(true);
    assert!(
        g.goal_over_open >= g.band_headroom / 2,
        "the band's goal for the growth arm: the fixture must bite: {g:?}"
    );
}

// ---- R-LIMIT-ASKED (v2 step 1b): the limit is asked wherever R can pass it ----

const MIB: usize = 1024 * 1024;

#[derive(Debug)]
struct LimitAsked {
    /// H > 0: the large birth past the goal left the full open and armed
    /// the precise safepoint (an allocation point is not precise).
    birth_deferred_to_safepoint: bool,
    /// The next precise safepoint was the `by=limit` drain.
    safepoint_drained: bool,
    /// Reading, goal, active, pending, drains at the birth (diagnostic).
    #[allow(dead_code)] // shown by the assertion messages
    at_birth: (usize, usize, bool, bool, u64),
    limit_drains: u64,
}

/// A rooted old chain (the full has work), then the safepoint arm opens ahead
/// (H > 0) and one large birth passes the goal, then a precise safepoint. (An
/// arm at its threshold, H = 0, opens nothing: R-AT-THRESHOLD-IS-SYNC.)
fn limit_asked(sabotaged: bool) -> LimitAsked {
    std::thread::spawn(move || unsafe {
        let _copying = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        let _polls = policy::MovingLoopPollsGuard::on();
        reset_global_roots();
        let _roots = ShadowAndGlobalRootResetGuard;
        promote_young_space_for_tests();
        let mut next = NUMBER;
        for _ in 0..CHAIN {
            let (c, c_fields) = alloc_old_test_object(1);
            c_fields.write(next);
            next = ptr_bits(c as usize);
        }
        let root = Box::into_raw(Box::new(next));
        js_gc_register_global_root(root as i64);
        use policy::budgeted_test as sw;
        sw::LIMIT_ASKED_SABOTAGED.with(|s| s.set(sabotaged));
        let step = policy::GC_STEP_BYTES.with(|c| c.replace(usize::MAX / 4));

        // (2) H > 0, then one large birth past the goal.
        assert!(
            policy::test_open_old_full_at_safepoint(64 * MIB),
            "premise: the safepoint arm opens"
        );
        assert!(
            gc_budgeted_cycle_active(),
            "premise: opened ahead, the full is paced"
        );
        let (_, goal, _) = policy::test_open_full_goal().expect("premise: open");
        let drains = limit_drains();
        let past = goal.saturating_sub(policy::test_mature_reading()) + 2 * MIB;
        let born = crate::buffer::js_buffer_alloc(past as i32, 1) as usize;
        let pending = GC_SAFEPOINT_PENDING.with(std::cell::Cell::get);
        let at_birth = (
            policy::test_mature_reading(),
            goal,
            gc_budgeted_cycle_active(),
            pending,
            limit_drains() - drains,
        );
        let birth_deferred_to_safepoint =
            gc_budgeted_cycle_active() && pending && limit_drains() == drains;
        policy::test_safepoint_moving_minor_with(None);
        let safepoint_drained = !gc_budgeted_cycle_active() && limit_drains() == drains + 1;
        for _ in 0..1_000_000 {
            if !gc_budgeted_cycle_active() {
                break;
            }
            budgeted_step();
        }
        let _ = born;
        sw::LIMIT_ASKED_SABOTAGED.with(|s| s.set(false));
        policy::GC_STEP_BYTES.with(|c| c.set(step));
        LimitAsked {
            birth_deferred_to_safepoint,
            safepoint_drained,
            at_birth,
            limit_drains: limit_drains(),
        }
    })
    .join()
    .expect("limit-asked fixture thread must not panic")
}

#[test]
fn the_limit_is_asked_at_the_birth_that_passes_it() {
    let l = limit_asked(false);
    assert!(
        l.birth_deferred_to_safepoint,
        "the allocation point defers the limit to the precise safepoint: {l:?}"
    );
    assert!(
        l.safepoint_drained,
        "the next precise safepoint is the `by=limit` drain: {l:?}"
    );
    assert_eq!(l.limit_drains, 1, "exactly one drain: {l:?}");
}

#[test]
fn sabotaged_limit_asked_only_after_minors_keeps_the_full_open_past_the_goal() {
    let l = limit_asked(true);
    assert!(
        !l.safepoint_drained,
        "asked only after minors: the full stays open past its goal: {l:?}"
    );
}

// ---------------------------------------------------------------------------
// R-LIMIT-COUNTS-PROMOTION (TRIGFULL1 M1): the limit ask before a minor beside
// an open full reads `R + P`, P = what that minor can promote. A young set
// whose promotion passes the goal drains the full first; the minor then runs
// with no full open and its promotion is not kept by that full.

#[derive(Debug)]
struct PromotionAsk {
    /// H of the full the fixture opened ahead.
    headroom: usize,
    /// Old bytes the minor promoted (reading after the minor less before it).
    promoted: usize,
    /// `by=limit` drains the safepoint ran.
    drains: u64,
    /// Minors that ran inside the open full.
    in_cycle: u64,
    /// The full is still open after the safepoint.
    open_after: bool,
    /// The reading right after the drained full finished, less the reading
    /// before the minor: the promoted bytes that full kept (a sync full at
    /// the safepoint, before the minor, leaves the reading before it).
    kept_promoted: usize,
    /// Every object of the young set reads back intact after the minor.
    young_intact: bool,
}

/// An old chain (so the full takes slices), a full opened ahead with
/// `headroom` past its snapshot, then a rooted young set of `young` objects
/// (16 slots each) and a precise safepoint with nursery pressure.
fn promotion_ask(headroom: usize, young: usize, uncounted: bool) -> PromotionAsk {
    std::thread::spawn(move || unsafe {
        let _placement = policy::ByteStorePolicyTestGuard::new(usize::MAX);
        let _moving = policy::force_moving_gc_pacing();
        let _copying = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        reset_global_roots();
        let _roots = ShadowAndGlobalRootResetGuard;
        promote_young_space_for_tests();
        // The minor promotes every survivor (the burst the rule is about).
        let _age = crate::gc::tenuring::set_survivals_for_test(1);
        let step = policy::GC_STEP_BYTES.with(|c| c.replace(usize::MAX / 4));
        use policy::budgeted_test as sw;
        sw::PROMOTION_UNCOUNTED_SABOTAGED.with(|s| s.set(uncounted));
        // This fixture asks what the limit counts before a minor; the young
        // allocation that fills the promotable set must not pay the full on the
        // way (R-ASSIST-QUANTUM is measured by the `assist_quantum` fixture).
        sw::ASSIST_QUANTUM_SABOTAGED.with(|s| s.set(true));
        let mut next = NUMBER;
        for _ in 0..CHAIN {
            let (c, c_fields) = alloc_old_test_object(1);
            c_fields.write(next);
            next = ptr_bits(c as usize);
        }
        let root = Box::into_raw(Box::new(next));
        js_gc_register_global_root(root as i64);

        assert!(
            policy::test_open_old_full_at_safepoint(headroom),
            "premise: opened ahead"
        );
        for _ in 0..1000 {
            if policy::gc_budgeted_full_holds_young_out() {
                break;
            }
            budgeted_step();
        }
        assert!(
            policy::gc_budgeted_full_holds_young_out(),
            "premise: past the snapshot"
        );

        // The young set: a rooted chain, each object's slot 1 a number.
        let mut head = NUMBER;
        for _ in 0..young {
            let (y, y_fields) = alloc_nursery_test_object(16);
            y_fields.write(head);
            y_fields.add(1).write(NUMBER);
            head = ptr_bits(y as usize);
        }
        let young_root = Box::into_raw(Box::new(head));
        js_gc_register_global_root(young_root as i64);

        // Promotion is old growth: the `old` part of `R*` (R-ONE-READING:
        // `R*` itself already counts the young set before the minor).
        let before = policy::test_full_reading_parts().0;
        let drains = limit_drains();
        let minors = minors_in_cycle();
        let handled =
            policy::test_safepoint_moving_minor_with(Some(policy::BudgetedGcTrigger::ArenaBytes));
        assert!(handled, "premise: the safepoint was handled");
        let after = policy::test_full_reading_parts().0;
        let open_after = gc_budgeted_cycle_active();
        let drains = limit_drains() - drains;
        let in_cycle = minors_in_cycle() - minors;
        let kept_promoted = if drains == 0 {
            0
        } else {
            sw::DRAIN_OLD_AFTER
                .with(std::cell::Cell::get)
                .saturating_sub(before)
        };

        let mut young_intact = true;
        let mut cur = *young_root;
        for _ in 0..young {
            if cur == NUMBER {
                young_intact = false;
                break;
            }
            let fields = (cur & crate::value::POINTER_MASK) as usize
                + std::mem::size_of::<crate::object::ObjectHeader>();
            let fields = fields as *const u64;
            if fields.add(1).read() != NUMBER {
                young_intact = false;
                break;
            }
            cur = fields.read();
        }
        young_intact &= cur == NUMBER;

        for _ in 0..1_000_000 {
            if !gc_budgeted_cycle_active() {
                break;
            }
            budgeted_step();
        }
        sw::ASSIST_QUANTUM_SABOTAGED.with(|s| s.set(false));
        sw::PROMOTION_UNCOUNTED_SABOTAGED.with(|s| s.set(false));
        policy::GC_STEP_BYTES.with(|c| c.set(step));
        PromotionAsk {
            headroom,
            promoted: after.saturating_sub(before),
            drains,
            in_cycle,
            open_after,
            kept_promoted,
            young_intact,
        }
    })
    .join()
    .expect("promotion-ask fixture thread must not panic")
}

/// Young objects whose promotion passes a 64 KiB headroom several times over.
const YOUNG_PAST: usize = 4096;
const SMALL_AHEAD: usize = 64 * 1024;

#[test]
fn a_minor_whose_promotion_passes_the_goal_drains_the_full_first() {
    let ask = promotion_ask(SMALL_AHEAD, YOUNG_PAST, false);
    assert!(
        ask.promoted >= 2 * ask.headroom,
        "premise: P passes the goal: {ask:?}"
    );
    assert!(
        ask.young_intact,
        "the young set survives the minor intact: {ask:?}"
    );
    assert_eq!(
        ask.drains, 1,
        "one `by=limit` drain, before the minor: {ask:?}"
    );
    assert_eq!(ask.in_cycle, 0, "the minor runs with no full open: {ask:?}");
    assert!(!ask.open_after, "{ask:?}");
    assert!(
        ask.kept_promoted < ask.promoted / 4,
        "the drained full leaves what a sync full there leaves: the promotion is not kept: {ask:?}"
    );
}

#[test]
fn sabotaged_promotion_uncounted_keeps_the_promoted_set_past_the_goal() {
    let ask = promotion_ask(SMALL_AHEAD, YOUNG_PAST, true);
    assert!(
        ask.promoted >= 2 * ask.headroom,
        "premise: P passes the goal: {ask:?}"
    );
    assert_eq!(
        ask.in_cycle, 1,
        "R alone: the minor runs inside the full: {ask:?}"
    );
    assert!(
        ask.kept_promoted >= ask.promoted / 2,
        "R alone: the drained full keeps the promoted set: the fixture must bite: {ask:?}"
    );
}

#[test]
fn a_minor_whose_promotion_fits_under_the_goal_runs_inside_the_full() {
    let ask = promotion_ask(64 * 1024 * 1024, 16, false);
    assert!(ask.young_intact, "{ask:?}");
    assert_eq!(ask.drains, 0, "P fits under the goal: no drain: {ask:?}");
    assert_eq!(
        ask.in_cycle, 1,
        "the minor runs inside the open full as before: {ask:?}"
    );
}

// ---- R-ONE-READING (TRIGFULL1 assist step 1): the pacer reads R* = old + promote ----

#[derive(Debug)]
struct OneReading {
    /// `U_rem` when the young allocation started (bytes per unit = 1).
    #[allow(dead_code)] // shown by the assertion messages
    remaining: usize,
    /// Growth of the `old` and `promote` parts of `R*` across the young allocation.
    old_grew: usize,
    young_grew: usize,
    /// Units the pacer charged for that allocation, as a share of `remaining`.
    charged_permille: usize,
    /// The minor beside the full: limit drains it caused, whether it ran
    /// inside the full, how far `R*` fell, units charged across it, and the
    /// owed units before and after it.
    minor_drains: u64,
    minor_in_cycle: bool,
    fell: usize,
    charged_across_minor: usize,
    owed_before_minor: usize,
    owed_after_minor: usize,
    /// Allocation went on in 1 MiB rounds, each followed by one assist:
    /// whether the full completed, `R*` against the goal at the last round,
    /// and the limit drains on the way.
    completed: bool,
    reading_at_end: usize,
    goal: usize,
    drains_to_end: u64,
}

unsafe fn young_garbage(bytes: usize) {
    let target = policy::test_mature_reading() + bytes;
    while policy::test_mature_reading() < target {
        let _ = alloc_nursery_test_object(16);
    }
}

/// An old chain, a full opened ahead with `H = 8 MiB` past its snapshot, then
/// young garbage only (no old growth): (1) 4 MiB of it charges the pacer
/// `~U_rem x 4/8`; (2) the safepoint minor finds `R* < goal` (no drain), runs
/// inside the full, frees the garbage, and `R*` falls with nothing charged;
/// (3) more young garbage with one assist per MiB completes the full before
/// `R*` reaches the goal, with no limit drain.
fn one_reading(old_only: bool) -> OneReading {
    std::thread::spawn(move || unsafe {
        let _placement = policy::ByteStorePolicyTestGuard::new(usize::MAX);
        let _moving = policy::force_moving_gc_pacing();
        let _copying = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        reset_global_roots();
        let _roots = ShadowAndGlobalRootResetGuard;
        promote_young_space_for_tests();
        let step = policy::GC_STEP_BYTES.with(|c| c.replace(usize::MAX / 4));
        use policy::budgeted_test as sw;
        let mut next = NUMBER;
        for _ in 0..(CHAIN * 10) {
            let (c, c_fields) = alloc_old_test_object(1);
            c_fields.write(next);
            next = ptr_bits(c as usize);
        }
        let root = Box::into_raw(Box::new(next));
        js_gc_register_global_root(root as i64);
        // The young objects' descriptor exists before anything is measured.
        let _ = alloc_nursery_test_object(16);
        let rate = policy::test_set_full_bytes_per_work_unit(1);
        sw::PACE_OLD_ONLY_SABOTAGED.with(|s| s.set(old_only));
        // This fixture measures what the pacer charges; its payers are
        // explicit (`test_assist_step`), so allocation trips none
        // (R-ASSIST-QUANTUM is measured by the `assist_quantum` fixture).
        sw::ASSIST_QUANTUM_SABOTAGED.with(|s| s.set(true));

        assert!(
            policy::test_open_old_full_at_safepoint(8 * MIB),
            "premise: opened ahead"
        );
        for _ in 0..1000 {
            if policy::gc_budgeted_full_holds_young_out() {
                break;
            }
            budgeted_step();
        }
        assert!(
            policy::gc_budgeted_full_holds_young_out(),
            "premise: past the snapshot"
        );
        let (opened, goal, _) = policy::test_open_full_goal().expect("premise: open");

        // (1) 4 MiB of young garbage, no minor.
        let (done0, _) = policy::test_charge_pacer().expect("open");
        let remaining = opened.saturating_sub(done0);
        let (old0, young0) = policy::test_full_reading_parts();
        let charged0 = sw::PACED_UNITS.with(std::cell::Cell::get);
        young_garbage(4 * MIB);
        let (old1, young1) = policy::test_full_reading_parts();
        let (_, owed1) = policy::test_charge_pacer().expect("still open after 4 MiB");
        let charged = sw::PACED_UNITS.with(std::cell::Cell::get) - charged0;

        // (2) the safepoint minor beside the full.
        let before = policy::test_mature_reading();
        let drains = limit_drains();
        let minors = minors_in_cycle();
        let charged1 = sw::PACED_UNITS.with(std::cell::Cell::get);
        let handled =
            policy::test_safepoint_moving_minor_with(Some(policy::BudgetedGcTrigger::ArenaBytes));
        assert!(handled, "premise: the safepoint was handled");
        let after = policy::test_mature_reading();
        let minor_drains = limit_drains() - drains;
        let minor_in_cycle = minors_in_cycle() == minors + 1;
        let owed_after_minor = policy::test_charge_pacer().map_or(0, |(_, owed)| owed);
        let charged_across_minor = sw::PACED_UNITS.with(std::cell::Cell::get) - charged1;

        // (3) allocation goes on; one assist per MiB pays the pacer.
        let drains = limit_drains();
        let mut reading_at_end = policy::test_mature_reading();
        for _ in 0..64 {
            if !gc_budgeted_cycle_active() || reading_at_end >= goal {
                break;
            }
            young_garbage(MIB);
            policy::test_assist_step(1);
            reading_at_end = policy::test_mature_reading();
        }
        let completed = !gc_budgeted_cycle_active();
        let drains_to_end = limit_drains() - drains;
        for _ in 0..1_000_000 {
            if !gc_budgeted_cycle_active() {
                break;
            }
            budgeted_step();
        }
        sw::PACE_OLD_ONLY_SABOTAGED.with(|s| s.set(false));
        sw::ASSIST_QUANTUM_SABOTAGED.with(|s| s.set(false));
        policy::test_set_full_bytes_per_work_unit(rate);
        policy::GC_STEP_BYTES.with(|c| c.set(step));
        OneReading {
            remaining,
            old_grew: old1.saturating_sub(old0),
            young_grew: young1.saturating_sub(young0),
            charged_permille: ((charged as u128 * 1000) / remaining.max(1) as u128) as usize,
            minor_drains,
            minor_in_cycle,
            fell: before.saturating_sub(after),
            charged_across_minor,
            owed_before_minor: owed1,
            owed_after_minor,
            completed,
            reading_at_end,
            goal,
            drains_to_end,
        }
    })
    .join()
    .expect("one-reading fixture thread must not panic")
}

#[test]
fn young_allocation_beside_an_open_full_pays_its_pacer_and_the_full_ends_by_the_goal() {
    let r = one_reading(false);
    eprintln!("one_reading: {r:?}");
    assert!(
        r.young_grew >= 4 * MIB && r.old_grew < 256 * 1024,
        "premise: young only: {r:?}"
    );
    // U_rem x 4/8 charged at once is 500; charged in pieces as assists ran
    // on the way, up to U_rem x ln 2 (693).
    assert!(
        (400..=750).contains(&r.charged_permille),
        "4 MiB of young into 8 MiB of headroom owes ~half the remaining work: {r:?}"
    );
    assert_eq!(
        r.minor_drains, 0,
        "R* < goal before the minor: no drain: {r:?}"
    );
    assert!(
        r.minor_in_cycle,
        "the minor runs inside the open full: {r:?}"
    );
    assert!(
        r.fell >= 3 * MIB,
        "the minor frees the young garbage: R* falls: {r:?}"
    );
    assert_eq!(
        r.charged_across_minor, 0,
        "a falling R* charges nothing: {r:?}"
    );
    assert!(r.owed_after_minor <= r.owed_before_minor, "{r:?}");
    assert!(r.completed, "the paced full completes: {r:?}");
    assert!(
        r.reading_at_end < r.goal,
        "before R* reaches the goal: {r:?}"
    );
    assert_eq!(r.drains_to_end, 0, "with no limit drain: {r:?}");
}

#[test]
fn sabotaged_pacer_on_old_growth_alone_owes_nothing_for_young_allocation() {
    let r = one_reading(true);
    eprintln!("one_reading: {r:?}");
    assert!(
        r.young_grew >= 4 * MIB && r.old_grew < 256 * 1024,
        "premise: young only: {r:?}"
    );
    assert!(
        r.charged_permille < 10,
        "R alone: young allocation charges the pacer nothing: the fixture must bite: {r:?}"
    );
}

/// The inline bump limit the allocation path stands on now, and the current
/// nursery block's end (refreshed first: the limit as `allocation_limit`
/// computes it at this point).
unsafe fn inline_limit_and_block_end() -> (usize, usize, usize) {
    crate::arena::refresh_inline_allocation_limit();
    let state = &*crate::arena::hot_inline_state();
    let arena = &*crate::arena::hot_arena();
    (
        state.offset,
        state.size,
        arena.blocks[arena.current].bump_end,
    )
}

#[derive(Debug)]
struct AssistQuantum {
    /// No full open: the inline limit is the block's end (identity).
    identity_before: bool,
    /// Right after the open: `q`, and the limit's distance from the offset.
    quantum: usize,
    cap: usize,
    room: usize,
    /// Young bytes allocated (no minor) until the full completed or `R*`
    /// reached the goal; assists the full took; the largest assist budget.
    #[allow(dead_code)] // shown by the assertion messages
    allocated: usize,
    assists: usize,
    max_assist_units: usize,
    /// Per assist: the young bytes since the previous assist (the open for
    /// the first) against `q` in force over that interval (read right after
    /// the previous step, the quantum the bump limit was set from). The
    /// widest interval relative to its `q`, how many intervals passed
    /// `max(q, 4096)` plus one birth, and the largest single birth.
    #[allow(dead_code)] // shown by the assertion messages
    worst_interval: usize,
    #[allow(dead_code)] // shown by the assertion messages
    worst_q: usize,
    over_q: usize,
    #[allow(dead_code)] // shown by the assertion messages
    max_birth: usize,
    completed: bool,
    reading_at_end: usize,
    goal: usize,
    /// Limit drains from the open to the end, the precise safepoint included.
    drains: u64,
    /// The full gone: the limit is the block's end again.
    identity_after: bool,
}

/// R-ASSIST-QUANTUM fixture: a rooted old chain (the full takes many slices),
/// a full opened ahead with `H = 4 MiB`, then young allocation in small births
/// with no minor and no safepoint: the bump trips one assist slice every `q`
/// bytes, so the full completes before `R*` reaches its goal; then a precise
/// safepoint (where an unfinished full past its goal drains `by=limit`).
fn assist_quantum(sabotaged: bool) -> AssistQuantum {
    std::thread::spawn(move || unsafe {
        let _placement = policy::ByteStorePolicyTestGuard::new(usize::MAX);
        let _moving = policy::force_moving_gc_pacing();
        let _copying = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        reset_global_roots();
        let _roots = ShadowAndGlobalRootResetGuard;
        promote_young_space_for_tests();
        let step = policy::GC_STEP_BYTES.with(|c| c.replace(usize::MAX / 4));
        use policy::budgeted_test as sw;
        let mut next = NUMBER;
        for _ in 0..(CHAIN * 100) {
            let (c, c_fields) = alloc_old_test_object(1);
            c_fields.write(next);
            next = ptr_bits(c as usize);
        }
        let root = Box::into_raw(Box::new(next));
        js_gc_register_global_root(root as i64);
        let _ = alloc_nursery_test_object(4);
        let (_, limit0, end0) = inline_limit_and_block_end();
        let identity_before = limit0 == end0;
        let rate = policy::test_set_full_bytes_per_work_unit(1);
        sw::ASSIST_QUANTUM_SABOTAGED.with(|s| s.set(sabotaged));
        sw::MAX_ASSIST_UNITS.with(|c| c.set(0));

        let drains = limit_drains();
        assert!(
            policy::test_open_old_full_at_safepoint(4 * MIB),
            "premise: opened ahead"
        );
        for _ in 0..1000 {
            if policy::gc_budgeted_full_holds_young_out() {
                break;
            }
            budgeted_step();
        }
        assert!(
            policy::gc_budgeted_full_holds_young_out(),
            "premise: past the snapshot"
        );
        let (_, goal, _) = policy::test_open_full_goal().expect("premise: open");
        let quantum = policy::open_full_assist_quantum().unwrap_or(0);
        let (offset, limit, end) = inline_limit_and_block_end();
        let cap = limit - offset;
        let room = end - offset;

        let start = policy::test_mature_reading();
        let mut reading_at_end = start;
        let mut assists = policy::test_open_full_assists().unwrap_or(0);
        let assists_at_open = assists;
        let mut q_in_force = quantum;
        let mut last_assist_reading = start;
        let (mut worst_interval, mut worst_q, mut over_q, mut max_birth) =
            (0usize, quantum, 0usize, 0usize);
        while gc_budgeted_cycle_active() && reading_at_end < goal {
            let _ = alloc_nursery_test_object(4);
            let now = policy::test_mature_reading();
            max_birth = max_birth.max(now.saturating_sub(reading_at_end));
            reading_at_end = now;
            let Some(now_assists) = policy::test_open_full_assists() else {
                break;
            };
            if now_assists > assists {
                let interval = now.saturating_sub(last_assist_reading);
                let floor_q = q_in_force.max(4096);
                if interval.saturating_mul(worst_q.max(4096))
                    > worst_interval.saturating_mul(floor_q)
                {
                    worst_interval = interval;
                    worst_q = q_in_force;
                }
                if interval > floor_q + max_birth {
                    over_q += 1;
                }
                last_assist_reading = now;
                assists = now_assists;
                q_in_force = policy::open_full_assist_quantum().unwrap_or(q_in_force);
            }
        }
        let assists = assists - assists_at_open;
        let completed = !gc_budgeted_cycle_active();
        let allocated = reading_at_end.saturating_sub(start);
        policy::test_safepoint_moving_minor_with(None);
        let drains = limit_drains() - drains;
        for _ in 0..1_000_000 {
            if !gc_budgeted_cycle_active() {
                break;
            }
            budgeted_step();
        }
        let (_, limit1, end1) = inline_limit_and_block_end();
        sw::ASSIST_QUANTUM_SABOTAGED.with(|s| s.set(false));
        policy::test_set_full_bytes_per_work_unit(rate);
        policy::GC_STEP_BYTES.with(|c| c.set(step));
        AssistQuantum {
            identity_before,
            quantum,
            cap,
            room,
            allocated,
            assists,
            max_assist_units: sw::MAX_ASSIST_UNITS.with(std::cell::Cell::get),
            worst_interval,
            worst_q,
            over_q,
            max_birth,
            completed,
            reading_at_end,
            goal,
            drains,
            identity_after: limit1 == end1,
        }
    })
    .join()
    .expect("assist-quantum fixture thread must not panic")
}

#[test]
fn young_allocation_trips_one_assist_slice_every_quantum_and_the_full_ends_by_its_goal() {
    let r = assist_quantum(false);
    eprintln!("assist_quantum: {r:?}");
    let c = policy::test_automatic_work_units_ceiling();
    assert!(
        r.identity_before,
        "no full open: the inline limit is the block's: {r:?}"
    );
    assert!(r.quantum >= 4096, "q is floored at one page: {r:?}");
    assert!(
        r.cap <= r.quantum && r.cap < r.room,
        "the open full caps the bump at offset + q: {r:?}"
    );
    assert!(
        r.completed,
        "allocation alone pays the full to completion: {r:?}"
    );
    assert!(
        r.reading_at_end < r.goal,
        "before R* reaches the goal: {r:?}"
    );
    assert_eq!(r.drains, 0, "with no limit drain: {r:?}");
    assert!(
        r.assists >= 10,
        "the full is paid in many assist slices: {r:?}"
    );
    // q is recomputed after every step from the remaining work: each assist
    // is measured against the q in force over its own interval (the bump
    // trips on the birth that crosses offset + q: at most one birth over).
    assert_eq!(
        r.over_q, 0,
        "one assist per quantum in force of young bytes, not per block: {r:?}"
    );
    assert!(
        r.max_assist_units <= c,
        "an assist is one slice of at most C units: {r:?}"
    );
    assert!(
        r.identity_after,
        "the full gone, the limit is the block's again: {r:?}"
    );
}

#[test]
fn sabotaged_no_quantum_leaves_the_full_to_the_limit_drain() {
    let r = assist_quantum(true);
    eprintln!("assist_quantum: {r:?}");
    assert!(
        r.cap == r.room,
        "premise: no quantum, the limit is the block's: {r:?}"
    );
    assert!(
        !r.completed,
        "block refills alone do not pay the full by its goal: {r:?}"
    );
    assert!(
        r.drains >= 1,
        "R* reaches the goal and the safepoint drains it: {r:?}"
    );
    assert!(r.identity_after, "{r:?}");
}

// ---- R-READING-THROUGH-SWEEP: the forget at sweep start does not move R* ----

#[derive(Debug)]
struct ThroughSweep {
    /// Listed hole bytes before the full opened, and the full's headroom.
    listed: usize,
    #[allow(dead_code)] // shown by the assertion messages
    headroom: usize,
    goal: usize,
    /// `R*` on the last step before the sweep, and on the step it started.
    before_sweep: usize,
    at_sweep_start: usize,
    forgotten_at_start: usize,
    /// The largest `R*` from the sweep's start to its end.
    max_in_sweep: usize,
    /// `R*` once the full completed; the forgotten count then; whether the
    /// old reading is the plain `in use - listed` one again.
    at_end: usize,
    forgotten_at_end: usize,
    plain_at_end: bool,
    completed_by_steps: bool,
    limit_drains: u64,
}

/// A rooted chain of old objects, each followed by an unreachable 248-byte old
/// cell; one synchronous full makes every cell a listed hole inside a live
/// block. Then a full opened ahead with `H` = a quarter of those holes,
/// sliced with no allocation through AtomicFinalize -> Sweep, a precise
/// safepoint right after the sweep's start (where a reading past the goal
/// drains `by=limit`), and slices to the end.
fn reading_through_sweep(sabotaged: bool) -> ThroughSweep {
    std::thread::spawn(move || unsafe {
        let _copying = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        let _polls = policy::MovingLoopPollsGuard::on();
        reset_global_roots();
        let _roots = ShadowAndGlobalRootResetGuard;
        promote_young_space_for_tests();
        let mut next = NUMBER;
        for _ in 0..(CHAIN * 8) {
            let (c, c_fields) = alloc_old_test_object(1);
            c_fields.write(next);
            next = ptr_bits(c as usize);
            let _ = crate::arena::arena_alloc_gc_old(248, 8, GC_TYPE_STRING);
        }
        let root = Box::into_raw(Box::new(next));
        js_gc_register_global_root(root as i64);
        let step = policy::GC_STEP_BYTES.with(|c| c.replace(usize::MAX / 4));
        policy::GC_OLD_RECLAIM_PENDING.with(|pending| pending.set(true));
        assert!(
            policy::test_safepoint_moving_minor_with(Some(policy::BudgetedGcTrigger::OldReclaim)),
            "premise: the synchronous full ran"
        );
        for _ in 0..1_000_000 {
            if !gc_budgeted_cycle_active() {
                break;
            }
            budgeted_step();
        }
        let listed = old_free::old_free_bytes();
        assert!(
            listed >= CHAIN * 8 * 200,
            "premise: the dead cells are listed holes: {listed}"
        );

        old_free::FORGOTTEN_UNCOUNTED_SABOTAGED.with(|s| s.set(sabotaged));
        let headroom = listed / 4;
        let drains = limit_drains();
        assert!(
            policy::test_open_old_full_at_safepoint(headroom),
            "premise: opened ahead"
        );
        let (_, goal, _) = policy::test_open_full_goal().expect("premise: open");
        let sweep = GcCyclePhase::Sweep.ffi_code();
        let mut before_sweep = policy::test_mature_reading();
        for _ in 0..1_000_000 {
            // The sweep's walk state (and its forget) is built by the first
            // sweep step, not by the step that enters the phase.
            if !gc_budgeted_cycle_active()
                || (budgeted_phase() == sweep && old_free::old_free_forgotten_bytes() != 0)
            {
                break;
            }
            before_sweep = policy::test_mature_reading();
            budgeted_step();
        }
        assert_eq!(budgeted_phase(), sweep, "premise: sliced into the sweep");
        assert!(
            old_free::old_free_forgotten_bytes() != 0,
            "premise: the sweep forgot the holes"
        );
        let at_sweep_start = policy::test_mature_reading();
        let forgotten_at_start = old_free::old_free_forgotten_bytes();
        let mut max_in_sweep = at_sweep_start;
        policy::test_safepoint_moving_minor_with(None);
        let mut completed_by_steps = gc_budgeted_cycle_active();
        for _ in 0..1_000_000 {
            if !gc_budgeted_cycle_active() {
                break;
            }
            max_in_sweep = max_in_sweep.max(policy::test_mature_reading());
            budgeted_step();
        }
        completed_by_steps &= !gc_budgeted_cycle_active();
        let at_end = policy::test_mature_reading();
        let forgotten_at_end = old_free::old_free_forgotten_bytes();
        let plain_at_end = policy::old_gen_reclaimable_pressure_bytes()
            == crate::arena::old_gen_in_use_bytes().saturating_sub(old_free::old_free_bytes());
        old_free::FORGOTTEN_UNCOUNTED_SABOTAGED.with(|s| s.set(false));
        policy::GC_STEP_BYTES.with(|c| c.set(step));
        ThroughSweep {
            listed,
            headroom,
            goal,
            before_sweep,
            at_sweep_start,
            forgotten_at_start,
            max_in_sweep,
            at_end,
            forgotten_at_end,
            plain_at_end,
            completed_by_steps,
            limit_drains: limit_drains() - drains,
        }
    })
    .join()
    .expect("reading-through-sweep fixture thread must not panic")
}

#[test]
fn the_reading_holds_through_the_sweep_start_and_the_full_ends_without_a_drain() {
    let r = reading_through_sweep(false);
    eprintln!("reading_through_sweep: {r:?}");
    assert!(
        r.forgotten_at_start >= r.listed,
        "premise: the sweep forgot the listed holes: {r:?}"
    );
    assert!(
        r.at_sweep_start.abs_diff(r.before_sweep) <= crate::arena::BLOCK_SIZE,
        "R* is continuous at the sweep's start (within one block): {r:?}"
    );
    assert!(
        r.max_in_sweep <= r.before_sweep,
        "nothing allocated: R* never rises in the sweep: {r:?}"
    );
    assert!(
        r.max_in_sweep < r.goal,
        "the sweep stays under the goal: {r:?}"
    );
    assert_eq!(r.limit_drains, 0, "no limit drain: {r:?}");
    assert!(
        r.completed_by_steps,
        "the full ends in its own slices: {r:?}"
    );
    assert_eq!(
        r.forgotten_at_end, 0,
        "the rebuild listed every forgotten hole again: {r:?}"
    );
    assert!(
        r.plain_at_end,
        "at the end the reading is the plain in-use minus listed: {r:?}"
    );
    assert!(r.at_end <= r.before_sweep, "{r:?}");
}

#[test]
fn sabotaged_forgotten_holes_counted_as_in_use_jump_past_the_goal_and_drain() {
    let r = reading_through_sweep(true);
    eprintln!("reading_through_sweep: {r:?}");
    assert!(
        r.at_sweep_start >= r.before_sweep + r.listed / 2,
        "the forgotten holes read as in use: R* jumps at the sweep's start: {r:?}"
    );
    assert!(
        r.at_sweep_start > r.goal,
        "past the goal with nothing allocated: {r:?}"
    );
    assert_eq!(
        r.limit_drains, 1,
        "the next precise safepoint drains by=limit: {r:?}"
    );
    assert!(!r.completed_by_steps, "{r:?}");
}

// ---- R-PARK-AT-THRESHOLD-IS-SYNC: an arm at its threshold is paid inside the park ----

#[derive(Debug)]
struct ParkAtThreshold {
    /// The arm the bursts left owing at the boundary, and its headroom.
    owed: Option<(&'static str, usize)>,
    resumed: bool,
    open_after_park: bool,
    old_before: usize,
    old_after_park: usize,
    /// `by=limit` drains from the park through the precise safepoint after it.
    limit_drains: u64,
    open_after_safepoint: bool,
}

/// A rooted 48 MiB live set (the large band), a full begun at a boundary,
/// then two dropped 36 MiB bursts of old 4 MiB buffers: the burst arm owes at
/// its threshold (`H = 0`). The program parks with one single-call slice allowed
/// before its timer wake, then reaches a precise safepoint (where an open full at
/// `R* = goal` drains `by=limit`).
fn park_at_threshold(sabotaged: bool) -> ParkAtThreshold {
    std::thread::spawn(move || {
        use super::super::allocation_pacing::BurstBoundaryGuard;
        use super::super::idle_reclaim::test_support::*;
        let _isolation = GcTestIsolationGuard::new();
        let _placement = policy::ByteStorePolicyTestGuard::new(usize::MAX);
        let _moving = policy::force_moving_gc_pacing();
        let _thresholds = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _reducer = IdleReclaimTestGuard::new(0);
        let frame = js_shadow_frame_push(1);
        let keep = crate::buffer::js_buffer_alloc((48 * MIB) as i32, 37);
        js_shadow_slot_set(0, crate::value::JSValue::pointer(keep.cast()).bits());
        {
            let _boundary = BurstBoundaryGuard::enter();
            gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(
                GcTriggerKind::Direct,
            ));
        }
        // The growth band is a separate trigger: this fixture is the burst arm.
        policy::GC_LAST_OLD_RECLAIM_IN_USE_BYTES.with(|bytes| bytes.set(usize::MAX / 4));
        for _ in 0..18 {
            crate::buffer::js_buffer_alloc((4 * MIB) as i32, 13);
        }
        let owed = super::super::allocation_pacing::owing_arm(true);
        // One slice of one stepper call: a slice is otherwise a wall-clock
        // budget, and a fast build finishes this small full inside it.
        set_test_slice_us(Some(0));
        set_test_max_slices(Some(1));
        use policy::budgeted_test as sw;
        sw::PARK_AT_THRESHOLD_SYNC_SABOTAGED.with(|s| s.set(sabotaged));
        let drains = limit_drains();
        let old_before = crate::arena::old_gen_in_use_bytes();
        let resumed = idle_reclaim_park_hook(2000) == ParkVerdict::Resume;
        let open_after_park = gc_budgeted_cycle_active();
        let old_after_park = crate::arena::old_gen_in_use_bytes();
        policy::test_safepoint_moving_minor_with(None);
        let open_after_safepoint = gc_budgeted_cycle_active();
        let limit_drains = limit_drains() - drains;
        for _ in 0..1_000_000 {
            if !gc_budgeted_cycle_active() {
                break;
            }
            budgeted_step();
        }
        sw::PARK_AT_THRESHOLD_SYNC_SABOTAGED.with(|s| s.set(false));
        set_test_max_slices(None);
        set_test_slice_us(None);
        let still = crate::value::JSValue::from_bits(js_shadow_slot_get(0))
            .as_pointer::<crate::buffer::BufferHeader>();
        assert_eq!(
            crate::buffer::js_buffer_get(still, 0),
            37,
            "the live set survived"
        );
        js_shadow_frame_pop(frame);
        ParkAtThreshold {
            owed,
            resumed,
            open_after_park,
            old_before,
            old_after_park,
            limit_drains,
            open_after_safepoint,
        }
    })
    .join()
    .expect("park-at-threshold fixture thread must not panic")
}

#[test]
fn an_arm_at_its_threshold_at_the_park_runs_the_synchronous_full_inside_the_park() {
    let r = park_at_threshold(false);
    eprintln!("park_at_threshold: {r:?}");
    assert!(
        matches!(r.owed, Some((_, 0))),
        "premise: an arm owes at its threshold: {r:?}"
    );
    assert!(r.resumed, "the park resumes after the full: {r:?}");
    assert!(
        !r.open_after_park,
        "no cycle is left open at the wake: {r:?}"
    );
    assert!(
        r.old_after_park + 32 * MIB < r.old_before,
        "the dead bursts were swept inside the park: {r:?}"
    );
    assert_eq!(
        r.limit_drains, 0,
        "no limit drain at the next safepoint: {r:?}"
    );
    assert!(!r.open_after_safepoint, "{r:?}");
}

#[test]
fn sabotaged_park_open_at_the_threshold_leaves_a_full_the_next_safepoint_drains() {
    let r = park_at_threshold(true);
    eprintln!("park_at_threshold: {r:?}");
    assert!(
        matches!(r.owed, Some((_, 0))),
        "premise: an arm owes at its threshold: {r:?}"
    );
    assert!(
        r.open_after_park,
        "the park opened a budgeted full at H = 0: {r:?}"
    );
    assert_eq!(
        r.limit_drains, 1,
        "the next precise safepoint drains it by=limit: {r:?}"
    );
}

// ---- R-WORK-COUNTS-SWEEP: the owed work holds the sweep's units from the open ----

#[derive(Debug)]
struct SweepWork {
    /// Dead old cells planted, and the sweep units the full read at its open.
    dead: usize,
    sweep_units_at_open: usize,
    /// `U_rem` right after the open, on the last reading before the sweep's
    /// first step and on the reading after it.
    rem_at_open: usize,
    rem_before_sweep: usize,
    rem_at_sweep_start: usize,
    /// The largest rise of `U_rem` between two readings, and the ceiling `C`.
    max_rise: usize,
    ceiling: usize,
    assists: usize,
    completed: bool,
    reading_at_end: usize,
    goal: usize,
    /// Limit drains from the open through the precise safepoint after it.
    drains: u64,
}

/// `H` of the measured full: 352 KiB. The rule pays the whole owed work
/// (mark, the 1M-cell sweep, the step tail) in ~71 assists of `C` units:
/// ~284 KiB at the floor quantum of one page, so it fits `H` (it is paid
/// before the goal for any `H` from 288 KiB up). A mark paced on its own work
/// alone spends `H` as if the mark were all of it and leaves the sweep, which
/// joins `U_rem` at its start, too little: at the floor the twin reaches the
/// goal ~13 assists short (it does up to 384 KiB; above that the recomputed
/// quantum absorbs the step up before the floor binds).
const SWEEP_WORK_HEADROOM: usize = 352 * 1024;

/// A rooted chain of old objects (the mark's work) and a million unreachable
/// 24-byte old cells (only the sweep walks them). A first full
/// run to its end measures the mark's rate; the cells are planted again; a
/// full opened ahead with `H = SWEEP_WORK_HEADROOM` is then paid only by young
/// allocation (no minor), and a precise safepoint follows (where a full past its goal
/// drains `by=limit`).
fn sweep_work(sabotaged: bool) -> SweepWork {
    std::thread::spawn(move || unsafe {
        let _placement = policy::ByteStorePolicyTestGuard::new(usize::MAX);
        let _moving = policy::force_moving_gc_pacing();
        let _copying = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        reset_global_roots();
        let _roots = ShadowAndGlobalRootResetGuard;
        promote_young_space_for_tests();
        let step = policy::GC_STEP_BYTES.with(|c| c.replace(usize::MAX / 4));
        use policy::budgeted_test as sw;
        let live = CHAIN * 8;
        let dead = 1_000_000;
        let mut next = NUMBER;
        for _ in 0..live {
            let (c, c_fields) = alloc_old_test_object(1);
            c_fields.write(next);
            next = ptr_bits(c as usize);
        }
        let root = Box::into_raw(Box::new(next));
        js_gc_register_global_root(root as i64);
        let plant = || {
            for _ in 0..dead {
                let _ = crate::arena::arena_alloc_gc_old(24, 8, GC_TYPE_STRING);
            }
        };
        plant();
        let _ = alloc_nursery_test_object(4);
        let rate = policy::test_set_full_bytes_per_work_unit(32);
        // The first full measures the mark's rate (old bytes per mark unit).
        // It runs in assist-sized slices (one slice = the work-unit ceiling),
        // the slice an allocation assist takes.
        assert!(
            policy::test_open_old_full_at_safepoint(4 * MIB),
            "premise: opened ahead"
        );
        let slice = policy::test_automatic_work_units_ceiling() as u64;
        for _ in 0..10_000_000 {
            if !gc_budgeted_cycle_active() {
                break;
            }
            let mut out = JsGcStepResult::default();
            js_gc_step_work_units(slice, &mut out);
        }
        assert!(
            !gc_budgeted_cycle_active(),
            "premise: the first full completed"
        );
        plant();

        sw::SWEEP_TERM_AT_BUILD_SABOTAGED.with(|s| s.set(sabotaged));
        let drains = limit_drains();
        let h = SWEEP_WORK_HEADROOM;
        assert!(
            policy::test_open_old_full_at_safepoint(h),
            "premise: opened ahead"
        );
        let (rem_at_open, sweep_units_at_open) =
            policy::test_open_full_remaining().expect("premise: open");
        for _ in 0..1000 {
            if policy::gc_budgeted_full_holds_young_out() {
                break;
            }
            budgeted_step();
        }
        assert!(
            policy::gc_budgeted_full_holds_young_out(),
            "premise: past the snapshot"
        );
        let (_, goal, _) = policy::test_open_full_goal().expect("premise: open");
        let sweep = GcCyclePhase::Sweep.ffi_code();
        let mut rem = policy::test_open_full_remaining().map_or(0, |r| r.0);
        let mut max_rise = 0;
        let mut rem_before_sweep = rem;
        let mut rem_at_sweep_start = 0;
        let mut seen_sweep_steps = 0;
        let mut assists = 0;
        let mut reading_at_end = policy::test_mature_reading();
        while gc_budgeted_cycle_active() && reading_at_end < goal {
            let assists_before = policy::test_open_full_assists().unwrap_or(assists);
            let phase_before = budgeted_phase();
            for _ in 0..16 {
                let _ = alloc_nursery_test_object(4);
            }
            assists = policy::test_open_full_assists().unwrap_or(assists);
            reading_at_end = policy::test_mature_reading();
            let Some((now, _)) = policy::test_open_full_remaining() else {
                break;
            };
            max_rise = max_rise.max(now.saturating_sub(rem));
            if assists > assists_before && phase_before == sweep {
                // The reading after the first step that ran in the sweep.
                if seen_sweep_steps == 0 {
                    rem_at_sweep_start = now;
                }
                seen_sweep_steps += 1;
            } else if seen_sweep_steps == 0 {
                rem_before_sweep = now;
            }
            rem = now;
        }
        let completed = !gc_budgeted_cycle_active();
        policy::test_safepoint_moving_minor_with(None);
        let drains = limit_drains() - drains;
        for _ in 0..1_000_000 {
            if !gc_budgeted_cycle_active() {
                break;
            }
            budgeted_step();
        }
        sw::SWEEP_TERM_AT_BUILD_SABOTAGED.with(|s| s.set(false));
        sw::SWEEP_TERM_PENDING.with(|s| s.set(false));
        policy::test_set_full_bytes_per_work_unit(rate);
        policy::GC_STEP_BYTES.with(|c| c.set(step));
        SweepWork {
            dead,
            sweep_units_at_open,
            rem_at_open,
            rem_before_sweep,
            rem_at_sweep_start,
            max_rise,
            ceiling: policy::test_automatic_work_units_ceiling(),
            assists,
            completed,
            reading_at_end,
            goal,
            drains,
        }
    })
    .join()
    .expect("sweep-work fixture thread must not panic")
}

#[test]
fn the_owed_work_holds_the_sweep_from_the_open_and_the_full_ends_by_assists() {
    let r = sweep_work(false);
    eprintln!("sweep_work: {r:?}");
    assert!(
        r.sweep_units_at_open >= r.dead,
        "the open counts the cells the sweep walks: {r:?}"
    );
    assert!(
        r.rem_at_open >= r.sweep_units_at_open,
        "the sweep is in U_rem from the open: {r:?}"
    );
    assert!(
        r.max_rise <= r.ceiling,
        "U_rem never steps up (within one slice): {r:?}"
    );
    assert!(
        r.rem_at_sweep_start <= r.rem_before_sweep,
        "no step up at the sweep's start: {r:?}"
    );
    assert!(
        r.completed,
        "young allocation alone pays the full to its end: {r:?}"
    );
    // The last step is paced to the goal itself (U_rem = one slice, q = the
    // headroom left): it trips on the birth that reaches the goal.
    assert!(r.reading_at_end <= r.goal + 4096, "by the goal: {r:?}");
    assert_eq!(r.drains, 0, "no limit drain: {r:?}");
    assert!(r.assists >= 5, "in many assist slices: {r:?}");
}

#[test]
fn sabotaged_sweep_counted_once_built_steps_up_and_leaves_the_full_to_the_limit_drain() {
    let r = sweep_work(true);
    eprintln!("sweep_work: {r:?}");
    assert!(
        r.rem_at_sweep_start >= r.rem_before_sweep + r.dead / 2,
        "the sweep's units join at its start: U_rem steps up: {r:?}"
    );
    assert!(!r.completed, "the mark was paced on too little work: {r:?}");
    assert!(
        r.drains >= 1,
        "R* reaches the goal and the safepoint drains it: {r:?}"
    );
}

/// R-PROBE-BOUNDED inside an open budgeted full (R-MINOR-IN-CYCLE).
#[derive(Debug)]
struct ProbeInFull {
    /// The full had finished marking and was sweeping when the minor ran.
    in_sweep: bool,
    /// The untraced path's instrument veto at the minor (none past the mark).
    veto: Option<&'static str>,
    ran_in_cycle: bool,
    not_drained: bool,
    finished: u64,
    capped: u64,
    marked_bytes: usize,
    y_bytes: usize,
    /// The old `q` the full marked reads the same mark after the minor.
    q_mark_unchanged: bool,
    /// The live young `y` was evacuated (moved) and is intact.
    y_moved_intact: bool,
    /// After the full ends: `p`, `q` and the evacuated `y` are kept.
    kept_after_full: bool,
}

/// A rooted old `p` names an old `q` (traced by the full) and, through its
/// remembered slot, a young `y`; beside `y` the nursery is churn. With the full
/// sweeping, a minor on a 1000 permille reading runs the bounded probe inside
/// it: the probe judges the young space by the minor's own marks (the young
/// space is lifted into the minor), finishes under its cap having marked `y`,
/// and the cycle evacuates. The full's marks are untouched: the probe's
/// rollback clears only the minor's marks.
fn bounded_probe_inside_open_full(lift_sabotaged: bool) -> ProbeInFull {
    std::thread::spawn(move || unsafe {
        let _copying = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        reset_global_roots();
        let _roots = ShadowAndGlobalRootResetGuard;
        promote_young_space_for_tests();

        let (q, _) = alloc_old_test_object(0);
        let (p, p_fields) = alloc_old_test_object(2);
        js_write_barrier_slot(ptr_bits(p as usize), p_fields as u64, ptr_bits(q as usize));
        p_fields.write(ptr_bits(q as usize));
        p_fields.add(1).write(crate::value::TAG_UNDEFINED);
        // Old garbage, so the full's sweep takes more than one step.
        for _ in 0..CHAIN {
            let _ = alloc_old_test_object(0);
        }
        let p_root = Box::into_raw(Box::new(ptr_bits(p as usize)));
        js_gc_register_global_root(p_root as i64);

        open_budgeted_full_past_snapshot();
        for _ in 0..1_000_000 {
            if !satb_marking() {
                break;
            }
            budgeted_step();
        }
        let in_sweep = gc_budgeted_cycle_active() && !satb_marking();

        let (y, y_fields) = alloc_nursery_test_object(1);
        y_fields.write(NUMBER);
        let y_bytes = (*header_from_user_ptr(y as *const u8)).size as usize;
        js_write_barrier_slot(
            ptr_bits(p as usize),
            p_fields.add(1) as u64,
            ptr_bits(y as usize),
        );
        p_fields.add(1).write(ptr_bits(y as usize));
        for _ in 0..4000 {
            let _ = young_leaf();
        }
        let q_marked = is_marked(q as usize);

        let _promote = super::super::InPlacePromotionTestGuard::untraced();
        let veto = crate::gc::copying::test_untraced_promotion_instrument_veto();
        let probes = crate::gc::promote_in_place::bounded_probes();
        let capped = crate::gc::promote_in_place::bounded_probes_capped();
        let before = minors_in_cycle();
        super::super::minor_in_cycle::YOUNG_LIFT_SABOTAGED.with(|s| s.set(lift_sabotaged));
        let _ = gc_collect_minor();
        super::super::minor_in_cycle::YOUNG_LIFT_SABOTAGED.with(|s| s.set(false));
        let ran_in_cycle = minors_in_cycle() == before + 1;
        let not_drained = gc_budgeted_cycle_active();
        let capped = crate::gc::promote_in_place::bounded_probes_capped() - capped;
        let finished = crate::gc::promote_in_place::bounded_probes() - probes - capped;
        let marked_bytes = crate::gc::promote_in_place::last_bounded_probe_marked_bytes();
        let q_mark_unchanged = is_marked(q as usize) == q_marked;
        let y2 = (p_fields.add(1).read() & crate::value::POINTER_MASK) as usize;
        let y_moved_intact = y2 != y as usize && object_holds_number(y2);
        if !y_moved_intact {
            p_fields.add(1).write(NUMBER);
        }

        for _ in 0..1_000_000 {
            if !gc_budgeted_cycle_active() {
                break;
            }
            budgeted_step();
        }
        assert!(!gc_budgeted_cycle_active(), "the full completes");
        let live = heap_objects();
        let kept_after_full = live.contains(&(p as usize))
            && live.contains(&(q as usize))
            && y_moved_intact
            && object_holds_number(y2);
        ProbeInFull {
            in_sweep,
            veto,
            ran_in_cycle,
            not_drained,
            finished,
            capped,
            marked_bytes,
            y_bytes,
            q_mark_unchanged,
            y_moved_intact,
            kept_after_full,
        }
    })
    .join()
    .expect("R-PROBE-BOUNDED open-full fixture thread must not panic")
}

#[test]
fn a_bounded_probe_inside_an_open_full_uses_the_minors_marks_and_keeps_the_fulls() {
    let r = bounded_probe_inside_open_full(false);
    assert!(
        r.in_sweep && r.veto.is_none(),
        "premise: the full sweeps, nothing vetoes: {r:?}"
    );
    assert!(
        r.ran_in_cycle && r.not_drained,
        "the minor runs inside the open full: {r:?}"
    );
    assert_eq!(
        (r.finished, r.capped),
        (1, 0),
        "the probe ran and finished under its cap: {r:?}"
    );
    assert!(
        r.marked_bytes >= r.y_bytes,
        "the probe measured the live young object by the minor's own marks: {r:?}"
    );
    assert!(
        r.q_mark_unchanged,
        "the full's mark on `q` is untouched: {r:?}"
    );
    assert!(
        r.y_moved_intact,
        "the measured cohort was evacuated with `y` in it: {r:?}"
    );
    assert!(
        r.kept_after_full,
        "the full keeps `p`, `q` and the evacuated `y`: {r:?}"
    );
}

#[test]
fn sabotaged_probe_judging_young_by_the_fulls_marks_measures_nothing() {
    let r = bounded_probe_inside_open_full(true);
    assert!(r.in_sweep && r.ran_in_cycle, "premise: {r:?}");
    assert!(
        r.marked_bytes < r.y_bytes,
        "judged through the full's young TAMS, the live young object reads marked and \
         the probe does not count it: the fixture must bite: {r:?}"
    );
}

/// R-PROBE-DISCARDS test 5: a bounded probe with young large present, inside
/// an open full.
#[derive(Debug)]
struct ProbeColouredLarge {
    birth_bit: bool,
    in_sweep: bool,
    ran_in_cycle: bool,
    probes: u64,
    /// The container's colour is the same after the minor as before it.
    colour_unchanged: bool,
    /// The old `q` the full marked reads the same mark after the minor.
    q_mark_unchanged: bool,
    /// The young child the container holds survives the minor, intact.
    child_intact: bool,
    /// After the full: the container and its child are kept.
    kept_after_full: bool,
}

/// A young-large container `c` is born coloured while an open full marks
/// (R-LARGE-BIRTH-LIVE) and stays rooted; with the full sweeping, `c` takes a
/// young child, the nursery fills with churn, and a minor on a 1000 permille
/// reading runs the bounded probe inside the full with `c` in use. The probe
/// finds `c` already marked and does not take it into its own marks, so its
/// rollback leaves the full's colour on `c` and on the old `q`; the young child
/// survives the retry.
fn probe_beside_a_coloured_young_large_birth(sabotage: u8) -> ProbeColouredLarge {
    std::thread::spawn(move || unsafe {
        let _copying = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        reset_global_roots();
        let _roots = ShadowAndGlobalRootResetGuard;
        promote_young_space_for_tests();

        let (q, _) = alloc_old_test_object(0);
        let q_root = Box::into_raw(Box::new(ptr_bits(q as usize)));
        js_gc_register_global_root(q_root as i64);
        for _ in 0..CHAIN {
            let _ = alloc_old_test_object(0);
        }
        open_budgeted_full_past_snapshot();
        let c = young_large_array();
        let c_header = header_from_user_ptr(c as *const u8) as usize;
        let birth_bit = crate::arena::MarkBits::of(c_header).test(c_header);
        let c_root = Box::into_raw(Box::new(ptr_bits(c as usize)));
        js_gc_register_global_root(c_root as i64);
        for _ in 0..1_000_000 {
            if !satb_marking() {
                break;
            }
            budgeted_step();
        }
        let in_sweep = gc_budgeted_cycle_active() && !satb_marking();

        let (child, child_fields) = alloc_nursery_test_object(1);
        child_fields.write(NUMBER);
        crate::array::js_array_set_f64_extend(c, 0, f64::from_bits(ptr_bits(child as usize)));
        for _ in 0..4000 {
            let _ = young_leaf();
        }
        let colour_before = is_marked(c as usize);
        let q_marked = is_marked(q as usize);

        let _promote = super::super::InPlacePromotionTestGuard::untraced();
        let _sabotage = super::super::copying::bounded_probe_sabotage::Guard::arm(sabotage);
        let probes = crate::gc::promote_in_place::bounded_probes();
        let before = minors_in_cycle();
        let _ = gc_collect_minor();
        let ran_in_cycle = minors_in_cycle() == before + 1;
        let probes = crate::gc::promote_in_place::bounded_probes() - probes;
        let colour_unchanged = is_marked(c as usize) == colour_before;
        let q_mark_unchanged = is_marked(q as usize) == q_marked;
        let c2 =
            ((*c_root) & crate::value::POINTER_MASK) as usize as *mut crate::array::ArrayHeader;
        let child2 =
            (crate::array::js_array_get_f64(c2, 0).to_bits() & crate::value::POINTER_MASK) as usize;
        let child_intact = object_holds_number(child2);
        if !child_intact {
            crate::array::js_array_set_f64_extend(c2, 0, f64::from_bits(NUMBER));
        }
        drop(_sabotage);

        for _ in 0..1_000_000 {
            if !gc_budgeted_cycle_active() {
                break;
            }
            budgeted_step();
        }
        assert!(!gc_budgeted_cycle_active(), "the full completes");
        let live = heap_objects();
        let c3 =
            ((*c_root) & crate::value::POINTER_MASK) as usize as *mut crate::array::ArrayHeader;
        let child3 =
            (crate::array::js_array_get_f64(c3, 0).to_bits() & crate::value::POINTER_MASK) as usize;
        let kept_after_full =
            live.contains(&(c3 as usize)) && child_intact && object_holds_number(child3);
        ProbeColouredLarge {
            birth_bit,
            in_sweep,
            ran_in_cycle,
            probes,
            colour_unchanged,
            q_mark_unchanged,
            child_intact,
            kept_after_full,
        }
    })
    .join()
    .expect("R-PROBE-DISCARDS open-full fixture thread must not panic")
}

#[test]
fn a_probe_beside_a_coloured_young_large_birth_keeps_the_fulls_colours() {
    let r = probe_beside_a_coloured_young_large_birth(0);
    assert!(
        r.birth_bit && r.in_sweep && r.ran_in_cycle,
        "premise: {r:?}"
    );
    assert_eq!(
        r.probes, 1,
        "the probe runs inside the full with young large present: {r:?}"
    );
    assert!(
        r.colour_unchanged && r.q_mark_unchanged,
        "the full's colours are untouched: {r:?}"
    );
    assert!(
        r.child_intact,
        "the container's young child survives the minor: {r:?}"
    );
    assert!(
        r.kept_after_full,
        "the full keeps the container and its child: {r:?}"
    );
}
