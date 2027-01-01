//! The `run_with_parse_cache` compile orchestrator (pure code move).
//!
//! This is the full driver that lowers, codegens, links, and packages a
//! TypeScript program. It was relocated wholesale out of `compile.rs` to keep
//! the trunk small; all helpers it relies on live in sibling modules and are
//! reached via `use super::*`.

use super::*;

#[cfg(any(
    not(feature = "backend-wasm"),
    not(feature = "backend-swiftui"),
    not(feature = "backend-glance"),
    not(feature = "backend-wear-tiles")
))]
use super::helpers::backend_disabled_msg;

use super::dev_session::{self, KeptWalks};
use anyhow::{Context, Result, anyhow, bail};
use perry_parser::reads;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use crate::OutputFormat;
use crate::compile_line::{self, Event};

mod c_archive;
mod c_library;
mod codegen_helpers;
mod cross_module_types;
pub(super) use codegen_helpers::configured_module_codegen_threads;
use codegen_helpers::namespace_local_function_wrapper_symbol;

mod dylib_target;
mod dynamic_imports;
mod explicit_target;
mod export_tables;
mod host_surface_guard;
mod imported_classes;
mod link_stage;
mod module_job;
mod module_options;
#[cfg(feature = "target-wasi")]
mod web_ffi;
#[cfg(feature = "target-wasi")]
mod web_runtime;
use dylib_target::{apple_dylib_cross_target, apple_sdk_sysroot, verify_dylib_target_linkable};

mod artifacts;
mod codegen_schedule;
use codegen_schedule::module_codegen_callable_count;

mod activation;

mod codegen_inputs;
mod link_set;
mod method_candidates;
mod object_output;

mod collect;
mod context;
mod hir_finish;
mod program_layouts;
mod program_prepass;
mod program_shape;
mod realm_reach;
mod session_knobs;
mod static_shapes;
pub(crate) use dynamic_imports::KeptDynamicImports;
use explicit_target::{
    ANDROID_WIDGET_TARGET_NAMES, IOS_WIDGET_TARGET_NAMES, WATCHOS_WIDGET_TARGET_NAMES,
    WEAROS_TILE_TARGET_NAMES, WEB_LEGACY_TARGET_NAMES, validate_explicit_target,
};
pub(crate) use export_tables::KeptTables;
pub(crate) use link_stage::{AtomCensuses, KeptSymbols};
pub(crate) use program_layouts::KeptCensus;
pub(crate) use static_shapes::BirthsPass;

/// What a perry built without `target-wasi` says for `--target web`; it never falls back to the previous backend.
#[cfg(any(test, not(feature = "target-wasi")))]
const WEB_NEEDS_WASI: &str = "--target web needs a Perry build with WASI support (the `target-wasi` feature), \
and this one has none. Install the npm package (`npm install -g @perryts/perry`), or rebuild with \
`cargo build --release -p perry --features target-wasi`; `--target web-legacy` is the previous backend.";

/// The CJS wrapper always materializes the evaluated `module.exports` as
/// the synthetic top-level `_cjs` binding. Keep this structural check here
/// (rather than keying on `.cjs`) because CommonJS packages commonly use
/// `.js` files too.
fn is_wrapped_cjs(module: &perry_hir::Module) -> bool {
    module
        .init
        .iter()
        .any(|stmt| matches!(stmt, perry_hir::Stmt::Let { name, .. } if name == "_cjs"))
}

/// Is `name`, declared by the module at `origin`, the record binding of a
/// wrapped CommonJS module, which is no member of a namespace?
fn is_cjs_record_of(ctx: &CompilationContext, origin: &str, name: &str) -> bool {
    perry_hir::is_cjs_record_export(name)
        && ctx
            .native_modules
            .get(Path::new(origin))
            .is_some_and(|module| module.is_cjs_record_export(name))
}

/// Same as [`run`] but accepts an optional in-memory [`ParseCache`] that
/// `perry dev` uses to reuse parsed ASTs across rebuilds in a single session.
/// Pass `None` for the batch-compile path.
pub fn run_with_parse_cache(
    args: CompileArgs,
    parse_cache: Option<&mut ParseCache>,
    format: OutputFormat,
    use_color: bool,
    verbose: u8,
) -> Result<CompileResult> {
    run(args, parse_cache, None, format, use_color, verbose)
}

/// One build of a `perry dev` session.
pub fn run_in_session(
    args: CompileArgs,
    session: &mut DevSession,
    format: OutputFormat,
    use_color: bool,
    verbose: u8,
) -> Result<CompileResult> {
    let recorded = !args.type_check && dev_session::is_on();
    let walks = recorded.then_some(&mut session.walks);
    let parse_cache = &mut session.parse_cache;
    let built = run(args, Some(parse_cache), walks, format, use_color, verbose);
    // A collection that failed did not get to drop them.
    if recorded && session.walks.has_records() {
        session.parse_cache.finish_lowering(true);
    }
    built
}

fn run(
    args: CompileArgs,
    parse_cache: Option<&mut ParseCache>,
    walks: Option<&mut KeptWalks>,
    format: OutputFormat,
    use_color: bool,
    verbose: u8,
) -> Result<CompileResult> {
    let _strip_tmp = super::strip_dedup::StripTmpGuard;
    perry_wpfacts::forget_disk();
    let _line = compile_line::show(format, args.quiet, verbose);
    let mut args = args;
    args.input = crate::commands::run::resolve_entry_file(Some(&args.input))?;
    let folders = [
        output_folder(&args).unwrap_or(Path::new(".")).to_path_buf(),
        std::env::temp_dir(),
    ];
    run_with_input(args, parse_cache, walks, format, use_color, verbose)
        .map_err(|error| disk_space::explain(error, folders.iter().map(PathBuf::as_path)))
}

fn output_folder(args: &CompileArgs) -> Option<&Path> {
    let folder = args.output.as_deref()?.parent()?;
    (!folder.as_os_str().is_empty()).then_some(folder)
}

