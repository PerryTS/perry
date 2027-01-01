use super::*;

fn unit(prefix: &str, refs: &[(&str, &[&str])]) -> Unit {
    Unit {
        prefix: prefix.into(),
        refs: refs
            .iter()
            .map(|(s, r)| (s.to_string(), r.iter().map(|x| x.to_string()).collect()))
            .collect(),
        ..Unit::default()
    }
}

/// The runtime's own declarations (and LLVM intrinsics) decide; nothing else
/// is allowed.
fn declared(s: &str) -> Option<Class> {
    super::declared(s)
}

fn verdict<'a>(v: &'a [Verdict], p: &str) -> &'a Verdict {
    v.iter().find(|v| v.prefix == p).unwrap()
}

#[test]
fn a_module_reaching_only_declared_entries_is_a_candidate() {
    let a = unit(
        "a",
        &[
            (
                "a__init_body",
                &["js_set_alloc", "a_helper", "perry_global_a__1"],
            ),
            ("a_helper", &["js_set_add", "js_array_alloc"]),
            ("perry_global_a__1", &[]),
        ],
    );
    let v = solve(std::slice::from_ref(&a), &declared);
    assert!(verdict(&v, "a").candidate, "{v:?}");
    assert_eq!(a.module_globals(), ["perry_global_a__1"]);
}

#[test]
fn math_random_date_and_process_env_trip() {
    for host in [
        "js_math_random",
        "js_date_now",
        "js_date_new",
        "js_process_env_get",
    ] {
        assert!(declared(host).is_none(), "{host} must not be declared");
        let a = unit("a", &[("a__init_body", &["a_f"]), ("a_f", &[host])]);
        let v = solve(&[a], &declared);
        let a = verdict(&v, "a");
        assert!(!a.candidate);
        assert_eq!(a.reason, format!("trip:{host}"));
    }
}

#[test]
fn an_impure_import_disqualifies() {
    let dep = unit(
        "dep",
        &[("dep__init_body", &["js_date_now"]), ("dep__init", &[])],
    );
    let user = unit(
        "user",
        &[
            ("user__init_body", &["js_array_alloc"]),
            ("user__init_evaluate", &["dep__init", "user__init"]),
            ("user__init", &[]),
        ],
    );
    let v = solve(&[dep, user], &declared);
    assert_eq!(verdict(&v, "dep").reason, "trip:js_date_now");
    let user = verdict(&v, "user");
    assert!(!user.candidate);
    assert_eq!(user.reason, "dep:dep");
    assert_eq!(user.deps, ["dep"]);
}

#[test]
fn a_pure_import_keeps_the_candidate_and_its_init_is_not_followed() {
    let dep = unit(
        "dep",
        &[
            ("dep__init_body", &["js_set_alloc"]),
            ("dep__init", &["js_date_now"]),
        ],
    );
    let user = unit(
        "user",
        &[
            ("user__init_body", &["dep__init", "dep_f"]),
            ("user__init_evaluate", &["dep__init"]),
        ],
    );
    let dep_f = unit("dep2", &[("dep_f", &["js_eq"])]);
    let v = solve(&[dep, user, dep_f], &declared);
    assert!(verdict(&v, "user").candidate, "{v:?}");
}

#[test]
fn a_class_disqualifies() {
    let mut a = unit("a", &[("a__init_body", &["js_array_alloc"])]);
    a.has_classes = true;
    let v = solve(&[a], &declared);
    assert_eq!(verdict(&v, "a").reason, "class");
}

#[test]
fn a_class_entry_trips_even_without_the_hir_flag() {
    let a = unit("a", &[("a__init_body", &["js_class_new_instance"])]);
    let v = solve(&[a], &declared);
    assert!(verdict(&v, "a").reason.starts_with("trip:"));
}

#[test]
fn an_undeclared_entry_reached_through_a_closure_info_trips() {
    // `fn$info` global -> its body: the body's entries count.
    let a = unit(
        "a",
        &[
            (
                "a__init_body",
                &[
                    "js_closure_alloc_singleton",
                    "a_cb$info",
                    "js_closure_call1",
                ],
            ),
            ("a_cb$info", &["a_cb"]),
            ("a_cb", &["js_fs_read_file_sync"]),
        ],
    );
    let v = solve(&[a], &declared);
    assert_eq!(verdict(&v, "a").reason, "trip:js_fs_read_file_sync");
}

#[test]
fn every_reached_entry_is_declared_or_the_module_trips() {
    let a = unit(
        "a",
        &[(
            "a__init_body",
            &["js_set_add", "js_array_alloc", "js_os_platform", "js_eq"],
        )],
    );
    let v = solve(&[a], &declared);
    let a = verdict(&v, "a");
    for e in &a.entries {
        assert!(
            declared(e).is_some() || a.reason.contains(e.as_str()),
            "{e} neither declared nor tripped"
        );
    }
    assert!(!a.candidate);
}

