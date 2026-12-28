//! The compile tail after module codegen: failure summary, reports, the
//! runtime libraries, linking, bundling and the final `CompileResult`.

use super::*;

mod bundle;
mod dylib;
mod embedded_assets;
mod failure;
mod plan;
mod platform_staging;
mod reports;
mod runtime_installs;
mod snap_image;
mod static_seeds;
pub(crate) use static_seeds::AtomCensuses;
mod staticlib;
mod symbol_stubs;
#[cfg(feature = "target-wasi")]
mod wasi;

/// The orchestrator state the tail consumes, moved in once codegen is done.
pub(super) struct LinkInputs {
    pub(super) args: CompileArgs,
    #[cfg(feature = "target-wasi")]
    pub(super) web_runtime: bool,
    #[cfg(feature = "target-wasi")]
    pub(super) web_loop: bool,
    pub(super) native_class_receipt: Option<serde_json::Value>,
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
    pub(super) desc_rows: Vec<perry_codegen::layout_ordinals::DescBandRow>,
    pub(super) project_root: PathBuf,
    pub(super) reach_report: Option<super::super::reach_report::Session>,
    pub(super) cteval: Option<super::super::cteval::Session>,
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
        #[cfg(feature = "target-wasi")]
        web_runtime,
        #[cfg(feature = "target-wasi")]
        web_loop,
        native_class_receipt,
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
        desc_rows,
        project_root,
        reach_report,
        cteval,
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
    failure::summarize(
        &args,
        &ctx,
        &entry_path,
        &failed_modules,
        &object_output_dir,
        &object_staging,
        use_color,
    )?;

    reports::emit(
        &args,
        &explain_lowering,
        format,
        opt_report_format,
        statepoint_report_format,
        &typed_feedback,
        &ctx,
    )?;

    // A WASI link returns below: it reads no atom census, links no stdlib.
    #[cfg(feature = "target-wasi")]
    let wasi = target
        .as_deref()
        .and_then(super::super::wasi_flavour::Flavour::from_target)
        .is_some();
    #[cfg(not(feature = "target-wasi"))]
    let wasi = false;
    // Not in the native-browser link set (see the check after the program
    // providers): whatever archive the search path holds is not linked there.
    let stdlib_lib_resolved: Option<PathBuf> = if wasi || ctx.native_browser_code_type.is_some() {
        None
    } else {
        find_stdlib_library(target.as_deref())
    };
    // SEEDLINK S1: the atom image's slot array is sized by the runtime
    // archives' atom records (a Geisterhand runtime is built later: no slot
    // array).
    // SEEDEXT1: and laid out in their entry layout, so only the archives the
    // link takes count: the stdlib only when it is linked (the predicate of
    // `symbol_stubs::generate`).
    let atom_archives: Vec<PathBuf> = if wasi || ctx.needs_geisterhand {
        Vec::new()
    } else {
        let links_stdlib = ctx.needs_stdlib || is_windows_target(target.as_deref());
        find_runtime_library(target.as_deref())
            .ok()
            .into_iter()
            .chain(stdlib_lib_resolved.clone().filter(|_| links_stdlib))
            .collect()
    };
    // R-STATIC-BAND S4.5 (R-ROW-COLOUR-FINAL): the atom census of the
    // program's modules and those archives, read before the seed unit: it
    // decides the agent's colouring, so the seed unit emits every image row's
    // colour masks final.
    let link_plan = plan::LinkPlan::new(
        &ctx,
        &args,
        target.as_deref(),
        object_cache.is_enabled() && !wasi,
    );
    let kept_passes = ctx.pass_results.clone();
    let mut atom_census = (!wasi).then(|| {
        static_seeds::CensusInputs::new(
            &args,
            &obj_paths,
            &obj_fingerprints,
            program_layout_ordinals.dynamic_layouts,
            &atom_archives,
            kept_passes.as_ref().map(|kept| &kept.censuses),
        )
    });

