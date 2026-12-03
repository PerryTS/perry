//! Routes for imports that fall back to the V8 runtime bridge.

use super::ImportRoutes;

pub(super) fn add(hir_module: &perry_hir::Module, routes: &mut ImportRoutes) {
    let ImportRoutes {
        import_function_origin_names,
        import_function_prefixes,
        import_function_v8_specifiers,
        namespace_v8_specifiers,
        ..
    } = routes;
    let sanitize_name = perry_codegen::symbol_names::module_prefix;
    // Issue #678 followup: V8-fallback imports. Native imports above
    // wire `perry_fn_<src>__<name>` extern symbols; V8 imports route
    // through the runtime bridge instead. We populate BOTH
    // `import_function_prefixes` (with a synthetic prefix so the
    // codegen's `Some(source_prefix) = prefixes.get(name)` arm fires
    // and the V8-specifier short-circuit inside it triggers) AND
    // `import_function_v8_specifiers` (the actual specifier the bridge
    // hands to `js_load_module`). The synthetic prefix never reaches
    // a `perry_fn_...` symbol because every codegen site probes
    // `import_function_v8_specifiers` first.
    for import in &hir_module.imports {
        if import.type_only || import.runtime_erased {
            continue;
        }
        if import.module_kind != perry_hir::ModuleKind::Interpreted {
            continue;
        }
        // The V8 bridge takes a specifier string and resolves it
        // through deno_core's Node loader — bare specifiers like
        // "ink" and absolute paths both work. Prefer the resolved
        // canonical path (matches the `JsModule.specifier` key in
        // `ctx.js_modules`) so the same module-handle cache hits
        // across imports of the same package from different sites.
        let specifier = import
            .resolved_path
            .clone()
            .unwrap_or_else(|| import.source.clone());
        let synthetic_prefix = format!("__v8__{}", sanitize_name(&specifier));
        for spec in &import.specifiers {
            match spec {
                perry_hir::ImportSpecifier::Named { imported, local } => {
                    import_function_prefixes.insert(local.clone(), synthetic_prefix.clone());
                    import_function_v8_specifiers.insert(local.clone(), specifier.clone());
                    if local != imported {
                        import_function_prefixes.insert(imported.clone(), synthetic_prefix.clone());
                        import_function_v8_specifiers.insert(imported.clone(), specifier.clone());
                        // Issue #818 (Effect.succeed pattern) follow-up:
                        // when an aliased named-import (`import { Foo
                        // as Bar }`) of a V8 module is used as a
                        // static-method receiver (`Bar.method(...)`),
                        // the codegen's StaticMethodCall arm sees
                        // class_name = "Bar" — but the V8 namespace
                        // exposes the property under "Foo". Record the
                        // local→imported mapping in
                        // `import_function_origin_names` so the bridge
                        // call reaches the right namespace property.
                        // Without this, aliased Effect-shaped imports
                        // would look up a missing property and fall to
                        // undefined.
                        import_function_origin_names.insert(local.clone(), imported.clone());
                    }
                }
                perry_hir::ImportSpecifier::Default { local } => {
                    import_function_prefixes.insert(local.clone(), synthetic_prefix.clone());
                    import_function_v8_specifiers.insert(local.clone(), specifier.clone());
                    // #1195 — `import YAML from "yaml"` lands here.
                    // When the local name is used as a static-method
                    // receiver (`YAML.parse(...)`), the StaticMethodCall
                    // arm in expr/static_method.rs looks up
                    // `import_function_origin_names[class_name]` to
                    // pick the namespace property name, falling back
                    // to the local name. Without this insert, the
                    // bridge would ask V8 for `ns.YAML` (which doesn't
                    // exist on the proxy module's namespace; it
                    // re-exports the default under the literal
                    // "default" key). Record the local→"default"
                    // override so the bridge resolves the right
                    // namespace property.
                    import_function_origin_names.insert(local.clone(), "default".to_string());
                }
                perry_hir::ImportSpecifier::Namespace { local } => {
                    // Namespace bindings (`import * as X from "ink"`)
                    // are already registered into `namespace_imports`
                    // by the pre-loop above. For pure-namespace usage
                    // with no companion `Named` import, the V8 module
                    // has no static export list to register members
                    // against — so we record `local → specifier` here.
                    // The codegen's StaticMethodCall arm and the
                    // namespace-member-call arm in `lower_call.rs`
                    // probe `namespace_v8_specifiers` and, on a hit,
                    // emit `js_call_v8_export(specifier, member,
                    // args, argc)` so `R.sum([1,2,3])` (`import * as
                    // R from "ramda"`) reaches V8 instead of falling
                    // to the `double_literal(0.0)` stub. Unblocks
                    // ramda / date-fns / jose / effect wildcard
                    // namespace usage.
                    namespace_v8_specifiers.insert(local.clone(), specifier.clone());
                }
            }
        }
    }
}