#[test]
fn the_entry_is_not_a_candidate_and_a_deferred_module_is() {
    let mut e = unit("e", &[("e__init_body", &[])]);
    e.entry = true;
    e.init_order = vec!["b".into(), "a".into()];
    let mut d = unit("d", &[("d__init_body", &[])]);
    d.deferred = true;
    let a = unit("a", &[("a__init_body", &[])]);
    let b = unit("b", &[("b__init_body", &[])]);
    let units = [e, d, a, b];
    let v = solve(&units, &declared);
    assert_eq!(verdict(&v, "e").reason, "entry");
    assert!(verdict(&v, "d").candidate, "{v:?}");
    assert_eq!(ordered(&units, &v), ["b", "a", "d"]);
}

#[test]
fn the_runner_calls_inits_in_order_and_names_every_root() {
    let a = unit(
        "a",
        &[
            ("a__init_body", &[]),
            ("perry_global_a__3", &[]),
            ("perry_global_a__1", &[]),
        ],
    );
    let b = unit(
        "b",
        &[
            ("b__init_body", &[]),
            ("perry_global_b__2", &[]),
            ("perry_global_b__2x", &[]),
        ],
    );
    let ll = runner_ll(&[a, b], &["b".into(), "a".into()]);
    let bi = ll
        .find("call void @js_cteval_run(ptr @b__init, ptr @perry_cteval_mod_0, i64 1)")
        .unwrap();
    let ai = ll
        .find("call void @js_cteval_run(ptr @a__init, ptr @perry_cteval_mod_1, i64 1)")
        .unwrap();
    assert!(bi < ai, "{ll}");
    assert!(
        ll.contains(
            "[3 x ptr] [ptr @perry_global_b__2, ptr @perry_global_a__1, ptr @perry_global_a__3]"
        ),
        "{ll}"
    );
    assert!(
        ll.contains("call void @js_cteval_cut(ptr @perry_cteval_roots, i64 3"),
        "{ll}"
    );
    assert!(ll.contains("b\\09perry_global_b__2\\0A"), "{ll}");
}

#[test]
fn llvm_intrinsics_are_pure_and_dispatch_is_gated_at_run_time() {
    let a = unit(
        "a",
        &[(
            "a__init_body",
            &[
                "llvm.threadlocal.address.p0",
                "llvm.memcpy.p0.p0.i64",
                "memset",
            ],
        )],
    );
    assert!(verdict(&solve(&[a], &declared), "a").candidate);
    // A dispatch entry is allowed: the runner link wraps it with the gate.
    assert_eq!(
        declared("js_native_call_method_by_id"),
        Some(Class::Dispatch)
    );
    assert!(dispatch_entries().contains(&"js_native_call_method_by_id"));
    let b = unit("b", &[("b__init_body", &["js_native_call_method_by_id"])]);
    assert!(verdict(&solve(&[b], &declared), "b").candidate);
    // Entries that run getters with no gate stay undeclared.
    let c = unit("c", &[("c__init_body", &["js_object_get_field_slow"])]);
    assert_eq!(
        verdict(&solve(&[c], &declared), "c").reason,
        "trip:js_object_get_field_slow"
    );
}

#[test]
fn the_runner_declares_the_pure_builtins_to_the_gate() {
    let pure = pure_builtins();
    for b in [
        "Array.prototype.push",
        "Set.prototype.add",
        "%TypedArray%.prototype.fill",
    ] {
        assert!(pure.contains(&b), "{pure:?}");
    }
    let infos = pure_builtin_infos();
    assert_eq!(infos.len(), pure.len());
    assert!(
        infos.iter().all(|i| i.starts_with("perry_fn_info_")),
        "{infos:?}"
    );
    let a = unit("a", &[("a__init_body", &[]), ("perry_global_a__1", &[])]);
    let ll = runner_ll(&[a], &["a".into()]);
    assert!(ll.contains(&format!("[{} x ptr]", infos.len())), "{ll}");
    let d = ll
        .find("call void @js_cteval_declare(ptr @perry_cteval_pure")
        .unwrap();
    assert!(d < ll.find("call void @js_cteval_run(").unwrap(), "{ll}");
}

#[test]
fn compiler_data_is_static_and_runtime_data_trips() {
    let mut a = unit(
        "a",
        &[(
            "a__init_body",
            &["perry_class_keys_packed_a__0", "js_runtime_table"],
        )],
    );
    a.data = vec![
        "perry_class_keys_packed_a__0".into(),
        "js_runtime_table".into(),
    ];
    assert_eq!(
        verdict(&solve(&[a], &declared), "a").reason,
        "trip:js_runtime_table"
    );
}

/// An inline birth names the class states of the page heap, its refill entry
/// and the runtime birth behind them (`expr::inline_birth`): a module that
/// allocates inline stays a candidate.
#[test]
fn an_inline_birth_is_declared() {
    for s in [
        "PERRY_PHEAP_STATES",
        "js_pheap_refill",
        "PERRY_INLINE_ARENA_STATE",
        "js_inline_arena_slow_alloc",
    ] {
        assert_eq!(declared(s), Some(Class::Pure), "{s}");
    }
}
