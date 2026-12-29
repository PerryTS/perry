//! #7903 — a "time-budgeted" step is only as bounded as its largest single
//! work unit.
//!
//! Two units need slicing to stay bounded: weak processing, where a `FinalizationRegistry`
//! is one holder however many records it owns, and final root remark, which re-scans the
//! roots and then drains everything they newly reach.
//!
//! These tests are adversarial in the sense the issue asked for: they build the
//! pathological shape rather than assert that an ordinary run stays quiet.
//! Every one of them asserts a **liveness counter** — that the sliced path
//! actually ran — before asserting the bound, because a run where the sliced
//! path never executed reports the same zeros as a run where it worked
//! perfectly.

use super::super::*;
use super::support::*;

fn reset_old_reclaim_pressure() {
    GC_OLD_RECLAIM_PENDING.with(|pending| pending.set(false));
    GC_LAST_OLD_RECLAIM_IN_USE_BYTES.with(|bytes| bytes.set(0));
}

extern "C" fn finreg_step_bounds_callback(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _held: f64,
) -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// Root a FinalizationRegistry in shadow slot 0 and give it `records`
/// registrations. Targets are deliberately unrooted: a registry whose records
/// all resolve is the cheap case, and the expensive one is what needs bounding.
fn rooted_registry_with_records(records: usize) {
    let cb = crate::closure::js_closure_alloc(crate::fn_info!(finreg_step_bounds_callback, 1), 0);
    let reg = crate::weakref::js_finreg_new(f64::from_bits(ptr_bits(cb as usize)));
    js_shadow_slot_set(0, ptr_bits(reg as usize));
    for _ in 0..records {
        add_one_registration();
    }
}

/// Register one more record against the slot-0 registry. Used both to build the
/// fixture and, mid-cycle, as the *mutator* restructuring the entries array
/// under a live record cursor.
fn add_one_registration() {
    let target = crate::object::js_object_alloc(0, 0);
    let reg_v = f64::from_bits(js_shadow_slot_get(0));
    let _ = crate::weakref::js_finreg_register(
        reg_v,
        f64::from_bits(ptr_bits(target as usize)),
        f64::from_bits(crate::value::TAG_TRUE),
        f64::from_bits(crate::value::TAG_UNDEFINED),
    );
}

/// Start a budgeted cycle and return once it is active.
fn start_budgeted_cycle(result: &mut JsGcStepResult) {
    GC_OLD_RECLAIM_PENDING.with(|pending| pending.set(true));
    assert_eq!(
        js_gc_step_work_units(1, result),
        JS_GC_STEP_STATUS_ACTIVE,
        "old-gen pressure must start a budgeted cycle"
    );
}

/// Drive the active cycle one work unit at a time, calling `between` after each
/// step. Returns the number of steps taken.
fn drive_one_unit_at_a_time(mut between: impl FnMut(usize)) -> usize {
    let mut result = JsGcStepResult::default();
    let mut steps = 0usize;
    loop {
        let status = js_gc_step_work_units(1, &mut result);
        if status != JS_GC_STEP_STATUS_ACTIVE {
            return steps;
        }
        steps += 1;
        assert!(
            steps < 200_000,
            "budgeted cycle did not complete in a sane number of one-unit steps"
        );
        between(steps);
    }
}
