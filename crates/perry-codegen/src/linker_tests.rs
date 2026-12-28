//! Clang discovery, version preflight, compile-plan shaping, and temp-path
//! naming — the unit-test half of `linker.rs`.
//!
//! Split out for the 2,000-line file cap, not because it is a different
//! subject; `use super::*` gives it the same view of the module as before.

use super::*;

fn version_block(target_line: &str) -> String {
    format!("clang version 18.0.0\n{}\nThread model: posix", target_line)
}

#[test]
fn parses_common_clang_version_banners() {
    assert_eq!(
        parse_clang_major_version("Ubuntu clang version 14.0.0-1ubuntu1.1"),
        Some(14)
    );
    assert_eq!(
        parse_clang_major_version("Apple clang version 17.0.0 (clang-1700.0.13.5)"),
        Some(17)
    );
    assert_eq!(
        parse_clang_major_version("Debian clang version 18.1.8\nTarget: x86_64-linux-gnu"),
        Some(18)
    );
    assert_eq!(parse_clang_major_version("not a clang banner"), None);
}

#[test]
fn version_banner_on_stderr_wins_over_stdout_wrapper_noise() {
    let selected = select_clang_version_output(
        "wrapper: selecting system toolchain",
        "Ubuntu clang version 14.0.0-1ubuntu1.1",
    );
    assert_eq!(
        selected.as_deref(),
        Some("Ubuntu clang version 14.0.0-1ubuntu1.1")
    );
    assert_eq!(
        select_clang_version_output("clang version 18.1.8", "warning").as_deref(),
        Some("clang version 18.1.8")
    );
}

#[test]
fn prefers_supported_versioned_clang_over_old_path_default() {
    let candidates = vec![
        PathBuf::from("/usr/bin/clang"),
        PathBuf::from("/usr/bin/clang-18"),
        PathBuf::from("/usr/bin/clang-15"),
    ];
    let selected =
        select_clang_candidate_with(candidates, |path| match path.file_name()?.to_str()? {
            "clang" => Some(14),
            "clang-18" => Some(18),
            "clang-15" => Some(15),
            _ => None,
        });
    assert_eq!(selected, Some(PathBuf::from("/usr/bin/clang-18")));
}

#[test]
fn retains_first_candidate_to_report_an_old_only_install() {
    let candidates = vec![
        PathBuf::from("/usr/bin/clang"),
        PathBuf::from("/usr/bin/clang-14"),
    ];
    let selected = select_clang_candidate_with(candidates, |_| Some(14));
    assert_eq!(selected, Some(PathBuf::from("/usr/bin/clang")));
}

#[test]
fn old_clang_preflight_explains_the_opaque_pointer_requirement() {
    let error = ensure_supported_clang_major(Path::new("/usr/bin/clang"), Some(14))
        .expect_err("clang 14 must be rejected");
    let message = error.to_string();
    assert!(message.contains("too old (14 < 15)"));
    assert!(message.contains("opaque-pointer LLVM IR"));
    assert!(message.contains("PERRY_LLVM_CLANG"));
    assert!(ensure_supported_clang_major(Path::new("/usr/bin/clang-15"), Some(15)).is_ok());
    assert!(ensure_supported_clang_major(Path::new("/toolchain-wrapper"), None).is_ok());
}

#[test]
fn hint_for_mingw_clang_on_windows_targets_msvc() {
    // Only the host-is-windows arm fires this hint. The build matrix runs
    // these tests on every host, so we gate the assertion on cfg(windows).
    // On non-Windows hosts the function falls through to the generic
    // PERRY_LLVM_CLANG suggestion — also asserted below.
    let v = version_block("Target: x86_64-w64-windows-gnu");
    let hint = build_clang_failure_hint(
        "lld-link: error: undefined symbol: __main",
        &v,
        "x86_64-pc-windows-msvc",
    );
    if cfg!(target_os = "windows") {
        assert!(
            hint.contains("MinGW/GNU"),
            "expected MinGW hint, got: {}",
            hint
        );
        assert!(hint.contains("winget install LLVM.LLVM"));
        assert!(hint.contains("PERRY_LLVM_CLANG"));
    } else {
        assert!(hint.contains("PERRY_LLVM_CLANG"));
    }
}

#[test]
fn hint_for_override_module_target_triple_warning() {
    let v = version_block("Target: x86_64-pc-linux-gnu");
    let hint = build_clang_failure_hint(
        "warning: overriding the module target triple with x86_64-pc-linux-gnu",
        &v,
        "x86_64-unknown-linux-gnu",
    );
    // On non-Windows hosts the override-warning branch should win.
    if !cfg!(target_os = "windows") {
        assert!(
            hint.contains("overriding the module target triple"),
            "expected override hint, got: {}",
            hint
        );
    }
}