    // Design step 4, WRT step 2: the static shape seed unit (see
    // `perry_codegen::stubs::static_shape_seed_ll`), the seed table the
    // entry's layout image names; empty when the program has no seedable id.
    let seed_path = static_seeds::write_object(
        &args,
        format,
        &object_output_dir,
        &program_layout_ordinals,
        &program_layouts,
        program_static_seeds,
        &desc_rows,
        &link_plan,
        &mut atom_census,
        &target,
        verbose,
    )?;
    #[cfg(feature = "target-wasi")]
    if let Some(flavour) = target
        .as_deref()
        .and_then(super::super::wasi_flavour::Flavour::from_target)
    {
        return wasi::link(
            &args,
            &compiled_features,
            &ctx,
            flavour,
            web_runtime,
            web_loop,
            format,
            obj_cleanup_paths,
            obj_paths,
            &object_output_dir,
            seed_path,
            verbose,
        );
    }

    // Resolved before codegen (design §4.4); a WASI build returned above.
    let optimized_libs: OptimizedLibs =
        optimized_libs.expect("native link set is resolved before codegen");

    // Optional runtime features — and perry-stdlib's, when the stdlib is
    // linked — install through the installers this object registers (see
    // `stdlib_installs.rs`): everything the archive was compiled with for an
    // auto-optimized archive, only this program's features for a prebuilt
    // full-feature one. Generated before the stub scan below so the scan sees
    // its install references resolved by the runtime/stdlib archives.
    runtime_installs::emit(
        &component_host_lib,
        &ctx,
        family_live,
        format,
        &mut obj_cleanup_paths,
        &mut obj_fingerprints,
        &mut obj_paths,
        &object_output_dir,
        &optimized_libs,
        &stdlib_lib_resolved,
        &target,
        verbose,
        &wasm_host_lib_resolved,
        args.native_worker_image,
    )?;

    // Keep the native object order unchanged; WASI appended this same seed
    // object before its early return above.
    if let Some(seed_path) = seed_path {
        obj_cleanup_paths.push(seed_path.clone());
        obj_paths.push(seed_path);
        obj_fingerprints.push(None);
    }
    // R-SEED-IMAGE P2: the atom image covers the key records of every object
    // the link holds so far (the program's modules, the seed unit, installs):
    // the census read before the seed unit takes the objects added since.
    // SEEDEXT1: a linked staticlib keeps the image out of its archive: the
    // runtime's weak image symbol already resolves, so an archive member
    // defining it is never pulled. `staticlib::link` writes it beside the
    // archive for the host to link as an object (`--no-link` delivers it with
    // the other objects).
    let mut staticlib_atom_image = None;
    if let Some(atom_image) = static_seeds::write_atom_image(
        &args,
        &link_plan,
        atom_census,
        &obj_paths,
        &object_output_dir,
        &target,
    )? {
        obj_cleanup_paths.push(atom_image.clone());
        if args.output_type == "staticlib" && !args.no_link {
            staticlib_atom_image = Some(atom_image);
        } else {
            obj_paths.push(atom_image);
            obj_fingerprints.push(None);
        }
    }

