//! R-STATIC-BAND S4.7: the runtime scanner table is the scanner set `gc_init`
//! registered before it (names, order, budgeted step/state, source), and the
//! merged list keeps every run-time registration in its old place.

use super::super::roots::{MutableRootScannerEntry, MutableRootScannerList, MUTABLE_ROOT_SCANNERS};
use super::super::runtime_root_table::{
    H1, H2, H3, H4, H5, H6, H7, RUNTIME_ROOT_SCANNERS, RUNTIME_ROOT_SCANNER_COUNT,
};
use super::super::*;

/// One expected entry, or the place of a conditional registration.
#[derive(Clone, Copy)]
enum Golden {
    Entry(MutableRootScannerEntry),
    Hook,
}

macro_rules! golden {
    ($scanner:expr_2021 $(,)?) => {
        Golden::Entry(MutableRootScannerEntry {
            scanner: $scanner,
            source: MutableRootScannerSource::RuntimeMutableScanner,
            budgeted_scanner: None,
            budgeted_state_factory: None,
            name: stringify!($scanner),
        })
    };
}

macro_rules! golden_budgeted {
    ($scanner:expr_2021, $step:expr_2021, $state:expr_2021, $source:expr_2021 $(,)?) => {
        Golden::Entry(MutableRootScannerEntry {
            scanner: $scanner,
            source: $source,
            budgeted_scanner: Some($step),
            budgeted_state_factory: Some($state),
            name: stringify!($scanner),
        })
    };
}