#[test]
fn hint_for_missing_library_message() {
    let v = version_block("Target: aarch64-apple-darwin23.0.0");
    let hint = build_clang_failure_hint(
        "ld: library not found for -lSystem",
        &v,
        "arm64-apple-macosx15.0.0",
    );
    assert!(
        hint.contains("library") || hint.contains("PERRY_LLVM_CLANG"),
        "got: {}",
        hint
    );
}

#[test]
fn hint_falls_back_when_no_pattern_matches() {
    let v = version_block("Target: aarch64-apple-darwin23.0.0");
    let hint = build_clang_failure_hint(
        "(some unrelated clang stderr)",
        &v,
        "arm64-apple-macosx15.0.0",
    );
    assert!(
        hint.contains("PERRY_LLVM_CLANG"),
        "fallback hint should mention PERRY_LLVM_CLANG; got: {}",
        hint
    );
    assert!(hint.contains("arm64-apple-macosx15.0.0"));
}

#[test]
fn compile_plan_records_effective_target_and_native_tuning() {
    let plan = build_clang_compile_plan(
        PathBuf::from("clang"),
        PathBuf::from("/tmp/input.ll"),
        PathBuf::from("/tmp/output.o"),
        None,
        false,
        false,
    );
    assert!(plan.clang_args.contains(&"-fno-math-errno".to_string()));
    // Both backends read the plan: the in-process one applies its `-mllvm`
    // options process-wide (`inprocess::global_init`). Perry links LLVM 23,
    // whose LoopUnroll joins parallel subtraction accumulators correctly
    // (llvm/llvm-project#210957), so the LLVM 22 workaround that turned the
    // transform off must not come back: it costs about 40% on integer
    // reduction loops.
    for args in [&plan.clang_args, &plan.analysis_clang_args] {
        assert!(
            !args
                .iter()
                .any(|a| a.starts_with("-unroll-add-parallel-reductions")),
            "{args:?}"
        );
    }
    // Native compilation defaults to size-optimized -Os (see
    // `size_optimization_requested`); `PERRY_LL_SIZE_OPT=0` restores -O3.
    assert!(plan.clang_args.contains(&"-Os".to_string()));
    assert!(plan.clang_args.contains(&"-target".to_string()));
    assert!(plan.analysis_clang_args.contains(&"-target".to_string()));
    // The default is the effective triple's fixed baseline, never the build
    // machine's CPU.
    let expected = baseline_cpu_for_target(&plan.effective_target).map(|cpu| {
        if plan.effective_target.starts_with("x86_64") {
            format!("-march={cpu}")
        } else {
            format!("-mcpu={cpu}")
        }
    });
    assert!(
        !plan
            .clang_args
            .iter()
            .any(|arg| arg == "-march=native" || arg == "-mcpu=native")
    );
    assert_eq!(plan.native_tuning_arg, expected);
    assert!(!plan.effective_target.is_empty());
}

#[test]
fn compile_plan_defaults_to_os() {
    // Module size is deliberately absent from the compile plan: Perry's
    // runtime optimization contract does not change for large generated IR.
    // Scalability is handled by codegen-unit partitioning and structured
    // outlining before LLVM sees the function bodies.
    //
    // The default optimization level is `-Os`: measured on the quiet bench mini,
    // `-Os` costs no runtime speed on the benchmark corpus while materially
    // shrinking dense generated bundles. `PERRY_LL_SIZE_OPT=0` restores `-O3`.
    let plan = build_clang_compile_plan(
        PathBuf::from("clang"),
        PathBuf::from("/tmp/input.ll"),
        PathBuf::from("/tmp/output.o"),
        None,
        false,
        false,
    );
    assert!(plan.clang_args.contains(&"-Os".to_string()));
    assert!(!plan.clang_args.contains(&"-O3".to_string()));
    assert!(!plan.clang_args.contains(&"-O0".to_string()));
}

#[test]
fn size_optimization_is_on_unless_explicitly_disabled() {
    // Unset means enabled — the default flipped once `-Os` was measured to cost
    // no runtime speed on the benchmark corpus.
    assert!(size_optimization_requested(None));
    for enabled in ["1", "true", "TRUE", " on ", "yes", "", "anything-else"] {
        assert!(size_optimization_requested(Some(enabled)), "{enabled}");
    }
    // Only an explicit negative restores `-O3`, for bisection or to buy back
    // compile time.
    for disabled in ["0", "false", "off", "no", "OFF", " 0 "] {
        assert!(!size_optimization_requested(Some(disabled)), "{disabled}");
    }
}

