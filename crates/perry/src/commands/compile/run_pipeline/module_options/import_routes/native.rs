//! Routes for imports of natively compiled modules.

use super::super::*;
use super::ImportRoutes;
use crate::commands::compile::resolve::edges::ReexportEnd;

/// #5916: how many `export { X } from "src"` hops to follow when resolving an
/// imported name back to the module that actually declares it. Barrel chains in
/// the wild are a handful of levels deep at most; the cap is a belt-and-braces
/// stop so a pathological (or cyclic) re-export graph can never spin forever.
const MAX_REEXPORT_HOPS: usize = 16;

mod named;
mod namespace;
mod reexport;

/// Where the scan for a `NamespaceReExport` of `name`, imported from `module`
/// at `path`, starts. That follows from the graph alone, so each `(path, name)` is walked once
/// for all importers and all preparations.
fn namespace_scan_start(
    env: &ModuleOptionsEnv<'_>,
    module: Option<&perry_hir::Module>,
    path: &str,
    name: &str,
) -> ReexportEnd {
    env.namespace_starts
        .get_or_find(path, name, || walk_reexports(env, module, path, name))
}

fn walk_reexports(
    env: &ModuleOptionsEnv<'_>,
    source_module: Option<&perry_hir::Module>,
    path: &str,
    name: &str,
) -> ReexportEnd {
    let mut ns_scan_hir = source_module;
    let mut ns_scan_path = None;
    let mut ns_scan_name = name.to_owned();
    for _ in 0..MAX_REEXPORT_HOPS {
        let Some(hir) = ns_scan_hir else { break };
        let importer = ns_scan_path.as_deref().unwrap_or(Path::new(path));
        // Already the declaring module — nothing to follow.
        if hir.exports.iter().any(|e| {
            matches!(
                e,
                perry_hir::Export::NamespaceReExport { name, .. }
                    if *name == ns_scan_name
            )
        }) {
            break;
        }
        // Follow either an explicit named re-export or an
        // `export *` barrel whose target owns this name. The
        // latter is how Effect and OpenCode expose namespace
        // values through public entry points.
        let named_hop = hir.exports.iter().find_map(|e| match e {
            perry_hir::Export::ReExport {
                source,
                imported,
                exported,
            } if *exported == ns_scan_name => Some((source.clone(), imported.clone())),
            _ => None,
        });
        let export_all_hop = || {
            hir.exports.iter().find_map(|e| {
                let perry_hir::Export::ExportAll { source } = e else {
                    return None;
                };
                let (target_path, _) = env.edges.resolve(source, importer)?;
                let target = target_path.to_string_lossy().to_string();
                env.all_module_exports
                    .get(&target)
                    .is_some_and(|exports| exports.contains_key(&ns_scan_name))
                    .then(|| (source.clone(), ns_scan_name.clone()))
            })
        };
        // `import { X } from "m"; export { X }` re-exports X
        // exactly as `export { X } from "m"` does, but lowers to
        // an Import plus `Export::Named`, which neither arm above
        // matches — so the scan stopped one module short of a
        // `NamespaceReExport` origin and the local was never
        // classified as a namespace.
        let named_import_hop = || {
            let local = hir.exports.iter().find_map(|e| match e {
                perry_hir::Export::Named { local, exported } if *exported == ns_scan_name => {
                    Some(local.as_str())
                }
                _ => None,
            })?;
            hir.imports.iter().find_map(|import| {
                if import.type_only || import.runtime_erased {
                    return None;
                }
                import.specifiers.iter().find_map(|spec| match spec {
                    perry_hir::ImportSpecifier::Named {
                        imported,
                        local: import_local,
                    } if import_local == local => Some((import.source.clone(), imported.clone())),
                    _ => None,
                })
            })
        };
        let Some((hop_src, hop_imported)) =
            named_hop.or_else(export_all_hop).or_else(named_import_hop)
        else {
            break;
        };
        let Some((hop_path, _)) = env.edges.resolve(&hop_src, importer) else {
            break;
        };
        let Some(hop_hir) = env.ctx.native_modules.get(&hop_path) else {
            break;
        };
        ns_scan_path = Some(hop_path);
        ns_scan_hir = Some(hop_hir);
        ns_scan_name = hop_imported;
    }
    (ns_scan_path, ns_scan_name)
}