fn run_with_input(
    mut args: CompileArgs,
    parse_cache: Option<&mut ParseCache>,
    walks: Option<&mut KeptWalks>,
    format: OutputFormat,
    use_color: bool,
    verbose: u8,
) -> Result<CompileResult> {
    if let Some(resolved) = args.target.as_deref().and_then(super::web_target::resolve) {
        if let Some(warning) = resolved.warning {
            eprintln!("{warning}");
        }
        args.target = Some(resolved.name.into());
    }
    // `wasi`, `wasip2`, the WASI triples and `--wasi-preview` name Perry's WASI
    // targets; fold them first so every later `args.target` read sees one name.
    args.target = super::resolve_wasi_target(args.target.take(), args.wasi_preview.as_deref())?;
    // The flag is folded into `target`; the build-cache key hashes the whole args.
    args.wasi_preview = None;
    c_library::check_target(&args.output_type, args.target.as_deref())?;
    super::native_files::check_sanitizer(&args)?;
    super::wasi_flavour::require_support(args.target.as_deref())?;
    // #13717: fail an unrecognized explicit `--target` up-front, before any
    // object is emitted for the host triple.
    validate_explicit_target(args.target.as_deref())?;
    explicit_target::validate_brotli(args.brotli, args.target.as_deref())?;
    if let Some(folder) = output_folder(&args) {
        // The linker writes there minutes from now, and creates no folder.
        fs::create_dir_all(folder)
            .with_context(|| format!("Cannot create the output folder {}", folder.display()))?;
    }
    if args.target.as_deref() == Some(explicit_target::WEB_PAGE_TARGET) {
        #[cfg(feature = "target-wasi")]
        return web_runtime::compile(args, parse_cache, format, use_color, verbose);
        #[cfg(not(feature = "target-wasi"))]
        bail!(WEB_NEEDS_WASI);
    }
    compile_target(args, parse_cache, walks, format, use_color, verbose, None)
}