/// `gc_init`'s registrations at 70db8703a4 (before the table), in order, with
/// its conditional registration groups as `Hook`. Generated from that
/// function's `reg_scanner!` / `reg_budgeted_scanner!` calls and the two
/// helpers it called (`register_prototype_addr_cache_scanner`: 2 entries,
/// `register_property_atom_scanner`: 1).
fn golden_registrations() -> Vec<Golden> {
    let mut out = Vec::new();
    out.push(golden_budgeted!(
        scan_runtime_handle_roots_mut,
        scan_runtime_handle_roots_mut_step,
        new_runtime_handle_root_scan_state,
        MutableRootScannerSource::RuntimeHandles
    ));
    out.push(golden_budgeted!(
        scan_temp_roots_mut,
        scan_temp_roots_mut_step,
        new_temp_root_scan_state,
        MutableRootScannerSource::RuntimeMutableScanner
    ));
    out.push(golden!(
        crate::promise::scan_native_async_completion_roots_mut
    ));
    out.push(golden!(crate::module_require::scan_module_path_roots_mut));
    out.push(golden!(
        crate::module_require::scan_cjs_main_module_root_mut
    ));
    out.push(golden_budgeted!(
        promise_mutable_root_scanner,
        crate::promise::scan_promise_roots_mut_step,
        crate::promise::new_promise_root_scan_state,
        MutableRootScannerSource::RuntimeMutableScanner
    ));
    out.push(golden_budgeted!(
        timer_mutable_root_scanner,
        crate::timer::scan_timer_roots_mut_step,
        crate::timer::new_timer_root_scan_state,
        MutableRootScannerSource::RuntimeMutableScanner
    ));
    out.push(golden!(crate::object::shapes::scan_shape_table_rekey_mut));
    out.push(golden!(exception_mutable_root_scanner));
    out.push(golden!(async_context_mutable_root_scanner));
    out.push(Golden::Hook);
    out.push(golden!(shape_cache_mutable_root_scanner));
    out.push(golden!(crate::regex::scan_last_exec_groups_root_mut));
    out.push(golden!(
        crate::builtins::arithmetic::scan_typeof_string_roots_mut
    ));
    out.push(golden!(crate::array::scan_prototype_addr_cache_roots_mut));
    out.push(golden!(crate::agent_ptrs::scan_intrinsic_proto_roots_mut));
    out.push(golden!(
        crate::object::prototype_chain::scan_prototype_resolution_stack_roots_mut
    ));
    out.push(golden!(crate::v8::scan_v8_promise_hook_roots_mut));
    out.push(golden!(transition_cache_mutable_root_scanner));
    out.push(golden!(crate::object::scan_object_cache_roots_mut));
    out.push(golden!(crate::bun_ffi::scan_bun_ffi_roots_mut));
    out.push(Golden::Hook);
    out.push(golden_budgeted!(
        crate::object::scan_class_side_table_roots_mut,
        crate::object::scan_class_side_table_roots_mut_step,
        crate::object::new_class_side_table_root_scan_state,
        MutableRootScannerSource::RuntimeMutableScanner
    ));
    out.push(golden!(crate::object::scan_dispatch_binding_roots_mut));
    out.push(golden!(crate::object::scan_private_lexical_brand_roots_mut));
    out.push(golden!(crate::node_inspector::scan_inspector_roots_mut));
    out.push(golden!(crate::object::scan_class_inheritance_roots_mut));
    out.push(golden!(
        crate::child_process::reactor::cp_reactor_scan_roots_mut
    ));
    #[cfg(any(unix, windows))]
    out.push(golden!(crate::pty::reactor::pty_reactor_scan_roots_mut));
    out.push(golden!(crate::string::scan_utf16_index_roots_mut));
    out.push(Golden::Hook);
    out.push(golden!(small_int_cache_mutable_root_scanner));
    out.push(golden!(concat_memo_mutable_root_scanner));
    out.push(golden!(pin::scan_pinned_object_roots_mut));
    out.push(golden!(crate::buffer::pool::scan_pool_roots_mut));
    out.push(golden!(
        crate::string::trim_cache::scan_trim_cache_roots_mut
    ));
    out.push(golden!(
        crate::builtins::scan_console_log_singleton_roots_mut
    ));
    out.push(golden!(crate::builtins::scan_inspect_runs_mut));
    out.push(Golden::Hook);
    out.push(golden!(
        crate::weakref::scan_pending_finalization_jobs_roots_mut
    ));
    out.push(golden!(crate::weakref::scan_weak_holders_roots_mut));
    out.push(golden!(crate::string::scan_property_atoms));
    out.push(golden!(ephemeron::scan_ephemeron_seeds_roots_mut));
    out.push(golden!(
        crate::node_submodules::scan_node_submodule_singleton_roots_mut
    ));
    out.push(golden!(crate::promise::scan_iter_result_root_mut));
    out.push(golden!(crate::promise::scan_async_step_thunk_cache_mut));
    out.push(golden!(crate::closure::scan_singleton_closure_roots_mut));
    out.push(golden!(
        crate::object::scan_native_callable_export_roots_mut
    ));
    out.push(golden!(crate::object::scan_class_capture_value_roots_mut));
    out.push(golden!(crate::object::scan_class_env_roots_mut));
    out.push(golden!(crate::node_vm::scan_vm_roots_mut));
    out.push(Golden::Hook);
    out.push(golden!(crate::tls::scan_tls_roots_mut));
    out.push(golden!(crate::process::scan_process_finalization_roots_mut));
    out.push(golden!(
        crate::process::scan_process_module_loader_roots_mut
    ));
    out.push(golden!(crate::process::scan_process_env_cache_roots_mut));
    out.push(golden!(
        crate::process::argv_once::scan_process_argv_roots_mut
    ));
    out.push(golden!(crate::process::scan_permission_cache_roots_mut));
    out.push(Golden::Hook);
    out.push(golden!(crate::object::scan_error_constructor_root_mut));
    out.push(golden!(crate::tty::scan_tty_resize_callback_root_mut));
    out.push(golden!(crate::frame::scan_frame_callback_roots_mut));
    out.push(golden!(crate::tui::input::scan_tui_input_handler_root_mut));
    out.push(golden!(crate::object::scan_current_new_target_root_mut));
    out.push(golden!(
        crate::object::scan_accessor_receiver_override_root_mut
    ));
    out.push(golden!(crate::object::scan_pending_fetch_signal_root_mut));
    out.push(golden!(crate::promise::scan_unhandled_rejection_roots_mut));
    out.push(Golden::Hook);
    #[cfg(feature = "full")]
    out.push(golden!(crate::plugin::scan_plugin_roots_mut));
    out.push(golden!(
        crate::geisterhand_registry::scan_geisterhand_roots_mut
    ));
    out.push(golden!(
        crate::ui_text_registry::scan_ui_text_registry_roots_mut
    ));
    out.push(golden!(crate::tools::scan_tool_roots_mut));
    out.push(golden_budgeted!(
        crate::tui::hooks::scan_hook_slot_roots_mut,
        crate::tui::hooks::scan_hook_slot_roots_mut_step,
        crate::tui::hooks::new_hook_slot_root_scan_state,
        MutableRootScannerSource::RuntimeMutableScanner
    ));
    out.push(golden_budgeted!(
        crate::tui::state::scan_state_slot_roots_mut,
        crate::tui::state::scan_state_slot_roots_mut_step,
        crate::tui::state::new_state_slot_root_scan_state,
        MutableRootScannerSource::RuntimeMutableScanner
    ));
    #[cfg(feature = "ohos-napi")]
    out.push(golden!(
        crate::arkts_callbacks::arkts_callbacks_root_scanner_mut
    ));
    out
}