#[test]
fn explicit_application_opt_level_overrides_the_size_default() {
    for (spelling, expected) in [
        ("0", "-O0"),
        ("o0", "-O0"),
        ("1", "-O1"),
        ("O2", "-O2"),
        ("3", "-O3"),
        ("s", "-Os"),
        ("Oz", "-Oz"),
    ] {
        assert_eq!(application_opt_flag(Some(spelling), None), expected);
    }
    assert_eq!(application_opt_flag(Some("unknown"), None), "-Os");
    assert_eq!(application_opt_flag(Some("unknown"), Some("0")), "-O3");
}

#[test]
fn size_function_attributes_follow_the_same_policy_as_the_pass_pipeline() {
    for (explicit, size_opt, expected) in [
        (None, None, " optsize"),
        (None, Some("0"), ""),
        (Some("s"), Some("0"), " optsize"),
        (Some(" Os "), None, " optsize"),
        (Some("z"), None, " optsize minsize"),
        (Some("Oz"), Some("off"), " optsize minsize"),
        (Some("0"), None, ""),
        (Some("O1"), None, ""),
        (Some("2"), None, ""),
        (Some("O3"), None, ""),
        (Some("unknown"), None, " optsize"),
        (Some("unknown"), Some("0"), ""),
    ] {
        assert_eq!(
            size_function_attrs_for_opt_flag(application_opt_flag(explicit, size_opt)),
            expected,
            "explicit={explicit:?}, size_opt={size_opt:?}"
        );
    }
}

#[test]
fn compile_plan_explicit_target_gets_the_same_baseline_as_a_host_build() {
    let plan = build_clang_compile_plan(
        PathBuf::from("clang"),
        PathBuf::from("/tmp/input.ll"),
        PathBuf::from("/tmp/output.o"),
        Some("x86_64-unknown-linux-gnu"),
        false,
        false,
    );
    assert_eq!(plan.effective_target, "x86_64-unknown-linux-gnu");
    assert_eq!(plan.native_tuning_arg.as_deref(), Some("-march=x86-64-v3"));
    assert!(plan.clang_args.contains(&"-march=x86-64-v3".to_string()));
    assert!(
        plan.analysis_clang_args
            .contains(&"-march=x86-64-v3".to_string())
    );
    assert!(
        !plan
            .clang_args
            .iter()
            .any(|arg| arg == "-march=native" || arg == "-mcpu=native")
    );
}

#[test]
fn cpu_default_is_a_fixed_baseline_per_triple() {
    for (triple, expected) in [
        ("x86_64-unknown-linux-gnu", Some("-march=x86-64-v3")),
        ("x86_64-unknown-linux-musl", Some("-march=x86-64-v3")),
        ("x86_64-apple-darwin", Some("-march=x86-64-v3")),
        ("x86_64-apple-macosx14.0.0", Some("-march=x86-64-v3")),
        ("x86_64-pc-windows-msvc", Some("-march=x86-64-v3")),
        ("arm64-apple-macosx15.0.0", Some("-mcpu=apple-m1")),
        ("aarch64-apple-darwin", Some("-mcpu=apple-m1")),
        // The LLVM baseline: armv8-a on aarch64 Linux / Android, the SDK
        // default on iOS, the ABI baseline on x86-64 Android and HarmonyOS.
        ("aarch64-unknown-linux-gnu", None),
        ("aarch64-linux-android", None),
        ("arm64-apple-ios17.0", None),
        ("x86_64-apple-ios17.0-simulator", None),
        ("x86_64-linux-android", None),
        ("x86_64-unknown-linux-ohos", None),
        ("wasm32-wasip1", None),
    ] {
        assert_eq!(
            cpu_tuning_arg_for(None, triple).as_deref(),
            expected,
            "{triple}"
        );
    }
}

#[test]
fn cpu_tuning_explicit_cpu_spells_march_or_mcpu_by_target_arch() {
    // #6125: an explicit baseline applies to host AND cross builds, and
    // the flag spelling follows the effective target's architecture.
    assert_eq!(
        cpu_tuning_arg_for(Some("x86-64-v2"), "x86_64-unknown-linux-gnu").as_deref(),
        Some("-march=x86-64-v2")
    );
    assert_eq!(
        cpu_tuning_arg_for(Some("x86-64-v4"), "x86_64-unknown-linux-musl").as_deref(),
        Some("-march=x86-64-v4")
    );
    assert_eq!(
        cpu_tuning_arg_for(Some("apple-m2"), "arm64-apple-macosx15.0.0").as_deref(),
        Some("-mcpu=apple-m2")
    );
}