fn compile_target(
    mut args: CompileArgs,
    mut parse_cache: Option<&mut ParseCache>,
    mut walks: Option<&mut KeptWalks>,
    format: OutputFormat,
    use_color: bool,
    verbose: u8,
    web_host: Option<&mut explicit_target::WebHost>,
) -> Result<CompileResult> {
    let started = std::time::SystemTime::now();
    if let Some(walks) = walks.as_deref_mut() {
        walks.begin_build();
    }
    let asked = reads::BuildLog::open();
    #[cfg(feature = "target-wasi")]
    let web_runtime = args.target.as_deref() == Some(explicit_target::WEB_PAGE_TARGET);
    #[cfg(feature = "target-wasi")]
    if web_runtime {
        args.target = Some(super::wasi_flavour::Flavour::P1.target().into());
    } else if args.target.as_deref() == Some("wasi") {
        perry_codegen::wasi_toolchain::check()?;
    }
    let session_knobs::SessionKnobs {
        typed_feedback,
        _source_remap,
        _unit_objects,
        trace_hir,
        opt_report_format,
    } = session_knobs::configure(&mut args, format, verbose)?;

    let context::ProgramContext {
        project_root,
        mut ctx,
        bunfs_text_modules,
        explain_lowering,
    } = context::create(&args, opt_report_format)?;
    let build_cache_probe = BuildCacheProbe::new(
        &args,
        &project_root,
        &ctx.cache_root,
        &ctx.cache_dir,
        started,
        asked,
    );
    let build_cache_stats = build_cache_probe.probe();
    if build_cache_stats.hit {
        if let OutputFormat::Json = format {
            build_cache_probe.print_json_hit(&build_cache_stats)?;
        } else if verbose > 0 {
            println!("Build cache hit: {}", build_cache_stats.reason);
        }
        return Ok(build_cache_probe.compile_result_for_hit());
    }

    match format {
        OutputFormat::Text => println!("Collecting modules..."),
        OutputFormat::Json => {}
    }

    // Tier 2.x: package.json + perry.toml + i18n + google_auth config
    // loading lifted into compile/host_config.rs::apply_pkg_and_toml_config.
    let mut collect = |ctx: &mut _| {
        let _warnings = reads::count_warnings();
        collect::run(&args, ctx, format, &mut parse_cache, &project_root, verbose)
    };
    let collect::Collected {
        i18n_config,
        i18n_translations,
        progress,
        bundled_extensions,
    } = match (collect_modules::record::Check::requested(), walks) {
        (None, None) => collect(&mut ctx)?,
        (None, Some(walks)) => walks.collect(&mut ctx, collect, || {
            Ok(context::create(&args, opt_report_format)?.ctx)
        })?,
        (Some(check), _) => {
            let mut recorded = |ctx: &mut CompilationContext| {
                reads::begin_build();
                ctx.walk_records = Some(Default::default());
                let (collected, session) = reads::capture(|| collect(ctx));
                let records = collect_modules::record::take(ctx, session);
                anyhow::Ok((collected?, records.expect("a recorded program")))
            };
            let (collected, first) = recorded(&mut ctx)?;
            let mut rebuilt = context::create(&args, opt_report_format)?.ctx;
            let (_, again) = recorded(&mut rebuilt)?;
            check.report(&ctx, &first, &again)?;
            collected
        }
    };
    if std::env::var("PERRY_COLLECT_ONLY").ok().as_deref() == Some("1") {
        collect_modules::reexport_prune::write_graph(&mut ctx, &args.input.canonicalize()?)?;
        return Ok(CompileResult {
            output_path: ctx.cache_dir.join("audit.json"),
            target: "module-graph".into(),
            bundle_id: None,
            codegen_cache_stats: None,
        });
    }

    // A session whose program is the one it built last has its executable.
    if let Some(kept) = &ctx.pass_results {
        let target = args.target.as_deref();
        if kept
            .build
            .ends_here(ctx.walked.as_ref(), &build_cache_probe, target)
        {
            let built = build_cache_probe.compile_result_for_hit();
            if let OutputFormat::Text = format {
                println!("Program unchanged: {}", built.output_path.display());
            }
            return Ok(built);
        }
    }

    // A C library is its native files alone: nothing of the regular pipeline
    // below has a part in it.
    if let Some(kind) = c_library::Kind::of(&args.output_type) {
        return c_library::build(kind, &args, &ctx, format, verbose);
    }

    // #15750: needs the whole static import graph, and runs before every
    // backend and HIR transform reads the module bodies.
    // R-TDZ-DONE: the same graph, for module-level let/const (first: it
    // reads the class start markers class_tdz strips).
    module_tdz::apply(&mut ctx);
    class_tdz::apply(&mut ctx);

    compile_line::tell(Event::Program {
        callables: ctx
            .native_modules
            .values()
            .map(module_codegen_callable_count)
            .sum(),
        analysed: perry_wpfacts::enabled(),
    });

    if let Some(result) =
        tiny_program::try_compile(&args, &ctx, web_host.is_some(), format, verbose)?
    {
        if let Some(host) = web_host {
            *host = explicit_target::WebHost::Tiny;
        }
        return Ok(result);
    }

    // #2309: tree-shake the final module graph — prune unreachable
    // node_modules modules and re-raise any deferred refusal that survives.
    // No-op unless tree-shaking is enabled.
    // The compile's one activation pass (dynamic reach runs it) and its roots
    // go to the facts (`perry_wpfacts::Activation`).
    let (activation, activation_roots) = activation::run(&args, &mut ctx)?;

    // --- Web/WASM target: emit WASM binary + JS runtime bridge ---
    if args
        .target
        .as_deref()
        .is_some_and(|t| WEB_LEGACY_TARGET_NAMES.contains(&t))
    {
        #[cfg(feature = "backend-wasm")]
        {
            return compile_for_wasm(&ctx, &args, format);
        }
        #[cfg(not(feature = "backend-wasm"))]
        {
            anyhow::bail!(backend_disabled_msg(
                args.target.as_deref().unwrap_or("web-legacy"),
                "backend-wasm",
            ));
        }
    }

    // --- Widget targets: emit platform-specific source + optional native provider ---
    if args
        .target
        .as_deref()
        .is_some_and(|t| IOS_WIDGET_TARGET_NAMES.contains(&t))
    {
        #[cfg(feature = "backend-swiftui")]
        {
            return compile_for_ios_widget(&ctx, &args, format);
        }
        #[cfg(not(feature = "backend-swiftui"))]
        {
            anyhow::bail!(backend_disabled_msg("ios-widget", "backend-swiftui"));
        }
    }
    if args
        .target
        .as_deref()
        .is_some_and(|t| WATCHOS_WIDGET_TARGET_NAMES.contains(&t))
    {
        #[cfg(feature = "backend-swiftui")]
        {
            return compile_for_watchos_widget(&ctx, &args, format);
        }
        #[cfg(not(feature = "backend-swiftui"))]
        {
            anyhow::bail!(backend_disabled_msg("watchos-widget", "backend-swiftui"));
        }
    }
    if args
        .target
        .as_deref()
        .is_some_and(|t| ANDROID_WIDGET_TARGET_NAMES.contains(&t))
    {
        #[cfg(feature = "backend-glance")]
        {
            return compile_for_android_widget(&ctx, &args, format);
        }
        #[cfg(not(feature = "backend-glance"))]
        {
            anyhow::bail!(backend_disabled_msg("android-widget", "backend-glance"));
        }
    }
    if args
        .target
        .as_deref()
        .is_some_and(|t| WEAROS_TILE_TARGET_NAMES.contains(&t))
    {
        #[cfg(feature = "backend-wear-tiles")]
        {
            return compile_for_wearos_tile(&ctx, &args, format);
        }
        #[cfg(not(feature = "backend-wear-tiles"))]
        {
            anyhow::bail!(backend_disabled_msg("wearos-tile", "backend-wear-tiles"));
        }
    }

    // Every target left links the runtime. Its archives must have the built-ins
    // of perry's realm tables; codegen reads the tables with the facts on or off.
    super::runtime_compat::check_archives(&ctx, args.target.as_deref())?;

    let i18n_table = hir_finish::run(
        &args,
        &mut ctx,
        format,
        &i18n_config,
        &i18n_translations,
        trace_hir,
        verbose,
    );

    let mut obj_paths = Vec::new();
    let mut obj_cleanup_paths = Vec::new();

    let program_shape::ProgramShape {
        entry_path,
        deferred_readiness,
        program_has_worker,
        program_has_thread_agents,
        thread_literal_module_prefixes,
        non_entry_module_names,
        native_provider_installs,
    } = program_shape::analyze(&args, &mut ctx, format, verbose)?;
    let sanitize_name = perry_codegen::symbol_names::module_prefix;

    let program_prepass::Prepass {
        exported_enums,
        class_proven_this_methods,
        class_proven_this_tower_methods,
        mut exported_object_literals,
        object_literal_writes,
        all_type_aliases,
        need,
        dropped_source,
        source_need_seconds,
        program_facts,
        native_class_receipt,
    } = program_prepass::run(activation, &activation_roots, &args, &mut ctx)?;

    let export_tables::ExportTables {
        exported_classes,
        class_canonical_path,
        exported_var_names,
        exported_append_names,
        exported_return_shapes,
        tables: export_tables,
    } = export_tables::build(
        &ctx,
        &ctx.native_modules,
        &mut exported_object_literals,
        object_literal_writes,
    )?;

    let export_tables::Tables {
        classes: _,
        exported_func_param_counts,
        exported_func_has_rest,
        exported_func_synthetic_arguments,
        exported_func_rest_and_arguments,
        exported_func_receivers,
        exported_func_return_types,
        all_module_exports,
        all_module_export_origin_names,
    } = &*export_tables;

    let target = args.target.clone();

    // Fail-fast for HarmonyOS: without the OHOS SDK we can't cross-compile the
    // runtime or invoke the link, and the downstream error chain is two
    // confusing messages instead of one. Check up front unless a prebuilt
    // harmonyos runtime is already on disk (the npm-distribution case, once
    // that ships). `find_runtime_library` is a borrowed-result, so we inspect
    // without propagating errors.
    if matches!(
        target.as_deref(),
        Some("harmonyos") | Some("harmonyos-simulator")
    ) && find_harmonyos_sdk().is_none()
        && find_runtime_library(target.as_deref()).is_err()
    {
        anyhow::bail!(
            "OHOS SDK not found. --target {} needs the OpenHarmony native SDK \
             (clang + musl sysroot) to cross-compile perry-runtime.\n\n\
             Install DevEco Studio from https://developer.huawei.com/consumer/en/develop \
             (the SDK ships under Preferences → SDK Platforms → OpenHarmony), or \
             download the standalone \"OpenHarmony SDK\" bundle.\n\n\
             Then export OHOS_SDK_HOME pointing at the SDK root — the directory \
             that contains `native/llvm/bin/clang` and `native/sysroot/`.\n\n\
             Common defaults already probed:\n  \
             - $HOME/Library/Huawei/Sdk  (macOS DevEco default)\n  \
             - $HOME/Huawei/Sdk          (Linux DevEco default)",
            target.as_deref().unwrap()
        );
    }

    // Pre-compute feature flags (moved out of parallel loop to avoid ctx mutation)
    // Whole-program: may `main` end without the event loop (binary size)?
    let program_is_synchronous = super::sync_program::program_is_synchronous(&ctx);
    let compiled_features: Vec<String> = if let Some(ref features_str) = args.features {
        let mut features: Vec<String> = features_str
            .split(',')
            .map(|f| f.trim().to_string())
            .filter(|f| !f.is_empty())
            .collect();
        let is_mobile = is_android_target(target.as_deref())
            || matches!(
                target.as_deref(),
                Some("ios")
                    | Some("ios-simulator")
                    | Some("visionos")
                    | Some("visionos-simulator")
                    | Some("watchos")
                    | Some("watchos-simulator")
                    | Some("tvos")
                    | Some("tvos-simulator")
                    | Some("harmonyos")
                    | Some("harmonyos-simulator")
            );
        if is_mobile {
            features.retain(|f| f != "plugins");
        }
        if features.iter().any(|f| f == "plugins") {
            ctx.needs_plugins = true;
        }
        // Auto-enable the HarmonyOS NAPI entry wrapper. Without this the
        // linked .so has no `napi_module_register` call and the ArkTS shim
        // fails at import time with "module entry not found".
        if matches!(
            target.as_deref(),
            Some("harmonyos") | Some("harmonyos-simulator")
        ) && !features.iter().any(|f| f == "ohos-napi")
        {
            features.push("ohos-napi".to_string());
        }
        features
    } else if matches!(
        target.as_deref(),
        Some("harmonyos") | Some("harmonyos-simulator")
    ) {
        // User didn't pass --features at all; still auto-enable ohos-napi.
        vec!["ohos-napi".to_string()]
    } else {
        Vec::new()
    };

    let mut ffi_functions = codegen_inputs::ffi_functions(&ctx);
    ffi_functions.extend(super::native_files::signatures(&ctx)?);

    // #1110 (follow-up): every loaded `perry.nativeLibrary` static
    // archive carries unresolved references to `perry_ffi_promise_new`
    // / `perry_ffi_promise_resolve_bits` / `perry_ffi_spawn_blocking`
    // (the C-ABI shims that perry-ffi declares and perry-stdlib
    // defines — see `crates/perry-stdlib/src/perry_ffi_async.rs`).
    // Wrappers like `@perryts/storekit` invariably use them — every
    // `returns: "promise"` manifest entry compiles to a perry-ffi
    // call site that pulls the symbol in. If the user's TS source
    // never touched anything else from `perry-stdlib`'s surface, the
    // existing `ctx.needs_stdlib` heuristic stayed `false` and the
    // link command was `Linking (runtime-only)…`, with the
    // perry_ffi_* symbols then surfacing as `Undefined symbols for
    // architecture arm64` at the final ld step. Force-enable stdlib
    // linkage whenever any nativeLibrary manifest is loaded.
    // Android UI also calls the perry-ffi async shims, even when the TS
    // program imports only perry/ui. Decide this before optimized-library
    // selection and the undefined-symbol scan, not just at the final link.
    if !ctx.native_libraries.is_empty() || (ctx.needs_ui && is_android_target(target.as_deref())) {
        ctx.needs_stdlib = true;
    }

    let codegen_inputs::CodegenInputs {
        js_module_specifiers,
        i18n_snapshot,
        verify_native_regions,
        disable_buffer_fast_path,
        cache_enabled,
    } = codegen_inputs::collect(&args, &ctx, &i18n_config, &i18n_table, &typed_feedback);
    // Target dir name for the cache layout. Using the resolved LLVM triple
    // keeps cross-compile caches from colliding with native-host caches.
    let cache_target_dir = target.as_deref().unwrap_or("host");
    let perry_version = env!("CARGO_PKG_VERSION");

    let dynamic_imports::DynamicImportTables {
        namespaces,
        import_call_paths,
        per_module_dyn_import_targets,
        program_may_register_loader_hooks,
    } = dynamic_imports::build(
        &ctx,
        &args,
        &entry_path,
        all_module_exports,
        program_has_worker,
    )?;
    // A program that can register a loader hook, or resolve a builtin by a
    // run-time name, can reach `node:crypto` by name.
    ctx.crypto_names_open |= program_may_register_loader_hooks;
    // A registered loader hook can import `node:perf_hooks` and replace
    // `performance.now`, so a `performance.now()` site stays a property read
    // and the family it reads is installed.
    if program_may_register_loader_hooks && ctx.uses_performance_now {
        ctx.uses_perf_hooks = true;
        ctx.uses_thread_codec = true;
    }

    let codegen_schedule::Schedule {
        total_codegen_modules,
        codegen_modules_started,
        codegen_modules_completed,
        codegen_started,
        codegen_progress_enabled,
        codegen_budget,
        codegen_modules,
        module_memory_estimates,
        module_start_order,
        module_jobs,
    } = codegen_schedule::plan(&ctx, format);
    compile_line::tell(Event::Modules(module_memory_estimates.clone()));
    let object_output::ObjectOutput {
        object_staging,
        no_link_destination,
        object_output_dir,
    } = object_output::stage(&args, total_codegen_modules)?;
    let method_candidates::MethodCandidates {
        native_module_paths_by_prefix,
        object_literal_method_candidates,
    } = method_candidates::collect(&ctx, &exported_object_literals);
    // Design GC_EFFECTS_AT_BUILD §4.4 (slice 4): the runtime provider set is
    // computed from HIR here, before codegen, and the link set (the
    // auto-optimize runtime/stdlib build or the prebuilt archives) is resolved
    // from it. Codegen does not add providers: every registry symbol a module
    // emits is checked against this set (`check_emitted_providers`), on a
    // fresh compile and on an object-cache hit alike. Order: HIR → features +
    // providers → link set → (GC effects table, slice 5) → codegen → link.
    //
    // Compiled-package code can call provider FFI without any matching
    // import in `ctx.native_module_imports` (Effect's `Stream` lowers to
    // `js_readable_stream_*`, Express's server to
    // `js_node_http_create_server`), so the import-driven flips alone miss
    // them; the HIR pass sees the native surfaces themselves.
    //
    // After this pass `ctx.needs_stdlib` is the one answer to "is
    // perry-stdlib linked", and codegen reads that same answer: the entry
    // prologue's `js_stdlib_init_dispatch`, the worker-entry registrations
    // and the cron arms of the event loop all exist because stdlib's symbols
    // are on the link line. A provider-only program (`new SQL()` from "bun",
    // an Effect `Stream`) links stdlib here, so it initializes it too;
    // otherwise its handle dispatchers stay unregistered.
    let program_providers = perry_codegen::providers::join_providers(
        ctx.module_pool.read(&ctx.native_modules, |_, module| {
            perry_codegen::providers::module_providers(module)
        }),
        &perry_codegen::providers::ProviderInputs {
            routing: &ctx.native_routing,
            entry_install_hooks: &native_provider_installs,
            uses_crypto_builtins: ctx.uses_crypto_builtins,
        },
    );
    for owner in &program_providers {
        use perry_codegen::ext_registry::OwnerKind;
        match *owner {
            OwnerKind::Stdlib { feature } => {
                // The auto-optimize layer (`build_optimized_libs`) rebuilds
                // perry-stdlib with only the features
                // `compute_required_features` derives from
                // `native_module_imports`; a provider reached without an
                // import adds its feature here so the rebuild includes the
                // providing module (#835/#846).
                ctx.needs_stdlib = true;
                if let Some(feat) = feature {
                    ctx.extra_stdlib_features.insert(feat);
                }
            }
            OwnerKind::WellKnown(key) => {
                // Inserting into native_module_imports flips the well-known
                // mechanism for this binding; `needs_stdlib` is what brings
                // the well-known libs onto the link line.
                ctx.native_module_imports.insert(key.to_string());
                ctx.needs_stdlib = true;
            }
        }
    }
    // The native-browser embedder links perry-runtime and this program's
    // objects only; perry-stdlib is not in its link set. What a native-browser
    // program needs from the Web platform is the realm's (feature detection
    // selects nothing for it), so a stdlib requirement that remains here is a
    // call into an archive the target cannot link: reject it now, naming what
    // needs it, instead of leaving undefined symbols for the embedder's link.
    if ctx.native_browser_code_type.is_some() && ctx.needs_stdlib {
        let mut needs: Vec<String> = ctx
            .native_module_imports
            .iter()
            .map(|module| format!("module `{module}`"))
            .collect();
        for owner in program_providers.iter() {
            if let perry_codegen::ext_registry::OwnerKind::Stdlib { feature } = owner {
                needs.push(format!("stdlib provider {feature:?}"));
            }
        }
        needs.sort();
        needs.dedup();
        bail!(
            "--native-browser-code-type links no perry-stdlib, but this program needs it ({})",
            if needs.is_empty() {
                "a stdlib runtime feature".to_string()
            } else {
                needs.join(", ")
            }
        );
    }
    let program_providers = std::sync::Arc::new(program_providers);
    // A module the program links without importing it (`net` for a program
    // that reaches `child_process`, whose stdio pipes are net sockets:
    // `optimized_libs::well_known_iteration_set`) carries its own stdlib
    // requirement, as an import of it would (`perry_hir::requires_stdlib`):
    // perry-ext-net resolves against perry-stdlib (perry-ffi's promise shims,
    // the TLS client preflight).
    if optimized_libs::well_known_iteration_set(&ctx)
        .iter()
        .any(|module| perry_hir::requires_stdlib(module))
    {
        ctx.needs_stdlib = true;
    }

    // A standalone WASI build links against the wasm32 runtime after
    // codegen and has no native link set.
    #[cfg(feature = "target-wasi")]
    let native_link_set_skipped = target
        .as_deref()
        .is_some_and(|t| super::wasi_flavour::Flavour::from_target(t).is_some());
    #[cfg(not(feature = "target-wasi"))]
    let native_link_set_skipped = false;

    // Issue #76 — the wasmi host archive. A program that references
    // `WebAssembly.*` sets `ctx.needs_wasm_runtime` (feature_detect.rs);
    // `--enable-wasm-runtime` is an explicit override folded into the same
    // flag, so every downstream step (the `wasm-host` install, the host's
    // registration in the generated installer object, the library link and
    // the symbol-stub scan) treats both alike. `libperry_wasm_host.a` is built
    // with the runtime archives when perry is built; it is located here, never
    // built.
    if args.enable_wasm_runtime {
        ctx.needs_wasm_runtime = true;
    }
    let use_wasm_host = ctx.needs_wasm_runtime;
    let wasm_host_lib_resolved = if use_wasm_host && !native_link_set_skipped {
        find_wasm_host_library(target.as_deref())
    } else {
        None
    };

    let link_set::LinkSet {
        optimized_libs,
        component_host_lib,
        gc_effects,
    } = link_set::resolve(
        &args,
        &compiled_features,
        &ctx,
        format,
        native_link_set_skipped,
        &target,
        verbose,
    )?;
    let module_pool = ctx
        .module_pool
        .of_width(module_jobs)
        .map_err(|error| anyhow!("failed to create module codegen pool: {error}"))?;
    // One set for the program; every module's options share it.
    let program_deferred_module_prefixes: std::sync::Arc<std::collections::HashSet<String>> =
        std::sync::Arc::new(
            ctx.native_modules
                .iter()
                .filter(|(_, m)| m.init_kind != perry_hir::ModuleInitKind::Eager)
                .map(|(_, m)| sanitize_name(&m.name))
                .collect(),
        );
    let modules_reaching_tla = super::init_order::modules_reaching_tla(&ctx);
    // Reuse the exact import-route preparation in both passes. The contract
    // pass releases each module's metadata before visiting the next module;
    // the second pass prepares owned options before releasing the HIR graph.
    let module_options_env = module_options::ModuleOptionsEnv {
        all_module_export_origin_names,
        all_module_exports,
        all_type_aliases: &all_type_aliases,
        args: &args,
        bundled_extensions: &bundled_extensions,
        cjs_namespace_paths: &namespaces.cjs_namespace_paths,
        class_canonical_path: &class_canonical_path,
        class_proven_this_methods: &class_proven_this_methods,
        class_proven_this_tower_methods: &class_proven_this_tower_methods,
        compiled_features: &compiled_features,
        ctx: &ctx,
        edges: super::resolve::edges::Edges::new(&ctx),
        namespace_starts: Default::default(),
        deferred_namespace_export_targets: &namespaces.deferred_namespace_export_targets,
        deferred_readiness: &deferred_readiness,
        disable_buffer_fast_path,
        dyn_target_paths: &namespaces.dyn_target_paths,
        import_call_paths: &import_call_paths,
        entry_path: &entry_path,
        exported_classes: &exported_classes,
        exported_enums: &exported_enums,
        exported_func_has_rest,
        exported_func_param_counts,
        exported_func_return_types,
        exported_func_synthetic_arguments,
        exported_func_rest_and_arguments,
        exported_func_receivers,
        exported_object_literals: &exported_object_literals,
        exported_return_shapes: &exported_return_shapes,
        exported_var_names: &exported_var_names,
        exported_append_names: &exported_append_names,
        ffi_functions: &ffi_functions,
        gc_effects: &gc_effects,
        i18n_snapshot: &i18n_snapshot,
        js_module_specifiers: &js_module_specifiers,
        modules_reaching_tla: &modules_reaching_tla,
        namespace_reexport_targets: &namespaces.namespace_reexport_targets,
        native_module_paths_by_prefix: &native_module_paths_by_prefix,
        native_provider_installs: &native_provider_installs,
        non_entry_module_names: &non_entry_module_names,
        object_literal_method_candidates: &object_literal_method_candidates,
        opt_report_format,
        per_module_dyn_import_targets: &per_module_dyn_import_targets,
        per_module_namespace_entries: &namespaces.per_module_namespace_entries,
        program_deferred_module_prefixes: &program_deferred_module_prefixes,
        program_has_thread_agents,
        program_has_worker,
        program_is_synchronous,
        program_may_register_loader_hooks,
        target: &target,
        thread_literal_module_prefixes: &thread_literal_module_prefixes,
        verify_native_regions,
    };
    let mut module_options = module_options::PreparedOptions::of(&module_options_env, &module_pool);
    let program_layouts::Layouts {
        constructor_contracts,
        program_layouts,
    } = program_layouts::compute(&args, &ctx, &module_options, program_facts.as_deref())?;
    // Design step 4 (DESIGN 7.2): link-time ShapeIds. Collect the content of
    // every class birth each module's string pool will mint — from codegen's
    // own derivation, run on the options the module's codegen gets — and
    // assign each distinct content one id in the static band, probing on
    // collision. A module then embeds the ids of its own contents; nothing
    // is keyed by class name.
    let static_shape_started = Instant::now();
    // The whole-program steps between the front end and module codegen can
    // run for minutes on a large graph. Each names itself when it starts and
    // ends, with its time and resident memory, so a stalled or growing step
    // shows in the log.
    let program_step = |label: &str, started: Option<Instant>| {
        if !codegen_progress_enabled {
            return;
        }
        let resident = super::host_memory::resident_note();
        match started {
            None if perry_codegen::phase_lines() => {}
            None => eprintln!("[perry] codegen: {label}{resident}"),
            Some(started) => eprintln!(
                "[perry] codegen: {label} done in {:.1}s{resident}",
                started.elapsed().as_secs_f64()
            ),
        }
    };
    // I32 at rest (PR C): the facts run before the births pre-pass, whose
    // class birth contents carry the I32 field lanes the facts admit
    // (`perry_codegen` `expr::rest_fields`), so a module's mint and the
    // program's static ids name the same contents.
    // wpfacts (whole-program invariance facts, slice 1): one more
    // whole-program pre-pass over the final HIR. It removes no check yet:
    // each module's codegen gets only the digest of the facts it can observe
    // (object-cache key) and, in a contract build, the claims section the
    // runtime checks. See `program_facts.rs` for the knobs.
    program_step("births pre-pass", None);
    // ACCBUILD3: a proven accessor site calls the holder's accessor by the
    // symbol its own module emits, named from the holder's module and class.
    // ONCHANGE3: the same for a proven method call's body entry.
    let accessor_symbol = |holder: &str,
                           class_id: u32,
                           func: u32,
                           key: &str,
                           member: super::program_facts::Member| {
        use super::program_facts::Member;
        let hir = ctx.native_modules.get(&PathBuf::from(holder))?;
        let prefix = compute_module_prefix(holder, &ctx.project_root, &ctx.module_prefix_overrides);
        match member {
            Member::Method => {
                super::program_facts::method_symbol_in(hir, &prefix, class_id, func, key)
            }
            Member::Get | Member::Set => super::program_facts::accessor_symbol_in(
                hir,
                &prefix,
                class_id,
                func,
                key,
                member == Member::Set,
            )
            .map(|s| (s, perry_codegen::DirectAbi::default())),
        }
    };
    let program_tables = static_shapes::ProgramTables {
        module_pool: &module_pool,
        constructor_contracts: &constructor_contracts,
        program_layouts: &program_layouts,
        program_facts: &program_facts,
        accessor_symbol: &accessor_symbol,
    };
    let layout_bands = super::layout_bands::request(&args)?;
    let static_shapes::StaticShapes {
        module_births,
        static_shape_ids,
        program_layout_ordinals,
        class_final_shapes,
        program_class_shape_ids,
        desc_rows,
    } = static_shapes::assign(
        &ctx,
        &mut module_options,
        &program_tables,
        &exported_object_literals,
        &program_step,
        static_shapes::ShapeImage {
            static_shape_started,
            dynamic_layouts: args.native_host.native_dynamic_layouts,
            layout_bands: &layout_bands,
            executable: args.output_type == "executable",
            target: target.as_deref(),
        },
        // A build that must lower every module takes no births over either.
        ctx.pass_results
            .as_deref()
            .filter(|_| cache_enabled)
            .map(|kept| &kept.births),
    )?;
    let realm_reach = realm_reach::close(&ctx)?;
    let reach_report = super::reach_report::start(&ctx, args.output_type != "executable")?;
    let cteval = super::cteval::start(
        &ctx,
        target.as_deref(),
        super::cteval::AgentReach {
            worker: program_has_worker,
            thread_agents: program_has_thread_agents,
            builtins_by_runtime_name: program_may_register_loader_hooks,
        },
        args.output_type == "executable",
    )?;
    // Finished LLVM units by the content of their IR, for the module jobs and
    // for the units the link stage compiles on this thread.
    let unit_store = (cache_enabled || ctx.unit_names.is_some())
        .then(|| super::object_cache::unit_store_identity(perry_version))
        .flatten()
        .map(|identity| match cache_enabled {
            true => perry_codegen::unit_cache::UnitStore::open(
                &ctx.cache_dir,
                cache_target_dir,
                identity,
            ),
            false => perry_codegen::unit_cache::UnitStore::naming(identity),
        });
    let _unit_store = perry_codegen::unit_cache::enter(unit_store.clone());
    // A CTEVAL build compiles every module: the candidate set comes from
    // each module's codegen, which a cached object would skip. So does a build
    // that checks the unit store.
    let object_cache = ObjectCache::new(
        &ctx.cache_dir,
        cache_target_dir,
        cache_enabled && cteval.is_none() && !perry_codegen::unit_cache::check_requested(),
    );
    let mut source_need = super::source_need::start(need, &dropped_source, source_need_seconds)?;
    // fninfer (decision 140): per-function inferred signatures over the
    // final HIR. Measurement dump only (`PERRY_FNINFER_DUMP=<path>`).
    super::fn_infer::dump(&ctx.native_modules);
    let static_shape_ids_by_module = static_shapes::by_module(
        &ctx,
        &module_options,
        module_births,
        &static_shape_ids,
        &program_layouts,
        static_shape_started,
    )?;
    // Design step 4: the program's static shape seed set — every seedable
    // static id some module's guards embed — collected from each module's
    // codegen (or its cache sidecar on a hit) and linked as one seed unit.
    let program_static_seeds: std::sync::Mutex<BTreeMap<u32, perry_codegen::BirthShape>> =
        std::sync::Mutex::new(BTreeMap::new());
    // Finish cross-module option preparation while the complete HIR graph is
    // available. Jobs then own their input, so lowering can release each HIR
    // before LLVM starts. The link phase needs only names and export metadata.
    let options_started = Instant::now();
    program_step("module options", None);
    // A module's static shape ids and class shape slice are taken when its
    // job starts, not here: the slice includes the producer classes of every
    // short-spread candidate, so prepared for all modules at once it held
    // the program's class shapes once per module.
    let slice_shape_ids = |path: &PathBuf, opts: &mut perry_codegen::CompileOptions| {
        opts.program_layout_ordinals = std::sync::Arc::clone(&program_layout_ordinals);
        if let Some((ids, class_ids)) = static_shape_ids_by_module.get(path) {
            opts.static_shape_ids = ids.clone();
            for cid in class_ids.iter() {
                if let Some(finals) = class_final_shapes.get(cid) {
                    opts.static_shape_ids.extend(finals.iter().cloned());
                }
            }
            opts.static_shape_ids.sort();
            opts.static_shape_ids.dedup();
            opts.program_class_shape_ids =
                program_class_shape_ids.restricted_to(class_ids.iter().copied());
        }
    };
    let prepared_options = module_options::prepare_all(
        &module_options_env,
        &program_tables,
        &codegen_modules,
        module_options,
        &realm_reach,
    );
    program_step("module options", Some(options_started));
    // `family_reach`, for the generated installer below.
    let family_live = crate::commands::stdlib_installs::family_live(program_facts.as_deref());
    // Per-module options now own the facts needed by lowering. Release the
    // program's preparation inputs before any LLVM worker starts.
    drop((
        exported_classes,
        exported_return_shapes,
        class_canonical_path,
        exported_object_literals,
        program_facts,
        std::sync::Arc::clone(&program_layouts),
        constructor_contracts,
        static_shape_ids,
        object_literal_method_candidates,
    ));
    // The P1 installer runs after module jobs consume the executable HIR.
    #[cfg(feature = "target-wasi")]
    if web_runtime && ctx.needs_ui && ctx.native_modules.contains_key(&entry_path) {
        ctx.web_dom_is_closed = optimized_libs::web_dom_is_closed(&ctx);
    }
    let mut prepared_options = prepared_options;
    let direct_calls = super::native_files::direct_calls(&ctx);
    if !direct_calls.is_empty() {
        for options in prepared_options.iter_mut().flatten() {
            (options.import_function_ffi_aliases).extend(direct_calls.iter().cloned());
        }
    }
    #[cfg(feature = "target-wasi")]
    if web_runtime {
        ctx.web_ffi =
            web_ffi::bind_declares(&ctx, &codegen_modules, &mut prepared_options, args.quiet);
    }
    let mut owned_modules = std::mem::take(&mut ctx.native_modules);
    for (path, module) in &owned_modules {
        let mut link_module = perry_hir::Module::new(module.name.clone());
        link_module.exports = module.exports.clone();
        link_module.exported_functions = module.exported_functions.clone();
        ctx.native_modules.insert(path.clone(), link_module);
    }
    let module_inputs: Vec<_> = codegen_modules
        .iter()
        .zip(prepared_options)
        .map(|(path, opts)| {
            std::sync::Mutex::new(Some((
                owned_modules
                    .remove(path)
                    .expect("scheduled module owns its HIR"),
                opts,
            )))
        })
        .collect();
    drop(owned_modules);
    // The program's facts, layouts and HIR are gone; give their pages back
    // before the codegen workers allocate the compile's peak.
    release_freed_heap();
    let module_job_env = module_job::ModuleJobEnv {
        args: &args,
        codegen_modules_completed: &codegen_modules_completed,
        codegen_modules_started: &codegen_modules_started,
        codegen_progress_enabled,
        codegen_started,
        ctx: &ctx,
        no_link_destination: &no_link_destination,
        object_cache: &object_cache,
        object_output_dir: &object_output_dir,
        perry_version,
        program_providers: &program_providers,
        program_static_seeds: &program_static_seeds,
        progress: &progress,
        total_codegen_modules,
        typed_feedback: &typed_feedback,
        unit_store: &unit_store,
    };
    let compile_module_job = |path: &PathBuf,
                              owned_hir: perry_hir::Module,
                              opts: Result<perry_codegen::CompileOptions, String>|
     -> Result<NativeObjectArtifact, String> {
        let result = module_job::compile_module_job(&module_job_env, path, owned_hir, opts);
        // The summary of all failures waits for the last module; a large
        // program reaches it long after this one.
        if let Err(error) = &result
            && codegen_progress_enabled
            && total_codegen_modules > 1
        {
            eprintln!("[perry] codegen: module {} FAILED: {error}", path.display());
        }
        result
    };
    let compile_results = module_job::run_all(
        module_job::JobSchedule {
            module_pool: &module_pool,
            module_jobs,
            codegen_budget: &codegen_budget,
            module_start_order: &module_start_order,
            module_memory_estimates: &module_memory_estimates,
        },
        &codegen_modules,
        &module_inputs,
        &slice_shape_ids,
        &compile_module_job,
    );
    compile_line::tell(Event::Linking);
    if let Some(kept) = &ctx.pass_results {
        let entries = &kept.cache_entries;
        entries.finish("cache entries", |path| {
            ctx.native_modules.contains_key(path)
        });
    }
    if let Some(report) = &mut source_need {
        report.capture(&ctx, &codegen_modules, &compile_results);
    }
    let artifacts::Artifacts {
        failed_modules,
        object_cache_paths_reused,
        object_cache_paths_stored,
        object_temp_writes,
        object_bytes_materialized,
        obj_fingerprints,
    } = artifacts::collect(
        &args,
        &codegen_modules,
        compile_results,
        &ctx,
        format,
        artifacts::ObjectOutputs {
            obj_cleanup_paths: &mut obj_cleanup_paths,
            obj_paths: &mut obj_paths,
            object_cache: &object_cache,
            parse_cache: &parse_cache,
        },
        verbose,
    )?;
    if let Some(store) = &unit_store {
        store.trim();
        let (reused, compiled) = store.counts();
        if std::env::var("PERRY_DEV_VERBOSE").as_deref() == Ok("1") && reused + compiled > 0 {
            eprintln!("  • LLVM units: {reused} reused, {compiled} compiled");
        }
    }

    if let Some(path) =
        super::native_files::write_object(&ctx, target.as_deref(), &object_output_dir)?
    {
        obj_cleanup_paths.push(path.clone());
        obj_paths.push(path);
    }

    if let Some(host) = web_host.filter(|_| ctx.needs_ui) {
        *host = explicit_target::WebHost::Dom;
    }
    link_stage::finish(link_stage::LinkInputs {
        args,
        #[cfg(feature = "target-wasi")]
        web_runtime,
        #[cfg(feature = "target-wasi")]
        web_loop: web_runtime && (ctx.needs_ui || ctx.web_ffi || !program_is_synchronous),
        native_class_receipt,
        build_cache_probe,
        build_cache_stats,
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
        obj_cleanup_paths,
        obj_fingerprints,
        obj_paths,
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
        target,
        typed_feedback,
        use_color,
        use_wasm_host,
        verbose,
        wasm_host_lib_resolved,
    })
}

/// Return the memory freed by the program-wide phases to the OS.
///
/// The compiler runs on the system allocator. glibc keeps freed blocks below
/// the top of its main arena mapped, and the whole-program facts, layouts and HIR
/// are built there by the main thread: on a large program 1.5-2.5 GB that
/// the codegen workers never reuse (each takes its own arena), so it sat
/// under the codegen peak. `malloc_trim(0)` hands those pages back (one
/// pass over the arenas, 20-200 ms). The retention was measured on glibc,
/// the only C library here with this call; others are left as they are.
fn release_freed_heap() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: malloc_trim takes no pointers; it only releases free heap pages.
    unsafe {
        libc::malloc_trim(0);
    }
}