    // Generate stubs for missing symbols from unresolved imports (npm packages etc.)
    // The same scan names the shared-library functions a native glibc link
    // binds lazily (`link::lazy_imports`).
    let lazy_import_candidates = symbol_stubs::generate(
        &ctx,
        &link_plan,
        format,
        &mut obj_cleanup_paths,
        &mut obj_fingerprints,
        &mut obj_paths,
        &object_output_dir,
        &optimized_libs,
        &stdlib_lib_resolved,
        &target,
        &wasm_host_lib_resolved,
    )?;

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
    let exe_path = match args.output.clone() {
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

    failure::link_empty_stubs(
        &ctx,
        &failed_modules,
        &mut obj_cleanup_paths,
        &mut obj_fingerprints,
        &mut obj_paths,
        &object_output_dir,
        &target,
    )?;

    // Resolve every explicit and graph-discovered asset before the no-link
    // return so diagnostics and the provenance manifest are available for
    let embedded_assets = embedded_assets::resolve(&args, &ctx)?;
    asset_manifest::write(&ctx, &embedded_assets, format)?;

    if args.no_link {
        // A staticlib module entry references the embedded-assets anchor, so
        // the object defining it is emitted beside the other program objects
        // (the linked path emits it below).
        if args.output_type == "staticlib" {
            embedded_assets::link_object(
                &args,
                &bunfs_text_modules,
                &ctx,
                &embedded_assets,
                format,
                &mut obj_cleanup_paths,
                &mut obj_fingerprints,
                &mut obj_paths,
                &object_output_dir,
                &target,
            )?;
        }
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
        super::super::native_class_ids::write_receipt(
            &args.native_class_id_receipt,
            &native_class_receipt,
            &obj_paths,
        )?;
        return Ok(CompileResult {
            output_path: exe_path,
            target: target.clone().unwrap_or_else(|| "native".to_string()),
            bundle_id: None,
            is_dylib,
            codegen_cache_stats,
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
    embedded_assets::link_object(
        &args,
        &bunfs_text_modules,
        &ctx,
        &embedded_assets,
        format,
        &mut obj_cleanup_paths,
        &mut obj_fingerprints,
        &mut obj_paths,
        &object_output_dir,
        &target,
    )?;
    // runtime archive), so the program's TLS slots get pages of their own.
    snap_image::push_tls_anchors(
        &mut obj_cleanup_paths,
        &mut obj_fingerprints,
        &mut obj_paths,
        &object_output_dir,
        &target,
    )?;
    // CTEVAL: the runner unit the entry hands to `js_cteval_enter`.
    if let Some(c) = &cteval {
        let runner = c.runner_object(&object_output_dir, &exe_path)?;
        obj_cleanup_paths.push(runner.clone());
        obj_fingerprints.push(None);
        obj_paths.push(runner);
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
    // The is_cross_* bindings are derived inside `link::build_and_run_link`, which is the
    // only consumer.

    // #1088 — staticlib output: bundle the object files into a `.a` / `.lib`
    // archive. Skip runtime / stdlib linking entirely; the Rust/C/C++ host
    // is expected to link `libperry_runtime.a` (and any extension archives
    // it uses) alongside our archive at its own link step. Codegen already
    // emits `perry_module_init` instead of `main` (see is_dylib branch in
    // codegen/entry.rs, which now also covers `staticlib`).
    if is_staticlib {
        return staticlib::link(
            &args,
            &compiled_features,
            &native_class_receipt,
            &ctx,
            exe_path,
            format,
            obj_cleanup_paths,
            obj_paths,
            staticlib_atom_image,
            &object_cache,
            &optimized_libs,
            &stdlib_lib_resolved,
            &target,
            verbose,
            &wasm_host_lib_resolved,
        );
    }

    // For dylib output, skip runtime/stdlib linking — symbols resolve from host at dlopen time
    if is_dylib {
        return dylib::link(
            &args,
            &native_class_receipt,
            &ctx,
            exe_path,
            format,
            is_linux,
            obj_cleanup_paths,
            obj_paths,
            &object_cache,
            &target,
            verbose,
        );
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

    let (image_objs, image_fps, mut image_prep, image_args) = snap_image::prepare(
        &args,
        &compiled_features,
        &ctx,
        &exe_path,
        format,
        &geisterhand_libs,
        &mut obj_fingerprints,
        &mut obj_paths,
        &object_output_dir,
        &optimized_libs,
        &runtime_lib,
        &stdlib_lib,
        &target,
        verbose,
        &wasm_host_lib,
        &lazy_import_candidates,
    )?;

    // CTEVAL: the runner's link wraps every `dispatch` entry with the
    // runtime's gate; the program's own link below does not.
    let cteval_wrap = cteval
        .as_ref()
        .map(|c| snap_image::ExtraLinkArgs::append(&c.wrap_args()));
    // ... and links the runner's runtime archives, whose call funnels check
    // what runtime code calls (`Session::runner_libs`).
    let (first_runtime_lib, first_stdlib_lib) = match &cteval {
        Some(c) => c.runner_libs(&runtime_lib, stdlib_lib.as_ref())?,
        None => (runtime_lib.clone(), stdlib_lib.clone()),
    };
    let first_link = std::time::Instant::now();
    let link_cache_status = build_and_run_link(
        &args.input,
        &ctx,
        target.as_deref(),
        &image_objs,
        &image_fps,
        &compiled_features,
        &first_runtime_lib,
        &first_stdlib_lib,
        geisterhand_libs.as_ref(),
        &optimized_libs.well_known_libs,
        optimized_libs.prefer_well_known_before_stdlib,
        &wasm_host_lib,
        &exe_path,
        format,
        args.debug_symbols,
        verbose,
        &lazy_import_candidates,
    )?;
    drop(cteval_wrap);
    drop(image_args);
    snap_image::verify(&exe_path, &mut image_prep)?;
    if let Some(c) = &cteval {
        if c.explicit() {
            eprintln!(
                "[cteval] runner link {} ms",
                first_link.elapsed().as_millis()
            );
        }
        // The program's link: no gate wrappers, and the image unit (when a
        // module is imaged) replaces the imaged modules' globals and attach
        // flags (the first link was the runner's).
        let image = c.run(&exe_path, &object_output_dir)?;
        let program_link = std::time::Instant::now();
        {
            let mut objs = image_objs.clone();
            let mut fps = image_fps.clone();
            if let Some(image) = image {
                objs.push(image.clone());
                fps.push(None);
                obj_cleanup_paths.push(image);
            }
            build_and_run_link(
                &args.input,
                &ctx,
                target.as_deref(),
                &objs,
                &fps,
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
                &lazy_import_candidates,
            )?;
        }
        if c.explicit() {
            eprintln!(
                "[cteval] program link {} ms",
                program_link.elapsed().as_millis()
            );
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

    platform_staging::stage(
        &args,
        &ctx,
        &exe_path,
        format,
        is_android,
        is_harmonyos,
        &project_root,
        &target,
    )?;

    if let Some(report) = &reach_report {
        report.finish(&exe_path)?;
    }
    if let Some(report) = source_need {
        if let Err(e) = report.finish(&exe_path) {
            eprintln!("[source-need] warning: {e:#}");
        }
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

    let (result_bundle_id, result_app_dir) = bundle::finish(
        &args,
        &build_cache_stats,
        &ctx,
        &exe_path,
        format,
        &i18n_config,
        &i18n_table,
        is_harmonyos,
        is_ios,
        is_tvos,
        is_visionos,
        is_watchos,
        &link_cache_status,
        &macos_bundle_layout,
        object_bytes_materialized,
        &object_cache,
        object_cache_paths_reused,
        object_cache_paths_stored,
        object_temp_writes,
        stem,
        &target,
    )?;

    emit_android_i18n_resources(
        is_android,
        i18n_table.as_ref(),
        i18n_config.as_ref(),
        &exe_path,
        format,
    );

    if link_cache_status.stats().linked {
        link_cache_status.check_relinked(&exe_path)?;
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

    // Last: a session keeps the lines told above with the build.
    let rest = build_cache_probe.write_manifest_after_success(
        &mut build_cache_stats,
        &ctx,
        &exe_path,
        target.as_deref(),
        &compiled_features,
        &build_cache_object_fingerprints,
        &build_cache_runtime_inputs,
        failed_modules.len(),
    );
    if let Some(kept) = &ctx.pass_results {
        let inputs = link_cache_status.inputs();
        kept.build
            .finish(rest.and_then(|rest| rest.linked_with(inputs, &build_cache_probe)))?;
    }

    let final_output_path = result_app_dir.unwrap_or(exe_path);
    let codegen_cache_stats = summarize_codegen_cache_stats(&object_cache);

    Ok(CompileResult {
        output_path: final_output_path,
        target: target.unwrap_or_else(|| "native".to_string()),
        bundle_id: result_bundle_id,
        is_dylib,
        codegen_cache_stats,
    })
}