fn same_entry(a: &MutableRootScannerEntry, b: &MutableRootScannerEntry) -> bool {
    a.name == b.name
        && std::ptr::fn_addr_eq(a.scanner, b.scanner)
        && a.source == b.source
        && match (a.budgeted_scanner, b.budgeted_scanner) {
            (None, None) => true,
            (Some(x), Some(y)) => std::ptr::fn_addr_eq(x, y),
            _ => false,
        }
        && match (a.budgeted_state_factory, b.budgeted_state_factory) {
            (None, None) => true,
            (Some(x), Some(y)) => std::ptr::fn_addr_eq(x, y),
            _ => false,
        }
}

/// Compare a table and its hook boundaries with the golden registrations.
fn check_table(
    golden: &[Golden],
    table: &[MutableRootScannerEntry],
    hooks: &[usize],
) -> Result<(), String> {
    let mut entries = 0usize;
    let mut hook = 0usize;
    for item in golden {
        match item {
            Golden::Hook => {
                if hooks.get(hook) != Some(&entries) {
                    return Err(format!(
                        "hook group {} sits after {entries} entries, table boundary {:?}",
                        hook + 1,
                        hooks.get(hook)
                    ));
                }
                hook += 1;
            }
            Golden::Entry(expected) => {
                let Some(actual) = table.get(entries) else {
                    return Err(format!("table ends before {}", expected.name));
                };
                if !same_entry(expected, actual) {
                    return Err(format!(
                        "entry {entries}: expected {}, table has {}",
                        expected.name, actual.name
                    ));
                }
                entries += 1;
            }
        }
    }
    if hook != hooks.len() {
        return Err(format!(
            "{} hook boundaries, golden has {hook}",
            hooks.len()
        ));
    }
    if entries != table.len() {
        return Err(format!(
            "table has {} entries, golden {entries}",
            table.len()
        ));
    }
    Ok(())
}

const HOOKS: [usize; 7] = [H1, H2, H3, H4, H5, H6, H7];

#[test]
fn runtime_table_is_the_pre_table_registration_list() {
    assert_eq!(RUNTIME_ROOT_SCANNERS.len(), RUNTIME_ROOT_SCANNER_COUNT);
    check_table(&golden_registrations(), &RUNTIME_ROOT_SCANNERS, &HOOKS).unwrap();
}

/// Sabotage twin: the comparison catches a scanner dropped from the table, two
/// scanners swapped, and a boundary moved.
#[test]
fn dropped_or_moved_scanner_is_caught() {
    let golden = golden_registrations();
    for dropped in [0, H1, RUNTIME_ROOT_SCANNER_COUNT - 1] {
        let mut table = RUNTIME_ROOT_SCANNERS.to_vec();
        table.remove(dropped);
        let mut hooks = HOOKS;
        for hook in &mut hooks {
            if *hook > dropped {
                *hook -= 1;
            }
        }
        assert!(
            check_table(&golden, &table, &hooks).is_err(),
            "drop {dropped}"
        );
    }
    let mut swapped = RUNTIME_ROOT_SCANNERS.to_vec();
    swapped.swap(2, 3);
    assert!(check_table(&golden, &swapped, &HOOKS).is_err());
    let mut moved = HOOKS;
    moved[3] += 1;
    assert!(check_table(&golden, &RUNTIME_ROOT_SCANNERS, &moved).is_err());
}

