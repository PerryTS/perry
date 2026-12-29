//! `[gc-survival]` / `[gc-trigger]` / `[gc-full]` / `[gc-budgeted]` /
//! `[gc-charge]` (gc/survival_diag.rs, gc/diag_sites.rs): the attribution
//! instruments are validated against heaps and cycles of KNOWN shape before
//! they are pointed at anything real. Every assertion here can fail on the
//! instrument: a lost drain propagation charges elements to the drain phase,
//! a missed worklist mirror misaligns the origin vector, an unconsumed site
//! label mislabels the next full, an uncounted step leaves `steps` short.

use super::super::*;
use super::support::*;

#[test]
fn full_site_label_is_consumed_once_and_counted_per_site() {
    use super::super::diag_sites::*;
    let _diag = crate::gc::telemetry::GcDiagTestGuard::force_on();
    set_full_site("survival_diag_test_a");
    assert_eq!(take_full_site(), "survival_diag_test_a");
    assert_eq!(
        take_full_site(),
        "sync",
        "a label is consumed by the first full after it; the next full must not inherit it"
    );
    let before = test_full_site_count("survival_diag_test_b");
    full_started("survival_diag_test_b", GcTriggerKind::Manual);
    full_started("survival_diag_test_b", GcTriggerKind::OldGenBytes);
    assert_eq!(test_full_site_count("survival_diag_test_b"), before + 2);
    assert_eq!(test_full_site_count("survival_diag_test_never"), 0);
}

#[test]
fn budgeted_accounting_counts_steps_and_root_scan_time() {
    use super::super::diag_sites::*;
    let _diag = crate::gc::telemetry::GcDiagTestGuard::force_on();
    budgeted_started(
        GcTriggerKind::OldGenBytes,
        GcCollectionKind::Full,
        GcProgressKind::MutatorAssist,
    );
    // Phase codes follow `GcCyclePhase::ffi_code`: 2 = root scan, 6 = sweep.
    budgeted_step_done(2, 300, 16);
    budgeted_step_done(2, 200, 16);
    budgeted_step_done(6, 50, 16);
    budgeted_completed(4096);
    let (steps, step_us, units, root_us) =
        test_last_budgeted().expect("a completed cycle publishes its accounting");
    assert_eq!(steps, 3);
    assert_eq!(step_us, 550);
    assert_eq!(units, 48);
    assert_eq!(
        root_us, 500,
        "root-scan time is the sum of the steps taken in phase 2"
    );
}

#[test]
fn charge_probe_attributes_only_under_the_diag() {
    use super::super::diag_sites::*;
    {
        // Diag OFF: a probe is inert and records nothing.
        let probe = ChargeProbe::begin();
        probe.end(7, ChargeKind::Assist);
    }
    let _diag = crate::gc::telemetry::GcDiagTestGuard::force_on();
    report_charges("survival_diag_test_reset");
    assert!(
        test_charge_rows().is_empty(),
        "report_charges drains the table"
    );
    let probe = ChargeProbe::begin();
    probe.end(7, ChargeKind::SyncFull);
    let probe = ChargeProbe::begin();
    probe.end(3, ChargeKind::Assist);
    let rows = test_charge_rows();
    let calls: u64 = rows.iter().map(|r| r.0).sum();
    let units: u64 = rows.iter().map(|r| r.1).sum();
    let fulls: u64 = rows.iter().map(|r| r.3).sum();
    assert_eq!(calls, 2, "two probes ended under the diag: rows={rows:?}");
    assert_eq!(units, 10);
    assert_eq!(fulls, 1);
    report_charges("survival_diag_test_done");
}
