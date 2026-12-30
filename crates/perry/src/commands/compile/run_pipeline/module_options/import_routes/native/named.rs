//! Named and default imports of a compiled module's functions, variables,
//! classes, object literals and enums.

use super::super::super::*;
use super::super::ImportRoutes;

pub(super) fn register(
    env: &ModuleOptionsEnv<'_>,
    spec: &perry_hir::ImportSpecifier,
    local_name: &str,
    exported_name: &str,
    resolved_path_str: &str,
    source_prefix: &str,
    routes: &mut ImportRoutes,
) {
    let ModuleOptionsEnv {
        all_module_export_origin_names,
        all_module_exports,
        class_canonical_path,
        class_proven_this_methods,
        class_proven_this_tower_methods,
        ctx,
        exported_classes,
        exported_enums,
        exported_func_has_rest,
        exported_func_param_counts,
        exported_func_return_types,
        exported_func_synthetic_arguments,
        exported_func_rest_and_arguments,
        exported_object_literals,
        exported_return_shapes,
        exported_var_names,
        exported_append_names,
        ..
    } = *env;
    let ImportRoutes {
        import_function_origin_names,
        import_function_prefixes,
        imported_classes,
        imported_enums,
        imported_has_rest,
        imported_param_counts,
        imported_return_types,
        imported_synthetic_arguments,
        imported_rest_and_arguments,
        imported_vars,
        ..
    } = routes;
    let key = (resolved_path_str.to_string(), exported_name.to_string());

    // Resolve the ORIGIN path of `exported_name` by following
    // re-exports. `index.js`'s `export { pgTable } from "./table.js"`
    // means the immediate import resolves to index.js but the
    // actual `Let pgTable = (...) => ...` lives in table.js. The
    // `exported_var_names` set is keyed by the ORIGIN path, so
    // looking up `(index.js, "pgTable")` misses; we need to walk
    // the re-export chain to find table.js. Refs #420.
    let origin_path: String = if let Some(exports) = all_module_exports.get(resolved_path_str) {
        if let Some(p) = exports.get(exported_name) {
            p.clone()
        } else {
            resolved_path_str.to_string()
        }
    } else {
        resolved_path_str.to_string()
    };
    let origin_key = (origin_path.clone(), exported_name.to_string());

    // Resolve effective prefix (follow re-exports)
    let effective_prefix = if origin_path != *resolved_path_str {
        compute_module_prefix(
            &origin_path,
            &ctx.project_root,
            &ctx.module_prefix_overrides,
        )
    } else {
        source_prefix.to_string()
    };

    // Issue #<TBD>: only key by `exported_name` in the
    // no-rename case (`local_name == exported_name`), where
    // the HIR's `ExternFuncRef` genuinely carries that
    // string. In the aliased case (#35/#321 above:
    // `ExternFuncRef` carries the LOCAL name, unique per
    // import site), inserting under `exported_name` too is
    // not just redundant — `exported_name` is whatever the
    // ORIGIN module happens to call it, so it can collide
    // with an unrelated LOCAL alias elsewhere in the same
    // file. Concrete repro: `import { a as n, c as a } from
    // "./x"; import { a as t } from "./y"` — the second
    // specifier's exported name "a" overwrote the first
    // import's *local* alias "a" (from `c as a`), silently
    // repointing `ExternFuncRef { name: "a" }` at module y
    // instead of x. Only inserting the ALIASED case under
    // `local_name` (never also under `exported_name`) keeps
    // every key in this map unique per file — local names
    // can't collide with each other (each `let`/import
    // binding needs a distinct identifier), but exported
    // names from different source modules can and do.
    if local_name == exported_name {
        import_function_prefixes.insert(exported_name.to_string(), effective_prefix.clone());
    } else {
        import_function_prefixes.insert(local_name.to_string(), effective_prefix.clone());
    }

    // Issue #678: if the import chain renames through a
    // re-export (`export { default as render } from
    // './render.js'`), the symbol in the origin module
    // is `perry_fn_<origin>__default`, not
    // `perry_fn_<origin>__render`. Surface the deeper
    // origin name via `import_function_origin_names` so
    // the codegen can pick the right suffix when forming
    // the extern symbol. The map is sparse — entries are
    // only inserted when origin_name != exported_name.
    let resolved_origin_name = all_module_export_origin_names
        .get(resolved_path_str)
        .and_then(|m| m.get(exported_name))
        .cloned();
    if let Some(ref origin_name) = resolved_origin_name
        && origin_name != exported_name
    {
        // Key by the same rule as `import_function_prefixes`
        // above: the LOCAL name for an aliased import, the
        // exported name otherwise — the HIR's `ExternFuncRef`
        // carries exactly that string. Also inserting an
        // aliased import under its EXPORTED name poisons any
        // same-file binding that happens to share it:
        // `import { XML } from "a"` + `import { XML as C }
        // from "b"` (where b's barrel does `export { default
        // as XML }`) rewrote a's `XML` suffix to `default`
        // and the link failed on `perry_fn_<a>__default`
        // (the fast-xml-parser × is-unsafe graph).
        if local_name == exported_name {
            import_function_origin_names.insert(exported_name.to_string(), origin_name.clone());
        } else {
            import_function_origin_names.insert(local_name.to_string(), origin_name.clone());
        }
    }

    // Issue #35 (#321): companion to the HIR-side change in
    // `module_decl.rs` (Named specifier now registers
    // `(local, local)`, so an ALIASED named import's
    // `ExternFuncRef` carries the unique LOCAL name). The
    // origin module still emits its symbol under the EXPORTED
    // name, so map `local → exported_name` (or the deeper
    // re-export origin name when one applies) here so codegen
    // forms `perry_fn_<src>__<exported>` rather than
    // `perry_fn_<src>__<local>`. Mirrors the #901 Default-import
    // override below. Only needed when `local != exported`
    // (the alias case); the no-alias case carries the export
    // name verbatim. Skip if the re-export-rename block above
    // already inserted a (deeper) override for this local.
    if matches!(spec, perry_hir::ImportSpecifier::Named { .. })
        && local_name != exported_name
        && !import_function_origin_names.contains_key(local_name)
    {
        import_function_origin_names.insert(local_name.to_string(), exported_name.to_string());
    }

    // Issue #901: companion to the HIR-side change at
    // `crates/perry-hir/src/lower.rs`'s Default specifier
    // (which now registers `(local, local)` instead of
    // `(local, "default")`). The HIR's `ExternFuncRef` now
    // carries the LOCAL name (unique per import site), so
    // `import_function_prefixes.get(local)` resolves to the
    // right source module. But the symbol the codegen emits
    // must still be `perry_fn_<src>__default` (or whatever
    // origin-name the source actually exports default as),
    // not `perry_fn_<src>__<local>` — the source module emits
    // its default-export symbol under the literal "default"
    // suffix. Insert the local→"default" override (or the
    // resolved origin name, when a re-export renamed it) so
    // every `perry_fn_<src>__<suffix>` construction site
    // probing `import_function_origin_names` picks the right
    // suffix. Pre-fix two same-file default imports of
    // different modules collided on the "default" key and
    // pino's `SORTING_ORDER.ASC` threw because `_req_9`
    // (`./lib/constants`) and `_req_10` (`./lib/tools`) both
    // resolved to `./lib/tools`. Pairs with the HIR change;
    // both must land for the resolution to be correct.
    if matches!(spec, perry_hir::ImportSpecifier::Default { .. }) {
        let suffix = resolved_origin_name
            .clone()
            .unwrap_or_else(|| exported_name.to_string());
        import_function_origin_names.insert(local_name.to_string(), suffix);
    }

    // Imported variables (not functions) — ExternFuncRef-as-value
    // should call the getter, not wrap as closure. Look up by the
    // ORIGIN path (where the `Let X = ...` actually lives), not
    // the immediate import path. Without this, re-exports through
    // `index.js` barrel files (drizzle's `pg-core/index.js`,
    // hono's adapter index files, etc.) silently fall through to
    // the direct-call path which treats the zero-arg getter's
    // return value AS the call result — pgTable("users", cols)
    // returned the closure handle (typeof === "function") with no
    // pgTable body actually invoked.
    //
    // Issue #678 followup: when a re-export rename routes
    // the import through `export default <var>`, the origin
    // module's `exported_objects` carries the synthetic
    // "default" entry (the only thing exported at that
    // shape) — not the consumer-visible name. Probe both
    // keys so the var-vs-function classification fires
    // even when re-export renaming is in play.
    let origin_key_under_origin_name = resolved_origin_name
        .as_ref()
        .map(|n| (origin_path.clone(), n.clone()));
    let source_exports_object =
        exported_var_names.contains(&(resolved_path_str.to_string(), exported_name.to_string()));
    if source_exports_object
        || exported_var_names.contains(&origin_key)
        || origin_key_under_origin_name
            .as_ref()
            .map(|k| exported_var_names.contains(k))
            .unwrap_or(false)
    {
        // #10286: key this set by the LOCAL name only, exactly as
        // `import_function_prefixes` above already does. Codegen
        // asks `ctx.imported_vars.contains(name)` with the name an
        // `ExternFuncRef` carries, and in the aliased case that is
        // the LOCAL name. Inserting the ORIGIN module's
        // `exported_name` too claims an identifier this module may
        // bind to something else entirely: minifiers reuse short
        // aliases across import statements, so
        // `import { t as e } from "./a"; import { extend as t } from "./b"`
        // put "t" in this set on behalf of module a, which made the
        // call `t(...)` compile as a var read of a not-yet-published
        // slot instead of a call to b's function — undefined during
        // module init, correct afterwards. Local names cannot
        // collide with each other inside one module (each binding
        // needs a distinct identifier), but exported names from
        // different source modules can and do.
        if local_name == exported_name {
            imported_vars.insert(exported_name.to_string());
        } else {
            imported_vars.insert(local_name.to_string());
        }

        let origin_export_name = resolved_origin_name
            .clone()
            .unwrap_or_else(|| exported_name.to_string());
        if exported_append_names.contains(&(origin_path.clone(), origin_export_name.clone())) {
            imported_vars.insert(perry_codegen::imported_append_key(local_name));
        }
        if let Some(capability) =
            exported_object_literals.get(&(origin_path.clone(), origin_export_name.clone()))
        {
            imported_classes.push(imported_object_literal_from_capability(
                capability,
                effective_prefix.clone(),
                origin_export_name,
                local_name.to_string(),
            ));
        }
    }

    // Imported classes
    if let Some(class) = exported_classes.get(&key) {
        let class_prefix = canonical_class_source_prefix(
            class,
            class_canonical_path,
            &ctx.project_root,
            &ctx.module_prefix_overrides,
            &effective_prefix,
        );
        // Issue #665: when the user wrote `import X from "pkg"`
        // and `pkg`'s default export is a class, the importer
        // still registers `exported_name="default"` into
        // `import_function_prefixes` above. Codegen's wrapper-
        // emission loop iterates that map and — for any name
        // NOT in `imported_class_names` — emits a function
        // wrapper that calls `perry_fn_<src>__default`, which
        // the source module never defines (the source only has
        // a `_Child_constructor` symbol). That declares an
        // unresolved extern and the link step errors with
        // `Undefined symbols: ___perry_wrap_perry_fn_<src>__default`.
        // Push a SECOND ImportedClass entry whose `local_alias`
        // is the exported_name (`"default"` for default imports,
        // or the original-name for `{ Foo as Bar }`-style
        // renames). codegen's `imported_class_names` builder
        // adds both `ic.name` and `ic.local_alias`, so the
        // exported_name lands in the set and the wrapper-
        // emission loop takes the `is_class` no-op-stub branch
        // instead of declaring a phantom function. The second
        // entry also registers `class_ids[exported_name]`,
        // letting consumer-side `Expr::ExternFuncRef { name:
        // exported_name }` resolve to the class-id NaN-box.
        if local_name != exported_name {
            imported_classes.push(imported_class_from_hir(
                class,
                class_prefix.clone(),
                Some(exported_name.to_string()),
                proven_this_methods_for_import(class, class_proven_this_methods),
                proven_this_methods_for_import(class, class_proven_this_tower_methods),
            ));
        }
        imported_classes.push(imported_class_from_hir(
            class,
            class_prefix,
            if *local_name != class.name {
                Some(local_name.to_string())
            } else {
                None
            },
            proven_this_methods_for_import(class, class_proven_this_methods),
            proven_this_methods_for_import(class, class_proven_this_tower_methods),
        ));
    }

    // Imported param counts
    if let Some(&param_count) = exported_func_param_counts.get(&key) {
        imported_param_counts.insert(exported_name.to_string(), param_count);
        if local_name != exported_name {
            imported_param_counts.insert(local_name.to_string(), param_count);
        }
    }

    // Issue #608 — propagate has_rest alongside the param
    // count so the cross-module call site can pack the
    // trailing args into a rest array.
    if exported_func_has_rest.get(&key).copied().unwrap_or(false) {
        imported_has_rest.insert(exported_name.to_string());
        if local_name != exported_name {
            imported_has_rest.insert(local_name.to_string());
        }
    }
    if exported_func_synthetic_arguments.contains(&key) {
        imported_synthetic_arguments.insert(exported_name.to_string());
        if local_name != exported_name {
            imported_synthetic_arguments.insert(local_name.to_string());
        }
    }
    if exported_func_rest_and_arguments.contains(&key) {
        imported_rest_and_arguments.insert(exported_name.to_string());
        if local_name != exported_name {
            imported_rest_and_arguments.insert(local_name.to_string());
        }
    }

    // Imported return types
    if let Some(return_type) = exported_func_return_types.get(&key) {
        imported_return_types.insert(local_name.to_string(), return_type.clone());
    }

    // #7170 R2: cross-module return-shape provenance. Resolve
    // the same exact origin path/name the call-symbol plumbing
    // above uses, then install both halves atomically:
    //
    //  * LOCAL ExternFuncRef name -> returned shape, and
    //  * the source class's field metadata in imported_classes.
    //
    // The producer pre-pass exports anonymous record shapes
    // only. Their names content-address the complete field
    // shape, so a same-named local class is the same layout;
    // named user classes remain fail-closed in this increment.
    let return_shape_origin_name = resolved_origin_name
        .as_deref()
        .unwrap_or(exported_name)
        .to_string();
    let return_shape_key = (origin_path.clone(), return_shape_origin_name);
    if let Some(class) = exported_return_shapes.get(&return_shape_key).copied() {
        let imported_index = match imported_classes
            .iter()
            .position(|imported| imported.name == class.name)
        {
            Some(index) => index,
            None => {
                let class_prefix = compute_module_prefix(
                    &origin_path,
                    &ctx.project_root,
                    &ctx.module_prefix_overrides,
                );
                imported_classes.push(imported_class_from_hir(
                    class,
                    class_prefix,
                    None,
                    proven_this_methods_for_import(class, class_proven_this_methods),
                    proven_this_methods_for_import(class, class_proven_this_tower_methods),
                ));
                imported_classes.len() - 1
            }
        };
        let imported = &mut imported_classes[imported_index];
        if !imported
            .return_shape_imports
            .iter()
            .any(|n| n == local_name)
        {
            imported.return_shape_imports.push(local_name.to_string());
        }
    }

    // Imported enums
    if let Some(members) = exported_enums.get(&key) {
        imported_enums.add(local_name, members);
    }
}