/// A fresh thread's `gc_init` gives the collector the table, with any
/// conditional registration between its old neighbours: the merged list read
/// back equals the golden order with each present hook scanner at its group.
#[test]
fn gc_init_on_a_fresh_thread_visits_the_golden_order() {
    std::thread::spawn(|| {
        assert!(!crate::gc::thread_gc_initialized());
        crate::gc::gc_init();
        MUTABLE_ROOT_SCANNERS.with(|scanners| {
            let scanners = scanners.borrow();
            assert_eq!(scanners.runtime_len(), RUNTIME_ROOT_SCANNER_COUNT);
            let golden = golden_registrations();
            let mut merged = scanners.iter();
            let mut hook = 0usize;
            let dynamic: Vec<(usize, &MutableRootScannerEntry)> =
                scanners.dynamic_entries().collect();
            // Registrations made before gc_init's first install (slot 0).
            for (slot, entry) in &dynamic {
                if *slot == 0 {
                    assert!(same_entry(entry, merged.next().unwrap()));
                }
            }
            for item in &golden {
                match item {
                    Golden::Hook => {
                        // Every scanner registered at this group's point.
                        for (slot, entry) in &dynamic {
                            if *slot == HOOKS[hook] {
                                assert!(same_entry(entry, merged.next().unwrap()));
                            }
                        }
                        hook += 1;
                    }
                    Golden::Entry(expected) => {
                        let actual = merged.next().expect("merged list ends early");
                        assert!(
                            same_entry(expected, actual),
                            "{} vs {}",
                            expected.name,
                            actual.name
                        );
                    }
                }
            }
            // Only registrations after gc_init's last group may follow.
            for (slot, entry) in &dynamic {
                if *slot == RUNTIME_ROOT_SCANNER_COUNT {
                    assert!(same_entry(entry, merged.next().unwrap()));
                }
            }
            assert!(merged.next().is_none());
            assert_eq!(scanners.len(), scanners.to_vec().len());
        });
    })
    .join()
    .unwrap();
}

fn fake(name: &'static str) -> MutableRootScannerEntry {
    MutableRootScannerEntry {
        scanner: |_| {},
        source: MutableRootScannerSource::RuntimeMutableScanner,
        budgeted_scanner: None,
        budgeted_state_factory: None,
        name,
    }
}

/// Merge order, `get`, `len`, `to_vec` and `truncate` agree with a plain
/// vector built by pushing in the same order.
#[test]
fn merged_list_matches_push_order() {
    let mut list = MutableRootScannerList::new();
    let mut plain: Vec<&'static str> = Vec::new();
    list.push(fake("before"));
    plain.push("before");
    let table = &RUNTIME_ROOT_SCANNERS;
    list.install_runtime_through(table, H1);
    plain.extend(table[..H1].iter().map(|e| e.name));
    list.push(fake("hook1a"));
    list.push(fake("hook1b"));
    plain.extend(["hook1a", "hook1b"]);
    list.install_runtime_through(table, H3);
    plain.extend(table[H1..H3].iter().map(|e| e.name));
    list.push(fake("hook3"));
    plain.push("hook3");
    list.install_runtime_through(table, RUNTIME_ROOT_SCANNER_COUNT);
    plain.extend(table[H3..].iter().map(|e| e.name));
    list.push(fake("late"));
    plain.push("late");
    let names = |list: &MutableRootScannerList| list.iter().map(|e| e.name).collect::<Vec<_>>();
    assert_eq!(names(&list), plain);
    assert_eq!(list.len(), plain.len());
    assert_eq!(
        list.to_vec().iter().map(|e| e.name).collect::<Vec<_>>(),
        plain
    );
    for (index, name) in plain.iter().enumerate() {
        assert_eq!(list.get(index).map(|e| e.name), Some(*name), "get({index})");
    }
    assert!(list.get(plain.len()).is_none());
    for cut in [plain.len() - 1, H3 + 4, H3 + 3, H1 + 2, 1, 0] {
        let mut cut_list = list.clone();
        cut_list.truncate(cut);
        assert_eq!(names(&cut_list), plain[..cut], "truncate({cut})");
        cut_list.push(fake("again"));
        assert_eq!(cut_list.iter().last().map(|e| e.name), Some("again"));
    }
    // A taken (default) list is empty: the GC test guard's starting point.
    let taken = std::mem::take(&mut list);
    assert!(list.is_empty() && list.iter().next().is_none());
    assert_eq!(names(&taken), plain);
}
