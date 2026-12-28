//! The last whole-program HIR passes before codegen: native-instance fixups,
//! i18n, module-level const folding and the HIR trace.

use super::*;

/// Guard the calls bound to a built-in member: a store key that became a
/// constant after the builtin-write scan and names such a member stays a
/// run-time key, and `main` arms the runtime with the members. Again after a
/// solve that stopped at its limit, whose namespace pairs bound more calls.
pub(super) fn guard_bound_members(ctx: &mut CompilationContext) {
    let unnamed = perry_hir::patched_builtins::unnamed_bound_members(&ctx.patched_builtins);
    ctx.module_pool.edit(&mut ctx.native_modules, |_, module| {
        perry_transform::static_write_keys::run(module, &unnamed);
    });
    perry_hir::builtin_write_flag::set_direct_members(perry_hir::patched_builtins::direct_members(
        &ctx.patched_builtins,
    ));
}

pub(super) fn run(
    args: &CompileArgs,
    ctx: &mut CompilationContext,
    format: OutputFormat,
    i18n_config: &Option<perry_transform::i18n::I18nConfig>,
    i18n_translations: &BTreeMap<String, BTreeMap<String, String>>,
    trace_hir: bool,
    verbose: u8,
) -> Option<perry_transform::i18n::I18nStringTable> {
    run_native_instance_fixups(ctx);
    #[cfg(feature = "backend-arkts")]
    harvest_harmonyos_index_ets(args, ctx, format);

    let i18n_table = apply_i18n_pass(ctx, i18n_config.as_ref(), i18n_translations, format);

    // Module-level const literals fold into their reads only now, after the
    // whole transform phase: every cross-module harvest has been taken from
    // the unfolded bodies, so no inlining decision moves, while the typed-ABI
    // clone rules and the lowering see the literal (a one-line predicate
    // comparing against an `export const` earns its typed clone). This runs
    // before the HIR trace and before the object-cache fingerprint, so both
    // describe exactly what codegen consumes.
    // An imported literal `const` folds first (R-IMPORT-CONST), so a local
    // initializer or key built from it folds with the module's own. The facts
    // solve this folded HIR.
    let entry_path = args
        .input
        .canonicalize()
        .unwrap_or_else(|_| args.input.clone());
    let imported = super::super::import_consts::fold(ctx, &entry_path);
    if verbose > 0 && matches!(format, OutputFormat::Text) {
        eprintln!(
            "Imported const reads folded: {} in {} modules; importers refused: {}; modules with a loader: {}",
            imported.reads,
            imported.modules,
            imported.refused,
            imported.loaders.len()
        );
        if verbose > 1 {
            for (path, loader) in &imported.loaders {
                eprintln!("  loader: {}: {loader}", path.display());
            }
        }
    }
    ctx.module_pool.edit(&mut ctx.native_modules, |_, module| {
        perry_transform::module_const_fold::run(module);
    });
    // The last fold is done: a store key that became a constant after the
    // builtin-write scan keeps its run-time check (`builtin_write_guard`).
    guard_bound_members(ctx);

    // `--source-root-target @entry`: every baked module path, folded or not,
    // reaches the program with the run-time install root put in. After the
    // fold, so a folded path literal is covered too.
    if perry_hir::source_remap::fingerprint()
        .is_some_and(|f| f.ends_with(perry_hir::source_remap::INSTALL_ROOT_MARK))
    {
        ctx.module_pool.edit(&mut ctx.native_modules, |_, module| {
            perry_transform::install_paths::resolve_install_paths(module);
        });
    }

    // #9843: the segment-view for-of matcher's hit counter, taken here for
    // the same reason the HIR trace is taken here — this is the last point
    // before codegen, so the statements scanned are exactly the statements
    // codegen consumes. Running it at this point (rather than only inside
    // `collect_type_facts` on a rayon worker) is what makes "does the tier
    // fire on the real bundle?" answerable in HIR-lowering time instead of a
    // full LLVM build. Gated on `PERRY_SEGVIEW_DIAG`; costs nothing otherwise.
    // #9843: the segment-view lowering. Default OFF (`PERRY_SEGVIEW=1`) because
    // the runtime's view entry points do not exist yet, so an on-by-default
    // rewrite would emit calls that fail to link. Runs here, at the same point
    // as the counter and the HIR trace, so what it rewrites is exactly what
    // codegen consumes.
    if perry_codegen::segview_lowering_enabled() {
        if perry_codegen::segview_diag_enabled() {
            // The rewrite prints a line per module: in their order.
            for hir_module in ctx.native_modules.values_mut() {
                perry_codegen::segview_rewrite_module(hir_module);
            }
        } else {
            ctx.module_pool.edit(&mut ctx.native_modules, |_, module| {
                perry_codegen::segview_rewrite_module(module);
            });
        }
    }

    if perry_codegen::segview_diag_enabled() {
        let mut diag = perry_codegen::SegViewDiag::default();
        for (path, hir_module) in &ctx.native_modules {
            diag.scan_module(&path.display().to_string(), hir_module);
        }
        diag.report();
    }

    if trace_hir {
        dump_hir_for_debug(ctx, args.compiler.focus.as_deref());
    }

    write_i18n_key_registry(ctx, i18n_table.as_ref());

    match format {
        OutputFormat::Text => println!("Generating code..."),
        OutputFormat::Json => {}
    }
    i18n_table
}
