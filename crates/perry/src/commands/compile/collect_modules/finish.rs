//! Module-collection finish step.
//!
//! Split out of `collect_modules.rs` (2000-line-per-file cap). Pure
//! relocation of `collect_module_finish`.

use super::*;

#[path = "split_size.rs"]
mod split_size;

pub(crate) fn collect_module_finish(
    prepared: PreparedModule,
    ctx: &mut CompilationContext,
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
    super::super::native_files::collect(&canonical, &mut hir_module, ctx)?;
    // A wrapped module's cache key, in finish (evaluation) order.
    if hir_module
        .imports
        .iter()
        .any(|i| i.source == super::super::cjs_wrap::support::SPECIFIER)
    {
        let key = perry_hir::source_remap::baked_path_of(&canonical).into_owned();
        if !ctx.cjs_support_keys.contains(&key) {
            ctx.cjs_support_keys.push(key);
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
        let mut extra_methods: std::collections::HashMap<(String, String), MethodCandidate> =
            std::collections::HashMap::new();
        let mut extra_functions: std::collections::HashMap<(String, String), FunctionCandidate> =
            std::collections::HashMap::new();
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
        if enable_cross_module_inline {
            for (prior_path, prior_module) in &ctx.native_modules {
                // The strict harvester rejects ExternFuncRef-using methods.
                // The loose variant records each required extern name;
                // `inline_functions` imports a name into the destination only
                // when a call site there actually inlined a body that reads
                // it (#11244) -- each such import is a module-init edge.
                // First-write-wins on key collision (rare — issue #309 cycle
                // breaker). Strict-harvest entries are functionally equivalent
                // when colliding with the loose variant (same body), so
                // either ordering is correct.
                for (k, v) in gather_cross_module_methods_with_extern_imports(prior_module) {
                    extra_methods.entry(k).or_insert(v);
                }
                for (k, v) in gather_cross_module_methods(prior_module) {
                    extra_methods.entry(k).or_insert(v);
                }
                let source_path = prior_path.to_string_lossy().into_owned();
                for (exported, candidate) in gather_cross_module_functions(prior_module) {
                    extra_functions
                        .entry((source_path.clone(), exported))
                        .or_insert(candidate);
                }
            }

            // Publish candidates through ordinary re-export barrels. A HIR
            // ReExport/ExportAll edge is not also an Import entry, so resolve
            // its source with the compile driver's canonical resolver (the
            // same path identity used by module collection and codegen).
            // A bounded fixpoint mirrors ESM's transitive named/export-star
            // surface without weakening identity matching to a bare name.
            let reexport_surfaces: Vec<_> = ctx
                .native_modules
                .iter()
                .map(|(path, module)| {
                    (
                        path.clone(),
                        path.to_string_lossy().into_owned(),
                        module.exports.clone(),
                    )
                })
                .collect();
            for _ in 0..=reexport_surfaces.len() {
                let mut additions = Vec::new();
                for (prior_path, barrel_path, exports) in &reexport_surfaces {
                    for export in exports {
                        match export {
                            perry_hir::Export::ReExport {
                                source,
                                imported,
                                exported,
                            } => {
                                let Some((resolved, perry_hir::ModuleKind::NativeCompiled)) =
                                    cached_resolve_import(source, prior_path, ctx)
                                else {
                                    continue;
                                };
                                let resolved = resolved.to_string_lossy().into_owned();
                                if let Some(candidate) =
                                    extra_functions.get(&(resolved, imported.clone()))
                                {
                                    additions.push((
                                        (barrel_path.clone(), exported.clone()),
                                        candidate.clone(),
                                    ));
                                }
                            }
                            perry_hir::Export::ExportAll { source } => {
                                let Some((resolved, perry_hir::ModuleKind::NativeCompiled)) =
                                    cached_resolve_import(source, prior_path, ctx)
                                else {
                                    continue;
                                };
                                let resolved = resolved.to_string_lossy().into_owned();
                                for ((candidate_path, exported), candidate) in &extra_functions {
                                    if candidate_path == &resolved && exported != "default" {
                                        additions.push((
                                            (barrel_path.clone(), exported.clone()),
                                            candidate.clone(),
                                        ));
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
                let mut changed = false;
                for (key, candidate) in additions {
                    if let std::collections::hash_map::Entry::Vacant(entry) =
                        extra_functions.entry(key)
                    {
                        entry.insert(candidate);
                        changed = true;
                    }
                }
                if !changed {
                    break;
                }
            }
        }
        // Cross-module field-type info: `(class_name, field_name) ->
        // field_class_name`. Lets the inliner's `resolve_receiver_class`
        // walk a chain like `world.commandBuffer.set(...)` — without it,
        // the receiver match bails at the first PropertyGet and the call
        // stays a runtime dispatch. Built from every prior module's
        // class.fields where the type is `Named(...)`.
        let mut extra_class_fields: std::collections::HashMap<(String, String), String> =
            std::collections::HashMap::new();
        if enable_cross_module_inline {
            for prior_module in ctx.native_modules.values() {
                for class in &prior_module.classes {
                    for f in &class.fields {
                        if let perry_hir::types::Type::Named(field_class) = &f.ty {
                            extra_class_fields
                                .entry((class.name.clone(), f.name.clone()))
                                .or_insert_with(|| field_class.clone());
                        }
                    }
                }
            }
        }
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
            &extra_methods,
            &extra_functions,
            &extra_class_fields,
            &extra_anon_classes,
            next_class_id,
            ctx.inline_functions,
        );
        ctx.loop_copy_growth = perry_transform::inline::program_growth();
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
    ctx.native_modules.insert(canonical, hir_module);
    Ok(())
}
