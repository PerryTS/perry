//! PERRY_GC_LOG prints its per-collection line with no diagnostics install:
//! the collection log is a direct call under the log flag, not a hook that
//! only `diagnostic_hooks::install()` sets.

use super::super::*;
use super::support::*;

#[test]
fn gc_log_collection_line_is_reached_without_diagnostics_install() {
    let log = crate::gc::telemetry::GcLogTestGuard::force_on();
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _ = young_leaf();
    gc_collect_minor();
    assert!(
        log.lines() >= 1,
        "a collection with the log flag on must reach log_collection, got {} lines",
        log.lines()
    );
}