#[test]
fn cpu_tuning_generic_drops_the_baseline() {
    for off in ["generic", "off", "none", "0", "false"] {
        assert_eq!(
            cpu_tuning_arg_for(Some(off), "x86_64-apple-darwin"),
            None,
            "'{off}' should disable tuning"
        );
    }
    // Whitespace / empty values fall back to the default.
    assert_eq!(
        cpu_tuning_arg_for(Some("  "), "x86_64-apple-darwin").as_deref(),
        Some("-march=x86-64-v3")
    );
}

#[test]
fn cpu_tuning_native_is_an_explicit_opt_in() {
    assert_eq!(
        cpu_tuning_arg_for(Some("native"), "x86_64-unknown-linux-gnu").as_deref(),
        Some("-march=native")
    );
    assert_eq!(
        cpu_tuning_arg_for(Some("native"), "aarch64-unknown-linux-gnu").as_deref(),
        Some("-mcpu=native")
    );
}

#[test]
fn compile_plan_metadata_json_contains_object_source() {
    let temp = env::temp_dir().join(format!(
        "perry_compile_plan_test_{}_{}.json",
        std::process::id(),
        TEMP_NONCE_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let plan = build_clang_compile_plan(
        PathBuf::from("clang"),
        PathBuf::from("/tmp/input.ll"),
        PathBuf::from("/tmp/output.o"),
        Some("x86_64-unknown-linux-gnu"),
        false,
        false,
    );
    write_compile_plan_metadata(&plan, &temp).unwrap();
    let text = fs::read_to_string(&temp).unwrap();
    let _ = fs::remove_file(&temp);
    assert!(text.contains("\"clang_path\": \"clang\""));
    assert!(text.contains("\"effective_target\": \"x86_64-unknown-linux-gnu\""));
    assert!(text.contains("\"object_path\": \"/tmp/output.o\""));
    assert!(text.contains("\"stderr_remarks_path\": \"/tmp/output.o.clang-stderr\""));
}

#[test]
fn temp_nonce_counter_is_unique_across_concurrent_calls() {
    // Regression test for #509: two rayon workers calling
    // `compile_ll_to_object` concurrently must NOT generate the same
    // **output** temp-file path. The counter is mixed into the `.o`
    // basename (the `.ll` is content-addressed — see #7131).
    use std::collections::HashSet;
    use std::thread;

    let mut handles = Vec::new();
    for _ in 0..16 {
        handles.push(thread::spawn(|| {
            let mut local: Vec<u64> = Vec::with_capacity(16);
            for _ in 0..16 {
                local.push(TEMP_NONCE_COUNTER.fetch_add(1, Ordering::Relaxed));
            }
            local
        }));
    }
    let mut all: Vec<u64> = Vec::with_capacity(256);
    for h in handles {
        all.extend(h.join().unwrap());
    }
    let unique: HashSet<u64> = all.iter().copied().collect();
    assert_eq!(
        unique.len(),
        all.len(),
        "TEMP_NONCE_COUNTER produced duplicate values: total={}, unique={}",
        all.len(),
        unique.len(),
    );
}

#[test]
fn ll_temp_basename_is_content_addressed_not_clocked() {
    // #7131: two calls with identical IR must produce the same `.ll`
    // basename (so clang embeds a deterministic source path). The `.o`
    // basename still differs via the counter.
    let tmp = env::temp_dir();
    let ir = "define void @f() {\n  ret void\n}\n";
    let (a, _, _) = llvm_temp_paths(&tmp, ir);
    let (b, _, _) = llvm_temp_paths(&tmp, ir);
    let (ll_a, obj_a) = (&a.ll_path, &a.obj_path);
    let (ll_b, obj_b) = (&b.ll_path, &b.obj_path);
    assert_eq!(
        ll_a.file_name(),
        ll_b.file_name(),
        "same IR must share the content-addressed .ll basename"
    );
    assert_ne!(
        obj_a.file_name(),
        obj_b.file_name(),
        ".o basenames must stay unique across calls (#509)"
    );
    // Different IR → different .ll basename.
    let (c, _, _) = llvm_temp_paths(&tmp, "define void @g() {\n  ret void\n}\n");
    assert_ne!(ll_a.file_name(), c.ll_path.file_name());
    // No pid / wall-clock digits of variable width — only hex hash.
    let name = ll_a.file_name().unwrap().to_string_lossy();
    assert!(
        name.starts_with("perry_llvm_") && name.ends_with(".ll"),
        "unexpected .ll name: {name}"
    );
    let hex = name
        .trim_start_matches("perry_llvm_")
        .trim_end_matches(".ll");
    assert_eq!(hex.len(), 16, "hash must be 16 lowercase hex digits: {hex}");
    assert!(
        hex.chars().all(|c| c.is_ascii_hexdigit()),
        "hash must be hex: {hex}"
    );
}

#[test]
fn object_temp_name_is_unique_across_processes_but_ll_is_not() {
    // The `.o` name must carry the pid: two `perry` processes compiling identical IR would
    // otherwise agree on the object path, and `compile_ll_to_object` deletes the object
    // after reading it, so they would delete each other's (#7135):
    //   Failed to read clang output at …/perry_llvm_<hash>_0.o
    // Both processes start TEMP_NONCE_COUNTER at 0, so the counter cannot
    // separate them; only the pid can.
    let tmp = env::temp_dir();
    let ir = "define void @f() {\n  ret void\n}\n";

    // Same IR, same counter, DIFFERENT process.
    let p1 = llvm_temp_paths_for(&tmp, ir, 1111, 0);
    let p2 = llvm_temp_paths_for(&tmp, ir, 2222, 0);
    let (ll_p1, obj_p1) = (&p1.ll_path, &p1.obj_path);
    let (ll_p2, obj_p2) = (&p2.ll_path, &p2.obj_path);
    assert_eq!(
        ll_p1.file_name(),
        ll_p2.file_name(),
        "the .ll is what clang records into the object; it must stay a pure \
         function of the IR across processes (#7131)"
    );
    assert_ne!(
        obj_p1.file_name(),
        obj_p2.file_name(),
        "two processes with identical IR must NOT share an object path — \
         they delete it out from under each other (#509 across processes)"
    );

    // Same process, different call: the counter still has to separate
    // in-process rayon workers.
    let c0 = llvm_temp_paths_for(&tmp, ir, 1111, 0);
    let c1 = llvm_temp_paths_for(&tmp, ir, 1111, 1);
    assert_ne!(c0.obj_path.file_name(), c1.obj_path.file_name());

    // The atomic-write staging name needs the same separation: both
    // processes reach it with the same hash and the same counter, and
    // `File::create` truncates.
    assert_ne!(
        ll_staging_path(ll_p1, 1111, 0).file_name(),
        ll_staging_path(ll_p1, 2222, 0).file_name(),
        "staging .tmp name must be per-process"
    );
    assert_ne!(
        ll_staging_path(ll_p1, 1111, 0).file_name(),
        ll_staging_path(ll_p1, 1111, 1).file_name(),
        "staging .tmp name must be per-call"
    );

    // …and the staging file must never be mistaken for the real `.ll`.
    assert_ne!(
        ll_staging_path(ll_p1, 1111, 0).file_name(),
        ll_p1.file_name()
    );
}

#[test]
fn ll_content_hash_is_stable_for_fixed_input() {
    // Pin the FNV-1a value so a future hash swap is intentional.
    assert_eq!(ll_content_hash(""), 0xcbf2_9ce4_8422_2325);
    assert_eq!(ll_content_hash("a"), 0xaf63_dc4c_8601_ec8c);
}

#[test]
fn rs4gc_refuses_wineh_funclet_modules_before_the_pass_runs() {
    // #7354: rewrite-statepoints-for-gc crashes (0xC0000005) on WinEH funclet
    // pads — reproduced from an eight-line module with one `invoke` unwinding
    // to a `catchswitch`. The refusal must fire on the funclet instructions...
    let funclets = "\
        pad:\n  %cs = catchswitch within none [label %catch] unwind to caller\n\
        catch:\n  %cp = catchpad within %cs [ptr @filter]\n";
    let refusal = rs4gc_funclet_refusal(funclets).expect("funclet module must be refused");
    assert!(refusal.contains("funclet"), "{refusal}");
    assert!(refusal.contains("#7354"), "{refusal}");
    assert!(
        rs4gc_funclet_refusal("  %cp = cleanuppad within none []\n").is_some(),
        "cleanup funclets take the same crash path"
    );

    // ...and must NOT fire on the Itanium EH shape RS4GC supports, nor on a
    // user string literal that merely names the opcode.
    assert!(rs4gc_funclet_refusal("  %lp = landingpad { ptr, i32 } cleanup\n").is_none());
    assert!(
        rs4gc_funclet_refusal("@str = constant [10 x i8] c\"catchpad!\00\"\n").is_none(),
        "a string literal naming the opcode is not a funclet"
    );
}