pub(super) fn add(
    env: &ModuleOptionsEnv<'_>,
    bound_import_locals: &HashSet<&str>,
    hir_module: &perry_hir::Module,
    specifier_bound_names: &HashSet<String>,
    routes: &mut ImportRoutes,
) -> Result<(), String> {
    let ModuleOptionsEnv {
        all_module_exports,
        class_canonical_path,
        class_proven_this_methods,
        class_proven_this_tower_methods,
        ctx,
        deferred_namespace_export_targets,
        exported_classes,
        ..
    } = *env;
    let sanitize_name = perry_codegen::symbol_names::module_prefix;
    for import in &hir_module.imports {
        if import.module_kind != perry_hir::ModuleKind::NativeCompiled {
            continue;
        }
        let resolved_path = match &import.resolved_path {
            Some(p) => p,
            None => continue,
        };
        let resolved_path_str = resolved_path.clone();
        let source_module = ctx
            .native_modules
            .iter()
            .find(|(p, _)| p.to_string_lossy() == *resolved_path)
            .map(|(_, m)| m);
        let source_prefix = match &source_module {
            Some(m) => sanitize_name(&m.name),
            None => continue,
        };
        // A whole-declaration `import type` contributes no runtime
        // binding or init edge (#684), but a named class annotation
        // may still carry useful producer-authored field metadata.
        // Attach only that exact class when its defining module is
        // already present in the value-reachable graph. Do not touch
        // function/namespace maps, imported vars, native libraries,
        // or module-init dependencies: those were the collision and
        // phantom-load hazards #684 removed.
        if import.type_only || import.runtime_erased {
            for spec in &import.specifiers {
                let perry_hir::ImportSpecifier::Named { imported, local } = spec else {
                    continue;
                };
                let key = (resolved_path_str.clone(), imported.clone());
                let Some(class) = exported_classes.get(&key) else {
                    continue;
                };
                let origin_path = all_module_exports
                    .get(&resolved_path_str)
                    .and_then(|exports| exports.get(imported))
                    .cloned()
                    .unwrap_or_else(|| resolved_path_str.clone());
                let effective_prefix = if origin_path != resolved_path_str {
                    compute_module_prefix(
                        &origin_path,
                        &ctx.project_root,
                        &ctx.module_prefix_overrides,
                    )
                } else {
                    source_prefix.clone()
                };
                let class_prefix = canonical_class_source_prefix(
                    class,
                    class_canonical_path,
                    &ctx.project_root,
                    &ctx.module_prefix_overrides,
                    &effective_prefix,
                );
                let local_alias = (local != &class.name).then(|| local.clone());
                let duplicate = routes.imported_classes.iter().any(|existing| {
                    existing.name == class.name
                        && existing.local_alias.as_ref() == local_alias.as_ref()
                        && existing.source_prefix == class_prefix
                });
                if !duplicate {
                    routes.imported_classes.push(imported_class_from_hir(
                        class,
                        class_prefix,
                        local_alias,
                        proven_this_methods_for_import(class, class_proven_this_methods),
                        proven_this_methods_for_import(class, class_proven_this_tower_methods),
                    ));
                }
            }
            continue;
        }
        // PerryTS/storekit#1: when the import source is a package that
        // declares `perry.nativeLibrary` (e.g. `@perryts/storekit`),
        // its `.ts` source is a wrapper holding ambient `export
        // declare function` signatures — the real implementation lives
        // in the linked static library. There is no Perry wrapper
        // symbol `perry_fn_<src>__<name>` for the source to emit, so
        // registering the FFI specifier in `import_function_prefixes`
        // would route the caller through an undefined wrapper and
        // fail at link time. The per-specifier skip below lets
        // `lower_call.rs` fall through to the FFI-manifest path
        // (consults `ctx.ffi_signatures`, emits the call against the
        // FFI symbol declared in `package.json :: perry.nativeLibrary.
        // functions` plus a matching `declare external`).
        let native_library_for_import = ctx
            .native_libraries
            .iter()
            .find(|nl| nl.module == import.source);

        for spec in &import.specifiers {
            // Handle namespace imports (import * as X).
            //
            // Issue #4872: a DEFAULT import of a compiled module that
            // has NO `default` export gets the same treatment. The
            // CJS wrap lowers every `require('X')` to `import _req_N
            // from 'X'`; when X resolves to an ESM barrel with only
            // named exports (rxjs's src/index.ts, uid's index.mjs) or
            // to a type-only interface surface with no exports at all
            // (nestjs dist `*.interface.js`), there is no
            // `perry_fn_<src>__default` symbol for the consumer to
            // bind — the old fall-through registered the local as a
            // callable function import and the link died on
            // `__perry_wrap_perry_fn_<src>__default`. Node's
            // `require(esm)` semantics hand back the module namespace
            // object, so route the local through the namespace
            // machinery: member reads resolve per-export to origin
            // symbols, and a whole-value read materializes the
            // namespace object (empty for zero-export modules).
            let namespace_like_local: Option<&String> = match spec {
                perry_hir::ImportSpecifier::Namespace { local } => Some(local),
                perry_hir::ImportSpecifier::Default { local }
                    if super::super::super::export_tables::default_import_binds_namespace(
                        ctx,
                        &resolved_path_str,
                        all_module_exports,
                    ) =>
                {
                    Some(local)
                }
                _ => None,
            };
            if let Some(local) = namespace_like_local {
                namespace::register(
                    env,
                    namespace::NamespaceImport {
                        import,
                        spec,
                        local,
                        resolved_path_str: &resolved_path_str,
                        source_module,
                    },
                    bound_import_locals,
                    routes,
                );
                continue;
            }

            let (local_name, exported_name) = match spec {
                perry_hir::ImportSpecifier::Named { imported, local } => {
                    (local.clone(), imported.clone())
                }
                perry_hir::ImportSpecifier::Default { local } => {
                    (local.clone(), "default".to_string())
                }
                perry_hir::ImportSpecifier::Namespace { .. } => unreachable!(),
            };

            // PerryTS/storekit#1 + #5621: skip the wrapper-fn
            // registration when this specifier names an FFI function
            // declared in the source package's
            // `perry.nativeLibrary.functions` manifest. The source
            // `.ts` is ambient and has no Perry wrapper for the linker
            // to resolve, so the FFI-manifest path in `lower_call.rs`
            // must win. Two binding conventions route here:
            //   1. Exact match — the binding name IS the symbol
            //      (`js_storekit_load_products`, raw ambient style).
            //   2. Ergonomic camelCase (#5621) — the binding
            //      (`requestAdapter`) is the `js_<pkg>_<snake>` ⇒
            //      camelCase derivation of the symbol. Record the alias
            //      (keyed by the *local* binding, since call sites see
            //      the local name) so the call site rewrites it; exact
            //      matches need no alias.
            if let Some(nl) = native_library_for_import {
                let exact_symbol = nl
                    .functions
                    .iter()
                    .find(|f| f.name == exported_name)
                    .map(|f| f.name.clone());
                // Issue #6715: a REAL module export wins over a derived
                // ergonomic alias. The `js_<pkg>_<snake>` ⇒ camelCase
                // routing (#5621) is a convenience for packages whose
                // `.ts` only holds ambient `export declare function`
                // signatures (no body) — those are skipped at lowering
                // (`module_decl.rs`: `body.is_none()`), so they never
                // enter `all_module_exports`. But the documented wrapper
                // convention (native-extensions.md) is an ambient
                // `declare function js_<pkg>_speak(...)` PLUS a real
                // `export async function speak(...)` that transforms args
                // and calls the FFI symbol. When such a wrapper's name
                // collides with a manifest symbol's derived alias
                // (`js_speech_speak` → `speak`), the alias must NOT
                // shadow it — the import binds to the wrapper, which the
                // module emits a `perry_fn_<pkg>__speak` symbol for and
                // the fall-through named-import path registers below.
                // Only genuine, implemented value exports land here, so
                // ambient-declare-only packages keep the #5621 routing.
                let has_genuine_module_export = all_module_exports
                    .get(&resolved_path_str)
                    .is_some_and(|exports| exports.contains_key(&exported_name));
                // Collect ALL ergonomic matches so an ambiguous manifest
                // (two symbols deriving the same camelCase binding) is
                // rejected rather than silently bound to the first.
                let ergonomic_matches: Vec<String> =
                    if exact_symbol.is_some() || has_genuine_module_export {
                        Vec::new()
                    } else {
                        nl.functions
                            .iter()
                            .filter(|f| {
                                ergonomic_export_alias(&nl.module, &f.name).as_deref()
                                    == Some(exported_name.as_str())
                            })
                            .map(|f| f.name.clone())
                            .collect()
                    };
                if ergonomic_matches.len() > 1 {
                    return Err(format!(
                        "native library `{}` has ambiguous ergonomic exports for \
                             `{}`: the manifest symbols {:?} all derive the same \
                             camelCase binding. Rename the symbols so each derives a \
                             distinct binding, or import one by its raw `js_*` name.",
                        nl.module, exported_name, ergonomic_matches
                    ));
                }
                let matched_symbol = exact_symbol.or_else(|| ergonomic_matches.into_iter().next());
                if let Some(symbol) = matched_symbol {
                    // No alias needed when the binding already IS the
                    // symbol (raw exact-match, unaliased).
                    if symbol != local_name {
                        routes
                            .import_function_ffi_aliases
                            .insert(local_name.clone(), symbol);
                    }
                    continue;
                }
            }

            // Issue #5916: the `NamespaceReExport` we are about to scan
            // for may not sit in the module we import from — it can be
            // one or more `export { X } from "src"` hops upstream. A
            // barrel that does
            //     export { Token } from "./selfns"   // ReExport
            // where `selfns.ts` declares
            //     export * as Token from "./selfns"  // NamespaceReExport
            // exposes `Token` as a NAMESPACE, but the scan below only
            // looked at the barrel's own exports, saw a plain `ReExport`,
            // and fell through to the ordinary value path. `Token.estimate(…)`
            // then lowered to a `StaticMethodCall` referencing
            // `__perry_wrap_perry_fn_<barrel>__Token` — a closure wrapper
            // no module emits, so the link failed outright. (A ReExport of
            // an ordinary function/const across the same hop links fine;
            // it is specifically a NAMESPACE-valued binding that needs the
            // namespace routing.)
            //
            // Walk the re-export chain first so the scan runs against the
            // module that actually DECLARES the namespace, under the name
            // it declares it with. When no hop applies (the overwhelmingly
            // common case) this leaves the scan target exactly where it was,
            // so behaviour is unchanged.
            let (ns_scan_end, ns_scan_name) =
                namespace_scan_start(env, source_module, &resolved_path_str, &exported_name);
            let (ns_scan_hir, ns_scan_path) = match &ns_scan_end {
                None => (source_module, resolved_path_str.clone()),
                Some(end) => (
                    ctx.native_modules.get(end),
                    end.to_string_lossy().to_string(),
                ),
            };

            // Issue #310: when the source module re-exports the
            // imported name as a namespace (`export * as Foo from
            // "./Foo"`), the local binding behaves identically to
            // `import * as Foo from "pkg/Foo"` — `Foo.member` should
            // dispatch through the namespace path. Detect this by
            // looking at the source module's HIR exports for a
            // `NamespaceReExport` whose name matches the imported
            // name, then route the local through `namespace_imports`
            // + register the namespace target's full export surface.
            // Keep phase on named aliases through Named/ReExport/ExportAll barrels.
            if let Some(target) = deferred_namespace_export_targets
                .get(&(resolved_path_str.clone(), exported_name.clone()))
            {
                routes.namespace_imports.push(local_name.clone());
                routes.deferred_namespace_imports.insert(local_name.clone());
                routes.namespace_source_prefixes.insert(
                    local_name.clone(),
                    compute_module_prefix(
                        &target.to_string_lossy(),
                        &ctx.project_root,
                        &ctx.module_prefix_overrides,
                    ),
                );
                continue;
            }
            let handled_as_namespace_reexport = reexport::register(
                env,
                &local_name,
                ns_scan_hir,
                &ns_scan_path,
                &ns_scan_name,
                bound_import_locals,
                routes,
            );
            if handled_as_namespace_reexport {
                continue;
            }

            named::register(
                env,
                spec,
                &local_name,
                &exported_name,
                &resolved_path_str,
                &source_prefix,
                routes,
            );
        }

        // Named imports only bring in explicitly-imported symbols, so
        // a class that leaks out of the source module as the return
        // type of an imported *function* (e.g. `import { makeThing }`
        // where `makeThing(): Promise<Thing>`) leaves `Thing` invisible
        // to this module's dispatch tables. `t.doWork(...)` then can't
        // find `("Thing", "doWork")` in `ctx.methods` and falls through
        // to `js_native_call_method`, which returns the receiver's
        // ObjectHeader as a stub. Closes #83.
        //
        // Mirror the namespace-import behavior: for every
        // native-compiled module we import from (and every module that
        // module transitively re-exports from), enumerate every class
        // defined in that module and register it for dispatch, even
        // when the class name wasn't in the specifier list. Local
        // classes with the same name take precedence in
        // `compile_module` (the `class_table.contains_key` check), so
        // this doesn't clobber anything.
        //
        // We iterate `ctx.native_modules` directly — NOT the
        // `exported_classes` BTreeMap. `exported_classes` gets alias
        // entries stamped under every re-exporter's path (the
        // `Export::ReExport` / `Export::ExportAll` propagation loop
        // above), so iterating it would hand us the class keyed by
        // `index.ts` when it was actually compiled under
        // `pool.ts`. Using each module's own `hir.classes` Vec guarantees
        // `src_path` is the TRUE defining module, so the mangled
        // `perry_method_<source_prefix>__<Class>__<method>` symbol
        // matches what that module actually emitted (otherwise the
        // linker fails with "undefined symbol
        // _perry_method_src_index_ts__Pool__query" when Pool was
        // compiled under src_pool_ts).
        let mut origin_paths: std::collections::HashSet<String> = std::collections::HashSet::new();
        origin_paths.insert(resolved_path_str.clone());
        if let Some(exports) = all_module_exports.get(&resolved_path_str) {
            for origin_path in exports.values() {
                origin_paths.insert(origin_path.clone());
            }
        }
        for (src_pathbuf, src_hir) in &ctx.native_modules {
            let src_path = src_pathbuf.to_string_lossy().to_string();
            if !origin_paths.contains(&src_path) {
                continue;
            }
            for class in &src_hir.classes {
                if !class.is_exported {
                    continue;
                }
                // #10356: this loop registers classes the importing module
                // never named in its specifier list. The comment above
                // argues that is safe because a same-named LOCAL class
                // wins in `compile_module` — true, but a global intrinsic
                // is not a local class, so nothing outranks the implicit
                // entry and `new Request(...)` in the importer builds the
                // exporter's `class Request` instead of the global one.
                // (A generated SDK exporting `Request`/`Response`/`Headers`
                // is common: hey-api, openapi-typescript, oazapfts.)
                // An EXPLICIT `import { Request } from "./mod.js"` is
                // pushed by the specifier-driven sites above and already
                // wins the name dedup below, so it is unaffected.
                // An exported `class Readable` does the same to an importer
                // that extends the one of `node:stream` (#17836).
                if perry_hir::analysis::may_name_builtin_class(&class.name)
                    || specifier_bound_names.contains(&class.name)
                {
                    continue;
                }
                // Dedup across multiple import statements: the same class
                // may be transitively reachable from several imports, and
                // the same-class-twice case would produce duplicate
                // `@perry_class_keys_<modprefix>__<Class>` globals in IR.
                // Same-name local classes win via `compile_module`'s
                // class_table check, so this filter is strictly about
                // cross-module twinning.
                if routes.imported_classes.iter().any(|c| c.name == class.name) {
                    continue;
                }
                let class_prefix = compute_module_prefix(
                    &src_path,
                    &ctx.project_root,
                    &ctx.module_prefix_overrides,
                );
                routes.imported_classes.push(imported_class_from_hir(
                    class,
                    class_prefix,
                    None,
                    proven_this_methods_for_import(class, class_proven_this_methods),
                    proven_this_methods_for_import(class, class_proven_this_tower_methods),
                ));
            }
        }
    }
    Ok(())
}
