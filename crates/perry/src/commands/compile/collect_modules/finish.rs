//! Module-collection finish step.
//!
//! Split out of `collect_modules.rs` (2000-line-per-file cap). Pure
//! relocation of `collect_module_finish`.

use super::inline_pool::InlinePool;
use super::*;

#[path = "split_size.rs"]
mod split_size;

pub(crate) fn collect_module_finish(
    prepared: PreparedModule,
    ctx: &mut ModuleWalk<'_>,
    next_class_id: &mut perry_hir::ClassId,
    visited: &HashSet<PathBuf>,
    target: Option<&str>,
    skip_transforms: bool,
    progress: &VerboseProgress,
) -> Result<()> {
    let PreparedModule {
        canonical,
        module_name,
        mut hir_module,
    } = prepared;
    super::super::native_files::collect(&canonical, &mut hir_module, ctx, target)?;
    // A wrapped module's cache key, in finish (evaluation) order.
    if hir_module
        .imports
        .iter()
        .any(|i| i.source == super::super::cjs_wrap::support::SPECIFIER)
    {
        let key = perry_hir::source_remap::baked_path_of(&canonical).into_owned();
        if !ctx.cjs_support_keys.contains(&key) {
            ctx.out.cjs_support_keys.push(key);
        }
    }

    // Issue #535 — `perry/ui` `state<T>` desugar pass.
    let is_harmonyos = matches!(target, Some("harmonyos") | Some("harmonyos-simulator"));
    if !is_harmonyos {
        perry_transform::state_desugar::run(&mut hir_module);
    }

    // Run HIR transforms AFTER imports/re-exports have been recursively
    // collected, so `ctx.native_modules` already contains every dependency
    // of this module. The cross-module method-inlining harvester below
    // pulls inlinable methods from those prior modules — without this
    // ordering, a consumer (e.g. `sync-hotpath.test.ts`) would inline
    // BEFORE `world.ts` finished processing, missing every `World.*`
    // candidate and leaving the hot `world.set(...)` call as a runtime
    // dispatch.
    //
    // Pre-existing constraint: `transform_async_to_generator` runs AFTER
    // `inline_functions` (so inlined async bodies are still rewritten)
    // and BEFORE `transform_generators` (which consumes the generator
    // shape it produces). Issue #256.
    if !skip_transforms {
        progress.record(ProgressSnapshot {
            stage: "transform",
            module_path: Some(&canonical),
            module_name: Some(&module_name),
            visited: Some(visited.len()),
            collected: Some(ctx.native_modules.len() + ctx.js_modules.len()),
            ..Default::default()
        });
        if std::env::var("PERRY_INLINE_DEBUG").is_ok() {
            eprintln!(
                "[INLINE-DRIVER] processing {}: prior modules={:?}",
                hir_module.name,
                ctx.native_modules
                    .values()
                    .map(|m| m.name.as_str())
                    .collect::<Vec<_>>()
            );
        }
        let enable_cross_module_inline =
            ctx.native_modules.len() <= MAX_CROSS_MODULE_INLINE_PRIOR_MODULES;
        if std::env::var("PERRY_INLINE_DEBUG").is_ok() && !enable_cross_module_inline {
            eprintln!(
                "[INLINE-DRIVER] skipping cross-module inline harvest for {}: prior_modules={} budget={}",
                hir_module.name,
                ctx.native_modules.len(),
                MAX_CROSS_MODULE_INLINE_PRIOR_MODULES
            );
        }
        let mut pool = std::mem::take(&mut ctx.inline_pool);
        if enable_cross_module_inline {
            pool.sync(&ctx.native_modules);
            if super::super::incr_verify::enabled() {
                pool.verify(&ctx.native_modules)?;
            }
        }
        let no_candidates = InlinePool::default();
        let candidates = if enable_cross_module_inline {
            &pool
        } else {
            &no_candidates
        };
        let extra_functions = candidates.surface(ctx);
        // Cross-module anon-shape classes. Names are content-addressed
        // (FNV-1a hash of the canonical shape key), so dedup-by-name across
        // modules is correct: any two modules that synthesized a class for
        // the same closed-shape literal end up with byte-identical class
        // definitions under the same name. Required so that when
        // `inline_functions` copies a method body referencing
        // `__AnonShape_<hash>` into this module, codegen can resolve the
        // class definition (otherwise the field list is missing and the
        // literal lowers as a bare object with all properties dropped).
        let mut extra_anon_classes: std::collections::HashMap<String, &perry_hir::Class> =
            std::collections::HashMap::new();
        if enable_cross_module_inline {
            for prior_module in ctx.native_modules.values() {
                for (k, v) in gather_cross_module_anon_classes(prior_module) {
                    extra_anon_classes.entry(k).or_insert(v);
                }
            }
        }
        // Interprocedural deforestation. Runs BEFORE inline_functions
        // so the inliner sees deforested signatures (the rewritten
        // function takes an accumulator param; inlined call sites then
        // already use the new shape). Intra-module only — see
        // `deforest::run` doc-comment for limitations and the manual
        // ABC451D validation.
        progress.record(ProgressSnapshot {
            stage: "transform-deforest",
            module_path: Some(&canonical),
            module_name: Some(&module_name),
            visited: Some(visited.len()),
            collected: Some(ctx.native_modules.len() + ctx.js_modules.len()),
            ..Default::default()
        });
        perry_transform::deforest::run(&mut hir_module);
        progress.record(ProgressSnapshot {
            stage: "transform-inline-functions",
            module_path: Some(&canonical),
            module_name: Some(&module_name),
            visited: Some(visited.len()),
            collected: Some(ctx.native_modules.len() + ctx.js_modules.len()),
            ..Default::default()
        });
        perry_transform::inline::set_frames_named(ctx.copied_frames_named);
        perry_transform::inline::set_program_growth(ctx.loop_copy_growth);
        perry_transform::inline::inline_functions_with_class_ids(
            &mut hir_module,
            candidates.methods(),
            &extra_functions,
            candidates.class_fields(),
            &extra_anon_classes,
            next_class_id,
            ctx.inline_functions,
        );
        ctx.out.loop_copy_growth = Some(perry_transform::inline::program_growth());
        ctx.inline_pool = pool;
        // Post-inline HIR cleanups, in ONE call because they share their
        // ordering constraint — `perry_transform::post_inline_cleanups`:
        // static-trip-count for-loop unroll, then redundant property-read
        // elimination over diverging guard chains. Both want the INLINED
        // (and unrolled) bodies, and both must run BEFORE the async/generator
        // transforms: those rewrite control flow into state-machine shapes the
        // unroll match no longer recognizes, and box every body local into a
        // shared mutable cell, which would turn a hoisted `const` into one
        // more boxed cell. See crates/perry-transform/src/{unroll,prop_cse}.
        progress.record(ProgressSnapshot {
            stage: "transform-unroll-static-loops",
            module_path: Some(&canonical),
            module_name: Some(&module_name),
            visited: Some(visited.len()),
            collected: Some(ctx.native_modules.len() + ctx.js_modules.len()),
            ..Default::default()
        });
        perry_transform::post_inline_cleanups(&mut hir_module);
        // Structural function splitting (design note 2026-10-16): oversized
        // function and closure bodies are cut at single-entry/single-exit
        // statement ranges into typed region functions. After the inliner
        // and the post-inline cleanups (the bodies it sees are final), before
        // the async/generator transforms (their bodies are skipped; regions
        // are plain synchronous code). See perry-codegen
        // `codegen::split_regions`.
        let regions = perry_codegen::codegen::split_regions::split_large_bodies_in_program(
            &mut hir_module,
            &|source| split_size::namespace_members(ctx, &canonical, source),
        );
        if regions > 0 {
            log::debug!(
                "perry: split '{}' into {} region functions",
                hir_module.name,
                regions
            );
        }
        // Inline `finally` bodies before each abrupt completion
        // (`return` / `break` / `continue` / labeled-break / labeled-
        // continue) reachable inside a `try { ... } finally { Y }`
        // shape. Must run BEFORE `transform_async_to_generator` because
        // the async transform flattens `try`/`finally` into a flat
        // state-machine sequence — an abrupt completion in the body
        // terminates the state, leaving the appended finally as dead
        // code. Issue #536.
        progress.record(ProgressSnapshot {
            stage: "transform-inline-finally",
            module_path: Some(&canonical),
            module_name: Some(&module_name),
            visited: Some(visited.len()),
            collected: Some(ctx.native_modules.len() + ctx.js_modules.len()),
            ..Default::default()
        });
        inline_finally_into_returns(&mut hir_module);
        progress.record(ProgressSnapshot {
            stage: "transform-async-to-generator",
            module_path: Some(&canonical),
            module_name: Some(&module_name),
            visited: Some(visited.len()),
            collected: Some(ctx.native_modules.len() + ctx.js_modules.len()),
            ..Default::default()
        });
        assigned_imports::settle(ctx, &canonical, &hir_module);
        perry_transform::lower_async_module_body(&mut hir_module);
        transform_async_to_generator(&mut hir_module);
        // #8595: outline an oversized module-entry body into per-chunk
        // functions so no single function carries the whole init (which is
        // pathological for RS4GC relocation fan-out, ISel, and regalloc alike).
        // Automatic only for very large entries; PERRY_OUTLINE_ENTRY=1 forces
        // the transform and =0 disables it. Fail-safe exclusions leave the
        // original body untouched. See perry-codegen `codegen::entry_outline`.
        progress.record(ProgressSnapshot {
            stage: "transform-outline-entry",
            module_path: Some(&canonical),
            module_name: Some(&module_name),
            visited: Some(visited.len()),
            collected: Some(ctx.native_modules.len() + ctx.js_modules.len()),
            ..Default::default()
        });
        match perry_codegen::codegen::entry_outline::outline_entry_module(&mut hir_module) {
            perry_codegen::codegen::entry_outline::OutlineOutcome::Outlined { chunks } => {
                log::debug!(
                    "perry: outlined entry body of '{}' into {} chunk functions",
                    hir_module.name,
                    chunks
                );
            }
            perry_codegen::codegen::entry_outline::OutlineOutcome::Skipped(reason) => {
                log::debug!(
                    "perry: entry body of '{}' not outlined: {}",
                    hir_module.name,
                    reason
                );
            }
        }
        progress.record(ProgressSnapshot {
            stage: "transform-generators",
            module_path: Some(&canonical),
            module_name: Some(&module_name),
            visited: Some(visited.len()),
            collected: Some(ctx.native_modules.len() + ctx.js_modules.len()),
            ..Default::default()
        });
        transform_generators(&mut hir_module);
        // Scope context objects: group captured-and-mutated bindings into one
        // GC cell per scope activation. Last, so it sees the preallocation
        // statements the async/generator transforms emitted.
        perry_codegen::scope_env::group_scope_boxes(&mut hir_module);
    } else {
        // The web target compiles to wasm, which has no `yield`: its generators
        // become the same state machines, with `finally` bodies inlined first.
        inline_finally_into_returns(&mut hir_module);
        assigned_imports::settle(ctx, &canonical, &hir_module);
        perry_transform::transform_generators_without_private_frames(&mut hir_module);
    }

    // Optional features are selected after the graph-wide CommonJS proof
    // discards unreachable loader arms (run_pipeline).

    let collected_after_insert = ctx.native_modules.len() + ctx.js_modules.len() + 1;
    progress.record(ProgressSnapshot {
        stage: "collected",
        module_path: Some(&canonical),
        module_name: Some(&module_name),
        visited: Some(visited.len()),
        collected: Some(collected_after_insert),
        ..Default::default()
    });
    ctx.out.finished = Some((canonical, hir_module));
    Ok(())
}
