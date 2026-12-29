//! Process-wide diagnostic and reporting knobs a compile sets before anything
//! is collected: verification, source remapping, debug symbols, function
//! order, traces and the optimization and statepoint reports.

use super::*;

/// Diagnostic and reporting knobs the rest of the compile reads.
pub(super) struct SessionKnobs {
    pub(super) typed_feedback: Option<perry_codegen::typed_feedback_profile::Session>,
    pub(super) _source_remap: Option<perry_hir::source_remap::SourceRemapGuard>,
    pub(super) _unit_objects: Option<perry_codegen::debug_units::RetainUnitObjects>,
    pub(super) trace_hir: bool,
    pub(super) opt_report_format: Option<OptReportFormat>,
    pub(super) statepoint_report_format: Option<StatepointReportFormat>,
}

pub(super) fn configure(
    args: &mut CompileArgs,
    format: OutputFormat,
    verbose: u8,
) -> Result<SessionKnobs> {
    // Every field is written: `perry dev` compiles again in this process.
    perry_hir::compile_settings::set(perry_hir::compile_settings::Settings {
        debug_symbols: args.debug_symbols,
        opt_report: args.opt_report.is_some() || args.emit_types.is_some(),
        function_source_header: args.function_source.as_deref() == Some("header"),
        allow_computed_proto_writes: args.allow_computed_proto_writes,
        allow_computed_builtin_writes: args.allow_computed_builtin_writes,
        // `program_facts::configure` sets the rest.
        ..Default::default()
    });
    super::super::program_facts::configure(args)?;
    if perry_codegen::verify_facts::enabled() {
        unsafe { std::env::set_var("PERRY_NO_CACHE", "1") };
        perry_codegen::verify_facts::reset();
        // Life claims need the collector hooks of the instrumented variant.
        perry_codegen::verify_facts::set_instrumented_variant(
            super::super::optimized_libs::instrumented_variant_requested(),
        );
    }
    // The lifetime measurement's hooks (`PERRY_LIFE_MEASURE`, an instrument
    // knob) exist only in the instrumented variant, which the knob selects.
    if perry_codegen::verify_facts::life_measure_requested() {
        perry_codegen::verify_facts::set_instrumented_variant(
            super::super::optimized_libs::instrumented_variant_requested(),
        );
    }
    // The lifetime census (`PERRY_LIFE_CENSUS`) writes its rows from codegen;
    // a cache hit skips codegen and would leave the census silently empty.
    // It changes no emitted byte, so it is not a cache key; it forces the
    // uncached path instead.
    if perry_codegen::life_census_enabled() {
        unsafe { std::env::set_var("PERRY_NO_CACHE", "1") };
    }
    if perry_codegen::fallback_diag::enabled() {
        perry_codegen::fallback_diag::reset();
    }
    let typed_feedback = super::super::typed_feedback_profile::prepare(args)?;

    // #4826: fold `--libc musl` into the effective target up-front (before any
    // downstream code reads `args.target`) so the rest of the pipeline only
    // ever sees the concrete `linux-musl` triple family.
    super::super::native_class_ids::request(args)?;
    super::super::layout_bands::request(args)?;
    if args.native_browser_code_type.is_some() {
        anyhow::ensure!(
            cfg!(feature = "native-frontend-host"),
            "--native-browser-code-type requires native-frontend-host"
        );
        anyhow::ensure!(
            matches!(args.output_type.as_str(), "staticlib" | "dylib"),
            "Browser eval V2 requires library output"
        );
    }
    if args.native_worker_image {
        anyhow::ensure!(
            matches!(
                args.native_browser_code_type,
                Some(NativeBrowserCodeType::Script)
            ),
            "--native-worker-image requires --native-browser-code-type script"
        );
        anyhow::ensure!(
            args.native_dynamic_layouts,
            "--native-worker-image requires --native-dynamic-layouts (a worker shares its agent's layout plan)"
        );
    }
    args.target = apply_libc_to_target(args.target.take(), args.libc.as_deref())?;

    // `--source-root`: bake module source paths relative to a root so the
    // output does not depend on the build directory. Held for the whole compile:
    // HIR lowering, wrapper generation and codegen all read the process-global
    // remap.
    let _source_remap = match args.source_root.as_deref() {
        Some(root) => {
            let canonical_root = fs::canonicalize(root)
                .with_context(|| format!("--source-root: cannot resolve {}", root.display()))?;
            if !canonical_root.is_dir() {
                bail!("--source-root: {} is not a directory", root.display());
            }
            let target = args.source_root_target.as_deref().unwrap_or("/");
            if !target.starts_with('/') && target != perry_hir::source_remap::ENTRY_TARGET {
                bail!(
                    "--source-root-target must be an absolute '/' path or {:?} (the \
                     run-time directory of the program's image), got {target:?}",
                    perry_hir::source_remap::ENTRY_TARGET
                );
            }
            Some(perry_hir::source_remap::install(
                perry_hir::source_remap::SourceRemap::new(canonical_root, target),
            ))
        }
        None => None,
    };
    if args.unloadable_image && args.output_type != "staticlib" {
        bail!(
            "--unloadable-image applies to --output-type staticlib (a dylib is always \
             unloadable, an executable never is)"
        );
    }

    // Long native builds must never look hung. The codegen crate owns the
    // detailed phase/unit reporter; enable it for human-readable CLI output
    // and keep JSON output machine-clean.
    crate::compile_line::choose_codegen_lines(format, verbose);

    let _unit_objects = post_link::retain_unit_objects(args);

    // Function layout (`perry_codegen::function_order`): a recording build or
    // a recorded order, program-wide like the Worker flag. Set before module
    // codegen; the object-cache key and the link read it back.
    let function_layout = if args.record_function_order {
        perry_codegen::FunctionLayout::Record
    } else if let Some(path) = &args.function_order {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("reading --function-order {}", path.display()))?;
        perry_codegen::FunctionLayout::Order(std::sync::Arc::new(
            perry_codegen::FunctionOrder::parse(&text),
        ))
    } else {
        perry_codegen::FunctionLayout::Default
    };
    perry_codegen::set_program_function_layout(function_layout);
    perry_codegen::set_program_proper_tail_calls(args.platform == JavaScriptPlatform::Bun);

    // `--report-size` needs a symbol table to attribute size by crate, but not
    // full DWARF — reuse the lighter `PERRY_KEEP_SYMBOLS` strip-skip knob
    // rather than `--debug-symbols`, so asking for a size report doesn't
    // also pay for `-g` debug info it has no use for.
    if args.report_size && std::env::var_os("PERRY_KEEP_SYMBOLS").is_none() {
        unsafe { std::env::set_var("PERRY_KEEP_SYMBOLS", "1") };
    }

    // #6125: resolve the CPU-baseline knob (`--march` / env / perry.toml
    // `[build] march` / `[build] native_tuning`) into the canonical
    // PERRY_TARGET_CPU env var.
    // Codegen's clang invocation and the object/build cache keys read that
    // one var. Unset means the target triple's fixed baseline (x86-64-v3 on
    // x86-64), never the build box's CPU; `native` is an explicit opt-in.
    bootstrap::promote_cpu_baseline_env(args);
    bootstrap::promote_debug_build_env(args);

    // `--trace <stages>` consolidates the scattered debug-dump knobs into one
    // flag. Parse it up-front (single-threaded, before codegen spawns rayon
    // workers) so the `llvm` stage can promote itself to the env vars the
    // codegen + linker already honor.
    // `--focus NAME` alone implies `hir` — asking to focus something with no
    // stage selected obviously means "show me that function's HIR".
    let trace_stages: std::collections::HashSet<String> = args
        .trace
        .as_deref()
        .map(|s| {
            s.split(',')
                .map(|t| t.trim().to_ascii_lowercase())
                .filter(|t| !t.is_empty())
                .collect()
        })
        .unwrap_or_default();
    let trace_all = trace_stages.contains("all");
    let trace_hir = trace_all
        || trace_stages.contains("hir")
        || args.print_hir
        || (trace_stages.is_empty() && args.focus.is_some());
    let trace_llvm = trace_all || trace_stages.contains("llvm");
    if trace_llvm {
        // Land .ll files in a predictable per-build directory so the user
        // doesn't have to remember PERRY_SAVE_LL / PERRY_LLVM_KEEP_IR. Don't
        // clobber an explicit env override.
        if std::env::var_os("PERRY_SAVE_LL").is_none() {
            // Absolute path: codegen runs the .ll write on rayon workers whose
            // cwd we don't want to depend on. Join against cwd up-front.
            let dir = std::env::current_dir()
                .unwrap_or_else(|_| PathBuf::from("."))
                .join(".perry-trace")
                .join("llvm");
            let _ = std::fs::create_dir_all(&dir);
            unsafe { std::env::set_var("PERRY_SAVE_LL", &dir) };
            // Deliberately NOT `PERRY_LLVM_KEEP_IR` (#11495). `PERRY_SAVE_LL`
            // alone writes every module's `.ll` here, which is the whole
            // documented contract. KEEP_IR additionally parks a marked-keep
            // scratch dir and a native-reps JSON in `$TMPDIR` per module,
            // which the stale reaper must never touch, so every traced
            // compile (the gc-root-dominance corpus runs hundreds) leaked
            // them for good. Set KEEP_IR yourself when you want those.
            // The per-module object cache short-circuits codegen for unchanged
            // modules — which means `emit_module` (and thus the .ll write)
            // never runs and the trace dir comes up empty. Force a full
            // recompile for this build, exactly like --verify-native-regions.
            unsafe { std::env::set_var("PERRY_NO_CACHE", "1") };
            if matches!(format, OutputFormat::Text) {
                println!("[trace] LLVM IR → {}", dir.display());
            }
        }
    }

    // `--opt-report` and `--emit-types` need codegen to run: a cached object
    // skips `compile_module`, which records the entries. They change no emitted
    // byte, so they are not part of the object-cache key.
    if args.opt_report.is_some() || args.emit_types.is_some() {
        unsafe { std::env::set_var("PERRY_NO_CACHE", "1") };
    }

    // Native-stack GC root-pressure report. Like `--opt-report`, this is
    // observational and must be enabled before rayon starts module codegen.
    // Cache reuse is disabled because cached objects bypass the lowering that
    // records each function.
    //
    // `PERRY_STATEPOINT_REPORT` is written here and read by the rayon module
    // workers; it is NOT a user-facing knob. The flag is the single entry point: an env
    // spelling would be a GC env knob with no CI arm (CLAUDE.md's kill policy).
    let statepoint_report_format = args.statepoint_report;
    // Written unconditionally — set when the flag is present, REMOVED when it is
    // not. Two reasons, both found in review of #7322:
    //
    // 1. `perry dev` reuses the process, so leaving a previous build's value in
    //    place made the flag sticky: one `--statepoint-report` run turned it on
    //    for every later compile in that process.
    // 2. `statepoint_report::enabled()` reads this variable, so a value inherited
    //    from the user's environment would switch reporting on without the flag —
    //    i.e. the env spelling would still be a knob, which is exactly what the
    //    kill-policy deletion was supposed to end. Clearing it makes the flag the
    //    only entry point in fact and not merely by convention.
    match statepoint_report_format {
        Some(fmt) => {
            unsafe {
                std::env::set_var(
                    "PERRY_STATEPOINT_REPORT",
                    match fmt {
                        StatepointReportFormat::Json => "json",
                        StatepointReportFormat::Text => "text",
                    },
                )
            };
            unsafe { std::env::set_var("PERRY_NO_CACHE", "1") };
            // `perry dev` reuses the process; discard records from its previous
            // build before starting this one.
            let _ = perry_codegen::statepoint_report::take_records();
        }
        None => unsafe { std::env::remove_var("PERRY_STATEPOINT_REPORT") },
    }
    Ok(SessionKnobs {
        typed_feedback,
        _source_remap,
        _unit_objects,
        trace_hir,
        opt_report_format: args.opt_report,
        statepoint_report_format,
    })
}
