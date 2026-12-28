//! Project configuration, build-time codegen steps and module collection, up to
//! a lowered, named program graph.

use super::*;

/// What module collection hands the rest of the compile.
pub(super) struct Collected {
    pub(super) i18n_config: Option<perry_transform::i18n::I18nConfig>,
    pub(super) i18n_translations: BTreeMap<String, BTreeMap<String, String>>,
    pub(super) progress: VerboseProgress,
    pub(super) bundled_extensions: Vec<(PathBuf, String)>,
}

pub(super) fn run(
    args: &CompileArgs,
    ctx: &mut CompilationContext,
    format: OutputFormat,
    parse_cache: &mut Option<&mut ParseCache>,
    project_root: &PathBuf,
    verbose: u8,
) -> Result<Collected> {
    let (i18n_config, i18n_translations) =
        apply_pkg_and_toml_config(&args, &project_root, ctx, format)?;
    ctx.solid_client = ctx.solid_jsx.runtime_for(&args.input)?.is_some();

    // #1680 (Phase 2 of #1677): run host-declared build-time codegen steps
    // (e.g. `ajv/standalone`, `prisma generate`) before module collection so
    // the eval-free generated output is on disk for the normal compile path.
    let skip_codegen = args.no_codegen || codegen_steps::skip_from_env();
    codegen_steps::run_codegen_steps(&ctx, skip_codegen, format)?;

    // Reproduce bundler-injected file-map modules (for example OpenCode's
    // `opencode-web-ui.gen.ts`) after upstream preparation has populated the
    // asset directory and before the import graph is resolved.
    asset_modules::generate(&args.asset_module, ctx, format)?;
    module_aliases::register(&args.module_alias, ctx)?;

    // #1681 (Phase 3 of #1677): self-hosted build-time `precompile(...)`.
    // If this is the capture subprocess, enter capture mode; otherwise, when
    // the entry uses `precompile(`, compile+run it via Perry itself (no node,
    // no V8) to evaluate the codegen at build time and install the captured
    // generated sources for the main compile below.
    precompile_capture::prepare_precompile(&args, ctx, format)?;

    maybe_init_type_checker(&args, &project_root, format, ctx)?;

    let mut visited = HashSet::new();
    let skip_transforms = args
        .target
        .as_deref()
        .is_some_and(|t| WEB_LEGACY_TARGET_NAMES.contains(&t));
    let progress = VerboseProgress::new(format, verbose);

    // Issue #444: canonicalize the user's entry path once so collect_modules
    // can compare every module's canonical path against it and set
    // `is_entry_module=true` only on the actual entry (driving
    // `import.meta.main`). Failures fall through silently — collect_modules
    // canonicalizes again and would surface any IO error there.
    if ctx.entry_canonical.is_none() {
        if let Ok(c) = args.input.canonicalize() {
            ctx.entry_canonical = Some(c);
        }
    }

    let entry = ctx.entry_canonical.as_deref().unwrap_or(&args.input);
    let entry = collect_modules::module_name(&ctx.project_root, entry);
    ctx.class_ids = super::super::class_numbering::first_walk(args, &entry);
    let class_ids = ctx.class_ids.clone();

    // The sources this walk prepares feed the second walk
    // (`rerun_collect_with_class_field_types`), which drops them.
    let mut prepared_sources = collect_modules::PreparedSources::default();
    collect_modules::collect_modules_with_sources(
        &args.input,
        ctx,
        &mut visited,
        format,
        args.target.as_deref(),
        &class_ids,
        skip_transforms,
        &progress,
        parse_cache.as_deref_mut(),
        collect_modules::WalkSources::Keep(&mut prepared_sources),
    )?;

    // Bundle extensions if --bundle-extensions specified
    let bundled_extensions: Vec<(PathBuf, String)> =
        if let Some(ext_dir) = args.bundle_extensions.clone() {
            bundle_extensions_into_ctx(
                &ext_dir,
                &args,
                ctx,
                &mut visited,
                &class_ids,
                skip_transforms,
                &progress,
                parse_cache.as_deref_mut(),
                format,
                &mut prepared_sources,
            )?
        } else {
            Vec::new()
        };

    // Declared addons can be reached by computed loaders, with no literal
    // graph edge. Admit them before settling the lowering census as well.
    collect_modules::collect_declared_addons(ctx, args.target.as_deref())?;

    rerun_collect_with_class_field_types(
        &args,
        ctx,
        &mut visited,
        &class_ids,
        skip_transforms,
        &progress,
        parse_cache.as_deref_mut(),
        format,
        prepared_sources,
    )?;

    progress.front_end_done();
    if let Some(cache) = parse_cache.as_deref_mut() {
        cache.finish_lowering(ctx.walk_records.is_some());
    }

    collect_modules::record::walks_ended(ctx)?;

    super::super::lowered_program::settle(ctx)?;
    // Select from the surviving HIR, never from the wrapper's discarded
    // dynamic loader. In particular a dead createRequire import cannot
    // select URL/dgram, or contribute opaque keys to streams selection.
    collect_modules::feature_detect::detect_program_optional_feature_usage(ctx)?;
    super::super::loader_sites::link_builtins_loaded_by_value(ctx);

    collect_modules::collect_declared_addons(ctx, args.target.as_deref())?;
    // The lowering and the closed-world bit above saw every open addon; one
    // first admitted here would be linked against a census that missed it.
    anyhow::ensure!(
        !admit_open_native_addons(ctx),
        "an open Node-API addon was admitted after the program's dynamic-code census"
    );

    // "Just works" transparency (#466 follow-up): when perry auto-preferred a
    // bundled PARTIAL well-known binding over a `node_modules/<pkg>` copy the
    // user actually installed, say so once per package. The build still
    // succeeds (this is the zero-config path); the note points at the escape
    // hatch for anyone who needs the full npm surface.
    if matches!(format, OutputFormat::Text) && !ctx.partial_binding_autoprefers.is_empty() {
        for pkg in &ctx.partial_binding_autoprefers {
            let krate = if perry_hir::is_bs3_owner(pkg) {
                "perry-stdlib".to_owned()
            } else {
                self::well_known::lookup_well_known(pkg)
                    .map(|b| b.krate.clone())
                    .unwrap_or_else(|| format!("perry-ext-{pkg}"))
            };
            eprintln!(
                "  note: serving `{pkg}` from the bundled native binding `{krate}` \
                 (a partial drop-in), ignoring your installed `node_modules/{pkg}`. \
                 Add `{pkg}` to `perry.compilePackages` to AOT-compile the real JS instead."
            );
        }
    }
    // A `perry.nativeAddons` grant for a package Perry implements natively has
    // nothing to grant: every loader of that specifier gets the native module,
    // so the package's own files and its Node-API addon are never reached.
    if matches!(format, OutputFormat::Text) {
        for pkg in &ctx.native_addon_packages {
            if perry_hir::is_native_module_specifier(pkg) && !ctx.compile_packages.contains(pkg) {
                eprintln!(
                    "  note: `perry.nativeAddons` lists `{pkg}`, which Perry implements \
                     natively; the entry has no effect. Add `{pkg}` to \
                     `perry.compilePackages` to compile the package and host its Node-API \
                     addon instead."
                );
            }
        }
    }

    collect_modules::reexport_prune::finish(ctx);
    run_post_collect_preflight(&args, ctx, format)?;
    // Every module of the program is lowered and named (the preflight
    // re-derives names from the final project root): give modules whose
    // sanitized names collide distinct symbol prefixes before any prefix is
    // derived.
    module_prefixes::disambiguate(ctx)?;
    Ok(Collected {
        i18n_config,
        i18n_translations,
        progress,
        bundled_extensions,
    })
}
