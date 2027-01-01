//! Every side table that holds heap cells hands each of its slots to its
//! scanner's visitor. Each slot gets a cell of its own here, so a scanner that
//! skips one slot is named by that slot.

use super::super::super::*;
use super::super::support::{test_captured_singleton_func, test_no_capture_singleton_func};

static NO_CAPTURE_INFO: crate::closure::JsFunctionInfo =
    crate::closure::JsFunctionInfo::of(test_no_capture_singleton_func as crate::fn_info!(@ty 0));
static CAPTURED_INFO: crate::closure::JsFunctionInfo =
    crate::closure::JsFunctionInfo::of(test_captured_singleton_func as crate::fn_info!(@ty 0));

/// The cells planted, by the slot that holds each.
#[derive(Default)]
struct Planted(Vec<(&'static str, usize)>);

impl Planted {
    fn cell(&mut self, slot: &'static str) -> usize {
        let user = crate::object::js_object_alloc(0, 0) as usize;
        self.0.push((slot, user));
        user
    }

    fn value(&mut self, slot: &'static str) -> f64 {
        f64::from_bits(POINTER_TAG | self.cell(slot) as u64)
    }

    /// Runs `scan` with a recording visitor and requires every planted cell.
    fn assert_visited(self, family: &str, scan: impl FnOnce(&mut RuntimeRootVisitor<'_>)) {
        let mut seen = Vec::new();
        let mut record = |value: f64| seen.push((value.to_bits() & POINTER_MASK) as usize);
        scan(&mut RuntimeRootVisitor::for_copy(&mut record));
        for (slot, user) in self.0 {
            assert!(
                seen.contains(&user),
                "{family}: the scanner did not visit {slot}"
            );
        }
    }
}

#[test]
fn promise_scanner_visits_every_queued_and_running_slot() {
    let mut p = Planted::default();
    crate::promise::test_seed_promise_scanner_roots(
        p.cell("promise") as *mut _,
        p.value("value"),
        p.value("context store"),
        p.cell("callback") as *const _,
        p.cell("next promise") as *mut _,
    );
    p.assert_visited("promise", promise_mutable_root_scanner);
}

#[test]
fn timer_scanner_visits_promise_callback_and_context_slots() {
    let mut p = Planted::default();
    crate::timer::test_seed_timer_scanner_roots(
        p.cell("promise") as *mut _,
        p.value("value"),
        p.cell("callback") as i64,
        p.value("argument"),
        p.value("context store"),
    );
    p.assert_visited("timer", timer_mutable_root_scanner);
}

#[test]
fn queued_microtask_scanner_visits_jobs_and_saved_contexts() {
    let mut p = Planted::default();
    crate::builtins::test_seed_queued_microtask(
        p.cell("callback") as i64,
        p.value("context store"),
    );
    crate::builtins::test_seed_queued_microtask_previous_context(p.value("previous context"));
    p.assert_visited(
        "queued microtask",
        crate::builtins::scan_queued_microtask_roots_mut,
    );
}

#[test]
fn shape_cache_scanner_visits_both_copies_of_a_key_list() {
    let mut seen = 0;
    let keys = crate::array::js_array_alloc(0);
    crate::object::test_seed_shape_cache_root(0x51A9_E001, keys);
    let mut record = |value: f64| {
        seen += usize::from(value.to_bits() & POINTER_MASK == keys as u64);
    };
    shape_cache_mutable_root_scanner(&mut RuntimeRootVisitor::for_copy(&mut record));
    assert_eq!(seen, 2, "the inline entry and the overflow entry");
}

#[cfg(feature = "regex-engine")]
#[test]
fn regex_scanner_visits_the_last_exec_groups() {
    let mut p = Planted::default();
    crate::regex::test_set_last_exec_groups(p.cell("groups") as *mut _);
    p.assert_visited("regex", crate::regex::scan_last_exec_groups_root_mut);
}

#[test]
fn json_scanner_visits_parse_values_and_cached_keys() {
    let mut p = Planted::default();
    crate::json::test_seed_parse_roots(p.value("parsed value"), p.cell("cached key") as *const _);
    p.assert_visited("json parse", json_parse_mutable_root_scanner);
}

#[test]
fn small_int_scanner_visits_a_cached_string() {
    let mut p = Planted::default();
    crate::string::test_seed_small_int_cache_root(7, p.cell("string of 7"));
    p.assert_visited("small int cache", small_int_cache_mutable_root_scanner);
}

#[test]
fn node_submodule_scanner_visits_exports_namespace_and_noop() {
    let mut p = Planted::default();
    crate::node_submodules::test_seed_node_submodule_roots(
        p.cell("exported closure") as *mut _,
        p.cell("namespace and pending uncaught value") as *mut _,
        p.cell("diagnostics noop") as *mut _,
    );
    p.assert_visited(
        "node submodules",
        crate::node_submodules::scan_node_submodule_singleton_roots_mut,
    );
}

#[test]
fn process_scanner_visits_an_event_listener() {
    let mut p = Planted::default();
    crate::os::test_seed_process_event_listener_root(p.cell("listener") as *const _);
    p.assert_visited(
        "process events",
        crate::os::scan_process_event_listener_roots_mut,
    );
}

#[test]
fn async_step_scanner_visits_both_cached_thunks() {
    let mut p = Planted::default();
    let key = crate::object::js_object_alloc(0, 0) as usize;
    crate::promise::test_seed_async_step_thunk_cache(
        key,
        p.cell("fulfill thunk") as *mut _,
        p.cell("reject thunk") as *mut _,
    );
    p.assert_visited(
        "async step thunks",
        crate::promise::scan_async_step_thunk_cache_mut,
    );
}

#[test]
fn singleton_closure_scanner_visits_closures_and_their_capture_key() {
    let mut p = Planted::default();
    crate::closure::test_seed_singleton_closure_cache(
        &NO_CAPTURE_INFO,
        p.cell("closure without captures") as *mut _,
    );
    crate::closure::test_seed_captured_singleton_closure_cache(
        &CAPTURED_INFO,
        vec![p.value("capture").to_bits()],
        p.cell("closure with a capture") as *mut _,
    );
    p.assert_visited(
        "singleton closures",
        crate::closure::scan_singleton_closure_roots_mut,
    );
}
