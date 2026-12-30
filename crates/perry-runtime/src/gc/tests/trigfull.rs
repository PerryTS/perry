//! TRIGFULL1 phase 1: the young space is outside the budgeted full
//! (R-YOUNG-OUT), a large birth inside an open full is born live and does not
//! finish it (R-LARGE-BIRTH-LIVE), and the full's end drops the young blocks'
//! marks (R-YOUNG-CLEAN-END). Each fixture has a sabotage twin that must fail.

use super::super::*;
use super::support::*;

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
#[ignore = "opens a budgeted full, which the page heap has not; successor on the full marker branch: pheap sabotage_nobornmark_is_caught_by_an_old_birth and _by_a_promotion"]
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
#[ignore = "opens a budgeted full, which the page heap has not; successor on the full marker branch: pheap sabotage_nobornmark_is_caught_by_an_old_birth and _by_a_promotion"]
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
#[ignore = "opens a budgeted full, which the page heap has not; successor on the full marker branch: pheap sabotage_nobornmark_is_caught_by_an_old_birth and _by_a_promotion"]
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
#[ignore = "opens a budgeted full, which the page heap has not; successor on the full marker branch: pheap sabotage_nolog_is_caught and sabotage_noyoungsnap_is_caught"]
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
#[ignore = "opens a budgeted full, which the page heap has not; successor on the full marker branch: pheap sabotage_nolog_is_caught and sabotage_noyoungsnap_is_caught"]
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
        let c_early = (!sabotage.born_in_cycle).then(young_large_array);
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
#[ignore = "opens a budgeted full, which the page heap has not; successor on the full marker branch: pheap sabotage_nolog_is_caught and sabotage_noyoungsnap_is_caught"]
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
#[ignore = "opens a budgeted full, which the page heap has not; successor on the full marker branch: cmark_weak_reads atom_lookup_in_a_cycle"]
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
#[ignore = "opens a budgeted full, which the page heap has not; successor on the full marker branch: cmark_weak_reads atom_lookup_in_image_storage_in_a_cycle"]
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
#[ignore = "opens a budgeted full, which the page heap has not; successor on the full marker branch: cmark_weak_reads atom_lookup_in_image_storage_in_a_cycle"]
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
#[ignore = "opens a budgeted full, which the page heap has not; successor on the full marker branch: cmark_weak_reads image_atom_storage_grows_in_a_cycle"]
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
#[ignore = "opens a budgeted full, which the page heap has not; successor on the full marker branch: cmark_weak_reads image_atom_storage_grows_in_a_cycle"]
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
#[ignore = "opens a budgeted full, which the page heap has not; successor on the full marker branch: pheap sabotage_nobornmark_is_caught_by_an_old_birth and _by_a_promotion"]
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
#[ignore = "opens a budgeted full, which the page heap has not; successor on the full marker branch: pheap sabotage_nolog_is_caught and sabotage_noyoungsnap_is_caught"]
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
#[ignore = "opens a budgeted full, which the page heap has not; successor on the full marker branch: pheap sabotage_nolog_is_caught and sabotage_noyoungsnap_is_caught"]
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

// ---- R-PACE-OLD D2: the pacer's share is proportional and carried past the slice cap ----

// ---- R-BASELINE-MARKED (P3b D3): births in the full are growth; lead 0 (v2 step 1) ----

// ---- R-ARM-OWNS + R-LIMIT-AT-GOAL (v2 step 1): the arm that owes the full owns its goal ----

// ---- R-AT-THRESHOLD-IS-SYNC: an arm at its threshold runs the synchronous full ----

/// An old reclaim that is owed (`pending`), or due because the old bytes grew
/// by the whole band, runs to its end inside the precise safepoint that finds
/// it. Red control: return true from the `OldReclaim` arm of
/// `gc_safepoint_moving_minor_collect` without the collection.
#[test]
fn an_arm_at_its_threshold_runs_the_synchronous_full_at_the_safepoint() {
    for pending in [true, false] {
        std::thread::spawn(move || {
            let _copying = CopyingNurseryTestGuard::new(1);
            let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
            let _pacing = policy::force_moving_gc_pacing();
            let _scan = ConservativeScanDisabledGuard::new();
            reset_global_roots();
            let _roots = ShadowAndGlobalRootResetGuard;
            let baseline = policy::old_gen_reclaimable_pressure_bytes();
            let band = policy::old_reclaim_open_bytes(baseline);
            assert!(
                band < 128 * MIB,
                "premise: below the byte-pacing arm ({band})"
            );
            // Not due while the cells are planted.
            policy::GC_LAST_OLD_RECLAIM_IN_USE_BYTES.with(|c| c.set(usize::MAX / 4));
            let mut planted = Vec::new();
            for _ in 0..(band / (32 * 1024) + 1) {
                planted
                    .push(crate::arena::arena_alloc_gc_old(32 * 1024, 8, GC_TYPE_STRING) as usize);
            }
            policy::GC_LAST_OLD_RECLAIM_IN_USE_BYTES
                .with(|c| c.set(if pending { usize::MAX / 4 } else { baseline }));
            policy::GC_OLD_RECLAIM_PENDING.with(|c| c.set(pending));

            let before = gc_collection_count();
            assert!(gc_safepoint_moving_minor());
            assert_eq!(gc_collection_count(), before + 1, "pending: {pending}");
            assert!(!gc_budgeted_cycle_active());
            assert!(!policy::GC_OLD_RECLAIM_PENDING.with(|c| c.get()));
            assert!(
                planted.iter().all(|&cell| cell_generation(cell).is_none()),
                "pending: {pending}: a full frees dead old cells"
            );
        })
        .join()
        .expect("at-threshold fixture thread must not panic");
    }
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

// ---- R-LIMIT-ASKED (v2 step 1b): the limit is asked wherever R can pass it ----

const MIB: usize = 1024 * 1024;

// ---------------------------------------------------------------------------
// R-LIMIT-COUNTS-PROMOTION (TRIGFULL1 M1): the limit ask before a minor beside
// an open full reads `R + P`, P = what that minor can promote. A young set
// whose promotion passes the goal drains the full first; the minor then runs
// with no full open and its promotion is not kept by that full.

// ---- R-ONE-READING (TRIGFULL1 assist step 1): the pacer reads R* = old + promote ----
