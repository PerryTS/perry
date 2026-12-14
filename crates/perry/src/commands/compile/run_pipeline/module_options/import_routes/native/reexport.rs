//! Named imports that resolve to an `export * as ns` namespace re-export.

use super::super::super::*;
use super::super::ImportRoutes;

pub(super) fn register(
    env: &ModuleOptionsEnv<'_>,
    local_name: &String,
    ns_scan_hir: Option<&perry_hir::Module>,
    ns_scan_path: &String,
    ns_scan_name: &String,
    bound_import_locals: &HashSet<&str>,
    routes: &mut ImportRoutes,
) -> bool {
    let ModuleOptionsEnv {
        all_module_export_origin_names,
        all_module_exports,
        class_canonical_path,
        class_proven_this_methods,
        class_proven_this_tower_methods,
        ctx,
        exported_classes,
        exported_func_has_rest,
        exported_func_param_counts,
        exported_func_synthetic_arguments,
        exported_func_rest_and_arguments,
        exported_func_receivers,
        exported_var_names,
        namespace_reexport_targets,
        ..
    } = *env;
    let ImportRoutes {
        import_function_origin_names,
        import_function_prefixes,
        imported_classes,
        imported_has_rest,
        imported_param_counts,
        imported_synthetic_arguments,
        imported_rest_and_arguments,
        imported_receivers,
        imported_vars,
        namespace_imports,
        namespace_member_nested,
        namespace_member_origin_names,
        namespace_member_prefixes,
        namespace_source_prefixes,
        ..
    } = routes;
    let mut handled_as_namespace_reexport = false;
    if let Some(src_hir) = ns_scan_hir {
        for export in &src_hir.exports {
            if let perry_hir::Export::NamespaceReExport {
                source: ns_src,
                name,
            } = export
            {
                if name != ns_scan_name {
                    continue;
                }
                // Native namespace targets (for example
                // `export * as NodeWS from "ws"`) have no HIR
                // module and no `@__perry_ns_ws` global. The
                // declaring module emits a zero-arg namespace
                // getter; classify this named import as a var so
                // consumer code calls that getter.
                if perry_hir::is_native_module_specifier(ns_src) {
                    let declaring_prefix = compute_module_prefix(
                        &ns_scan_path,
                        &ctx.project_root,
                        &ctx.module_prefix_overrides,
                    );
                    import_function_prefixes.insert(local_name.clone(), declaring_prefix);
                    if local_name != ns_scan_name {
                        import_function_origin_names
                            .insert(local_name.clone(), ns_scan_name.clone());
                    }
                    imported_vars.insert(local_name.clone());
                    handled_as_namespace_reexport = true;
                    break;
                }
                let importer = std::path::Path::new(&ns_scan_path);
                let Some((ns_target, _)) = resolve_import_with_context(ns_src, importer, &ctx)
                else {
                    break;
                };
                let ns_target_str = ns_target.to_string_lossy().to_string();
                let Some(target_exports) = all_module_exports.get(&ns_target_str) else {
                    break;
                };
                namespace_imports.push(local_name.clone());
                // `export * as ns` binds the target module's one namespace
                // object, the same a consumer's `import * as` reads.
                namespace_source_prefixes.insert(
                    local_name.clone(),
                    compute_module_prefix(
                        &ns_target_str,
                        &ctx.project_root,
                        &ctx.module_prefix_overrides,
                    ),
                );
                for (export_name, origin_path) in target_exports {
                    if perry_hir::is_cjs_record_export(export_name) {
                        continue;
                    }
                    let origin_prefix = compute_module_prefix(
                        origin_path,
                        &ctx.project_root,
                        &ctx.module_prefix_overrides,
                    );
                    // #10945: a namespace member enters the FLAT maps below only as a
                    // best-effort fallback for a bare-name call (#5927). A bare name that is a
                    // global intrinsic (`Array`, `Map`, `Request`, ...) never means the member in
                    // an importer that did not import it by name, and an entry here makes the
                    // importer's `new Array(n)` construct the member instead (`lower_new`'s
                    // `user_owns_construction`) -- effect's `Array.ts` exports
                    // `const Array = globalThis.Array`. Same rule #10356 applies to implicitly
                    // registered classes. The per-namespace entries are kept, so `ns.Array`
                    // still resolves.
                    let flat = !perry_hir::analysis::is_global_intrinsic_value_name(export_name)
                        && !bound_import_locals.contains(export_name.as_str());
                    // Issue #5927: `or_insert` — see the
                    // matching rationale on the
                    // `namespace_like_local` branch above.
                    // A namespace member is a best-effort
                    // fallback in this flat map; a PLAIN
                    // named import of the same bare name
                    // has no other resolution path and
                    // must always win, regardless of
                    // import-statement order.
                    if flat {
                        import_function_prefixes
                            .entry(export_name.clone())
                            .or_insert_with(|| origin_prefix.clone());
                    }
                    // Issue #5922 (companion to #680): also
                    // register under the per-namespace key so
                    // `Context.foo` and `Option.foo` resolve to
                    // their own sources even when two
                    // namespace-reexport targets imported into
                    // the same file happen to export a member
                    // with the same bare name. Without this,
                    // codegen's `expr/static_method.rs` (plus
                    // `namespace_call.rs` / `property_get.rs`
                    // for lowercase-receiver call/read forms)
                    // fall through to the flat
                    // `import_function_prefixes`, which the
                    // last-registered namespace silently wins.
                    namespace_member_prefixes.insert(
                        (local_name.clone(), export_name.clone()),
                        origin_prefix.clone(),
                    );
                    // Issue #678: surface origin-name overrides
                    // for the NamespaceReExport branch too.
                    let resolved_origin_name = all_module_export_origin_names
                        .get(&ns_target_str)
                        .and_then(|m| m.get(export_name))
                        .cloned();
                    if let Some(ref origin_name) = resolved_origin_name {
                        if flat && origin_name != export_name {
                            // Issue #5927: `or_insert` — see
                            // the matching rationale above.
                            import_function_origin_names
                                .entry(export_name.clone())
                                .or_insert_with(|| origin_name.clone());
                        }
                    }
                    // Issue #5924: unconditionally register
                    // every member under the per-namespace
                    // key, mirroring `namespace_member_prefixes`
                    // above (populated for every export, not
                    // just renamed ones). Found via a
                    // real-world `sst/opencode` compile:
                    // `import { Effect, Layer, Context,
                    // Schema, Types } from "effect"`
                    // processes all five namespace-reexport
                    // targets into this file's shared maps.
                    // When an EARLIER-processed namespace
                    // (e.g. `Effect`) re-exports a member
                    // under a rename (e.g. `Service`), the
                    // flat `import_function_origin_names`
                    // entry it leaves behind clobbers a
                    // LATER-processed namespace's (e.g.
                    // `Context`'s) *unrenamed* member of the
                    // same name — `Context.Service` resolved
                    // to the wrong symbol suffix and linking
                    // failed with an undefined
                    // `perry_fn_..._Context_ts__<
                    // wrong-suffix>` symbol. A *sparse*
                    // per-namespace map (only renamed
                    // members) doesn't fully fix this: an
                    // unrenamed member with no entry here
                    // would still fall back to the
                    // (possibly contaminated) flat map, so
                    // every member gets an entry — the
                    // resolved origin name when renamed,
                    // else the export name itself.
                    namespace_member_origin_names.insert(
                        (local_name.clone(), export_name.clone()),
                        resolved_origin_name
                            .clone()
                            .unwrap_or_else(|| export_name.clone()),
                    );

                    let key = (origin_path.clone(), export_name.clone());
                    // A renamed re-export keeps the callee signature under its origin name.
                    let func_key = (
                        origin_path.clone(),
                        resolved_origin_name
                            .clone()
                            .unwrap_or_else(|| export_name.clone()),
                    );
                    let scoped_func_key =
                        perry_codegen::namespace_member_func_key(&local_name, export_name);
                    if let Some(&param_count) = exported_func_param_counts.get(&func_key) {
                        if flat {
                            imported_param_counts.insert(export_name.clone(), param_count);
                        }
                        imported_param_counts.insert(scoped_func_key.clone(), param_count);
                    }
                    if exported_func_has_rest
                        .get(&func_key)
                        .copied()
                        .unwrap_or(false)
                    {
                        if flat {
                            imported_has_rest.insert(export_name.clone());
                        }
                        imported_has_rest.insert(scoped_func_key.clone());
                    }
                    if exported_func_synthetic_arguments.contains(&func_key) {
                        if flat {
                            imported_synthetic_arguments.insert(export_name.clone());
                        }
                        imported_synthetic_arguments.insert(scoped_func_key.clone());
                    }
                    if let Some(&receiver) = exported_func_receivers.get(&func_key) {
                        imported_receivers.insert(scoped_func_key.clone(), receiver);
                    }
                    if exported_func_rest_and_arguments.contains(&func_key) {
                        if flat {
                            imported_rest_and_arguments.insert(export_name.clone());
                        }
                        imported_rest_and_arguments.insert(scoped_func_key);
                    }
                    // Issue #321: NamespaceReExport members
                    // that are var-shaped exports (the
                    // canonical `export const succeed = (v) =>
                    // ...` shape in effect/Effect.ts and
                    // co-equivalent re-export hubs) must land
                    // in `imported_vars` under a namespace-
                    // qualified key so the codegen's
                    // StaticMethodCall and namespace-member
                    // call sites route through the zero-arg
                    // getter + `js_closure_callN`. Without
                    // this, `import { Effect } from "effect";
                    // Effect.succeed(42)` emitted a 1-arg
                    // direct call against the 0-arg getter
                    // — the source returned the closure
                    // pointer unchanged and `typeof
                    // Effect.succeed(42)` was `"function"`,
                    // and `runSync(program)` then threw
                    // `Cannot read properties of undefined`
                    // on `program._tag`. Mirrors the
                    // `Namespace { local }` branch above.
                    let origin_key_under_origin_name = resolved_origin_name
                        .as_ref()
                        .map(|name| (origin_path.clone(), name.clone()));
                    if exported_var_names.contains(&key)
                        || origin_key_under_origin_name
                            .as_ref()
                            .map(|key| exported_var_names.contains(key))
                            .unwrap_or(false)
                    {
                        imported_vars.insert(perry_codegen::namespace_member_var_key(
                            &local_name,
                            export_name,
                        ));
                    }
                    // #9285: a renamed class re-export is
                    // indexed under its origin name, while this
                    // namespace exposes `export_name`. Resolve
                    // through the same origin key used for the
                    // var classification above so the scoped
                    // ImportedClass retains both identities.
                    let imported_class = exported_classes.get(&key).or_else(|| {
                        origin_key_under_origin_name
                            .as_ref()
                            .and_then(|origin_key| exported_classes.get(origin_key))
                    });
                    if let Some(class) = imported_class {
                        let class_prefix = canonical_class_source_prefix(
                            class,
                            &class_canonical_path,
                            &ctx.project_root,
                            &ctx.module_prefix_overrides,
                            &origin_prefix,
                        );
                        let local_alias = if export_name == &class.name {
                            None
                        } else {
                            Some(export_name.clone())
                        };
                        let mut imported_class = imported_class_from_hir(
                            class,
                            class_prefix,
                            local_alias,
                            proven_this_methods_for_import(class, &class_proven_this_methods),
                            proven_this_methods_for_import(class, &class_proven_this_tower_methods),
                        );
                        imported_class.namespace = Some(local_name.clone());
                        imported_classes.push(imported_class);
                    }
                }
                // A named namespace re-export can itself expose
                // nested namespace aliases (Zod's `z.core`,
                // `z.locales`, `z.iso`, and `z.coerce` shape).
                // Mark those members explicitly and overwrite
                // the declaring-barrel prefixes registered by
                // the ordinary export walk above with the
                // namespace TARGET prefixes.
                if let Some(nested) = namespace_reexport_targets.get(&ns_target_str) {
                    for (alias, target_path) in nested {
                        let target_prefix = compute_module_prefix(
                            &target_path.to_string_lossy(),
                            &ctx.project_root,
                            &ctx.module_prefix_overrides,
                        );
                        namespace_member_prefixes
                            .insert((local_name.clone(), alias.clone()), target_prefix);
                        namespace_member_nested.insert((local_name.clone(), alias.clone()));
                    }
                }
                handled_as_namespace_reexport = true;
                break;
            }
        }
    }
    handled_as_namespace_reexport
}
