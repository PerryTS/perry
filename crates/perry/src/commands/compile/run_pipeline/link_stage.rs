//! The compile tail after module codegen: failure summary, reports, the
//! runtime libraries, linking, bundling and the final `CompileResult`.

use super::*;

/// The orchestrator state the tail consumes, moved in once codegen is done.
pub(super) struct LinkInputs {
    pub(super) args: CompileArgs,
    pub(super) build_cache_probe: BuildCacheProbe,
    pub(super) build_cache_stats: BuildCacheStats,
    pub(super) bunfs_text_modules: HashSet<String>,
    pub(super) compiled_features: Vec<String>,
    pub(super) component_host_lib: Option<PathBuf>,
    pub(super) ctx: CompilationContext,
    pub(super) entry_path: PathBuf,
    pub(super) explain_lowering: Option<super::super::lowering_report::ExplainLoweringRun>,
    pub(super) failed_modules: Vec<String>,
    pub(super) family_live: Option<u64>,
    pub(super) format: OutputFormat,
    pub(super) i18n_config: Option<perry_transform::i18n::I18nConfig>,
    pub(super) i18n_table: Option<perry_transform::i18n::I18nStringTable>,
    pub(super) obj_cleanup_paths: Vec<PathBuf>,
    pub(super) obj_fingerprints: Vec<Option<String>>,
    pub(super) obj_paths: Vec<PathBuf>,
    pub(super) object_bytes_materialized: usize,
    pub(super) object_cache_paths_reused: usize,
    pub(super) object_cache_paths_stored: usize,
    pub(super) object_cache: ObjectCache,
    pub(super) object_output_dir: PathBuf,
    pub(super) object_staging: Option<super::super::object_staging::StagingDir>,
    pub(super) object_temp_writes: usize,
    pub(super) opt_report_format: Option<OptReportFormat>,
    pub(super) optimized_libs: Option<OptimizedLibs>,
    pub(super) program_layout_ordinals: std::sync::Arc<perry_codegen::ProgramLayoutOrdinals>,
    pub(super) program_layouts: std::sync::Arc<perry_codegen::ProgramLayouts>,
    pub(super) program_static_seeds: std::sync::Mutex<BTreeMap<u32, perry_codegen::BirthShape>>,
    pub(super) project_root: PathBuf,
    pub(super) reach_report: Option<super::super::reach_report::Session>,
    pub(super) source_need: Option<super::super::source_need::Session>,
    pub(super) statepoint_report_format: Option<StatepointReportFormat>,
    pub(super) target: Option<String>,
    pub(super) typed_feedback: Option<perry_codegen::typed_feedback_profile::Session>,
    pub(super) use_color: bool,
    pub(super) use_wasm_host: bool,
    pub(super) verbose: u8,
    pub(super) wasm_host_lib_resolved: Option<PathBuf>,
}

