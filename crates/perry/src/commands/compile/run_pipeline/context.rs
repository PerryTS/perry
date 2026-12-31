//! The compilation context for the entry's project: its root, the cache and
//! bunfs roots, defines and the explain-lowering run.

use super::*;

/// The compilation context for the entry's project.
pub(super) struct ProgramContext {
    pub(super) project_root: PathBuf,
    pub(super) ctx: CompilationContext,
    pub(super) bunfs_text_modules: HashSet<String>,
    pub(super) explain_lowering: Option<super::super::lowering_report::ExplainLoweringRun>,
}

pub(super) fn create(
    args: &CompileArgs,
    opt_report_format: Option<OptReportFormat>,
) -> Result<ProgramContext> {
    // Canonicalize the input path first so its `.parent()` is an absolute directory.
    // Without this, a bare filename like `perry demo.ts` produced `Path::new("").parent()`
    // → fallback `"."`, and the walk-up loops below (package.json + perry.toml discovery)
    // immediately terminated because `PathBuf::from(".").pop()` returns false. That meant
    // perry.compilePackages / perry.packageAliases declared in a parent package.json were
    // silently ignored unless the user invoked perry from the directory containing it (#260).
    let project_root = args
        .input
        .canonicalize()
        .ok()
        .and_then(|p| p.parent().map(PathBuf::from))
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."));

    let mut ctx = CompilationContext::new(project_root.clone());
    ctx.macro_import_stack = args.macro_import_stack.clone();
    ctx.bun_platform = args.platform == JavaScriptPlatform::Bun;
    // `true` here would give every program the names.
    ctx.import_meta_bun_names = ctx.bun_platform;
    ctx.native_browser_code_type = args
        .native_host
        .native_browser_code_type
        .map(|goal| goal.hir());
    // #10281: the package `exports` / `imports` resolvers rank `bun` above
    // `node` for this target, so a package shipping both entries resolves the
    // one the bun binary would run.
    resolve::subpath_imports::set_bun_platform(ctx.bun_platform);
    ctx.cache_root = object_cache_project_root(&args.input, &project_root);
    ctx.bunfs_root = match args.bunfs_root.as_deref() {
        Some(root) => {
            let canonical = root.canonicalize().map_err(|error| {
                anyhow::anyhow!(
                    "failed to resolve --bunfs-root `{}`: {}",
                    root.display(),
                    error
                )
            })?;
            if !canonical.is_dir() {
                anyhow::bail!(
                    "invalid --bunfs-root `{}`: expected an extracted root directory",
                    root.display()
                );
            }
            Some(canonical)
        }
        None => None,
    };
    let bunfs_text_modules = embed::bunfs_text_modules(ctx.bunfs_root.as_deref())?;
    let explain_lowering = if args.compiler.explain_lowering {
        Some(lowering_report::ExplainLoweringRun::prepare(
            &ctx.cache_root,
        )?)
    } else {
        None
    };
    // Resolve the on-disk cache directory ONCE, here, before any cache
    // consumer runs. Precedence: `--cache-dir` → `PERRY_CACHE_DIR` →
    // perry.toml `[perry] cacheDir` → package.json `perry.cacheDir` →
    // default `<cache_root>/node_modules/.cache/perry` (the find-cache-dir
    // convention). `cache_dir_override` reads the env + perry.toml +
    // package.json half; the CLI flag wins over all three. Relative
    // overrides resolve against `cache_root`. Computed here because the
    // build-cache probe below runs before
    // `host_config::apply_pkg_and_toml_config`, so the build cache must
    // already know the dir. host_config re-resolves `ctx.cache_dir` to the
    // same value when it parses the config alongside its sibling `perry.*`
    // fields — that pass owns the canonical read.
    let cache_dir_override = args
        .cache_dir
        .clone()
        .or_else(|| object_cache::cache_dir_override(&ctx.cache_root));
    ctx.cache_dir = object_cache::resolve_cache_dir(&ctx.cache_root, cache_dir_override.as_deref());
    // #5247 / #7036: ask `collect_modules` to retain the CJS wrapper source
    // mapping whenever a later consumer needs original-source line numbers.
    // Text opt reports use the mapping for declaration snippets but do not
    // otherwise enable debug locations or symbols.
    ctx.native_debug = args.checks.native_debug;
    ctx.native_sanitize = args.checks.native_sanitize.as_deref().and_then(|name| {
        let all = perry_codegen::native_mode::Sanitizer::ALL;
        all.into_iter().find(|sanitizer| sanitizer.name() == name)
    });
    ctx.debug_symbols = args.debug_symbols
        || opt_report_format == Some(OptReportFormat::Text)
        || args.compiler.emit_types.is_some()
        || perry_codegen::fallback_diag::enabled();
    ctx.inline_functions = args.compiler.emit_types.is_none();
    ctx.copied_frames_named = perry_codegen::copied_frames_named(args.target.as_deref());

    ctx.expression_defines = super::super::defines::load(&project_root, &args.define)?;
    ctx.parsed_defines = perry_parser::defines::Defines::parse(&ctx.expression_defines)?;
    Ok(ProgramContext {
        project_root,
        ctx,
        bunfs_text_modules,
        explain_lowering,
    })
}
