//! Namespace-like imports of a compiled module: `import * as ns`, or a default
//! import of a module with no `default` export.

use super::super::super::*;
use super::super::ImportRoutes;

/// An import bound to a module's namespace.
pub(super) struct NamespaceImport<'a> {
    pub(super) import: &'a perry_hir::Import,
    pub(super) spec: &'a perry_hir::ImportSpecifier,
    pub(super) local: &'a str,
    pub(super) resolved_path_str: &'a str,
    pub(super) source_module: Option<&'a perry_hir::Module>,
}

pub(super) fn register(
    env: &ModuleOptionsEnv<'_>,
    namespace: NamespaceImport<'_>,
    bound_import_locals: &HashSet<&str>,
    routes: &mut ImportRoutes,
) {
    let NamespaceImport {
        import,
        spec,
        local,
        resolved_path_str,
        source_module,
    } = namespace;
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
        exported_func_receivers,
        exported_var_names,
        namespace_reexport_targets,
        ..
    } = *env;
    let ImportRoutes {
        cjs_interop_namespaces,
        deferred_namespace_imports,
        import_function_origin_names,
        import_function_prefixes,
        imported_classes,
        imported_enums,
        imported_has_rest,
        imported_param_counts,
        imported_return_types,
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
    if import.is_deferred {
        deferred_namespace_imports.insert(local.to_string());
    }
    namespace_imports.push(local.to_string());
    namespace_source_prefixes.insert(
        local.to_string(),
        compute_module_prefix(
            resolved_path_str,
            &ctx.project_root,
            &ctx.module_prefix_overrides,
        ),
    );
    // Issue #6586: a namespace import of a CommonJS module
    // whose `module.exports` value is itself the export
    // (`module.exports = function equal(){}`, no
    // `__esModule` marker) is TypeScript's
    // esModuleInterop=false interop — `import * as equal
    // from "fast-deep-equal"` binds `equal` to the whole
    // `require()` result (the default export), so a DIRECT
    // call `equal(a, b)` is a call OF that value. ajv's
    // `lib/compile/resolve.ts` does exactly this for
    // `fast-deep-equal` and `json-schema-traverse`, and
    // fast-json-stringify pulls ajv in. The CJS wrap emits
    // the value under the module's `default` symbol, but the
    // namespace binding had no `import_function_prefixes`
    // entry, so the direct call fell through to a bare
    // `equal` extern and the link died with
    // `Undefined symbols: "_equal"`. Wire the whole-value
    // binding to the `default` export exactly like a Default
    // specifier does below (member reads `ns.foo` are keyed
    // per-namespace via `namespace_member_prefixes` and are
    // unaffected). Only genuine namespace imports of a module
    // that actually HAS a `default` export qualify — the
    // #4872 default-import-of-a-named-only-barrel case that
    // also lands here has no `default` and is skipped.
    if matches!(spec, perry_hir::ImportSpecifier::Namespace { .. })
        && let Some(default_origin_path) = all_module_exports
            .get(resolved_path_str)
            .and_then(|exports| exports.get("default"))
            .cloned()
    {
        let default_prefix = compute_module_prefix(
            &default_origin_path,
            &ctx.project_root,
            &ctx.module_prefix_overrides,
        );
        let default_suffix = all_module_export_origin_names
            .get(resolved_path_str)
            .and_then(|m| m.get("default"))
            .cloned()
            .unwrap_or_else(|| "default".to_string());
        import_function_prefixes
            .entry(local.to_string())
            .or_insert(default_prefix.clone());
        import_function_origin_names
            .entry(local.to_string())
            .or_insert(default_suffix.clone());
        // The metadata maps are keyed by
        // (declaring-path, exported-name); the default
        // is declared at `default_origin_path` under
        // `default_suffix` (== "default" unless a
        // re-export renamed it).
        let key = (default_origin_path.clone(), default_suffix);
        // A CJS `module.exports = <expr>` becomes a
        // var-shaped default: a value binding emitted as
        // a zero-arg getter. A direct call must fetch the
        // closure via that getter and THEN invoke it with
        // the args (`js_closure_callN`), so mark the local
        // as an imported var — otherwise the call site
        // treats the getter's return value AS the call
        // result and `equal(1, 1)` yields the function
        // itself instead of `true`. Mirrors the
        // Default-import var classification below.
        if exported_var_names.contains(&key)
            || exported_var_names.contains(&(resolved_path_str.to_string(), "default".to_string()))
        {
            imported_vars.insert(local.to_string());
        }
        // A non-var-shaped default — a `module.exports =
        // function foo(){}` static-function or a
        // `module.exports = class Foo{}` — is called /
        // instantiated through the direct
        // `perry_fn_<mod>__default` symbol, so it needs
        // the same arity / rest / synthetic-arguments /
        // return-type / async / class / enum metadata the
        // Default specifier propagates below. Without it a
        // rest-param default mis-bundles its trailing args
        // and a class default has no ImportedClass entry
        // (so `new ns()` can't resolve). Key everything by
        // the namespace LOCAL, the name the consumer's
        // ExternFuncRef carries.
        if let Some(&param_count) = exported_func_param_counts.get(&key) {
            imported_param_counts.insert(local.to_string(), param_count);
        }
        if exported_func_has_rest.get(&key).copied().unwrap_or(false) {
            imported_has_rest.insert(local.to_string());
        }
        if exported_func_synthetic_arguments.contains(&key) {
            imported_synthetic_arguments.insert(local.to_string());
        }
        if exported_func_rest_and_arguments.contains(&key) {
            imported_rest_and_arguments.insert(local.to_string());
        }
        if let Some(return_type) = exported_func_return_types.get(&key) {
            imported_return_types.insert(local.to_string(), return_type.clone());
        }
        if let Some(class) = exported_classes.get(&key) {
            let class_prefix = canonical_class_source_prefix(
                class,
                class_canonical_path,
                &ctx.project_root,
                &ctx.module_prefix_overrides,
                &default_prefix,
            );
            imported_classes.push(imported_class_from_hir(
                class,
                class_prefix,
                Some(local.to_string()),
                proven_this_methods_for_import(class, class_proven_this_methods),
                proven_this_methods_for_import(class, class_proven_this_tower_methods),
            ));
        }
        if let Some(members) = exported_enums.get(&key) {
            imported_enums.add(local, members);
        }
    }
    // Register all exports from the source module
    if let Some(exports) = all_module_exports.get(resolved_path_str) {
        for (export_name, origin_path) in exports {
            if is_cjs_record_of(ctx, origin_path, export_name) {
                continue;
            }
            let origin_prefix =
                compute_module_prefix(origin_path, &ctx.project_root, &ctx.module_prefix_overrides);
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
            // Issue #5927: namespace members are a
            // best-effort fallback in the flat
            // `import_function_prefixes` map — the
            // authoritative lookup for genuine
            // namespace-member accesses is the
            // per-namespace `namespace_member_prefixes`
            // map populated unconditionally below. Use
            // `or_insert` (never overwrite) so a PLAIN
            // named import of the same bare name (which
            // has NO other resolution path — a bare
            // call has no namespace to scope against)
            // always wins the flat map, regardless of
            // which import statement is processed
            // first. Pre-fix, `import { omit } from
            // "remeda"` in the same file as `import {
            // Context } from "effect"` (where
            // effect's Context.ts also exports `omit`)
            // meant whichever import was LATER in
            // source order silently overwrote the
            // other's flat-map entry — opencode's
            // `provider.ts` has `Context` imported
            // after `omit`, so `omit(...)` (a bare
            // remeda call) resolved against
            // `Context.ts`'s prefix instead of
            // remeda's chunk.
            if flat {
                import_function_prefixes
                    .entry(export_name.clone())
                    .or_insert_with(|| origin_prefix.clone());
            }
            // Issue #678: surface origin-name overrides
            // for namespace-imported members too. A
            // member reached via a re-export rename
            // (`export { default as foo }`) needs the
            // codegen to call `perry_fn_<origin>__default`
            // when the consumer writes `ns.foo()`.
            let resolved_origin_name = all_module_export_origin_names
                .get(resolved_path_str)
                .and_then(|m| m.get(export_name))
                .cloned();
            if let Some(ref origin_name) = resolved_origin_name
                && flat
                && origin_name != export_name
            {
                // Issue #5927: same `or_insert`
                // rationale as `import_function_prefixes`
                // above — never let a namespace
                // member's origin-name rename
                // overwrite a plain import's entry.
                import_function_origin_names
                    .entry(export_name.clone())
                    .or_insert_with(|| origin_name.clone());
            }
            // Issue #5924: unconditionally register every
            // member under the per-namespace key —
            // mirrors `namespace_member_prefixes` below,
            // which is also populated for every export,
            // not just renamed ones. A *sparse* map here
            // (only renamed members) would still force a
            // fallback to the flat
            // `import_function_origin_names` for
            // unrenamed members, and that flat entry may
            // belong to a DIFFERENT namespace imported
            // into the same file. Storing every member's
            // resolved suffix (renamed or not) lets the
            // consumer treat a namespace hit as
            // authoritative and never fall through.
            namespace_member_origin_names.insert(
                (local.to_string(), export_name.clone()),
                resolved_origin_name
                    .clone()
                    .unwrap_or_else(|| export_name.clone()),
            );
            // Issue #680: also register under the
            // per-namespace key so `random.make` and
            // `tracer.make` can be disambiguated.
            namespace_member_prefixes.insert(
                (local.to_string(), export_name.clone()),
                origin_prefix.clone(),
            );

            let key = (origin_path.clone(), export_name.clone());
            // A renamed re-export keeps the callee signature under its origin name.
            let func_key = (
                origin_path.clone(),
                resolved_origin_name
                    .clone()
                    .unwrap_or_else(|| export_name.clone()),
            );
            let scoped_func_key = perry_codegen::namespace_member_func_key(local, export_name);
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
            // Issue #636: namespace-imported vars must
            // route through the zero-arg getter at
            // call sites (`ns.fn(args)` where `fn` is a
            // `let`/`const` binding holding a closure
            // — the canonical `export const make = (s)
            // => ...` shape). Without this, the codegen
            // falls through to the direct-call path
            // which treats the getter's return value
            // as the call result instead of invoking
            // the closure with `args`. Mirrors the
            // named-import branch at the var-detection
            // arm below. The key is namespace-qualified:
            // a flat `make` entry lets one namespace's
            // variable export misclassify another
            // namespace's declared function as a getter.
            //
            // Issue #4841: when the namespace member is a
            // re-export of a CJS submodule's `default`
            // (`import sfy from './sfy'; export { sfy }`,
            // where `./sfy` is `module.exports = function`),
            // the origin module records the var under its
            // "default" suffix — NOT the consumer-visible
            // member name. Probe both keys (mirrors the
            // named-import arm) so the var-vs-function
            // classification fires; otherwise `ns.sfy` takes
            // the function path and wraps the default getter
            // in a singleton closure, so `ns.sfy(args)`
            // RETURNS the function value instead of being it
            // (Stripe's `qs.stringify(...)` returned the qs
            // function ⇒ `.replace is not a function`).
            let origin_key_under_origin_name = resolved_origin_name
                .as_ref()
                .map(|n| (origin_path.clone(), n.clone()));
            if exported_var_names.contains(&key)
                || origin_key_under_origin_name
                    .as_ref()
                    .map(|k| exported_var_names.contains(k))
                    .unwrap_or(false)
            {
                imported_vars.insert(perry_codegen::namespace_member_var_key(local, export_name));
            }
            // #9285: re-export renames keep the class
            // metadata under its origin name (`Child`), not
            // the namespace-visible alias (`PublicChild`).
            // The var path above already consults this
            // origin key; class registration must do the
            // same or `new ns.PublicChild(arg)` falls
            // through to a function wrapper and never runs
            // the class constructor.
            let imported_class = exported_classes.get(&key).or_else(|| {
                origin_key_under_origin_name
                    .as_ref()
                    .and_then(|origin_key| exported_classes.get(origin_key))
            });
            if let Some(class) = imported_class {
                let class_prefix = canonical_class_source_prefix(
                    class,
                    class_canonical_path,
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
                    proven_this_methods_for_import(class, class_proven_this_methods),
                    proven_this_methods_for_import(class, class_proven_this_tower_methods),
                );
                // A namespace member is reachable only as
                // `local.export_name`; it is not a lexical
                // binding named `export_name`. Keeping that
                // ownership explicit prevents same-named
                // classes from replacing direct imports.
                imported_class.namespace = Some(local.to_string());
                imported_classes.push(imported_class);
            }
            // Enums likewise: `local.Kind.Value` is a runtime
            // property read, so no `Kind` enum binding (#13030).
        }
    }
    // Namespace aliases also participate in
    // `all_module_exports`, so repeat this after the
    // ordinary walk and let the TARGET prefix win over the
    // declaring barrel's prefix.
    if let Some(nested) = namespace_reexport_targets.get(resolved_path_str) {
        for (alias, target_path) in nested {
            let target_prefix = compute_module_prefix(
                &target_path.to_string_lossy(),
                &ctx.project_root,
                &ctx.module_prefix_overrides,
            );
            namespace_member_prefixes.insert((local.to_string(), alias.clone()), target_prefix);
            namespace_member_nested.insert((local.to_string(), alias.clone()));
        }
    }
    if source_module.is_some_and(is_wrapped_cjs) {
        if ctx.bun_platform {
            cjs_interop_namespaces.insert(local.to_string());
        }
        let default_prefix = compute_module_prefix(
            resolved_path_str,
            &ctx.project_root,
            &ctx.module_prefix_overrides,
        );
        let default_is_var = all_module_exports
            .get(resolved_path_str)
            .and_then(|exports| exports.get("default"))
            .is_some_and(|origin_path| {
                let origin_name = all_module_export_origin_names
                    .get(resolved_path_str)
                    .and_then(|names| names.get("default"))
                    .cloned()
                    .unwrap_or_else(|| "default".to_string());
                exported_var_names.contains(&(origin_path.clone(), origin_name))
            })
            || exported_var_names.contains(&(resolved_path_str.to_string(), "default".to_string()));
        // CJS namespace exotic objects expose both names
        // as aliases of the evaluated exports object. The
        // per-namespace origin map makes `module.exports`
        // call the existing `default` getter rather than a
        // nonexistent dotted symbol.
        for member in ["default", "module.exports"] {
            namespace_member_prefixes.insert(
                (local.to_string(), member.to_string()),
                default_prefix.clone(),
            );
            namespace_member_origin_names.insert(
                (local.to_string(), member.to_string()),
                "default".to_string(),
            );
            import_function_prefixes
                .entry(member.to_string())
                .or_insert_with(|| default_prefix.clone());
            import_function_origin_names
                .entry(member.to_string())
                .or_insert_with(|| "default".to_string());
            if member == "module.exports" || default_is_var {
                imported_vars.insert(perry_codegen::namespace_member_var_key(local, member));
            }
        }
    }
}
