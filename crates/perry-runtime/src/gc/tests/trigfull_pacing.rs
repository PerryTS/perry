use super::*;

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
        use super::super::super::allocation_pacing::BurstBoundaryGuard;
        use super::super::super::idle_reclaim::test_support::*;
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
        let owed = super::super::super::allocation_pacing::owing_arm(true);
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

        let _promote = super::super::super::InPlacePromotionTestGuard::untraced();
        let veto = crate::gc::copying::test_untraced_promotion_instrument_veto();
        let probes = crate::gc::promote_in_place::bounded_probes();
        let capped = crate::gc::promote_in_place::bounded_probes_capped();
        let before = minors_in_cycle();
        super::super::super::minor_in_cycle::YOUNG_LIFT_SABOTAGED.with(|s| s.set(lift_sabotaged));
        let _ = gc_collect_minor();
        super::super::super::minor_in_cycle::YOUNG_LIFT_SABOTAGED.with(|s| s.set(false));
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

        let _promote = super::super::super::InPlacePromotionTestGuard::untraced();
        let _sabotage = super::super::super::copying::bounded_probe_sabotage::Guard::arm(sabotage);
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
