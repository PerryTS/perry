//! Routes for imports of the recognized Node submodules.

use super::super::*;
use super::ImportRoutes;

pub(super) fn add(hir_module: &perry_hir::Module, routes: &mut ImportRoutes) {
    let ImportRoutes {
        import_function_node_submodule,
        namespace_node_submodules,
        ..
    } = routes;
    // Issue #841: register named + namespace imports from the
    // five recognized Node submodules — `node:timers/promises`,
    // `node:readline/promises`, `node:stream/promises`,
    // `node:stream/consumers`, `node:sys`. These don't resolve
    // to anything perry-stdlib can back, but the runtime ships
    // a `js_node_submodule_export_as_function` helper that
    // returns a function singleton for each known export, plus
    // `js_node_submodule_namespace` for namespace shapes.
    //
    // Without this registration the codegen's `ExternFuncRef`
    // value-form catch-all fell to TAG_TRUE, so `typeof
    // setTimeout` (from `node:timers/promises`) reported
    // `"boolean"` instead of `"function"`. Namespaces were
    // hard-errored at module-collection time pre-fix
    // (`collect_modules.rs::known_node_submodule_key`); they
    // now flow through and land here.
    for import in &hir_module.imports {
        if import.type_only || import.runtime_erased {
            continue;
        }
        let submod_key = match self::collect_modules::known_node_submodule_key(&import.source) {
            Some(k) => k.to_string(),
            None => continue,
        };
        for spec in &import.specifiers {
            match spec {
                perry_hir::ImportSpecifier::Named { imported, local } => {
                    // #1213: node:timers named imports (`import {
                    // setTimeout } from "node:timers"`) keep the global
                    // timer codegen fast-path (which handles the
                    // `setTimeout(fn, delay, ...args)` varargs form).
                    // Routing them through the submodule thunk here
                    // would drop varargs — only the `import * as`
                    // namespace shape uses the submodule. `promises` has
                    // no global to fall back on: it is the
                    // `node:timers/promises` object (#16344). A renamed
                    // import has no global of its name either.
                    if let Some(route) = timers_named_route(&submod_key, imported, local) {
                        import_function_node_submodule.insert(local.clone(), route);
                    } else if submod_key != "timers" {
                        // Register ONLY the local binding. For an
                        // aliased import (`import { setTimeout as ac5 }
                        // from "node:timers/promises"`) the in-scope
                        // name is `ac5`; the imported name `setTimeout`
                        // is NOT bound here — it still refers to the
                        // GLOBAL `setTimeout(callback, delay)`. A prior
                        // version also keyed the map by `imported` when
                        // `local != imported`, which made the bare
                        // global `setTimeout(fn, ms)` divert to the
                        // delay-first promises thunk and reject with
                        // `The "delay" argument must be of type number.
                        // Received function`. Keying only by `local`
                        // keeps the alias routed to the submodule export
                        // and leaves the unshadowed global intact.
                        import_function_node_submodule
                            .insert(local.clone(), (submod_key.clone(), imported.clone()));
                    }
                }
                perry_hir::ImportSpecifier::Default { local } => {
                    // Default imports route to "default" — known Node
                    // submodules expose an object-valued default export
                    // that is distinct from the namespace object.
                    import_function_node_submodule
                        .insert(local.clone(), (submod_key.clone(), "default".to_string()));
                }
                perry_hir::ImportSpecifier::Namespace { local } => {
                    namespace_node_submodules.insert(local.clone(), submod_key.clone());
                    // Already in `namespace_imports` via the
                    // pre-loop at L3441; nothing else to do.
                }
            }
        }
    }
}

/// The submodule export a named import from `node:timers` binds to, when it
/// does not keep the global timer fast-path.
fn timers_named_route(submod_key: &str, imported: &str, local: &str) -> Option<(String, String)> {
    let (submod, export) = match (submod_key, imported) {
        ("timers", "promises") => ("timers_promises", "default"),
        ("timers", _) if imported != local => (submod_key, imported),
        _ => return None,
    };
    Some((submod.to_string(), export.to_string()))
}

#[cfg(test)]
mod tests {
    use super::timers_named_route;

    #[test]
    fn a_timers_import_without_a_global_of_its_name_is_routed() {
        let route = |submod: &str, export: &str| Some((submod.to_string(), export.to_string()));
        assert_eq!(
            timers_named_route("timers", "promises", "promises"),
            route("timers_promises", "default")
        );
        for imported in ["setTimeout", "setImmediate", "clearTimeout"] {
            assert_eq!(timers_named_route("timers", imported, imported), None);
            assert_eq!(
                timers_named_route("timers", imported, "renamed"),
                route("timers", imported)
            );
        }
        assert_eq!(
            timers_named_route("timers_promises", "promises", "promises"),
            None
        );
    }
}
