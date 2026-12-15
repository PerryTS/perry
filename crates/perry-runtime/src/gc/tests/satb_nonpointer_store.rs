//! SATBSTATIC1: a store whose VALUE is no heap pointer (`null`, `undefined`,
//! a boolean, a number, a static String literal) still drops the slot's old
//! word. Compiled code emits the SATB-only arm for it (`write_barrier.rs`
//! `emit_satb_numeric_overwrite_barrier`): while `PERRY_GC_SATB_MARKING` is
//! set and the parent gate passes, it calls
//! `js_write_barrier_slot_validated_parent(parent, slot, value)` before the
//! store. That call must log the dropped word whatever the value is: an
//! object moved from that slot into a holder the mark already scanned is
//! kept. The twin is the store with no barrier at all (what the static-child
//! and non-pointer-value stores emitted before): the object is lost and the
//! mark verifier sees the edge.

use super::super::*;
use super::support::*;

fn trace_snapshot() -> GcTriggerSnapshot {
    GcTriggerSnapshot {
        kind: GcTriggerKind::Manual,
        steps_before: Some(GcStepSnapshot::current()),
    }
}

fn is_marked(user: usize) -> bool {
    unsafe { crate::gc::mark_state::is_marked(header_from_user_ptr(user as *const u8)) }
}

const NUMBER: u64 = 0x4045_0000_0000_0000; // 42.0

/// The non-pointer values a static child or a non-pointer-by-construction
/// value stores.
const VALUES: &[(&str, u64)] = &[
    ("null", crate::value::TAG_NULL),
    ("undefined", crate::value::TAG_UNDEFINED),
    ("true", crate::value::TAG_TRUE),
    ("number", NUMBER),
];

/// `b.f = value` while a full cycle marks, after `x = b.f` was stored into
/// `a`, which the mark already traced while `b` is still white. With
/// `barrier`, the store first takes the SATB-only arm's runtime call.
/// Returns (x kept, the verifier's missing edges at `a`).
fn overwrite_during_mark(value: u64, barrier: bool) -> (bool, usize) {
    std::thread::spawn(move || unsafe {
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        reset_global_roots();
        let _roots = ShadowAndGlobalRootResetGuard;
        const CHAIN: usize = 64;
        let (x, _) = alloc_old_test_object(0);
        let (y, _) = alloc_old_test_object(0);
        let (b, b_fields) = alloc_old_test_object(1);
        b_fields.write(ptr_bits(x as usize));
        let mut next = ptr_bits(b as usize);
        for _ in 0..CHAIN {
            let (c, c_fields) = alloc_old_test_object(1);
            c_fields.write(next);
            next = ptr_bits(c as usize);
        }
        let chain_root = Box::into_raw(Box::new(next));
        let (a, a_fields) = alloc_old_test_object(2);
        a_fields.write(ptr_bits(y as usize));
        a_fields.add(1).write(NUMBER);
        let a_root = Box::into_raw(Box::new(ptr_bits(a as usize)));
        js_gc_register_global_root(chain_root as i64);
        js_gc_register_global_root(a_root as i64);

        let mut state = GcCycleState::new_full(trace_snapshot());
        state.set_progress_kind(GcProgressKind::NormalIncremental);
        let mut window = false;
        for _ in 0..100_000 {
            if is_marked(y as usize) && !is_marked(b as usize) {
                window = true;
                break;
            }
            if state.phase() != GcCyclePhase::RootScan
                && state.phase() != GcCyclePhase::MarkPropagation
                && state.phase() != GcCyclePhase::BuildValidPointerSet
            {
                break;
            }
            state.step(GcWorkBudget::bounded(1));
        }
        assert!(window, "premise: `a` is traced while `b` is still white");
        assert!(!is_marked(x as usize), "premise: `x` is white");
        // The emitted arm's first test: the marking byte.
        assert!(
            crate::gc::barrier::satb::PERRY_GC_SATB_MARKING
                .load(std::sync::atomic::Ordering::Relaxed)
                != 0,
            "premise: compiled code sees the cycle marking"
        );

        // `saved = b.f; holder.k = saved`: x moves into the scanned holder.
        a_fields.add(1).write(ptr_bits(x as usize));
        // `b.f = <non-pointer>`: the SATB-only arm (the parent gate passes:
        // `b` is old), then the store.
        if barrier {
            js_write_barrier_slot_validated_parent(b as u64, b_fields as u64, value);
        }
        b_fields.write(value);

        for _ in 0..100_000 {
            if state.phase() == GcCyclePhase::Sweep {
                break;
            }
            state.step(GcWorkBudget::bounded(1));
        }
        assert_eq!(state.phase(), GcCyclePhase::Sweep);
        let kept = is_marked(x as usize);
        let mut stats = crate::gc::verify::MarkInvariantVerifyStats::default();
        crate::gc::verify::verify_marked_object_child_marks(
            &mut stats,
            header_from_user_ptr(a as *const u8),
        );
        // Do not leave a dangling edge for the sweep in the twin.
        a_fields.add(1).write(NUMBER);
        let _ = state.run_to_completion();
        drop(Box::from_raw(chain_root));
        drop(Box::from_raw(a_root));
        (kept, stats.missing_edges)
    })
    .join()
    .expect("satb fixture thread must not panic")
}

#[test]
fn a_non_pointer_overwrite_logs_the_dropped_word_during_the_mark() {
    for &(what, value) in VALUES {
        let (kept, missing) = overwrite_during_mark(value, true);
        assert!(kept, "{what}: the SATB arm must keep the moved object");
        assert_eq!(missing, 0, "{what}");
    }
}

#[test]
fn an_unbarriered_non_pointer_overwrite_loses_the_moved_object() {
    for &(what, value) in VALUES {
        let (kept, missing) = overwrite_during_mark(value, false);
        assert!(
            !kept,
            "{what}: with no barrier nothing else keeps the moved object"
        );
        assert!(
            missing > 0,
            "{what}: the mark verifier must report the edge"
        );
    }
}