pub(super) fn finish(inputs: LinkInputs) -> Result<CompileResult> {
    let LinkInputs {
        args,
        build_cache_probe,
        mut build_cache_stats,
        bunfs_text_modules,
        compiled_features,
        component_host_lib,
        ctx,
        entry_path,
        explain_lowering,
        failed_modules,
        family_live,
        format,
        i18n_config,
        i18n_table,
        mut obj_cleanup_paths,
        mut obj_fingerprints,
        mut obj_paths,
        object_bytes_materialized,
        object_cache_paths_reused,
        object_cache_paths_stored,
        object_cache,
        object_output_dir,
        object_staging,
        object_temp_writes,
        opt_report_format,
        optimized_libs,
        program_layout_ordinals,
        program_layouts,
        program_static_seeds,
        project_root,
        reach_report,
        source_need,
        statepoint_report_format,
        target,
        typed_feedback,
        use_color,
        use_wasm_host,
        verbose,
        wasm_host_lib_resolved,
    } = inputs;
    // ── Loud failure summary ─────────────────────────────────────────
    //
    // Render the per-module compile errors prominently *here*, before
    // `build_optimized_libs` runs cargo and floods stdout/stderr with
    // hundreds of lines of warnings. The individual `eprintln!("{}", msg)`
    // calls above produced one line per failure that gets buried in the
    // cargo noise; this block re-surfaces them in a box-drawn header so
    // it's the last thing the user sees before the linking step.
    //
    // Critically: if the *entry* module is in the failed list, the
    // linker can't possibly produce a working executable — `main` is
    // emitted by the entry module's `compile_module_entry` path, and a
    // stub `_perry_init_*` doesn't satisfy that. The original 0.5.0
    // mango bug was exactly this: 13 modules failed (including
    // `mango/src/app.ts` itself), the driver replaced them all with
    // empty inits, and the link step exploded with `Undefined symbols
    // for architecture arm64: "_main"` — which is a downstream symptom
    // that took a lot of digging to trace back to the real codegen
    // errors hidden in the build noise. Hard-fail here instead.
    let entry_module_name: Option<String> =
        ctx.native_modules.get(&entry_path).map(|h| h.name.clone());
    if !failed_modules.is_empty() {
        let entry_failed = entry_module_name
            .as_deref()
            .map(|name| failed_modules.iter().any(|m| m == name))
            .unwrap_or(false);

        // #3527: a per-module codegen failure produces a broken (or empty
        // stub) object. The driver historically linked empty `<prefix>__init`
        // stubs for *non-entry* failed modules and still reported success
        // (`COMPILE_EXIT=0`). For a real program that's a false positive: the
        // textbook Express app surfaced 49 modules failing codegen, linked
        // anyway, and `Bus error: 10`d at launch with zero output. The exit
        // code lied. Default to aborting the build on ANY module codegen
        // failure so the failure is visible in the exit status. The old
        // stub-link path — genuinely useful for the iterative "peel back one
        // blocker at a time" debugging the issue author did — stays available
        // behind `PERRY_ALLOW_PARTIAL_CODEGEN=1`.
        let allow_partial = std::env::var_os("PERRY_ALLOW_PARTIAL_CODEGEN").is_some();
        // A failed entry module always aborts: its `main` symbol is required
        // by the linker and an empty `<prefix>__init` stub doesn't satisfy
        // it. A non-entry failure aborts unless the partial-codegen hatch is
        // set.
        let will_abort = entry_failed || !allow_partial;

        let bar = "═".repeat(72);
        let (red_on, red_off, bold_on, bold_off) = if use_color {
            ("\x1b[1;31m", "\x1b[0m", "\x1b[1m", "\x1b[0m")
        } else {
            ("", "", "", "")
        };
        eprintln!();
        eprintln!("{}{}{}", red_on, bar, red_off);
        if entry_failed {
            eprintln!(
                "{}✗ ENTRY MODULE FAILED TO COMPILE — REFUSING TO LINK{}",
                red_on, red_off
            );
        } else if will_abort {
            eprintln!(
                "{}✗ {} module(s) failed to compile — REFUSING TO LINK{}",
                red_on,
                failed_modules.len(),
                red_off
            );
        } else {
            eprintln!(
                "{}⚠ {} module(s) failed to compile — linking with empty stubs{}",
                red_on,
                failed_modules.len(),
                red_off
            );
        }
        eprintln!("{}{}{}", red_on, bar, red_off);
        eprintln!();
        for m in &failed_modules {
            let is_entry = Some(m.as_str()) == entry_module_name.as_deref();
            let marker = if is_entry { " (entry)" } else { "" };
            eprintln!("  - {}{}{}{}", bold_on, m, marker, bold_off);
        }
        eprintln!();
        // #7167 failure policy: say where the objects of the modules that DID
        // compile are, and how to keep them. On `--no-link` they are already
        // the user's files at `-o` and nothing removes them; when linking,
        // the staging directory is removed on the way out (by `Drop`) unless
        // `--keep-intermediates` was given, so name both the path and the
        // flag rather than deleting in silence.
        if will_abort {
            match &object_staging {
                Some(staging) if args.keep_intermediates => eprintln!(
                    "Objects for the modules that compiled are kept in {} \
                     (--keep-intermediates).\n",
                    staging.path().display()
                ),
                Some(staging) => eprintln!(
                    "Objects for the modules that compiled were staged in {} and are \
                     removed on exit;\nre-run with --keep-intermediates to keep them. \
                     Diagnosing a codegen failure normally\nwants the IR instead \
                     (PERRY_LLVM_KEEP_IR=1).\n",
                    staging.path().display()
                ),
                None => eprintln!(
                    "Objects for the modules that compiled were written to {} and are \
                     left in place.\n",
                    object_output_dir.display()
                ),
            }
        }
        if entry_failed {
            eprintln!("Aborting: the entry module's `main` symbol is required by the linker.");
            eprintln!("Fix the codegen errors above (search for `Error compiling module`)");
            eprintln!("and re-run. The driver previously emitted an empty `<prefix>__init`");
            eprintln!("stub here and continued to link, which produced the misleading");
            eprintln!("`Undefined symbols: \"_main\"` error far downstream.");
            eprintln!();
            return Err(anyhow!(
                "entry module '{}' failed to compile (see errors above)",
                entry_module_name.as_deref().unwrap_or("?")
            ));
        } else if will_abort {
            eprintln!(
                "Aborting: {} module(s) above failed codegen. Linking the surviving",
                failed_modules.len()
            );
            eprintln!("objects with empty stubs would produce a binary that crashes (Bus");
            eprintln!("error / SIGSEGV) the moment any code in a failed module runs — so the");
            eprintln!("build fails here rather than emitting a misleading COMPILE_EXIT=0.");
            eprintln!();
            eprintln!("Fix the codegen errors above (search for `Error compiling module`),");
            eprintln!("or set `PERRY_ALLOW_PARTIAL_CODEGEN=1` to link empty `<prefix>__init`");
            eprintln!("stubs for the failed modules and surface deeper errors during");
            eprintln!("iterative debugging (the resulting binary is inert/unsafe in those");
            eprintln!("modules and may crash at runtime).");
            eprintln!();
            return Err(anyhow!(
                "{} module(s) failed to compile (see errors above); set \
                 PERRY_ALLOW_PARTIAL_CODEGEN=1 to link empty stubs anyway",
                failed_modules.len()
            ));
        } else {
            eprintln!("PERRY_ALLOW_PARTIAL_CODEGEN=1 set: continuing with linking. Empty");
            eprintln!("`<prefix>__init` stubs will be emitted for the failed modules so the");
            eprintln!("binary still links, but any code in those modules will be inert at");
            eprintln!("runtime (and may crash if actually invoked).");
            eprintln!();
        }
    }

    if let Some(session) = &typed_feedback {
        for decision in session.finish(args.typed_feedback_sites.as_deref())? {
            eprintln!(
                "[typed-feedback-replay] {} {} site {}: {}",
                if decision.accepted {
                    "accepted"
                } else {
                    "rejected"
                },
                decision.module,
                decision
                    .site_id
                    .map(|id| id.to_string())
                    .unwrap_or_else(|| "profile".into()),
                decision.reason
            );
        }
    }

    if let Some(explain_lowering) = explain_lowering.as_ref() {
        explain_lowering.emit(format)?;
    }

    // `--opt-report` (#6952). Drained once, after every module's codegen has
    // finished, and written to stderr so it never contaminates a `--format
    // json` stdout payload or a piped program output.
    if let Some(fmt) = opt_report_format {
        let entries = perry_codegen::opt_report::take_entries();
        let rendered = match fmt {
            OptReportFormat::Json => perry_codegen::opt_report::render_json(&entries),
            OptReportFormat::Text => perry_codegen::opt_report::render_text(&entries),
        };
        eprintln!("{rendered}");
    }

    if let Some(fmt) = statepoint_report_format {
        let records = perry_codegen::statepoint_report::take_records();
        let rendered = match fmt {
            StatepointReportFormat::Json => perry_codegen::statepoint_report::render_json(&records),
            StatepointReportFormat::Text => perry_codegen::statepoint_report::render_text(&records),
        };
        eprintln!("{rendered}");
    }

    // Design step 4, WRT step 2: the static shape seed unit (see
    // `perry_codegen::stubs::static_shape_seed_ll`), the seed table the
    // entry's layout image names; empty when the program has no seedable id.
    let program_static_seeds: Vec<(u32, perry_codegen::BirthShape)> = program_static_seeds
        .into_inner()
        .unwrap_or_else(|e| e.into_inner())
        .into_iter()
        .collect();
    let seed_path = {
        if matches!(format, OutputFormat::Text) && verbose > 0 {
            eprintln!("  static shape seeds: {}", program_static_seeds.len());
        }
        let seed_bytes = perry_codegen::stubs::generate_static_shape_seed_object_with_plan(
            &program_static_seeds,
            &program_layout_ordinals,
            target.as_deref(),
            &args.output_type,
            &program_layouts,
        )?;
        let seed_path = object_output_dir.join("_perry_static_shape_seeds.o");
        fs::write(&seed_path, &seed_bytes)?;
        seed_path
    };

    // Standalone WASI (#11379): link the wasm32 objects against the runtime
    // built for wasm32-wasip2 (`wasi`) or wasm32-wasip1 (`wasip1`) and stop;
    // none of the native link machinery below (auto-optimize, stdlib, stubs,
    // link cache) applies.
    #[cfg(feature = "target-wasi")]
    if let Some(flavour) = target
        .as_deref()
        .and_then(super::super::wasi_flavour::Flavour::from_target)
    {
        use super::super::wasi_flavour::Flavour;
        if args.output_type == "dylib" {
            return Err(anyhow!(
                "WASI library components use --output-type staticlib and a canonical WIT adapter"
            ));
        }
        if args.output_type == "staticlib" && flavour == Flavour::P1 {
            return Err(anyhow!(
                "--target wasip1 does not support --output-type staticlib: library components are P2 only (use --target wasi)"
            ));
        }
        let is_staticlib = args.output_type == "staticlib";
        let stem = args
            .input
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("output");
        let stem = super::super::super::sanitize::sanitize_for_linker_argv(stem);
        let exe_path = args.output.clone().unwrap_or_else(|| {
            output_path::default_output_path(false, is_staticlib, Some(flavour.target()), &stem)
        });
        // `--no-link`: the objects, already written where `-o` points
        // (#7167), are the product. Linking would read that object and
        // overwrite it with the component.
        if !args.no_link {
            let runtime_lib = find_runtime_library(Some(flavour.target()))?;
            let installer = super::super::link::wasi::feature_installer(
                flavour,
                &ctx,
                &compiled_features,
                &object_output_dir,
            )?;
            obj_cleanup_paths.push(installer.clone());
            obj_paths.push(installer);
            for input in super::super::link::wasi::addon_link_inputs(
                flavour,
                &ctx,
                &object_output_dir,
                verbose,
            )? {
                if input.starts_with(&object_output_dir) {
                    obj_cleanup_paths.push(input.clone());
                }
                obj_paths.push(input);
            }
            obj_cleanup_paths.push(seed_path.clone());
            obj_paths.push(seed_path);
            if is_staticlib {
                super::super::link::wasi::archive_library(
                    &obj_paths,
                    &runtime_lib,
                    &exe_path,
                    verbose,
                )?;
            } else {
                super::super::link::wasi::link_wasi(
                    flavour,
                    &obj_paths,
                    &runtime_lib,
                    &exe_path,
                    verbose,
                )?;
            }
            if let OutputFormat::Text = format {
                println!(
                    "Wrote WASI {}: {}",
                    match (is_staticlib, flavour) {
                        (true, _) => "static archive",
                        (false, Flavour::P2) => "component",
                        (false, Flavour::P1) => "module",
                    },
                    exe_path.display()
                );
            }
        }
        return Ok(CompileResult {
            output_path: exe_path,
            target: flavour.target().to_string(),
            bundle_id: None,
            is_dylib: is_staticlib,
            codegen_cache_stats: None,
            link_cache_stats: None,
            build_cache_stats: None,
        });
    }

    // Resolved before codegen (design §4.4); a WASI build returned above.
    let optimized_libs: OptimizedLibs =
        optimized_libs.expect("native link set is resolved before codegen");

    let stdlib_lib_resolved: Option<PathBuf> = find_stdlib_library(target.as_deref());

    // Optional runtime features — and perry-stdlib's, when the stdlib is
    // linked — install through the installers this object registers (see
    // `stdlib_installs.rs`): everything the archive was compiled with for an
    // auto-optimized archive, only this program's features for a prebuilt
    // full-feature one. Generated before the stub scan below so the scan sees
    // its install references resolved by the runtime/stdlib archives.
    {
        let (runtime_symbols, runtime_never) =
            crate::commands::stdlib_installs::runtime_installer_callees_by_fact(
                &optimized_libs.runtime_installs,
                family_live,
            );
        let stdlib_symbols = (ctx.needs_stdlib && stdlib_lib_resolved.is_some()).then(|| {
            crate::commands::stdlib_installs::installer_callees(&optimized_libs.stdlib_installs)
        });
        if matches!(format, OutputFormat::Text) && verbose > 0 {
            eprintln!("  runtime installs: {}", runtime_symbols.join(", "));
            eprintln!("  runtime families claimed never: {runtime_never:#x}");
            if let Some(stdlib) = &stdlib_symbols {
                eprintln!("  stdlib installs: {}", stdlib.join(", "));
            }
        }
        // The wasm host registers its entry points with the runtime before
        // `main` (`perry_abi::wasm_host`), so `js_runtime_install_wasm_host`
        // finds them.
        let mut registrations: Vec<String> = wasm_host_lib_resolved
            .is_some()
            .then(|| crate::commands::stdlib_installs::WASM_HOST_REGISTER_SYMBOL.to_string())
            .into_iter()
            .collect();
        if component_host_lib.is_some() {
            registrations.push(super::super::component_host::REGISTER.to_string());
        }
        let installer_bytes = perry_codegen::stubs::generate_feature_installer_object(
            &runtime_symbols,
            stdlib_symbols.as_deref(),
            &registrations,
            runtime_never,
            target.as_deref(),
        )?;
        let installer_path = object_output_dir.join("_perry_feature_installs.o");
        fs::write(&installer_path, &installer_bytes)?;
        obj_cleanup_paths.push(installer_path.clone());
        obj_paths.push(installer_path);
        obj_fingerprints.push(None);
    }

    // Keep the native object order unchanged; WASI appended this same seed
    // object before its early return above.
    obj_cleanup_paths.push(seed_path.clone());
    obj_paths.push(seed_path);
    obj_fingerprints.push(None);

    // Generate stubs for missing symbols from unresolved imports (npm packages etc.)
    {
        use std::collections::{BTreeSet, HashSet};
        let mut undefined_syms: HashSet<String> = HashSet::new();
        let mut defined_syms: HashSet<String> = HashSet::new();
        let mut emitted_ext_syms: BTreeSet<String> = BTreeSet::new();
        // The symbol-stub scan and the final link see the same artifact.
        let runtime_lib_path = find_runtime_library(target.as_deref()).ok();
        let stdlib_lib_path = stdlib_lib_resolved.clone();
        // Check if stdlib will be linked - if so, it provides perry_runtime symbols (no stubs needed)
        let target_is_windows = is_windows_target(target.as_deref());
        let will_link_stdlib = (ctx.needs_stdlib || target_is_windows) && stdlib_lib_path.is_some();
        // Issue #76 — when the wasm host is
        // being linked, scan its archive so the `perry_wasm_host_*` symbols
        // are recognised as defined and we don't synthesise empty stubs that
        // would shadow the real implementations.
        let wasm_host_lib_path = wasm_host_lib_resolved.clone();
        let mut all_scan_paths: Vec<PathBuf> = obj_paths.clone();
        if let Some(ref p) = runtime_lib_path {
            all_scan_paths.push(p.clone());
        }
        if ctx.needs_stdlib {
            if let Some(ref p) = stdlib_lib_path {
                all_scan_paths.push(p.clone());
            }
        }
        if let Some(ref p) = wasm_host_lib_path {
            all_scan_paths.push(p.clone());
        }
        // Wrapper archives can contain more than one provider's symbols
        // through static dependencies. Count their definitions before
        // reporting a missing wrapper for an emitted FFI call.
        let ext_scan_start = all_scan_paths.len();
        all_scan_paths.extend(optimized_libs.well_known_libs.iter().cloned());
        let ext_scan_end = all_scan_paths.len();
        // Scan UI library for defined symbols so we don't generate stubs for
        // functions that exist in the platform UI library (e.g. screen detection FFI)
        if ctx.needs_ui {
            if let Some(ui_lib) = find_ui_library(target.as_deref()) {
                all_scan_paths.push(ui_lib);
            }
        }
        // Mark native library FFI functions as defined so we don't generate stubs
        // that would shadow the real implementations in the native library .a/.so
        for native_lib in &ctx.native_libraries {
            for func in &native_lib.functions {
                defined_syms.insert(func.name.clone());
            }
        }
        // Platform detection for nm tool and symbol prefix
        let _is_ios = matches!(target.as_deref(), Some("ios-simulator") | Some("ios"));
        let is_android = is_android_target(target.as_deref());
        let is_harmonyos = matches!(
            target.as_deref(),
            Some("harmonyos") | Some("harmonyos-simulator")
        );
        let is_linux = matches!(target.as_deref(), Some(t) if t.starts_with("linux"))
            || (!cfg!(target_os = "macos") && !cfg!(target_os = "windows") && target.is_none());
        let is_windows = is_windows_target(target.as_deref());
        // Symbol prefix depends on object format:
        // Mach-O targets (macOS, iOS, watchOS, tvOS): nm shows `_` prefix
        // COFF (Windows targets): no prefix
        // ELF (Linux/Android/HarmonyOS targets): no prefix
        // Use TARGET (what we're compiling to), not HOST (what we're running on)
        let is_macho = matches!(
            target.as_deref(),
            Some("ios")
                | Some("ios-simulator")
                | Some("ios-widget")
                | Some("ios-widget-simulator")
                | Some("visionos")
                | Some("visionos-simulator")
                | Some("macos")
                | Some("watchos")
                | Some("watchos-simulator")
                | Some("tvos")
                | Some("tvos-simulator")
        ) || (!is_windows
            && !is_linux
            && !is_android
            && !is_harmonyos
            && cfg!(target_os = "macos"));
        // Find the nm tool: use llvm-nm when cross-compiling (host nm can't read foreign object formats)
        let needs_llvm_nm = is_windows || (is_macho && !cfg!(target_os = "macos"));
        let nm_cmd = if needs_llvm_nm {
            find_llvm_tool("llvm-nm")
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_else(|| "nm".to_string())
        } else {
            "nm".to_string()
        };
        // Scan object files in parallel for symbol resolution
        let scan_results: Vec<(HashSet<String>, HashSet<String>, HashSet<String>)> = all_scan_paths
            .par_iter()
            .enumerate()
            .map(|(index, scan_path)| {
                let mut local_undef = HashSet::new();
                let mut local_def = HashSet::new();
                let mut local_ext = HashSet::new();
                if let Ok(output) = std::process::Command::new(&nm_cmd)
                    .arg("-g")
                    .arg(scan_path)
                    .output()
                {
                    for line in String::from_utf8_lossy(&output.stdout).lines() {
                        let parts: Vec<&str> = line.split_whitespace().collect();
                        if parts.len() >= 2 {
                            let (st, sn) = if parts.len() == 3 {
                                (parts[1], parts[2])
                            } else {
                                (parts[0], parts[1])
                            };
                            let cn = if is_macho {
                                sn.strip_prefix('_').unwrap_or(sn)
                            } else {
                                sn
                            };
                            if st == "U" {
                                // Wrapper-private references do not need the
                                // app's generated missing-symbol stubs.
                                if (ext_scan_start..ext_scan_end).contains(&index) {
                                    continue;
                                }
                                if index < obj_paths.len()
                                    && perry_codegen::ext_registry::well_known_owner_for_symbol(cn)
                                        .is_some()
                                {
                                    local_ext.insert(cn.to_string());
                                }
                                if cn.starts_with("__export_") || cn.starts_with("__wrapper_") {
                                    local_undef.insert(cn.to_string());
                                } else if !will_link_stdlib
                                    && (cn == "js_call_function"
                                        || cn == "js_load_module"
                                        || cn == "js_new_from_handle"
                                        || cn == "js_new_instance"
                                        || cn == "js_create_callback"
                                        || cn == "js_runtime_init"
                                        || cn == "js_set_property"
                                        || cn == "js_get_export"
                                        || cn == "js_await_js_promise")
                                {
                                    local_undef.insert(cn.to_string());
                                } else if is_windows
                                    && (cn.starts_with("perry_ui_")
                                        || cn.starts_with("perry_system_")
                                        || cn.starts_with("perry_plugin_")
                                        || cn.starts_with("perry_get_"))
                                {
                                    local_undef.insert(cn.to_string());
                                }
                            } else if matches!(st, "T" | "t" | "D" | "d" | "S" | "s" | "B" | "b") {
                                local_def.insert(cn.to_string());
                            }
                        }
                    }
                }
                (local_undef, local_def, local_ext)
            })
            .collect();

        // Merge parallel scan results
        for (local_undef, local_def, local_ext) in scan_results {
            undefined_syms.extend(local_undef);
            defined_syms.extend(local_def);
            emitted_ext_syms.extend(local_ext);
        }
        let missing_ext = optimized_libs::missing_ext_archive_diagnostics(
            &emitted_ext_syms,
            &defined_syms,
            &optimized_libs.well_known_libs,
            target.as_deref(),
        );
        if !missing_ext.is_empty() {
            return Err(anyhow!(missing_ext.join("\n")));
        }
        let missing: Vec<String> = undefined_syms.difference(&defined_syms).cloned().collect();
        if !missing.is_empty() {
            let (mut md, mut mf, mut mi) = (Vec::new(), Vec::new(), Vec::new());
            for s in &missing {
                if s.starts_with("__export_") {
                    md.push(s.clone());
                } else if s == "js_await_any_promise" {
                    // Identity stub: takes f64, returns it as-is (pass-through for standalone builds)
                    mi.push(s.clone());
                } else {
                    mf.push(s.clone());
                }
            }
            if let OutputFormat::Text = format {
                eprintln!("  Generating stubs for {} missing symbols ({} data, {} functions, {} identity)", missing.len(), md.len(), mf.len(), mi.len());
                for s in &missing {
                    eprintln!("    - {}", s);
                }
            }
            let stub_bytes =
                perry_codegen::stubs::generate_stub_object(&md, &mf, &mi, target.as_deref())?;
            let stub_path = object_output_dir.join("_perry_stubs.o");
            fs::write(&stub_path, &stub_bytes)?;
            obj_cleanup_paths.push(stub_path.clone());
            obj_paths.push(stub_path);
            obj_fingerprints.push(None);
        }
    }

    // Generate JS bundle if needed
    let _js_bundle_path = if !ctx.js_modules.is_empty() {
        let bundle_path = generate_js_bundle(&ctx, Path::new("."))?;
        match format {
            OutputFormat::Text => println!("Generated JS bundle: {}", bundle_path.display()),
            OutputFormat::Json => {}
        }
        // Issue #818 follow-up: embed every JS module's source into the
        // final binary too. The V8 fallback `ModuleLoader` consults this
        // map before falling back to disk, so the resulting binary needs
        // no `node_modules/` co-located at runtime. The compiled `.o`
        // contributes a `__attribute__((constructor))` that calls
        // `js_register_embedded_module` once per bundled file.
        let tmp_dir = std::env::temp_dir().join(format!("perry-embed-{}", std::process::id()));
        let _ = fs::create_dir_all(&tmp_dir);
        match generate_embedded_js_object(&ctx, &tmp_dir) {
            Ok(obj) => {
                if matches!(format, OutputFormat::Text) {
                    println!("Embedded JS bundle: {}", obj.display());
                }
                obj_cleanup_paths.push(obj.clone());
                obj_paths.push(obj);
                obj_fingerprints.push(None);
            }
            Err(e) => {
                // Don't hard-fail — the on-disk `__perry_js_bundle.js`
                // still exists and the runtime falls back to filesystem
                // reads. Surface a warning so the build is visibly
                // degraded rather than silently shipping a binary that
                // requires `node_modules/`.
                eprintln!(
                    "warning: failed to embed JS bundle into binary ({}); the resulting binary will still require node_modules/ at runtime",
                    e
                );
            }
        }
        Some(bundle_path)
    } else {
        None
    };

    let raw_stem = args
        .input
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("output");
    // Issue #500: the input file stem flows into argv as `-o <stem>.dylib`
    // (and friends) to the linker. A pathological input filename like
    // `@evil.ts` re-triggers the ld64 response-file class of bug
    // (originally fixed in #467 for `package.json` names only). Route
    // through the shared sanitizer so the entire char-class is scrubbed
    // at one fuzz-tested choke point.
    let stem_owned = super::super::super::sanitize::sanitize_for_linker_argv(raw_stem);
    let stem = stem_owned.as_str();
    let is_dylib = args.output_type == "dylib";
    // #1088 — staticlib output: a Rust/C/C++ host links our `.a` / `.lib`
    // alongside `libperry_runtime.a` (and friends) and drives the event
    // loop itself via the FFI surface in `perry-runtime/src/event_pump.rs`
    // (`perry_poll`, `perry_has_work`, `perry_next_wake_ms`,
    // `perry_set_wake_callback`). Behaves like `dylib` at the codegen
    // layer (no `main` emission, `perry_module_init` entrypoint), but the
    // link step uses `ar` instead of `cc -shared`.
    let is_staticlib = args.output_type == "staticlib";
    // #854: kept as documentation of the library-output predicate; the
    // exe_path closure below branches on is_dylib/is_staticlib directly,
    // so this aggregate is currently unread.
    let _is_library_output = is_dylib || is_staticlib;
    // Capture the args fields that helpers downstream of the
    // `args.output.unwrap_or_else(...)` partial-move still need.
    // Per the saved feedback note on this file: any helper extracted
    // from `run_with_parse_cache` after this point must take individual
    // fields, not `&CompileArgs`.
    let input_path_owned: PathBuf = args.input.clone();
    let app_bundle_id_owned: Option<String> = args.app_bundle_id.clone();
    let exe_path = match args.output {
        // #4771: a user-supplied `-o NAME` without an extension won't launch
        // from PowerShell/cmd on a Windows target (and `.dll`/`.lib` are the
        // expected library shapes). Default the extension to the
        // target-appropriate one unless the user already gave one (e.g.
        // `-o app.appx` is respected verbatim). Non-Windows targets keep the
        // bare name — Unix executables are conventionally extension-less.
        Some(p) => {
            let is_windows_output = is_windows_target(target.as_deref());
            if is_windows_output && p.extension().is_none() {
                p.with_extension(windows_default_output_extension(is_dylib, is_staticlib))
            } else {
                p
            }
        }
        // The default output path when no `-o` is given. Lives in
        // `compile/output_path.rs` so the build cache fingerprints the same
        // file this link is about to write (#5740).
        None => output_path::default_output_path(is_dylib, is_staticlib, target.as_deref(), stem),
    };
    let macos_bundle_layout = bundle_macos::layout_for_compile(
        ctx.needs_ui,
        &args.output_type,
        target.as_deref(),
        &exe_path,
    )?;
    // An explicit `-o Name.app` is a directory destination. Other output
    // names keep the linked binary and also produce the sibling app bundle.
    let exe_path = if let Some(layout) = macos_bundle_layout
        .as_ref()
        .filter(|l| l.app_dir == exe_path)
    {
        fs::create_dir_all(layout.executable.parent().unwrap())?;
        layout.executable.clone()
    } else {
        exe_path
    };

    if !failed_modules.is_empty() {
        // The loud failure summary + abort already ran earlier (right
        // after the parallel compile loop). #3527: reaching this block
        // with a non-empty `failed_modules` now implies the caller set
        // `PERRY_ALLOW_PARTIAL_CODEGEN=1` — without it, any module failure
        // returns `Err` up there. So by the time we get here we know the
        // entry module compiled OK and every entry in `failed_modules` is
        // a non-entry module the caller has explicitly opted to stub out
        // so the binary can still link.
        // Generate one empty `<prefix>__init` per failed module — the
        // entry main and any consumer module call each non-entry init
        // in order, so the symbols need to exist or the linker fails.
        //
        // #837 fix: the old format was `_perry_init_<sanitized>`, which
        // was the naming convention before the codegen switched to
        // `<prefix>__init` for module initializers (see
        // crates/perry-codegen/src/codegen.rs:4668). The stub symbols
        // never matched the consumer-side declarations, so any program
        // with a failed-but-stubbable module dep — for example uuid's
        // sha1.js, which v5.js imports and the codegen can't yet lower
        // because of Uint8Array.of with 20 args — failed at link with
        // `Undefined symbols: _<prefix>__init`. Tracking the codegen
        // naming closes the link without papering over the underlying
        // module-failure: the binary still links, the stubbed module
        // body is inert, and any actual call into the missing exports
        // remains the symptom that surfaces the real bug.
        let sanitize_module_name = perry_codegen::symbol_names::module_prefix;
        let stub_init_names: Vec<String> = failed_modules
            .iter()
            .map(|m| format!("{}__init", sanitize_module_name(m)))
            .collect();
        // #903 follow-up (uuid regression): also emit closure-wrapper
        // stubs for the named exports of each failed module. Pre-#903 a
        // consumer's `import sha1 from "./sha1.js"` collided in the
        // shared `import_function_prefixes["default"]` slot with the
        // same file's `import v35 from "./v35.js"`, so the consumer-
        // side reference resolved to v35.js's wrapper symbol — which
        // existed because v35.js compiles fine. #903 corrected the
        // resolution so each default binding tracks its own source,
        // which surfaced uuid's preexisting sha1.js codegen failure
        // (`Uint8Array.of` with 20 args bails at lower_call.rs:~3226)
        // as a link error: `__perry_wrap_perry_fn_<sha1.js>__default`
        // is referenced by v5.js but never defined because sha1.js's
        // compile aborted before reaching the wrapper-emission loops
        // in codegen.rs:~2697 / ~2810.
        //
        // The link error is the symptom; the root cause (sha1.js
        // codegen) stays open. Emit no-op wrapper stubs so the link
        // succeeds — consumers that never call into the failed module
        // (uuid `v4()` is the canonical case; it doesn't use sha1)
        // run correctly, and consumers that DO call in observe a
        // NaN-boxed undefined return value (matching the inert
        // `__init` behavior).
        let mut stub_wrapper_names: Vec<String> = Vec::new();
        let mut stub_func_names: Vec<String> = Vec::new();
        for module_name in &failed_modules {
            let prefix = sanitize_module_name(module_name);
            // Look up the module's HIR (parse + lower succeeded; only
            // codegen failed, so the exports are known). The
            // `failed_modules` entry is `hir.name` from the codegen
            // error message at the par_iter site, not the original
            // path key, so iterate the native_modules map to find
            // the matching HIR.
            let Some(hir) = ctx.native_modules.values().find(|h| h.name == *module_name) else {
                continue;
            };
            for export in &hir.exports {
                if let perry_hir::Export::Named { local, exported } = export {
                    // An importer may name the export's origin instead.
                    let origin = hir.declared_export_origin(local, exported);
                    for name in [Some(exported), origin].into_iter().flatten() {
                        // Closure-wrapper form: consumer reads the import
                        // as a function value (`js_closure_alloc_singleton(
                        // @__perry_wrap_perry_fn_<src>__<name>)`).
                        let wrap_sym = perry_codegen::symbol_names::function_wrapper(&prefix, name);
                        stub_wrapper_names.push(wrap_sym);
                        // Direct-call form: consumer invokes the import
                        // by name (`perry_fn_<src>__<name>(args…)`). For
                        // a failed module the function never received a
                        // body, so emit a nullary stub returning undefined.
                        // The link only cares about the symbol existing;
                        // an arity mismatch at the call site lowers to an
                        // LLVM `call` with whatever args the consumer
                        // pushed — the body just discards them and
                        // returns undefined. Same fallback shape the
                        // empty `<prefix>__init` stub uses.
                        let direct_sym = perry_codegen::symbol_names::function(&prefix, name);
                        stub_func_names.push(direct_sym);
                    }
                }
            }
        }
        // Combine the `__init` stubs and the direct-call stubs into
        // one `missing_func_symbols` bucket — both share the nullary-
        // returning-undefined shape. Dedup to keep LLVM from
        // complaining about duplicate definitions in case the same
        // export is named twice (e.g. an alias).
        stub_func_names.extend(stub_init_names);
        stub_func_names.sort();
        stub_func_names.dedup();
        stub_wrapper_names.sort();
        stub_wrapper_names.dedup();
        if !stub_func_names.is_empty() || !stub_wrapper_names.is_empty() {
            let stub_bytes = perry_codegen::stubs::generate_stub_object_full(
                &[],
                &stub_func_names,
                &[],
                &stub_wrapper_names,
                target.as_deref(),
            )?;
            let stub_path = object_output_dir.join("_perry_failed_stubs.o");
            fs::write(&stub_path, &stub_bytes)?;
            obj_cleanup_paths.push(stub_path.clone());
            obj_paths.push(stub_path);
            obj_fingerprints.push(None);
        }
    }

    // Resolve every explicit and graph-discovered asset before the no-link
    // return so diagnostics and the provenance manifest are available for
    // compile-only workflows too.
    let mut embedded_assets = embed::resolve_embedded_assets(&args.embed, &ctx.cache_root)?;
    for (name, path) in &ctx.embedded_assets {
        if !embedded_assets
            .iter()
            .any(|(existing_name, _)| existing_name == name)
        {
            embedded_assets.push((name.clone(), path.clone()));
        }
    }
    embedded_assets.sort_by(|a, b| a.0.cmp(&b.0));
    asset_manifest::write(&ctx, &embedded_assets, format)?;

    if args.no_link {
        if perry_codegen::verify_facts::enabled() {
            perry_codegen::verify_facts::write_manifest(&exe_path)?;
        }
        let codegen_cache_stats = if object_cache.is_enabled() {
            Some((
                object_cache.hits(),
                object_cache.misses(),
                object_cache.stores(),
                object_cache.store_errors(),
            ))
        } else {
            None
        };
        return Ok(CompileResult {
            output_path: exe_path,
            target: target.clone().unwrap_or_else(|| "native".to_string()),
            bundle_id: None,
            is_dylib,
            codegen_cache_stats,
            link_cache_stats: None,
            build_cache_stats: None,
        });
    }

    // #5731 — embed static assets into the binary. Merge `--embed` with
    // `perry.embed` / `[compile] embed`, expand globs/directories relative to
    // the project root, and emit a registration object linked alongside the
    // user objects. The runtime serves these via `perry` / node:fs at runtime.
    // `project_root` above is the entry file's directory. Embed patterns and
    // config are package/project-root-relative, so use the same walked-up root
    // as package.json, perry.toml, and the on-disk caches. Otherwise an entry
    // at `src/main.ts` makes `--embed ./dist/**` silently search `src/dist`.
    if !embedded_assets.is_empty() || args.sea || args.output_type == "staticlib" {
        if let Some(obj) = embed::generate_embedded_asset_object(
            &embedded_assets,
            &object_output_dir,
            &bunfs_text_modules,
            ctx.bun_platform,
            args.sea,
            target.as_deref(),
        )? {
            obj_cleanup_paths.push(obj.clone());
            obj_paths.push(obj);
            obj_fingerprints.push(None);
        }
        let total: u64 = embedded_assets
            .iter()
            .filter_map(|(_, p)| fs::metadata(p).ok().map(|m| m.len()))
            .sum();
        if !embedded_assets.is_empty() {
            if let OutputFormat::Text = format {
                println!(
                    "Embedding {} asset(s) ({} bytes) into the executable",
                    embedded_assets.len(),
                    total
                );
            }
        }
    }

    // SNAP census compiles: the TLS anchors around the program objects (begin
    // first, end after every other compiled object, before the pads and the
    // runtime archive), so the program's TLS slots get pages of their own.
    if std::env::var_os("PERRY_SNAP_CENSUS").is_some_and(|v| !v.is_empty())
        || perry_codegen::stubs::snap_image_run()
    {
        for end in [false, true] {
            let bytes =
                perry_codegen::stubs::generate_snap_tls_anchor_object(end, target.as_deref())?;
            let path = object_output_dir.join(if end {
                "_perry_snap_tls_end.o"
            } else {
                "_perry_snap_tls_begin.o"
            });
            fs::write(&path, &bytes)?;
            obj_cleanup_paths.push(path.clone());
            if end {
                obj_paths.push(path);
                obj_fingerprints.push(None);
            } else {
                obj_paths.insert(0, path);
                obj_fingerprints.insert(0, None);
            }
        }
    }

    match format {
        OutputFormat::Text => {
            if ctx.needs_stdlib {
                println!("Linking (with stdlib)...");
            } else {
                println!("Linking (runtime-only)...");
            }
        }
        OutputFormat::Json => {}
    }

    let is_ios = matches!(target.as_deref(), Some("ios-simulator") | Some("ios"));
    let is_visionos = matches!(
        target.as_deref(),
        Some("visionos-simulator") | Some("visionos")
    );
    let is_android = is_android_target(target.as_deref());
    let is_harmonyos = matches!(
        target.as_deref(),
        Some("harmonyos") | Some("harmonyos-simulator")
    );
    let is_linux = matches!(target.as_deref(), Some(t) if t.starts_with("linux"))
        || (target.is_none() && cfg!(target_os = "linux"));
    let _is_windows = is_windows_target(target.as_deref());
    // is_watchos / is_tvos are defined below (near the per-platform link step).
    // The is_cross_* bindings used to live here, but they're now derived
    // inside `link::build_and_run_link` which is the only consumer.

    // #1088 — staticlib output: bundle the object files into a `.a` / `.lib`
    // archive. Skip runtime / stdlib linking entirely; the Rust/C/C++ host
    // is expected to link `libperry_runtime.a` (and any extension archives
    // it uses) alongside our archive at its own link step. Codegen already
    // emits `perry_module_init` instead of `main` (see is_dylib branch in
    // codegen/entry.rs, which now also covers `staticlib`).
    if is_staticlib {
        let runtime_lib_for_manifest = find_runtime_library(target.as_deref()).ok();
        if let Some(runtime) = &runtime_lib_for_manifest {
            ensure_runtime_library_compatible(runtime)?;
        }
        let windows_target = is_windows_target(target.as_deref());
        // Best-effort: drop a stale archive first so `ar` doesn't append to a
        // previous build's contents.
        let _ = fs::remove_file(&exe_path);
        let mut cmd = if windows_target {
            // Archiver precedence (2026-07 audit): MSVC `lib.exe` when a
            // Visual Studio install (or a vcvars prompt) provides one, else
            // LLVM's `llvm-lib` — a drop-in lib.exe replacement that ships
            // with `winget install LLVM.LLVM`, i.e. the lightweight-toolchain
            // path from `perry setup windows` — else `llvm-ar --format=coff`
            // as a last resort (rustup's llvm-tools carries llvm-ar but not
            // llvm-lib). Previously this spawned `lib.exe` unconditionally,
            // so LLVM+xwin users got a raw "program not found" spawn error.
            let Some(archiver) = find_windows_archiver() else {
                return Err(anyhow!(
                    "No Windows archiver found for --output-type staticlib. Perry needs \
                     MSVC lib.exe, or LLVM's llvm-lib / llvm-ar. Pick whichever is \
                     lighter for you:\n\
                     \n\
                     \x20  A) Lightweight (LLVM, no Visual Studio needed):\n\
                     \x20       winget install LLVM.LLVM\n\
                     \n\
                     \x20  B) MSVC (Visual Studio Build Tools + C++ workload):\n\
                     \x20       Visual Studio Installer → Modify → \"Desktop development with C++\"\n\
                     \x20       or: winget install Microsoft.VisualStudio.2022.BuildTools --override \
                     \"--quiet --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended\"\n\
                     \n\
                     Then open a new terminal and retry. Run `perry doctor` to verify."
                ));
            };
            windows_archiver_command(&archiver, &exe_path)
        } else {
            let mut c = Command::new("ar");
            // `c` create, `r` insert/replace, `s` write index. Matches what
            // rustc invokes via cc-rs for `crate-type = staticlib`.
            c.arg("crs").arg(&exe_path);
            c
        };
        for obj_path in &obj_paths {
            cmd.arg(obj_path);
        }
        let status = tool_output::run_internal_tool(&mut cmd, verbose)?;
        if !status.success() {
            return Err(anyhow!("Archiving staticlib failed"));
        }

        match format {
            OutputFormat::Text => println!("Wrote static archive: {}", exe_path.display()),
            OutputFormat::Json => {
                println!("{{\"output\": \"{}\"}}", exe_path.display());
            }
        }

        // #1088 follow-up: emit `<output>.linkdeps.json` next to the archive
        // so the host's build system can discover exactly which extra
        // archives it must add to its own link line. Perry already resolved
        // this set above (build_optimized_libs, the well-known table flips,
        // jsruntime / wasm-host finders) — emit it as a machine-readable
        // sidecar instead of forcing hosts to scrape the build log or
        // re-derive it from `well_known_bindings.toml`.
        // `libfoo.a` -> `libfoo.linkdeps.json`, `foo.lib` -> `foo.linkdeps.json`.
        // Drops the archive extension so the sidecar isn't named
        // `*.a.linkdeps.json`, which trips some tooling that strips file
        // extensions to derive a target's "name".
        let manifest_path = exe_path.with_extension("linkdeps.json");
        let mut link_archives: Vec<serde_json::Value> = Vec::new();
        let push_archive = |link_archives: &mut Vec<serde_json::Value>, role: &str, path: &Path| {
            let abs = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
            link_archives.push(serde_json::json!({
                "role": role,
                "path": abs.display().to_string(),
            }));
        };
        if let Some(p) = &runtime_lib_for_manifest {
            push_archive(&mut link_archives, "runtime", p);
        }
        if let Some(p) = &stdlib_lib_resolved {
            push_archive(&mut link_archives, "stdlib", p);
        }
        if let Some(p) = &wasm_host_lib_resolved {
            push_archive(&mut link_archives, "wasm-host", p);
        }
        if ctx.needs_ui {
            if let Some(p) = find_ui_library(target.as_deref()) {
                push_archive(&mut link_archives, "ui", &p);
            }
        }
        for p in &optimized_libs.well_known_libs {
            push_archive(&mut link_archives, "well-known", p);
        }
        let archive_abs = exe_path.canonicalize().unwrap_or_else(|_| exe_path.clone());
        let manifest = serde_json::json!({
            "version": 1,
            "archive": archive_abs.display().to_string(),
            "entry_symbol": "perry_module_init",
            "target": target.clone().unwrap_or_else(|| "native".to_string()),
            "link_archives": link_archives,
            "link_args": link::staticlib_link_args(
                &ctx,
                target.as_deref(),
                &optimized_libs.well_known_libs,
            ),
        });
        if let Err(e) = fs::write(
            &manifest_path,
            serde_json::to_string_pretty(&manifest).unwrap_or_default(),
        ) {
            // Best-effort: a failed sidecar write shouldn't fail the
            // build — the archive is the load-bearing artifact, the
            // manifest is convenience. Surface the error so the host
            // can fall back to scraping `--verbose` output if needed.
            eprintln!(
                "warning: failed to write linkdeps manifest at {}: {}",
                manifest_path.display(),
                e
            );
        } else if let OutputFormat::Text = format {
            println!("Wrote link manifest: {}", manifest_path.display());
        }

        if !args.keep_intermediates {
            for obj_path in &obj_cleanup_paths {
                let _ = fs::remove_file(obj_path);
            }
            // The staging directory itself is removed by `StagingDir`'s
            // `Drop` (#7167), so every exit — including the `?`s between here
            // and there — cleans up through one site rather than three that
            // each have to remember. This loop stays because
            // `obj_cleanup_paths` also holds objects from *outside* the
            // staging dir (the bitcode-link merge output, the embedded-JS
            // object under `perry-embed-<pid>/`).
        }

        let codegen_cache_stats = if object_cache.is_enabled() {
            Some((
                object_cache.hits(),
                object_cache.misses(),
                object_cache.stores(),
                object_cache.store_errors(),
            ))
        } else {
            None
        };
        return Ok(CompileResult {
            output_path: exe_path,
            target: target.clone().unwrap_or_else(|| "native".to_string()),
            bundle_id: None,
            // Reuse the dylib flag downstream — both library outputs share the
            // "no embedded event loop, host drives `perry_module_init`" shape.
            is_dylib: true,
            codegen_cache_stats,
            link_cache_stats: None,
            build_cache_stats: None,
        });
    }

    // For dylib output, skip runtime/stdlib linking — symbols resolve from host at dlopen time
    if is_dylib {
        // #6222: the link below runs the HOST toolchain. Reject a target it cannot
        // honour rather than emitting a host-arch dylib from a cross-compiled object.
        verify_dylib_target_linkable(target.as_deref())?;
        let is_dylib_windows = is_windows_target(target.as_deref());
        let has_plugin_deactivate = ctx
            .native_modules
            .values()
            .any(|m| m.exported_functions.iter().any(|(n, _)| n == "deactivate"));
        let mut cmd = if is_dylib_windows {
            // Windows — emit a .dll via lld-link. The plugin DLL's external
            // references to `perry_*` / `js_*` resolve against the host
            // process at LoadLibrary time, just like macOS
            // `-flat_namespace -undefined dynamic_lookup`.
            //
            // A .def file IS still needed here — lld-link's default is to
            // emit an empty export table, and the host's `loadPlugin` calls
            // `GetProcAddress(handle, "plugin_activate")` to find the
            // plugin's entry point. The `LIBRARY` directive names the DLL
            // and the `EXPORTS` section lists the three plugin ABI symbols
            // that the codegen layer emits for the dylib's entry module
            // (see `compile_module_entry`). `plugin_deactivate` is
            // optional and only listed when the user's `deactivate`
            // function is actually exported.
            //
            // `/FORCE:UNRESOLVED` lets the linker produce the DLL even though
            // every `perry_*` / `js_*` symbol is undefined; the loader fills
            // them in from the host at LoadLibrary time. Without it, the
            // link fails with LNK2019 on the first unresolved `js_*` symbol
            // and no DLL is emitted.
            //
            // lld-link is preferred here: it has always honored
            // /FORCE:UNRESOLVED on the LLVM .o files that Perry emits
            // (treating the missing symbols as warnings that produce a
            // runnable DLL). MSVC link.exe was historically excluded because
            // it returned 0 WITHOUT writing the DLL on this input; re-tested
            // 2026-07 against MSVC 14.50 (VS 2026 Build Tools), link.exe now
            // writes a loadable DLL (exit 0 + LNK4088, exports resolve via
            // GetProcAddress), so it is accepted as a fallback when lld-link
            // is absent. The post-link existence check below turns any older
            // toolset that still silently drops the output into an
            // actionable error instead of a mystery "file not found" later.
            // See also the cross-linker note in `select_linker_command`.
            let Some(linker) = find_lld_link()
                .or_else(|| find_llvm_tool("lld-link"))
                .or_else(|| find_msvc_link_exe(target.as_deref()))
            else {
                return Err(anyhow!(
                    "Building a Windows plugin .dll requires a COFF linker and none was \
                     found. Preferred: LLVM's lld-link — install via:\n\
                     \x20  winget install LLVM.LLVM\n\
                     then open a new terminal and retry (or set PERRY_LLD_LINK to an \
                     existing lld-link.exe).\n\
                     MSVC link.exe from Visual Studio Build Tools (\"Desktop development \
                     with C++\" workload) also works as a fallback."
                ));
            };
            let mut c = Command::new(linker);
            // Both linkers need the CRT + SDK lib dirs for /defaultlib:libcmt.
            // Mirror `select_linker_command`: a host-architecture LIB is valid
            // only for a native Windows target.
            if std::env::var("LIB").is_err() || !is_native_windows_target(target.as_deref()) {
                if let Some(lib_paths) = find_msvc_lib_paths(target.as_deref()) {
                    c.env("LIB", lib_paths);
                }
            }
            c.arg("/NOLOGO").arg("/DLL").arg("/FORCE:UNRESOLVED");
            let stem = exe_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("perry_plugin");
            let def_path = std::env::temp_dir().join(format!(
                "perry_plugin_dylib_{}_{}.def",
                std::process::id(),
                stem
            ));
            if let Ok(mut def_file) = std::fs::File::create(&def_path) {
                use std::io::Write;
                let _ = writeln!(def_file, "LIBRARY {}", stem);
                let _ = writeln!(def_file, "EXPORTS");
                let _ = writeln!(def_file, "    plugin_activate");
                let _ = writeln!(def_file, "    perry_plugin_abi_version");
                if has_plugin_deactivate {
                    let _ = writeln!(def_file, "    plugin_deactivate");
                }
            }
            c.arg(format!("/DEF:{}", def_path.display()));
            c
        } else if is_linux {
            let mut c = Command::new("cc");
            c.arg("-shared");
            c
        } else {
            let mut c = Command::new("cc");
            c.arg("-dynamiclib");
            // #6222: propagate `--target`. Without this the driver defaults to the
            // host, so `--target ios` cross-compiled the object correctly and then
            // linked it into a *macOS* dylib. `verify_dylib_target_linkable` above
            // has already rejected any target we cannot link on this host.
            let apple_cross = target.as_deref().and_then(apple_dylib_cross_target);
            if let Some((sdk, triple)) = apple_cross {
                let sysroot = apple_sdk_sysroot(sdk)?;
                c.arg("-target").arg(triple).arg("-isysroot").arg(&sysroot);
            }
            // A plugin does not link the runtime (symbols resolve from the host at
            // `dlopen` time), so undefined symbols must be permitted either way.
            // `-flat_namespace` is a macOS-only plugin convention and is DEPRECATED
            // on the embedded Apple platforms — passing it there makes the linker
            // warn on every build for no benefit.
            if apple_cross.is_none() {
                c.arg("-flat_namespace");
            }
            c.arg("-undefined").arg("dynamic_lookup");
            c
        };

        for obj_path in &obj_paths {
            cmd.arg(obj_path);
        }
        cmd.args(link::link_pad_args());

        if is_dylib_windows {
            // MSVC link.exe takes the output path as `/OUT:<path>`, not `-o`.
            cmd.arg(format!("/OUT:{}", exe_path.display()));
            // Pull in the MSVC static C runtime (libcmt) so the CRT
            // auto-generated DllMain + `_fltused` etc. resolve. Without
            // this, `LoadLibraryW` of the plugin DLL returns
            // `ERROR_DLL_INIT_FAILED` (Win32 error 1114) because the
            // plugin's auto-emitted `DllMain` references unresolved
            // CRT symbols. `/FORCE:UNRESOLVED` lets the link succeed
            // with those still-unresolved entries, but the loader
            // fails DLL_PROCESS_ATTACH. Linking libcmt resolves
            // everything in the plugin itself.
            cmd.arg("/defaultlib:libcmt");
        } else {
            // Linux also needs the system libraries the executable link has
            // always carried (`-lm -lpthread -ldl`): LLVM lowers the math
            // intrinsics in generated closures to libm calls, and glibc's
            // `floor`/`log10` live in libm.so, so a real-app ELF dylib link
            // failed with `undefined reference to 'floor'` (#8942). They go
            // AFTER the objects — GNU ld only resolves what precedes a `-l`.
            // macOS gets libm through the implicit `-lSystem`.
            link::push_unix_dylib_output(&mut cmd, is_linux, &exe_path);
        }
        cmd.args(link::extra_link_args());

        let status = tool_output::run_internal_tool(&mut cmd, verbose)?;
        if !status.success() {
            return Err(anyhow!("Linking dylib failed"));
        }
        if is_dylib_windows && !exe_path.exists() {
            // Guard for the legacy MSVC link.exe failure mode: some toolsets
            // exit 0 under /FORCE:UNRESOLVED yet never write the DLL (the
            // reason lld-link is preferred above).
            return Err(anyhow!(
                "The linker reported success but did not write {}.\n\
                 This is a known MSVC link.exe behavior with /FORCE:UNRESOLVED on \
                 some toolsets. Install LLVM's lld-link and retry:\n\
                 \x20  winget install LLVM.LLVM\n\
                 (or set PERRY_LLD_LINK to an existing lld-link.exe).",
                exe_path.display()
            ));
        }

        match format {
            OutputFormat::Text => println!("Wrote shared library: {}", exe_path.display()),
            OutputFormat::Json => {
                println!("{{\"output\": \"{}\"}}", exe_path.display());
            }
        }

        // Clean up intermediate files
        if !args.keep_intermediates {
            for obj_path in &obj_cleanup_paths {
                let _ = fs::remove_file(obj_path);
            }
            // The staging directory itself is removed by `StagingDir`'s
            // `Drop` (#7167), so every exit — including the `?`s between here
            // and there — cleans up through one site rather than three that
            // each have to remember. This loop stays because
            // `obj_cleanup_paths` also holds objects from *outside* the
            // staging dir (the bitcode-link merge output, the embedded-JS
            // object under `perry-embed-<pid>/`).
        }

        let codegen_cache_stats = if object_cache.is_enabled() {
            Some((
                object_cache.hits(),
                object_cache.misses(),
                object_cache.stores(),
                object_cache.store_errors(),
            ))
        } else {
            None
        };
        return Ok(CompileResult {
            output_path: exe_path,
            target: target.clone().unwrap_or_else(|| "native".to_string()),
            bundle_id: None,
            is_dylib: true,
            codegen_cache_stats,
            link_cache_stats: None,
            build_cache_stats: None,
        });
    }

    // Refresh the entire Geisterhand Cargo graph even when archives exist.
    // Cached files may contain different runtime builds (#10019). Keep Cargo's
    // exact artifact paths together through the link instead of searching again.
    let geisterhand_libs = if ctx.needs_geisterhand {
        Some(geisterhand::build_geisterhand_libs(
            target.as_deref(),
            format,
            verbose,
        )?)
    } else {
        None
    };
    let runtime_lib = if let Some(ref libs) = geisterhand_libs {
        libs.runtime.clone()
    } else {
        find_runtime_library(target.as_deref())?
    };
    // #8752: discovery only proves that an archive exists. A runtime copied
    // from an older compiler build can be found successfully and then fail at
    // the final link with undefined symbols for newly emitted entrypoints.
    // Read its embedded build stamp now so the error names the stale archive
    // and both builds before invoking the platform linker.
    ensure_runtime_library_compatible(&runtime_lib)?;
    // Geisterhand needs the full stdlib built against the same runtime,
    // including native-FFI async exports that TS feature detection may miss.
    let stdlib_lib = if let Some(ref libs) = geisterhand_libs {
        Some(libs.stdlib.clone())
    } else {
        stdlib_lib_resolved.clone()
    };
    let is_watchos = matches!(
        target.as_deref(),
        Some("watchos") | Some("watchos-simulator")
    );
    let is_tvos = matches!(target.as_deref(), Some("tvos") | Some("tvos-simulator"));

    // Issue #76 — locate the wasmi-based host library when WebAssembly runtime
    // support is requested. Absence is
    // a hard error when codegen detected `WebAssembly.*` usage, otherwise the
    // flag-only case silently degrades to None (the user will hit a link
    // error on first use, with the symbol name as the breadcrumb).
    let wasm_host_lib = if use_wasm_host {
        match wasm_host_lib_resolved {
            Some(lib) => {
                if let OutputFormat::Text = format {
                    println!("Using wasmi WebAssembly host runtime");
                }
                Some(lib)
            }
            None => {
                if ctx.needs_wasm_runtime {
                    return Err(anyhow!(
                        "WebAssembly.* used but libperry_wasm_host.a not found. Build it with: cargo build --release -p perry-wasm-host"
                    ));
                }
                None
            }
        }
    } else {
        None
    };

    // Build & run the per-platform link command. Tier 2.1 final extraction
    // (v0.5.342) — see crates/perry/src/commands/compile/link.rs.
    if let Some(report) = &reach_report {
        report.check()?;
    }

    // Image run (`PERRY_SNAP_IMAGE_RUN`): link B0, run it to the cut, then link
    // B1 with the image section (see `snap_image_emit`).
    let mut image_objs = obj_paths.clone();
    let mut image_fps = obj_fingerprints.clone();
    let mut image_prep = None;
    let image_old_args = std::env::var("PERRY_EXTRA_LINK_ARGS").ok();
    if perry_codegen::stubs::snap_image_run()
        && target.is_none()
        && cfg!(all(target_os = "linux", target_arch = "x86_64"))
    {
        let b0 = PathBuf::from(format!("{}.b0", exe_path.display()));
        let (hold_obj, hold_arg) =
            super::super::snap_image_emit::placeholder(&object_output_dir, target.as_deref())
                .map_err(|e| anyhow::anyhow!("snap image: {e}"))?;
        let mut b0_objs = obj_paths.clone();
        let mut b0_fps = obj_fingerprints.clone();
        b0_objs.push(hold_obj);
        b0_fps.push(None);
        unsafe {
            std::env::set_var(
                "PERRY_EXTRA_LINK_ARGS",
                format!("{} {hold_arg}", image_old_args.as_deref().unwrap_or("")),
            )
        };
        let b0_link = build_and_run_link(
            &args.input,
            &ctx,
            target.as_deref(),
            &b0_objs,
            &b0_fps,
            &compiled_features,
            &runtime_lib,
            &stdlib_lib,
            geisterhand_libs.as_ref(),
            &optimized_libs.well_known_libs,
            optimized_libs.prefer_well_known_before_stdlib,
            &wasm_host_lib,
            &b0,
            format,
            args.debug_symbols,
            verbose,
        );
        match &image_old_args {
            Some(v) => unsafe { std::env::set_var("PERRY_EXTRA_LINK_ARGS", v) },
            None => unsafe { std::env::remove_var("PERRY_EXTRA_LINK_ARGS") },
        }
        b0_link?;
        match super::super::snap_image_emit::prepare(&b0, &object_output_dir, target.as_deref()) {
            Ok(p) => {
                image_objs.push(p.object.clone());
                image_fps.push(None);
                unsafe {
                    std::env::set_var(
                        "PERRY_EXTRA_LINK_ARGS",
                        format!("{} {hold_arg}", image_old_args.as_deref().unwrap_or("")),
                    )
                };
                image_prep = Some(p);
            }
            Err(why) => eprintln!("perry: snap image: no image: {why}"),
        }
    }

    let link_cache_status = build_and_run_link(
        &args.input,
        &ctx,
        target.as_deref(),
        &image_objs,
        &image_fps,
        &compiled_features,
        &runtime_lib,
        &stdlib_lib,
        geisterhand_libs.as_ref(),
        &optimized_libs.well_known_libs,
        optimized_libs.prefer_well_known_before_stdlib,
        &wasm_host_lib,
        &exe_path,
        format,
        args.debug_symbols,
        verbose,
    )?;
    if let Some(p) = image_prep.take() {
        match &image_old_args {
            Some(v) => unsafe { std::env::set_var("PERRY_EXTRA_LINK_ARGS", v) },
            None => unsafe { std::env::remove_var("PERRY_EXTRA_LINK_ARGS") },
        }
        match super::super::snap_image_emit::verify(&exe_path, &p) {
            Ok(report) => {
                let _ = fs::write(format!("{}.snapimg.txt", exe_path.display()), report);
            }
            Err(why) => return Err(anyhow::anyhow!("snap image: {why}")),
        }
    }

    // Approved Node-API payloads are a relocatable authenticated sibling of
    // the executable. Run this even on a link-cache hit so a changed payload
    // refreshes distribution bytes without needlessly relinking the host.
    if let Some(sidecar) = stage_native_addon_sidecar(&ctx, &exe_path, target.as_deref())? {
        if matches!(format, OutputFormat::Text) {
            println!("Wrote Node-API sidecar: {}", sidecar.display());
        }
    }

    // HarmonyOS: emit the ArkTS EntryAbility + Index page next to the .so,
    // then bundle everything into a .hap. The ArkTS shim's import name is
    // templated off the actual .so filename so it matches at dlopen time.
    if is_harmonyos {
        if let Some(output_dir) = exe_path.parent() {
            let so_filename = exe_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("libperry_app.so");
            let stem = exe_path
                .file_stem()
                .and_then(|n| n.to_str())
                .unwrap_or("app")
                .trim_start_matches("lib");
            // Phase 2 v1 caveat: the destructive Index.ets harvest now happens
            // BEFORE codegen (see the harmonyos branch right after the i18n
            // transform pass). By the time we reach the post-link block here,
            // ctx.harmonyos_index_ets has the harvested ArkUI (if any). We just
            // pass it through to the EntryAbility/Index.ets writer.
            let index_ets = ctx.harmonyos_index_ets.as_deref();
            resources::stage_native_library_artifacts(&ctx, output_dir, format)?;
            let native_resources_dir = output_dir.join("NativeLibraries");
            match emit_harmonyos_arkts_stubs(output_dir, so_filename, index_ets) {
                Err(e) => eprintln!("Warning: failed to emit ArkTS shim: {}", e),
                Ok(()) => {
                    if matches!(format, OutputFormat::Text) {
                        println!("Wrote ArkTS shim: {}/ets/", output_dir.display());
                    }
                    let sdk = find_harmonyos_sdk();
                    // Locate the user's `assets/` folder so harmonyos_hap can
                    // copy it into the HAP's `resources/rawfile/`. Walk up
                    // from the entry file's directory looking for `assets/`
                    // — handles the common shape `<root>/src/app.ts` +
                    // `<root>/assets/icon.png` and the simpler in-root case.
                    let assets_dir = {
                        let mut probe = project_root.clone();
                        let mut found: Option<PathBuf> = None;
                        for _ in 0..4 {
                            let candidate = probe.join("assets");
                            if candidate.is_dir() {
                                found = Some(candidate);
                                break;
                            }
                            if !probe.pop() {
                                break;
                            }
                        }
                        found
                    };
                    let hap_args = crate::commands::harmonyos_hap::HapBuildArgs {
                        so_path: &exe_path,
                        ets_dir: &output_dir.join("ets"),
                        stem,
                        sdk_native: sdk.as_deref(),
                        quiet: !matches!(format, OutputFormat::Text),
                        // Phase 2 v7: forward CLI signing flags through to
                        // sign_hap. Each is None when the user didn't pass
                        // the flag; sign_hap then falls through to env var
                        // → saved config → bail.
                        p12_keystore: args.p12_keystore.as_deref(),
                        p12_password: args.p12_password.as_deref(),
                        cert_chain: args.harmonyos_cert.as_deref(),
                        profile: args.harmonyos_profile.as_deref(),
                        key_alias: args.harmonyos_key_alias.as_deref(),
                        assets_dir: assets_dir.as_deref(),
                        native_resources_dir: Some(native_resources_dir.as_path()),
                    };
                    match crate::commands::harmonyos_hap::build_hap(&hap_args) {
                        Ok(res) => {
                            if matches!(format, OutputFormat::Text) {
                                println!(
                                    "Wrote HAP: {} ({}, ets: {})",
                                    res.hap_path.display(),
                                    if res.signed { "signed" } else { "unsigned" },
                                    if res.abc_compiled {
                                        "bytecode"
                                    } else {
                                        "source"
                                    },
                                );
                            }
                        }
                        Err(e) => eprintln!("Warning: HAP assembly failed: {}", e),
                    }
                }
            }
        }
    }

    // For Android and HarmonyOS, copy companion shared libraries (.so) next to
    // the output binary so the downstream bundler (APK/AAB for Android, HAP for
    // HarmonyOS in PR B.3) can pick them up from the staging dir.
    if is_android || is_harmonyos {
        if let Some(output_dir) = exe_path.parent() {
            for native_lib in &ctx.native_libraries {
                if let Some(ref target_config) = native_lib.target_config {
                    let lib_name = &target_config.lib_name;
                    if lib_name.ends_with(".so") {
                        // Refs #564: use the shared probe helper so we also
                        // catch `target/<host-triple>/release/` when cargo
                        // is configured with a pinned default target.
                        let crate_target_dir = target_config.crate_path.join("target");
                        let candidate = library_search::locate_native_lib_artifact(
                            &crate_target_dir,
                            target.as_deref(),
                            lib_name,
                        );
                        if let Some(candidate) = candidate {
                            let dest = output_dir.join(lib_name);
                            if let Err(e) = fs::copy(&candidate, &dest) {
                                eprintln!(
                                    "Warning: failed to copy companion library {}: {}",
                                    lib_name, e
                                );
                            } else {
                                match format {
                                    OutputFormat::Text => {
                                        println!("Copied companion library: {}", lib_name)
                                    }
                                    OutputFormat::Json => {}
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    if let Some(report) = &reach_report {
        report.finish(&exe_path)?;
    }
    if let Some(report) = &source_need {
        report.finish(&exe_path)?;
    }

    // Finish editing the executable before copying/sealing an app bundle.
    // The link-cache fingerprint is written below, after bundle signing.
    if link_cache_status.stats().linked {
        strip_final_binary(
            &ctx,
            &exe_path,
            target.as_deref(),
            is_dylib,
            is_ios,
            is_visionos,
            is_tvos,
            is_watchos,
            is_harmonyos,
        )?;
    }

    // Track Apple bundle info for CompileResult
    let mut result_bundle_id: Option<String> = None;
    let mut result_app_dir: Option<PathBuf> = None;

    // For iOS targets, create a .app bundle
    if is_ios {
        let (app_dir, bundle_id) = build_ios_app_bundle(
            &input_path_owned,
            app_bundle_id_owned.as_deref(),
            &ctx,
            &exe_path,
            stem,
            target.as_deref(),
            &compiled_features,
            i18n_table.as_ref(),
            i18n_config.as_ref(),
            format,
        )?;
        result_bundle_id = Some(bundle_id);
        result_app_dir = Some(app_dir);
    } else if is_visionos {
        let (app_dir, bundle_id) = bundle_for_visionos(
            &exe_path,
            stem,
            target.as_deref(),
            &args.input,
            &ctx,
            i18n_table.as_ref(),
            i18n_config.as_ref(),
            format,
        )?;
        result_bundle_id = Some(bundle_id);
        result_app_dir = Some(app_dir);
    } else if is_watchos {
        let (app_dir, bundle_id) = bundle_for_watchos(
            &exe_path,
            stem,
            target.as_deref(),
            &args.input,
            &ctx,
            i18n_table.as_ref(),
            i18n_config.as_ref(),
            format,
        )?;
        result_bundle_id = Some(bundle_id);
        result_app_dir = Some(app_dir);
    } else if is_tvos {
        let (app_dir, bundle_id) = bundle_for_tvos(
            &exe_path,
            stem,
            target.as_deref(),
            &args.input,
            &ctx,
            format,
        )?;
        result_bundle_id = Some(bundle_id);
        result_app_dir = Some(app_dir);
    } else if let Some(layout) = macos_bundle_layout.as_ref() {
        if exe_path != layout.executable {
            post_link::emit_sandbox_sidecar(&ctx, &exe_path, format);
        }
        let (app_dir, bundle_id) = bundle_macos::bundle_for_macos(
            layout,
            &exe_path,
            &args.input,
            &ctx,
            target.as_deref(),
            i18n_table.as_ref(),
            i18n_config.as_ref(),
            format,
        )?;
        result_bundle_id = Some(bundle_id);
        result_app_dir = Some(app_dir);
    } else {
        // For Windows/Linux (non-bundle targets), copy asset directories next to the exe
        // so that resolve_asset_path can find them relative to the executable.
        if let Some(output_dir) = exe_path.parent() {
            resources::copy_standalone_resource_dirs(&args.input, output_dir);
            if !is_harmonyos {
                resources::stage_native_library_artifacts(&ctx, output_dir, format)?;
            }
        }

        match format {
            OutputFormat::Text => println!("Wrote executable: {}", exe_path.display()),
            OutputFormat::Json => {
                let codegen_cache = summarize_codegen_cache_stats(&object_cache).map(
                    |(hits, misses, stores, store_errors)| {
                        serde_json::json!({
                            "hits": hits,
                            "misses": misses,
                            "stores": stores,
                            "store_errors": store_errors,
                            "path_reuses": object_cache.path_reuses(),
                            "hit_bytes_materialized": object_cache.bytes_materialized(),
                            "object_temp_writes": object_temp_writes,
                            "object_bytes_materialized": object_bytes_materialized,
                            "object_cache_paths_reused": object_cache_paths_reused,
                            "object_cache_paths_stored": object_cache_paths_stored,
                        })
                    },
                );
                let link_cache_stats = link_cache_status.stats();
                let result = serde_json::json!({
                    "success": true,
                    "output": exe_path.to_string_lossy(),
                    "native_modules": ctx.native_modules.len(),
                    "js_modules": ctx.js_modules.len(),
                    "build_cache": {
                        "hit": false,
                        "miss_reason": build_cache_stats.reason,
                    },
                    "codegen_cache": codegen_cache,
                    "link_cache": {
                        "linked": link_cache_stats.linked,
                        "skipped": link_cache_stats.skipped,
                        "object_fingerprints_used": link_cache_stats.object_fingerprints_used,
                        "object_files_hashed": link_cache_stats.object_files_hashed,
                        "external_inputs_hashed": link_cache_stats.external_inputs_hashed,
                    },
                });
                println!("{}", serde_json::to_string(&result)?);
            }
        }

        post_link::emit_sandbox_sidecar(&ctx, &exe_path, format);
    }

    emit_android_i18n_resources(
        is_android,
        i18n_table.as_ref(),
        i18n_config.as_ref(),
        &exe_path,
        format,
    );

    if link_cache_status.stats().linked {
        write_link_cache_manifest(&link_cache_status, &exe_path);
    }

    let mut build_cache_runtime_inputs = Vec::new();
    build_cache_runtime_inputs.push(runtime_lib.clone());
    if let Some(path) = &stdlib_lib_resolved {
        build_cache_runtime_inputs.push(path.clone());
    }
    build_cache_runtime_inputs.extend(optimized_libs.well_known_libs.iter().cloned());
    if let Some(path) = &wasm_host_lib {
        build_cache_runtime_inputs.push(path.clone());
    }
    let build_cache_object_fingerprints: Vec<String> =
        obj_fingerprints.iter().filter_map(Clone::clone).collect();
    build_cache_probe.write_manifest_after_success(
        &mut build_cache_stats,
        &ctx,
        &exe_path,
        target.as_deref(),
        &compiled_features,
        &build_cache_object_fingerprints,
        &build_cache_runtime_inputs,
    );

    emit_attestation_sidecar(&ctx, &exe_path, format);
    if let Some(layout) = macos_bundle_layout.as_ref() {
        if exe_path != layout.executable {
            emit_attestation_sidecar(&ctx, &layout.executable, format);
        }
    }

    print_binary_size(format, &exe_path);

    emit_size_report(format, &exe_path, args.report_size);

    cleanup_intermediates(args.keep_intermediates, &obj_cleanup_paths);

    // #5206 / #5230: visible end-of-compile notice listing every
    // ahead-of-time-unsupported site that was compiled to a deferred runtime
    // error instead of blocking the build — runtime-unknown `eval(...)` /
    // `new Function(<dynamic body>)` and non-resolvable dynamic `import(...)`.
    // Strict mode (`--strict-eval` / `--strict-dynamic-import` / `perry.eval =
    // "error"` / `perry.dynamicImport = "error"` / `perry.strict`) never reaches
    // here for a covered site — it fails the build earlier. Text format only
    // (JSON consumers get a clean machine-readable result on stdout).
    print_deferred_eval_notice(format);

    let final_output_path = result_app_dir.unwrap_or(exe_path);
    let codegen_cache_stats = summarize_codegen_cache_stats(&object_cache);

    Ok(CompileResult {
        output_path: final_output_path,
        target: target.unwrap_or_else(|| "native".to_string()),
        bundle_id: result_bundle_id,
        is_dylib,
        codegen_cache_stats,
        link_cache_stats: Some(link_cache_status.stats()),
        build_cache_stats: Some(build_cache_stats),
    })
}
