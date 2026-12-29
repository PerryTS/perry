//! AST to HIR module-declaration lowering, with topical helpers split into
//! sibling modules.
use super::*;
use crate::ir::*;
use crate::types::{LocalId, Type};
use anyhow::Result;
use swc_common::Spanned;
use swc_ecma_ast as ast;
mod augmentation;
mod default_export_binding;
pub(super) mod import_redeclaration;
mod namespace;
pub(super) mod native_default_import;
pub(super) mod native_profile_import;
mod object_literal;
pub(super) mod static_import_bindings;

// Re-export moved items so existing `crate::...` / `super::*` call paths keep
// resolving. `lower_namespace_as_class` is also called from `lower/stmt.rs`.
pub(crate) use augmentation::record_type_augmentations;
use default_export_binding::default_export_function_binding;
pub(super) use default_export_binding::mark_exported_function_bodies;
pub(crate) use namespace::{lower_namespace, pre_register_module_namespaces};
use native_default_import::{
    canonicalize_native_import_source, is_cjs_style_native_default_import,
    node_submodule_default_export_key,
};
use object_literal::is_direct_object_literal;
use static_import_bindings::init_named_cell;
pub(super) use static_import_bindings::{
    import_is_runtime_erased, pre_register_static_import_bindings,
};

/// Exporting a local variable depends on the binding, not its initializer.
/// In particular, specialized HIR such as SetNewFromArray and Binary must
/// have the same module storage/getters as literals or generic calls (#9778).
/// Run after lowering the complete module so `export { x }; const x = ...`
/// and declarations without initializers work too.
pub(super) fn register_exported_local_variables(ctx: &LoweringContext, module: &mut Module) {
    fn collect_bindings(stmts: &[Stmt], bindings: &mut std::collections::HashSet<LocalId>) {
        for stmt in stmts {
            match stmt {
                Stmt::Let { id, .. } => {
                    bindings.insert(*id);
                }
                // Array-pattern declarations put their bindings inside the
                // IteratorClose scaffolding; mirror module_globals_emit's
                // storage walk without descending into closures or loops.
                Stmt::Try {
                    body,
                    catch,
                    finally,
                    ..
                } => {
                    collect_bindings(body, bindings);
                    if let Some(catch) = catch {
                        collect_bindings(&catch.body, bindings);
                    }
                    if let Some(finally) = finally {
                        collect_bindings(finally, bindings);
                    }
                }
                _ => {}
            }
        }
    }
    let mut locals = std::collections::HashSet::new();
    collect_bindings(&module.init, &mut locals);
    let mut registered: std::collections::HashSet<String> =
        module.exported_objects.iter().cloned().collect();
    for export in &module.exports {
        if let Export::Named { local, exported } = export {
            // A user-authored try block may declare the same spelling as an
            // imported binding or function. Only the binding visible in the
            // restored module scope can own this export's variable storage.
            if ctx
                .lookup_local(local)
                .is_some_and(|id| locals.contains(&id))
            {
                // Both names are consumed by existing importer/getter paths;
                // codegen derives storage ownership from Export::Named.local.
                for name in [local, exported] {
                    if registered.insert(name.clone()) {
                        module.exported_objects.push(name.clone());
                    }
                }
            }
        }
    }
}

pub(crate) fn lower_module_decl(
    ctx: &mut LoweringContext,
    module: &mut Module,
    decl: &ast::ModuleDecl,
    deferred_namespace_locals: &std::collections::HashSet<String>,
) -> Result<()> {
    match decl {
        ast::ModuleDecl::Import(import_decl) => {
            // Get the source module path
            let raw_source = import_decl.src.value.as_str().unwrap_or("").to_string();
            // Normalize "node:" prefix (e.g., "node:async_hooks" -> "async_hooks")
            let source = canonicalize_native_import_source(&raw_source);

            if raw_source.starts_with("node:") && source == "punycode.ucs2" {
                crate::lower_bail!(
                    import_decl.src.span,
                    "No such built-in module: {}",
                    raw_source
                );
            }

            if source == "reflect-metadata" {
                if import_decl.type_only || import_is_runtime_erased(import_decl, false) {
                    return Ok(());
                }
                install_reflect_metadata_shim(module);
                // Wrapped CommonJS barrels still reference the synthesized
                // import local even when require()'s result is discarded.
                for spec in &import_decl.specifiers {
                    let local = match spec {
                        ast::ImportSpecifier::Default(d) => d.local.sym.to_string(),
                        ast::ImportSpecifier::Namespace(n) => n.local.sym.to_string(),
                        ast::ImportSpecifier::Named(n) => n.local.sym.to_string(),
                    };
                    if ctx.lookup_local(&local).is_some() {
                        continue;
                    }
                    let id = ctx.define_local(local.clone(), Type::Any);
                    module.init.push(Stmt::Let {
                        lexical: false,
                        byte_offset: import_decl.span.lo.0,
                        id,
                        name: local,
                        ty: Type::Any,
                        mutable: true,
                        init: Some(Expr::Object(Vec::new())),
                    });
                }
                return Ok(());
            }

            // Check if this is a native module import
            let bare_prefix_only = is_bare_prefix_only_builtin(&raw_source);
            let is_native = is_native_module_specifier(&raw_source);

            // #3925: a `node:`-prefixed specifier must name a real Node
            // built-in module. Node throws `ERR_UNKNOWN_BUILTIN_MODULE` for
            // anything else — e.g. `node:punycode.ucs2`, where `ucs2` is a
            // *property* of `node:punycode`, not a module. (`punycode.ucs2`
            // stays in `NODE_SUBMODULES` as a Perry-internal dispatch namespace,
            // so the check keys off `NODE_BUILTIN_MODULES` — the real Node
            // surface — not `is_known_module`.) `is_native` keeps any
            // node:-prefixed NATIVE_MODULES entry resolvable.
            if raw_source.starts_with("node:")
                && !import_decl.type_only
                && !is_node_builtin_module(&source)
                && !is_native
            {
                crate::lower_bail!(
                    import_decl.span,
                    "Cannot find module '{}'. No such built-in module: {}",
                    raw_source,
                    raw_source
                );
            }

            // Native modules have no class metadata to extract — `node:fs`,
            // `node:path`, etc. produce no `ImportedClass` entries and the
            // runtime can't resolve type-only names anyway. Skip the whole
            // declaration for native modules.
            //
            // For TypeScript modules, fall through and process the
            // declaration even when `type_only` is set: the named-specifier
            // loop below treats a whole-`import type { ... }` like a
            // per-specifier `import { type ... }` (which already flowed
            // class info into `imported_classes` since the v0.5.405 fix).
            // Without this, `import type { Foo }` dropped Foo's class
            // metadata before it reached compile.rs, so codegen lost the
            // method registry — `obj.method()` worked only via the
            // runtime class-prototype fallback (#392 followup) and
            // `typeof obj.method` returned `"undefined"`. Issue #446.
            native_profile_import::register_native_profile_type_imports(ctx, &source, import_decl);
            if import_decl.type_only && is_native {
                return Ok(());
            }
            let whole_decl_type_only = import_decl.type_only;
            let runtime_erased = import_is_runtime_erased(import_decl, whole_decl_type_only);

            // Parse import specifiers
            let mut specifiers = Vec::new();
            for spec in &import_decl.specifiers {
                match spec {
                    ast::ImportSpecifier::Named(named) => {
                        // Skip individual type-only specifiers (`import { type Foo,
                        // Bar }`) only for native module imports — there's no
                        // class info to extract from `node:fs`, etc., and the
                        // runtime can't resolve them anyway. For TypeScript
                        // module imports, fall through and treat them as regular
                        // named imports so the source module's class info
                        // flows into `imported_classes` (for method dispatch on
                        // a `q: Query` typed local) and `cross_module_class_field_types`
                        // (for type inference on `someLocal.field` for-of
                        // iteration). Pre-fix, `import { type Query } from
                        // "../src"` made `q.forEach(...)` a silent no-op
                        // because Query was never registered with codegen —
                        // the spread call on the closure invoked a stub that
                        // returned undefined. ECS demo-simple repro.
                        let spec_type_only = named.is_type_only || whole_decl_type_only;
                        if spec_type_only && is_native {
                            // #1483: a type-only perry/ui widget import — e.g.
                            // `import { type Canvas as CanvasType }` — carries no
                            // value binding and is otherwise dropped here, but a
                            // `canvas: CanvasType` parameter still needs handle
                            // method dispatch. Record alias → canonical widget so
                            // fn_decl's param registration can resolve it.
                            if source == "perry/ui" {
                                let local = named.local.sym.to_string();
                                let imported = named
                                    .imported
                                    .as_ref()
                                    .map(|i| match i {
                                        ast::ModuleExportName::Ident(id) => id.sym.to_string(),
                                        ast::ModuleExportName::Str(s) => {
                                            s.value.as_str().unwrap_or("").to_string()
                                        }
                                    })
                                    .unwrap_or_else(|| local.clone());
                                if super::context::perry_ui_handle_widget(&imported) {
                                    ctx.ui_widget_type_aliases.insert(local, imported);
                                }
                            }
                            continue;
                        }
                        let local = named.local.sym.to_string();
                        let imported = named
                            .imported
                            .as_ref()
                            .map(|i| match i {
                                ast::ModuleExportName::Ident(id) => id.sym.to_string(),
                                ast::ModuleExportName::Str(s) => {
                                    s.value.as_str().unwrap_or("").to_string()
                                }
                            })
                            .unwrap_or_else(|| local.clone());
                        if is_native {
                            let is_node_core = perry_api_manifest::is_node_core_module(&source);
                            if is_node_core
                                && !perry_api_manifest::module_has_public_named_export(
                                    &source, &imported,
                                )
                            {
                                // Almost always a TS TYPE in a mixed import —
                                // `import { createCipheriv, BinaryLike } from "crypto"`.
                                // tsc/esbuild/Bun all erase such a specifier; bailing here
                                // failed the whole file. Defer: record it, bind nothing, and
                                // let `lower_ident_expr` raise this same error if the local is
                                // ever referenced as a VALUE (type positions are erased before
                                // expression lowering, so a genuine bad import still errors).
                                ctx.deferred_unknown_native_imports.insert(
                                    local.clone(),
                                    super::DeferredNamedImport::MissingExport {
                                        imported: imported.clone(),
                                        raw_source: raw_source.clone(),
                                        span: named.span,
                                    },
                                );
                                continue;
                            }
                            // `import { fetchText } from "node-fetch"`: a name the
                            // shim's manifest lacks binds nothing either.
                            if !is_node_core
                                && imported != "default"
                                && !(crate::is_bs3_owner(&source)
                                    && matches!(
                                        imported.as_str(),
                                        "SqliteError" | "module.exports"
                                    ))
                                && perry_api_manifest::module_lacks_member(&source, &imported)
                                // #1991: perry/ui's `Key`, `Modifier` and `MouseButton` are
                                // const enums with no runtime export; they are registered as
                                // HIR enums below, so they must not be deferred as unknown.
                                && !(source == "perry/ui"
                                    && perry_dispatch::ui_model::const_enum_members(&imported).is_some())
                            {
                                ctx.deferred_unknown_native_imports.insert(
                                    local.clone(),
                                    super::DeferredNamedImport::Unimplemented {
                                        module: source.clone(),
                                        imported: imported.clone(),
                                    },
                                );
                                continue;
                            }
                            // Register as native module function with the original method name
                            // e.g., import { v4 as uuid } from 'uuid' -> uuid maps to uuid.v4.
                            //
                            // Some named exports are object-valued submodule namespaces rather
                            // than callables. Route those locals to the canonical submodule so
                            // `import { types } from "node:util"; types.isX()` uses the same
                            // dispatch as `node:util/types` and `util.types.isX()`.
                            let (native_module, native_method) =
                                if is_node_core && imported == "default" {
                                    (source.clone(), None)
                                } else if source == "util" && imported == "types" {
                                    ("util.types".to_string(), None)
                                } else if source == "punycode" && imported == "ucs2" {
                                    ("punycode.ucs2".to_string(), None)
                                } else if source == "inspector"
                                    && matches!(
                                        imported.as_str(),
                                        "Network" | "NetworkResources" | "DOMStorage"
                                    )
                                {
                                    (format!("inspector.{imported}"), None)
                                } else if matches!(
                                    source.as_str(),
                                    "dns" | "stream" | "readline" | "timers"
                                ) && imported == "promises"
                                {
                                    // Other promises exports retain their submodule
                                    // dispatch. FS uses the parent export cell so
                                    // its named value is the CommonJS object.
                                    (format!("{source}/promises"), None)
                                } else {
                                    (source.clone(), Some(imported.clone()))
                                };
                            if native_method.is_none() && native_module != source {
                                ctx.native_import_value_origins
                                    .insert(local.clone(), (source.clone(), imported.clone()));
                            }
                            init_named_cell(
                                module,
                                &source,
                                &imported,
                                native_method.as_ref(),
                                named.span.lo.0,
                            );
                            ctx.register_native_module(local.clone(), native_module, native_method);
                            // #1991: `perry/ui` exposes these as numeric
                            // `const enum`s in `types/perry/ui/index.d.ts`.
                            // Native modules do not have source HIR enum
                            // declarations, so register the imported binding as
                            // a real HIR enum at the import site. That lets the
                            // existing enum-member lowering/codegen path handle
                            // `Key.Space`, including aliases like
                            // `import { Key as K } from "perry/ui"; K.Space`,
                            // instead of treating it as a runtime property read
                            // from a non-existent native-module object.
                            if source == "perry/ui" {
                                if let Some(model_members) =
                                    perry_dispatch::ui_model::const_enum_members(&imported)
                                {
                                    let enum_id = ctx.fresh_enum();
                                    let members: Vec<EnumMember> = model_members
                                        .into_iter()
                                        .map(|member| EnumMember {
                                            name: member.name.to_string(),
                                            value: EnumValue::Number(member.value as f64),
                                        })
                                        .collect();
                                    let member_values = members
                                        .iter()
                                        .map(|m| (m.name.clone(), m.value.clone()))
                                        .collect();
                                    ctx.define_enum(local.clone(), enum_id, member_values);
                                    module.enums.push(Enum {
                                        id: enum_id,
                                        name: local.clone(),
                                        members,
                                        is_exported: false,
                                    });
                                }
                            }
                        } else {
                            if !bare_prefix_only && is_node_builtin_module(&source) {
                                ctx.register_builtin_named_import(
                                    local.clone(),
                                    source.clone(),
                                    imported.clone(),
                                );
                            }
                            // Register as imported function. Issue #35 (#321):
                            // use the LOCAL name as the original-name marker
                            // (identity registration) — mirroring the Default
                            // specifier's #901 fix below — so the resulting
                            // `ExternFuncRef` carries a per-import-site UNIQUE
                            // name. Before this, an aliased named import
                            // registered `(local, imported)`, so the
                            // `ExternFuncRef` carried the EXPORTED name. Two
                            // modules exporting the SAME name (`export function
                            // equals` in both `eqA.ts` and `eqB.ts`, imported
                            // as `{ equals as eqA }` / `{ equals as eqB }`)
                            // both lowered to `ExternFuncRef { name: "equals" }`
                            // and the codegen's flat `import_function_prefixes`
                            // lookup keyed on "equals" collided — whichever
                            // module's prefix landed last in the HashMap won, so
                            // BOTH `eqA(...)` and `eqB(...)` dispatched into the
                            // same source module's `equals` body. effect's
                            // Context/Layer DI hit this (same-named cross-module
                            // helpers). The local name is unique per import
                            // site, so `ExternFuncRef { name: <local> }` resolves
                            // correctly against `import_function_prefixes` (which
                            // already inserts both `exported_name` AND
                            // `local_name`). The CLI's companion insert at
                            // `crates/perry/src/commands/compile.rs` places
                            // `local_name → exported_name` into
                            // `import_function_origin_names` so the symbol the
                            // codegen forms is still `perry_fn_<src>__<exported>`
                            // — matching what the origin module emits. When
                            // `local == imported` (the common no-alias case)
                            // this is identical to the previous behavior.
                            //
                            // A type-only specifier binds no value: tsc erases
                            // it, so the same name in a value position is the
                            // enclosing binding (a global such as `Array`). The
                            // specifier is still recorded below for class metadata.
                            if !spec_type_only {
                                ctx.register_imported_func(local.clone(), local.clone());
                            }
                        }
                        if crate::ir::is_cjs_record_export(&imported) {
                            ctx.cjs_import_sources.insert(local.clone(), source.clone());
                        }
                        specifiers.push(ImportSpecifier::Named { imported, local });
                    }
                    ast::ImportSpecifier::Default(default) => {
                        let local = default.local.sym.to_string();
                        if is_native {
                            // Default import of native module (e.g., import mysql from 'mysql2/promise')
                            // CommonJS-shaped Node builtins expose an actual
                            // `default` binding; node:test does too for its
                            // registration function. Other native modules keep
                            // the historical namespace-object default.
                            let native_method = if source == "test"
                                || crate::is_bs3_owner(&source)
                                || is_cjs_style_native_default_import(&source)
                            {
                                Some("default".to_string())
                            } else {
                                None
                            };
                            ctx.register_native_module(
                                local.clone(),
                                source.clone(),
                                native_method,
                            );
                            // The default export is `EventEmitter` itself; a
                            // class that extends it needs its cell
                            // (`prune_unused_named_cells`).
                            if source == "events" {
                                init_named_cell(
                                    module,
                                    &source,
                                    "EventEmitter",
                                    None,
                                    default.span.lo.0,
                                );
                            }
                            // #5257: a CJS-style Node builtin's default import
                            // binds the whole module namespace — `const cp =
                            // require('child_process')` is adopted as `import cp
                            // from 'child_process'`, and member calls like
                            // `cp.spawnSync(...)` must resolve through the
                            // builtin-module alias. The `import * as cp` form
                            // already registers it (Namespace branch below); the
                            // default form only did so for `process`, so
                            // `cp.spawnSync` lowered to nothing and returned
                            // `undefined` — breaking cross-spawn / execa / which
                            // (via isexe) under the require() adoption rewrite.
                            if source == "process" || is_cjs_style_native_default_import(&source) {
                                ctx.register_builtin_module_alias(local.clone(), source.clone());
                            }
                        } else if !bare_prefix_only
                            && node_submodule_default_export_key(&source).is_some()
                        {
                            ctx.register_imported_func(local.clone(), local.clone());
                            specifiers.push(ImportSpecifier::Default { local });
                            continue;
                        } else if !bare_prefix_only && is_node_builtin_module(&source) {
                            if source == "diagnostics_channel" {
                                ctx.register_imported_func(local.clone(), local.clone());
                                specifiers.push(ImportSpecifier::Default { local });
                                continue;
                            }
                            // #3906: a CJS-backed Node builtin *submodule* that
                            // isn't in NATIVE_MODULES (e.g.
                            // `node:timers/promises`, `node:stream/promises`).
                            // Its default import is an actual `default` binding,
                            // not the module namespace object. Register it as an
                            // imported function so the compile driver can route
                            // the binding through the known-node-submodule
                            // default export path instead of the generic JS
                            // module fallback.
                            ctx.register_imported_func(local.clone(), local.clone());
                            // The module's object, never a class.
                            ctx.namespace_import_locals.insert(local.clone());
                            if source == "fs/promises" {
                                ctx.register_builtin_module_alias(local.clone(), source.clone());
                            }
                        } else {
                            // Default import from JS module — register so calls resolve to
                            // ExternFuncRef. Use the LOCAL name as the original-name marker
                            // (identity registration) so the resulting ExternFuncRef carries a
                            // per-import-site UNIQUE name. Before this, every default import
                            // registered `(local, "default")`, so two `import X from "./a";
                            // import Y from "./b"` in the same file both lowered to
                            // `ExternFuncRef { name: "default" }` and the codegen's flat
                            // `import_function_prefixes` lookup keyed on "default" collided —
                            // whichever module's prefix landed last in the HashMap won, and
                            // both `X` and `Y` resolved to the SAME source module. Pino's
                            // CJS wrap exposed this: `const { SORTING_ORDER } =
                            // require('./lib/constants')` and `const { ... } =
                            // require('./lib/tools')` get hoisted as
                            // `import _req_9 from './lib/constants'; import _req_10 from
                            // './lib/tools'`, and pino.js's IIFE call `require('./lib/constants')`
                            // returned tools' exports, throwing
                            // `TypeError: Cannot read properties of undefined (reading 'ASC')`.
                            //
                            // The local name is unique per import site, so the resulting
                            // `ExternFuncRef { name: <local> }` looks up correctly against the
                            // CLI's `import_function_prefixes` (which already inserts both
                            // `exported_name="default"` AND `local_name=<unique>`). The CLI's
                            // companion insert at `crates/perry/src/commands/compile.rs`
                            // (right after the `import_function_prefixes` insert pair for
                            // Default specifiers) places `local_name → "default"` into
                            // `import_function_origin_names`, so the codegen's symbol
                            // construction at `lower_call.rs` / `expr.rs` builds
                            // `perry_fn_<src>__default` — matching what the origin module
                            // actually emits. Closes #901.
                            ctx.register_imported_func(local.clone(), local.clone());
                            // #4950: remember the react default-import binding
                            // so JSX in this module lowers to
                            // `<local>.createElement(...)` instead of Perry's
                            // eager `js_jsx` adapter (see jsx.rs).
                            if source == "react" && !whole_decl_type_only {
                                ctx.react_default_import_local = Some(local.clone());
                            }
                            ctx.cjs_import_sources.insert(local.clone(), source.clone());
                        }
                        specifiers.push(ImportSpecifier::Default { local });
                    }
                    ast::ImportSpecifier::Namespace(ns) => {
                        let local = ns.local.sym.to_string();
                        if is_native {
                            // Namespace import of native module (e.g., import * as mysql from 'mysql2')
                            // Methods are called via the namespace, so no specific method name
                            let native_source = if source == "process" {
                                "process.namespace".to_string()
                            } else {
                                source.clone()
                            };
                            ctx.register_native_module(local.clone(), native_source, None);
                            ctx.native_namespace_imports.insert(local.clone());
                            // Also register as builtin module alias so method-level
                            // recognition works (child_process, fs, os, etc.)
                            ctx.register_builtin_module_alias(local.clone(), source.clone());
                        } else {
                            // Namespace import from JS module - register so calls resolve to ExternFuncRef
                            ctx.register_imported_func(local.clone(), local.clone());
                            if source == "fs/promises" {
                                ctx.register_builtin_module_alias(local.clone(), source.clone());
                            }
                            // Record that `local` is a module namespace (not a
                            // class). `local.member(args)` must call the member,
                            // not lower to StaticMethodCall — see the heuristic
                            // in expr_call::static_and_instance.
                            ctx.namespace_import_locals.insert(local.clone());
                            // React namespace imports are the common TSX shape
                            // (`import * as React from "react"`). They need the
                            // same non-eager React element semantics as default
                            // React imports; Perry's native JSX adapter calls
                            // function components immediately and therefore runs
                            // hooks outside the reconciler.
                            if source == "react" && !whole_decl_type_only {
                                ctx.react_default_import_local = Some(local.clone());
                            }
                            // Remember the source so a later bare `export { local }`
                            // re-exports the namespace itself rather than a bare
                            // function symbol (see the local-export branch below).
                            ctx.namespace_import_sources
                                .insert(local.clone(), source.clone());
                        }
                        specifiers.push(ImportSpecifier::Namespace { local });
                    }
                }
            }

            // Determine module kind based on the source and whether it's native
            let module_kind = if is_native {
                ModuleKind::NativeRust
            } else {
                // Default to NativeCompiled - the compiler driver will update this
                // based on file resolution
                ModuleKind::NativeCompiled
            };

            module.imports.push(Import {
                source: if is_bare_prefix_only_builtin(&source) && !bare_prefix_only {
                    raw_source
                } else {
                    source
                },
                specifiers,
                is_native,
                module_kind,
                resolved_path: None, // Will be set by compiler driver during module resolution
                type_only: whole_decl_type_only,
                runtime_erased,
                is_dynamic: false,
                is_deferred: import_decl.phase == ast::ImportPhase::Defer,
                is_dynamic_target: false,
                is_deferred_require: false,
                is_adopted_require: false,
            });
        }
        ast::ModuleDecl::ExportDecl(export) => {
            match &export.decl {
                ast::Decl::Fn(fn_decl) => {
                    // Skip overload signatures (no body) — they share the same func_id
                    // as the implementation. Pushing them to module.functions would cause
                    // codegen to compile the empty-body overload and skip the real implementation.
                    if fn_decl.function.body.is_none() {
                        // `export declare function f()` binds nothing; an
                        // overload signature's implementation exports itself.
                        module.type_exports.push(TypeExport::Name {
                            exported: fn_decl.ident.sym.to_string(),
                        });
                        return Ok(());
                    }
                    let mut func = lower_fn_decl(ctx, fn_decl)?;
                    // A written binding is exported as that binding (its
                    // mutable local, `lower_module_fn.rs`), not as the function.
                    let written = ctx.declaration_binding_is_written(&func.name);
                    func.is_exported = !written;
                    let func_name = func.name.clone();
                    let func_id = func.id;
                    // Register return type for call-site inference
                    if !matches!(func.return_type, Type::Any) {
                        ctx.register_func_return_type(func_name.clone(), func.return_type.clone());
                    }
                    // If the declared return type maps to a native instance
                    // (e.g. `function openSocket(): Socket { ... }`), register
                    // the function as a factory so call sites can pick up
                    // the instance class — see lookup_func_return_native_instance.
                    if let Some((module, class)) =
                        native_instance_from_return_type(&func.return_type)
                    {
                        ctx.push_func_return_native_instance((
                            func_name.clone(),
                            module.to_string(),
                            class.to_string(),
                        ));
                    }
                    // Store parameter defaults for call-site resolution
                    let defaults: Vec<Option<Expr>> =
                        func.params.iter().map(|p| p.default.clone()).collect();
                    let param_ids: Vec<LocalId> = func.params.iter().map(|p| p.id).collect();
                    let rest_idx = func.params.iter().position(|p| p.is_rest);
                    let has_synth_args = func
                        .params
                        .last()
                        .is_some_and(|p| p.arguments_object.is_some());
                    ctx.func_defaults.push((
                        func.id,
                        defaults,
                        param_ids,
                        rest_idx,
                        has_synth_args,
                    ));
                    push_function_decl_dedup(module, func);
                    // Track in exports
                    module.exports.push(Export::Named {
                        local: func_name.clone(),
                        exported: func_name.clone(),
                    });
                    // Track exported function for cross-module value passing
                    if !written {
                        module.exported_functions.push((func_name, func_id));
                    }
                }
                ast::Decl::Var(var_decl) => {
                    // Handle exported variables
                    for decl in &var_decl.decls {
                        // #10363: `export declare const x` is erased like
                        // `export declare function`: no binding, no export.
                        if super::ambient::declarator_binds_nothing(var_decl, decl) {
                            let mut names = Vec::new();
                            collect_binding_names(&decl.name, &mut names);
                            module.type_exports.extend(
                                names
                                    .into_iter()
                                    .map(|exported| TypeExport::Name { exported }),
                            );
                            continue;
                        }
                        if lower_class_expression_declarator(
                            ctx,
                            module,
                            decl,
                            var_decl.kind != ast::VarDeclKind::Const,
                            var_decl.kind == ast::VarDeclKind::Var,
                        )? {
                            let name = get_binding_name(&decl.name)?;
                            module.exports.push(Export::Named {
                                local: name.clone(),
                                exported: name.clone(),
                            });
                            module.exported_objects.push(name);
                            continue;
                        }
                        if is_destructuring_pattern(&decl.name) {
                            let mut names = Vec::new();
                            collect_binding_names(&decl.name, &mut names);
                            if decl.init.is_some() {
                                let mutable = var_decl.kind != ast::VarDeclKind::Const;
                                let is_var = var_decl.kind == ast::VarDeclKind::Var;
                                let stmts =
                                    lower_var_decl_with_destructuring(ctx, decl, mutable, is_var)?;
                                module.init.extend(stmts);
                                for name in names {
                                    module.exports.push(Export::Named {
                                        local: name.clone(),
                                        exported: name.clone(),
                                    });
                                    module.exported_objects.push(name);
                                }
                                continue;
                            }
                        }

                        let name = get_binding_name(&decl.name)?;
                        let ty = extract_binding_type(&decl.name);
                        if let Some(init) = &decl.init {
                            // Check if this is a native class instantiation and register it.
                            // Mirrors the destructuring.rs path: first try the
                            // general `lookup_native_module` (covers any class
                            // imported from a known native module), then fall
                            // back to a small hardcoded map for global-style
                            // names. Pool/Client/MongoClient are intentionally
                            // NOT in the fallback — those names collide with
                            // user classes and TS-source npm packages (e.g.
                            // `@perryts/mysql` exports its own `Pool`); the
                            // legitimate `import { Pool } from "pg"` flow is
                            // caught by the general lookup above. (Issue #536.)
                            if let ast::Expr::New(new_expr) = init.as_ref() {
                                if let ast::Expr::Ident(class_ident) = new_expr.callee.as_ref() {
                                    let class_name = class_ident.sym.as_ref();
                                    // If the user has declared a class with this
                                    // name in the current module, it shadows the
                                    // hardcoded library-name fallback below — the
                                    // user-defined class wins. Without this gate
                                    // a user's `class Big { f0=0; ... }` was
                                    // routed through `big.js`'s handle-based
                                    // method dispatch (returning 0 for every
                                    // unknown property), so reads of any field
                                    // returned 0. Same shadowing logic applies
                                    // to the other hardcoded names below.
                                    let user_class_defined = module
                                        .classes
                                        .iter()
                                        .any(|c| c.name == class_name)
                                        || ctx.pending_classes.iter().any(|c| c.name == class_name);
                                    let module_name: Option<String> = if let Some((m, _)) =
                                        ctx.lookup_native_module(class_name)
                                    {
                                        Some(m.to_string())
                                    } else if user_class_defined {
                                        None
                                    } else {
                                        match class_name {
                                            "EventEmitter" | "EventEmitterAsyncResource" => {
                                                Some("events".to_string())
                                            }
                                            "AsyncLocalStorage" => Some("async_hooks".to_string()),
                                            "AsyncResource" => Some("async_hooks".to_string()),
                                            _ => None,
                                        }
                                    };
                                    // Handle-backed constructors dispatch through
                                    // HANDLE_*_DISPATCH; don't register them as
                                    // typed native instances or property reads can
                                    // be routed through native-class method lowering.
                                    // node:sqlite objects are ordinary objects with
                                    // prototypes (#11919), whatever the local alias.
                                    let sqlite_export = ctx
                                        .lookup_native_module(class_name)
                                        .and_then(|(m, export)| (m == "sqlite").then_some(export))
                                        .flatten();
                                    let module_name = match (class_name, module_name.as_deref()) {
                                        _ if matches!(
                                            sqlite_export,
                                            Some(
                                                "Database"
                                                    | "DatabaseSync"
                                                    | "Statement"
                                                    | "StatementSync"
                                                    | "Session"
                                            )
                                        ) =>
                                        {
                                            None
                                        }
                                        ("StringDecoder", Some("string_decoder"))
                                        | ("Recoverable" | "REPLServer", Some("repl"))
                                        | (
                                            "ClientRequest" | "IncomingMessage" | "ServerResponse",
                                            Some("http" | "node:http"),
                                        ) => None,
                                        _ if ctx
                                            .crypto_handle_constructor(class_ident.sym.as_ref())
                                            .is_some() =>
                                        {
                                            None
                                        }
                                        _ if ctx
                                            .constructed_through_export(class_ident.sym.as_ref())
                                            .is_some() =>
                                        {
                                            None
                                        }
                                        _ => module_name,
                                    };
                                    if let Some(native_module) = module_name {
                                        ctx.register_native_instance(
                                            name.clone(),
                                            native_module,
                                            class_name.to_string(),
                                        );
                                    }
                                }
                            }

                            // Check if this is an awaited native class instantiation (e.g., await new Redis())
                            if let ast::Expr::Await(await_expr) = init.as_ref() {
                                if let ast::Expr::New(new_expr) = await_expr.arg.as_ref() {
                                    if let ast::Expr::Ident(class_ident) = new_expr.callee.as_ref()
                                    {
                                        let class_name = class_ident.sym.as_ref();
                                        // Same user-class shadowing rule as the
                                        // non-await new-expr path above.
                                        let user_class_defined =
                                            module.classes.iter().any(|c| c.name == class_name)
                                                || ctx
                                                    .pending_classes
                                                    .iter()
                                                    .any(|c| c.name == class_name);
                                        let module_name: Option<String> = if let Some((m, _)) =
                                            ctx.lookup_native_module(class_name)
                                        {
                                            Some(m.to_string())
                                        } else if user_class_defined {
                                            None
                                        } else {
                                            match class_name {
                                                "EventEmitter" | "EventEmitterAsyncResource" => {
                                                    Some("events".to_string())
                                                }
                                                "AsyncLocalStorage" => {
                                                    Some("async_hooks".to_string())
                                                }
                                                "AsyncResource" => Some("async_hooks".to_string()),
                                                _ => None,
                                            }
                                        };
                                        // Mirror the handle-backed constructor skip
                                        // on this awaited-new branch.
                                        let module_name = match (class_name, module_name.as_deref())
                                        {
                                            ("StringDecoder", Some("string_decoder"))
                                            | ("Recoverable" | "REPLServer", Some("repl"))
                                            | (
                                                "ClientRequest" | "IncomingMessage"
                                                | "ServerResponse",
                                                Some("http" | "node:http"),
                                            ) => None,
                                            _ if ctx
                                                .crypto_handle_constructor(class_ident.sym.as_ref())
                                                .is_some() =>
                                            {
                                                None
                                            }
                                            _ if ctx
                                                .constructed_through_export(
                                                    class_ident.sym.as_ref(),
                                                )
                                                .is_some() =>
                                            {
                                                None
                                            }
                                            _ => module_name,
                                        };
                                        if let Some(native_module) = module_name {
                                            ctx.register_native_instance(
                                                name.clone(),
                                                native_module,
                                                class_name.to_string(),
                                            );
                                        }
                                    }
                                }
                            }

                            // Check if this is a native module factory function call (e.g., mysql.createPool())
                            if let ast::Expr::Call(call_expr) = init.as_ref() {
                                if let ast::Callee::Expr(callee) = &call_expr.callee {
                                    if let ast::Expr::Member(member) = callee.as_ref() {
                                        if let ast::Expr::Ident(obj_ident) = member.obj.as_ref() {
                                            let obj_name = obj_ident.sym.as_ref();
                                            // Check if it's a known native module
                                            // Clone module_name to avoid borrow conflict with ctx mutation below
                                            let native_mod = ctx
                                                .lookup_native_module(obj_name)
                                                .map(|(m, _)| m.to_string());
                                            if let Some(module_name_owned) = native_mod {
                                                if let ast::MemberProp::Ident(method_ident) =
                                                    &member.prop
                                                {
                                                    let method_name = method_ident.sym.as_ref();
                                                    // Map factory functions to their class names
                                                    let class_name = match (
                                                        module_name_owned.as_str(),
                                                        method_name,
                                                    ) {
                                                        (
                                                            "mysql2" | "mysql2/promise",
                                                            "createPool",
                                                        ) => Some("Pool"),
                                                        (
                                                            "mysql2" | "mysql2/promise",
                                                            "createConnection",
                                                        ) => Some("Connection"),
                                                        ("pg", "connect") => Some("Client"),
                                                        ("http" | "https", "request" | "get") => {
                                                            Some("ClientRequest")
                                                        }
                                                        // net.createConnection(host, port) returns a Socket handle.
                                                        // Without registering this, subsequent `sock.write/on/end/destroy`
                                                        // calls fall through to dynamic dispatch and never reach
                                                        // the `js_net_socket_*` FFI functions.
                                                        ("net", "createConnection") => {
                                                            Some("Socket")
                                                        }
                                                        ("dgram", "createSocket") => Some("Socket"),
                                                        ("tls", "createServer")
                                                        | ("tls", "Server") => Some("Server"),
                                                        ("http2", "createSecureServer") => {
                                                            Some("Http2SecureServer")
                                                        }
                                                        ("async_hooks", "createHook") => {
                                                            Some("AsyncHook")
                                                        }
                                                        ("dns" | "dns/promises", "Resolver") => {
                                                            Some("Resolver")
                                                        }
                                                        _ => None,
                                                    };
                                                    if let Some(class_name) = class_name {
                                                        let class_module =
                                                            if class_name == "ClientRequest" {
                                                                "http".to_string()
                                                            } else {
                                                                module_name_owned.clone()
                                                            };
                                                        ctx.register_native_instance(
                                                            name.clone(),
                                                            class_module.clone(),
                                                            class_name.to_string(),
                                                        );
                                                        // Also register as module-level native instance so it survives scope exits.
                                                        // Without this, pool = mysql.createPool() at module top level loses
                                                        // its native tracking when function scopes are entered/exited,
                                                        // causing pool.query() inside functions to miss the Pool dispatch.
                                                        ctx.push_module_native_instance((
                                                            name.clone(),
                                                            class_module,
                                                            class_name.to_string(),
                                                        ));
                                                    }
                                                }
                                            }
                                        }
                                    }

                                    // Check if this is a direct call to a default import from a native module
                                    // e.g., Fastify() where Fastify is imported from 'fastify'
                                    if let ast::Expr::Ident(func_ident) = callee.as_ref() {
                                        let func_name = func_ident.sym.as_ref();
                                        // Check if this is a default import from a native module
                                        if let Some((module_name, None)) =
                                            ctx.lookup_native_module(func_name)
                                        {
                                            // Register as native instance - the "class" is the module name for default exports
                                            ctx.register_native_instance(
                                                name.clone(),
                                                module_name.to_string(),
                                                "App".to_string(),
                                            );
                                        }
                                        // Check if this is a named import that returns a handle (e.g., State from perry/ui)
                                        if let Some((module_name, Some(method_name))) =
                                            ctx.lookup_native_module(func_name)
                                        {
                                            if module_name == "perry/ui"
                                                && super::context::perry_ui_factory_returns_handle(
                                                    method_name,
                                                )
                                            {
                                                ctx.register_native_instance(
                                                    name.clone(),
                                                    module_name.to_string(),
                                                    method_name.to_string(),
                                                );
                                            }
                                        }
                                        // node:http server (issue #577) — named-import factory:
                                        // `import { createServer } from "node:http"; const s = createServer(...)`.
                                        // Resolve module + method up front to drop the immutable borrow
                                        // on `ctx` before we mutate via register_native_instance + push.
                                        let factory_class: Option<&'static str> = ctx
                                            .lookup_native_module(func_name)
                                            .and_then(|(m, method)| match (m, method) {
                                                ("tls", Some("createServer"))
                                                | ("tls", Some("Server")) => Some("Server"),
                                                ("http2", Some("createSecureServer")) => {
                                                    Some("Http2SecureServer")
                                                }
                                                ("async_hooks", Some("createHook")) => {
                                                    Some("AsyncHook")
                                                }
                                                ("dns" | "dns/promises", Some("Resolver")) => {
                                                    Some("Resolver")
                                                }
                                                _ => None,
                                            });
                                        if let Some(class_name) = factory_class {
                                            // Module name comes from `lookup_native_module` —
                                            // re-look it up after the borrow ends.
                                            let module = ctx
                                                .lookup_native_module(func_name)
                                                .map(|(m, _)| m.to_string())
                                                .unwrap_or_default();
                                            ctx.register_native_instance(
                                                name.clone(),
                                                module.clone(),
                                                class_name.to_string(),
                                            );
                                            ctx.push_module_native_instance((
                                                name.clone(),
                                                module,
                                                class_name.to_string(),
                                            ));
                                        }
                                    }
                                }
                            }

                            // Check if this is an awaited factory call (e.g., const client = await MongoClient.connect(uri))
                            if let ast::Expr::Await(await_expr) = init.as_ref() {
                                if let ast::Expr::Call(call_expr) = await_expr.arg.as_ref() {
                                    if let ast::Callee::Expr(callee) = &call_expr.callee {
                                        if let ast::Expr::Member(member) = callee.as_ref() {
                                            if let ast::Expr::Ident(obj_ident) = member.obj.as_ref()
                                            {
                                                let obj_name = obj_ident.sym.as_ref();
                                                if let Some((module_name, _)) =
                                                    ctx.lookup_native_module(obj_name)
                                                {
                                                    if let ast::MemberProp::Ident(method_ident) =
                                                        &member.prop
                                                    {
                                                        let class_name = match (
                                                            module_name,
                                                            method_ident.sym.as_ref(),
                                                        ) {
                                                            (
                                                                "mysql2" | "mysql2/promise",
                                                                "createPool",
                                                            ) => Some("Pool"),
                                                            (
                                                                "mysql2" | "mysql2/promise",
                                                                "createConnection",
                                                            ) => Some("Connection"),
                                                            ("pg", "connect") => Some("Client"),
                                                            (
                                                                "http" | "https",
                                                                "request" | "get",
                                                            ) => Some("ClientRequest"),
                                                            _ => None,
                                                        };
                                                        if let Some(class_name) = class_name {
                                                            let class_module =
                                                                if class_name == "ClientRequest" {
                                                                    "http"
                                                                } else {
                                                                    module_name
                                                                };
                                                            ctx.register_native_instance(
                                                                name.clone(),
                                                                class_module.to_string(),
                                                                class_name.to_string(),
                                                            );
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }

                            // Check if this is a `new NativeClass(...)` expression
                            // e.g., const db = new Database('mango.db') where Database is from better-sqlite3
                            if let ast::Expr::New(new_expr) = init.as_ref() {
                                if let ast::Expr::Ident(class_ident) = new_expr.callee.as_ref() {
                                    let class_name_str = class_ident.sym.as_ref();
                                    // Check if this class comes from a native module import
                                    let native_info = ctx
                                        .lookup_native_module(class_name_str)
                                        .map(|(m, _)| m.to_string());
                                    if let Some(module_name) = native_info {
                                        let is_handle_backed_constructor = matches!(
                                            (class_name_str, module_name.as_str()),
                                            (
                                                "StringDecoder",
                                                "string_decoder" | "node:string_decoder"
                                            ) | (
                                                "Recoverable" | "REPLServer",
                                                "repl" | "node:repl"
                                            )
                                        ) || ctx
                                            .crypto_handle_constructor(class_name_str)
                                            .is_some()
                                            || ctx
                                                .constructed_through_export(class_name_str)
                                                .is_some();
                                        if !is_handle_backed_constructor {
                                            ctx.register_native_instance(
                                                name.clone(),
                                                module_name.clone(),
                                                class_name_str.to_string(),
                                            );
                                            ctx.push_module_native_instance((
                                                name.clone(),
                                                module_name,
                                                class_name_str.to_string(),
                                            ));
                                        }
                                    }
                                } else if let ast::Expr::Member(member) = new_expr.callee.as_ref() {
                                    if let (
                                        ast::Expr::Ident(module_ident),
                                        ast::MemberProp::Ident(class_ident),
                                    ) = (member.obj.as_ref(), &member.prop)
                                    {
                                        let module_alias = module_ident.sym.as_ref();
                                        if let Some(module_name) = ctx
                                            .lookup_native_module(module_alias)
                                            .map(|(m, _)| m.to_string())
                                        {
                                            let class_name_str = class_ident.sym.as_ref();
                                            let is_known_native_class = matches!(
                                                (module_name.as_str(), class_name_str),
                                                (
                                                    "async_hooks",
                                                    "AsyncLocalStorage" | "AsyncResource"
                                                ) | ("dns" | "dns/promises", "Resolver")
                                                    | (
                                                        "inspector" | "inspector/promises",
                                                        "Session"
                                                    )
                                            );
                                            if is_known_native_class {
                                                ctx.register_native_instance(
                                                    name.clone(),
                                                    module_name.clone(),
                                                    class_name_str.to_string(),
                                                );
                                                ctx.push_module_native_instance((
                                                    name.clone(),
                                                    module_name,
                                                    class_name_str.to_string(),
                                                ));
                                            }
                                        }
                                    }
                                }
                            }

                            // Check if this is a method call on a registered native instance (chaining).
                            // e.g., const db = client.db(name) where client is a mongodb native instance.
                            {
                                // Unwrap await if present
                                let actual_init =
                                    if let ast::Expr::Await(await_expr) = init.as_ref() {
                                        await_expr.arg.as_ref()
                                    } else {
                                        init.as_ref()
                                    };
                                if let ast::Expr::Call(call_expr) = actual_init {
                                    if let ast::Callee::Expr(callee) = &call_expr.callee {
                                        if let ast::Expr::Member(member) = callee.as_ref() {
                                            if let ast::Expr::Ident(obj_ident) = member.obj.as_ref()
                                            {
                                                let obj_name = obj_ident.sym.to_string();
                                                if let Some((module_name, _class)) = ctx
                                                    .lookup_native_instance(&obj_name)
                                                    .map(|(m, c)| (m.to_string(), c.to_string()))
                                                {
                                                    if let ast::MemberProp::Ident(method_ident) =
                                                        &member.prop
                                                    {
                                                        let method_name = method_ident.sym.as_ref();
                                                        // Determine if the method returns a handle (another native instance)
                                                        let returns_handle = match (
                                                            module_name.as_str(),
                                                            method_name,
                                                        ) {
                                                            (
                                                                "mysql2" | "mysql2/promise",
                                                                "getConnection",
                                                            ) => Some("PoolConnection"),
                                                            ("better-sqlite3", "prepare")
                                                                if !crate::bs3_owner() =>
                                                            {
                                                                Some("Statement")
                                                            }
                                                            _ => None,
                                                        };
                                                        if let Some(class_name) = returns_handle {
                                                            ctx.register_native_instance(
                                                                name.clone(),
                                                                module_name,
                                                                class_name.to_string(),
                                                            );
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }

                            // Check if this is an arrow function with a native return type
                            // e.g., export const getRedis = async (): Promise<Redis> => { ... }
                            if let ast::Expr::Arrow(arrow) = init.as_ref() {
                                if let Some(ref rt) = arrow.return_type {
                                    let return_type =
                                        extract_ts_type_with_ctx(&rt.type_ann, Some(ctx));
                                    // Unwrap Promise<T> for async functions
                                    let check_type = match &return_type {
                                        Type::Generic { base, type_args } if base == "Promise" => {
                                            type_args.first().unwrap_or(&return_type)
                                        }
                                        Type::Promise(inner) => inner.as_ref(),
                                        other => other,
                                    };
                                    if let Type::Named(type_name) = check_type {
                                        // Bare names (Redis, Socket, FastifyInstance, …) come from
                                        // the shared table in `misc.rs` — keeping a second copy here
                                        // is what let the Fastify types reach the parameter paths
                                        // but never the return paths (silent no-op `listen`).
                                        let module_info = native_instance_from_return_type(
                                            &return_type,
                                        )
                                        .or_else(|| {
                                            // Also check dotted names (e.g., mysql.Pool)
                                            let dot_pos = type_name.find('.')?;
                                            let module_alias = &type_name[..dot_pos];
                                            let class_name = &type_name[dot_pos + 1..];
                                            let (module_name, _) =
                                                ctx.lookup_native_module(module_alias)?;
                                            Some((module_name, class_name))
                                        });
                                        if let Some((module, class)) = module_info {
                                            ctx.push_func_return_native_instance((
                                                name.clone(),
                                                module.to_string(),
                                                class.to_string(),
                                            ));
                                        }
                                    }
                                }
                            }

                            // Track exported values that need cross-module access.
                            // Any exported const/let with an initializer needs a global data slot
                            // so that importing modules can read its value at runtime.
                            // This includes string, number, bigint, and boolean constants, not only
                            // Object/Call/Array/New/Arrow.
                            let needs_export_global = true;

                            // Check if this is a Widget({...}) call from perry/widget
                            if let ast::Expr::Call(call_expr) = init.as_ref() {
                                if let Some(widget_decl) = try_lower_widget_decl(ctx, call_expr) {
                                    module.widgets.push(widget_decl);
                                    continue;
                                }
                            }

                            let previous_shape_seed = ctx.prefer_exported_method_shape_seed;
                            ctx.prefer_exported_method_shape_seed = var_decl.kind
                                == ast::VarDeclKind::Const
                                && is_direct_object_literal(init);
                            let expr = lower_expr(ctx, init);
                            ctx.prefer_exported_method_shape_seed = previous_shape_seed;
                            let expr = expr?;
                            let id = if ctx.pre_registered_module_vars.remove(&name) {
                                ctx.pre_registered_module_var_decls.remove(&name);
                                let id = ctx.lookup_local(&name).unwrap();
                                if let Some((_, _, existing_ty)) =
                                    ctx.locals.iter_mut().rev().find(|(n, _, _)| n == &name)
                                {
                                    *existing_ty = ty.clone();
                                }
                                id
                            } else {
                                ctx.define_local(name.clone(), ty.clone())
                            };
                            ctx.record_local_source_span(id, decl.name.span());
                            module.init.push(Stmt::Let {
                                lexical: false,
                                byte_offset: decl.span.lo.0,
                                id,
                                name: name.clone(),
                                ty,
                                mutable: matches!(
                                    var_decl.kind,
                                    ast::VarDeclKind::Let | ast::VarDeclKind::Var
                                ),
                                init: Some(expr),
                            });
                            module.exports.push(Export::Named {
                                local: name.clone(),
                                exported: name.clone(),
                            });

                            // Register exported values that need cross-module globals
                            if needs_export_global {
                                module.exported_objects.push(name.clone());
                            }

                            // Handle identifier aliases: export const foo = existingVar;
                            if let ast::Expr::Ident(ident) = init.as_ref() {
                                let ref_name = ident.sym.to_string();
                                if let Some(func_id) = ctx.lookup_func(&ref_name) {
                                    // Function alias - add to exported_functions.
                                    // Importers read the alias as the function
                                    // itself, so its body is link-visible.
                                    if let Some(func) =
                                        module.functions.iter_mut().find(|f| f.id == func_id)
                                    {
                                        func.is_exported = true;
                                    }
                                    module.exported_functions.push((name, func_id));
                                } else {
                                    // Non-function alias (e.g., export const alias = someObject)
                                    // Needs its own export global for cross-module access
                                    module.exported_objects.push(name.clone());
                                }
                            }
                        } else {
                            // `export var X;` / `export let X;` with NO
                            // initializer. The canonical TypeScript-emitted
                            // enum/namespace IIFE pattern relies on this:
                            //
                            //   export var Color;
                            //   (function (Color) { Color["RED"]="red"; … })
                            //       (Color || (Color = {}));
                            //
                            // declares the binding uninitialized, then a
                            // following module-scope statement assigns it
                            // (`Color = {}` plus member writes). Pre-fix this
                            // arm did nothing: no `Stmt::Let` (so no backing
                            // module global / value-getter), no `Export` entry,
                            // and no `exported_objects` entry. The binding then
                            // wasn't in any consumer's `imported_vars`, so a
                            // consumer reading `Color` as a value fell through
                            // to the closure-wrapper path and referenced an
                            // undefined `__perry_wrap_perry_fn_<src>__Color`
                            // symbol → "Undefined symbols … Linking failed"
                            // (#5239). This pattern appears in nearly every
                            // TypeScript-compiled JS package, so it broadly
                            // gated native compilation of real npm trees.
                            //
                            // Fix: treat it like a hoisted `var` declared
                            // `undefined` — emit a `Stmt::Let { init: None }`
                            // backed by the (already pre-registered) local id,
                            // and register the export. The later module-scope
                            // assignments (`Color = {}`, `Color["RED"]="red"`)
                            // already lower to `LocalSet`/`PutValueSet` on the
                            // same id, so they flow into the exported binding
                            // and importers observe the populated object.
                            let id = if ctx.pre_registered_module_vars.remove(&name) {
                                ctx.pre_registered_module_var_decls.remove(&name);
                                let id = ctx.lookup_local(&name).unwrap();
                                if let Some((_, _, existing_ty)) =
                                    ctx.locals.iter_mut().rev().find(|(n, _, _)| n == &name)
                                {
                                    *existing_ty = ty.clone();
                                }
                                id
                            } else if let Some(id) = ctx.lookup_local(&name) {
                                id
                            } else {
                                ctx.define_local(name.clone(), ty.clone())
                            };
                            ctx.record_local_source_span(id, decl.name.span());
                            module.init.push(Stmt::Let {
                                lexical: false,
                                byte_offset: decl.span.lo.0,
                                id,
                                name: name.clone(),
                                ty,
                                mutable: true,
                                init: None,
                            });
                            module.exports.push(Export::Named {
                                local: name.clone(),
                                exported: name.clone(),
                            });
                            module.exported_objects.push(name.clone());
                        }
                    }
                }
                ast::Decl::Class(class_decl) => {
                    // A written binding is exported as that binding: the
                    // class itself is not what importers read.
                    let binding_name = class_decl.ident.sym.to_string();
                    let written = ctx.declaration_binding_is_written(&binding_name);
                    let mut class = lower_class_decl(ctx, class_decl, !written)?;
                    super::stmt::push_class_start(ctx, module, &class, class_decl.class.span.lo.0);
                    // R9BIRTH6: the init index its evaluation starts at.
                    class.decl_stmt = (!class.is_nested).then_some(module.init.len() as u32);
                    let class_name = class.name.clone();
                    super::stmt::push_written_class_binding(
                        ctx,
                        module,
                        &binding_name,
                        &class,
                        class_decl.ident.span,
                        export.span.lo.0,
                    );
                    // Issue #711: dynamic parent-class registration at the
                    // source position (see non-export class arm below for
                    // rationale).
                    if let Some(extends_expr) = &class.extends_expr {
                        module
                            .init
                            .push(Stmt::Expr(Expr::RegisterClassParentDynamic {
                                class_name: class_name.clone(),
                                parent_expr: extends_expr.clone(),
                            }));
                    }
                    let (computed_name_evaluations, _) =
                        crate::lower_decl::prepare_ordered_class_computed_names(
                            &class_decl.class.body,
                            &class,
                            &class.name,
                        );
                    module
                        .init
                        .extend(computed_name_evaluations.into_iter().map(Stmt::Expr));
                    module.init.extend(
                        crate::lower_decl::build_interleaved_static_init_stmts_after_computed_names(
                            &class_decl.class.body,
                            &class_name,
                            &class.static_fields,
                            &class.static_methods,
                        ),
                    );
                    super::stmt::push_class_binding(
                        ctx,
                        module,
                        &class,
                        class_decl.class.span.lo.0,
                    );
                    append_legacy_decorator_init_for_class(ctx, &mut module.init, &class);
                    push_class_dedup(module, class);
                    let local = if written { binding_name } else { class_name };
                    module.exports.push(Export::Named {
                        local: local.clone(),
                        exported: local,
                    });
                }
                ast::Decl::TsEnum(enum_decl) => {
                    let en = lower_enum_decl(ctx, enum_decl, true)?;
                    let enum_name = en.name.clone();
                    if !enum_decl.declare {
                        if let Some((_, bind)) = crate::lower_decl::enum_value_binding(
                            ctx,
                            &enum_name,
                            true,
                            &en.members,
                            enum_decl,
                        )? {
                            module.init.push(bind);
                        }
                    }
                    module.enums.push(en);
                    module.exported_objects.push(enum_name.clone());
                    module.exports.push(Export::Named {
                        local: enum_name.clone(),
                        exported: enum_name,
                    });
                }
                ast::Decl::TsInterface(iface_decl) => {
                    let iface = lower_interface_decl(ctx, iface_decl, true)?;
                    let iface_name = iface.name.clone();
                    module.interfaces.push(iface);
                    module.exports.push(Export::Named {
                        local: iface_name.clone(),
                        exported: iface_name,
                    });
                }
                ast::Decl::TsTypeAlias(alias_decl) => {
                    let alias = lower_type_alias_decl(ctx, alias_decl, true)?;
                    let alias_name = alias.name.clone();
                    module.type_aliases.push(alias);
                    module.exports.push(Export::Named {
                        local: alias_name.clone(),
                        exported: alias_name,
                    });
                }
                // export namespace X { ... } — a plain object, as tsc emits it
                ast::Decl::TsModule(ts_module) => {
                    // `export declare namespace N` (and one of types only)
                    // lowers to nothing; the name still exists for tsc.
                    if let ast::TsModuleName::Ident(id) = &ts_module.id {
                        if crate::patched_builtins::code::is_erased_namespace(ts_module) {
                            module.type_exports.push(TypeExport::Name {
                                exported: id.sym.to_string(),
                            });
                        }
                    }
                    lower_namespace(ctx, module, ts_module, true)?
                }
                _ => {}
            }
        }
        ast::ModuleDecl::ExportNamed(export_named) => {
            // Skip type-only exports (export type { ... }) - they have no runtime value
            if export_named.type_only {
                let source = export_named
                    .src
                    .as_ref()
                    .map(|src| src.value.as_str().unwrap_or("").to_string());
                for spec in &export_named.specifiers {
                    push_type_export(module, source.as_deref(), spec);
                }
                return Ok(());
            }
            // export { foo, bar as baz }
            // export { foo } from "source"
            if let Some(ref src) = export_named.src {
                // Re-export from another module
                let source = src.value.as_str().unwrap_or("").to_string();
                for spec in &export_named.specifiers {
                    match spec {
                        ast::ExportSpecifier::Named(named) => {
                            // Skip individual type-only specifiers (export { type Foo, Bar }),
                            if named.is_type_only {
                                push_type_export(module, Some(&source), spec);
                                continue;
                            }
                            let local = match &named.orig {
                                ast::ModuleExportName::Ident(id) => id.sym.to_string(),
                                ast::ModuleExportName::Str(s) => {
                                    s.value.as_str().unwrap_or("").to_string()
                                }
                            };
                            let exported = named
                                .exported
                                .as_ref()
                                .map(|e| match e {
                                    ast::ModuleExportName::Ident(id) => id.sym.to_string(),
                                    ast::ModuleExportName::Str(s) => {
                                        s.value.as_str().unwrap_or("").to_string()
                                    }
                                })
                                .unwrap_or_else(|| local.clone());

                            // A native module has no compiled source module for the
                            // driver to follow through a normal ReExport edge. Model
                            // the forwarding binding as a synthetic named import so
                            // codegen can publish a live getter for the builtin ESM
                            // export cell. The synthetic local is compiler-private:
                            // `export { x } from "node:m"` does not introduce `x`
                            // into this module's lexical scope.
                            // Node core builtins are the only sources with a
                            // manifest complete enough to validate named-export
                            // existence (`module_has_public_named_export` reads
                            // the generated API manifest, which is exhaustive
                            // only for core modules). Other Perry-native npm
                            // packages (ws, mysql2, ...) still need the
                            // same synthetic-import treatment below — #11044:
                            // ethers' `ws.ts` does `export { WebSocket } from
                            // "ws"`, and without this a facade re-export of a
                            // non-core native package fell through to the
                            // generic `Export::ReExport` arm below, which has
                            // no compiled source module to follow either — so
                            // codegen expected a local function body that was
                            // never emitted, and the link failed on
                            // `__perry_wrap_perry_fn_<mod>__<name>`.
                            //
                            // The forwarding import is the one `import { x } from
                            // "<source>"` would lower to, and whether it stands in
                            // for the re-export is that import's own predicate,
                            // `Import::has_native_value_bindings`, the one the
                            // driver (var-export classification) and codegen (the
                            // getter in `export_value_wrappers.rs`) read. A Node
                            // builtin without a native Rust module of its own
                            // (`node:stream/web`) is such a source too: gating on
                            // `is_native_module_specifier` alone left `export {
                            // ReadableStream } from "node:stream/web"` a plain
                            // ReExport, and importers linked against a
                            // `__perry_wrap_perry_fn_<mod>__ReadableStream` that no
                            // module defines.
                            let native_source = canonicalize_native_import_source(&source);
                            let is_native = is_native_module_specifier(&source);
                            let mut forwarding_import = Import {
                                source: if is_bare_prefix_only_builtin(&native_source) {
                                    source.clone()
                                } else {
                                    native_source.clone()
                                },
                                specifiers: Vec::new(),
                                is_native,
                                module_kind: if is_native {
                                    ModuleKind::NativeRust
                                } else {
                                    ModuleKind::NativeCompiled
                                },
                                resolved_path: None,
                                type_only: false,
                                runtime_erased: false,
                                is_dynamic: false,
                                is_deferred: false,
                                is_dynamic_target: false,
                                is_deferred_require: false,
                                is_adopted_require: false,
                            };
                            if forwarding_import.has_native_value_bindings() {
                                if is_native {
                                    let is_node_core =
                                        perry_api_manifest::is_node_core_module(&native_source);
                                    if is_node_core
                                        && !perry_api_manifest::module_has_public_named_export(
                                            &native_source,
                                            &local,
                                        )
                                    {
                                        crate::lower_bail!(
                                            named.span,
                                            "The requested module '{}' does not provide an export named '{}'",
                                            source,
                                            local
                                        );
                                    }
                                    init_named_cell(
                                        module,
                                        &native_source,
                                        &local,
                                        Some(&local),
                                        named.span.lo.0,
                                    );
                                }
                                let synthetic_local =
                                    format!("__perry_builtin_reexport_{}", ctx.fresh_local());
                                forwarding_import.specifiers.push(ImportSpecifier::Named {
                                    imported: local,
                                    local: synthetic_local.clone(),
                                });
                                module.imports.push(forwarding_import);
                                module.exports.push(Export::Named {
                                    local: synthetic_local,
                                    exported,
                                });
                                continue;
                            }
                            module.exports.push(Export::ReExport {
                                source: source.clone(),
                                imported: local,
                                exported,
                            });
                        }
                        ast::ExportSpecifier::Namespace(ns) => {
                            // `export * as Foo from "./Foo"` — closes #310. Pre-fix
                            // SWC's `ExportSpecifier::Namespace` was silently dropped
                            // here because the arm only matched `Named`. The
                            // re-exported file then never entered the module graph,
                            // and every `<name>.<member>` access in consumer code
                            // lowered to 0 (the unknown-identifier sentinel).
                            let name = match &ns.name {
                                ast::ModuleExportName::Ident(id) => id.sym.to_string(),
                                ast::ModuleExportName::Str(s) => {
                                    s.value.as_str().unwrap_or("").to_string()
                                }
                            };
                            module.exports.push(Export::NamespaceReExport {
                                source: source.clone(),
                                name,
                            });
                        }
                        // `export v from 'mod'` — TC39 stage-1, never standardised.
                        // Not emitted by tsc/swc TS output, so silently ignore.
                        ast::ExportSpecifier::Default(_) => {}
                    }
                }
            } else {
                // Local export: export { foo, bar as baz }
                for spec in &export_named.specifiers {
                    if let ast::ExportSpecifier::Named(named) = spec {
                        // Skip individual type-only specifiers (export { type Foo, Bar }),
                        // or the name of a namespace that holds only types.
                        let types = matches!(&named.orig, ast::ModuleExportName::Ident(id)
                            if ctx.type_only_namespaces.contains(&*id.sym));
                        if named.is_type_only || types {
                            push_type_export(module, None, spec);
                            continue;
                        }
                        let local = match &named.orig {
                            ast::ModuleExportName::Ident(id) => id.sym.to_string(),
                            ast::ModuleExportName::Str(s) => {
                                s.value.as_str().unwrap_or("").to_string()
                            }
                        };
                        let exported = named
                            .exported
                            .as_ref()
                            .map(|e| match e {
                                ast::ModuleExportName::Ident(id) => id.sym.to_string(),
                                ast::ModuleExportName::Str(s) => {
                                    s.value.as_str().unwrap_or("").to_string()
                                }
                            })
                            .unwrap_or_else(|| local.clone());

                        // When the re-exported local is a namespace import
                        // (`import * as z from "src"; export { z }`), it is NOT a
                        // plain binding — it is the module namespace of `src`.
                        // Emit it as a NamespaceReExport (the same lowering as
                        // `export * as z from "src"`, #310) so the importer
                        // receives the namespace object with all its members,
                        // not a bare `perry_fn_<mod>__z` function symbol. This is
                        // exactly how zod re-exports `z`, so without this every
                        // `z.object` / `z.coerce` in consumer code is undefined.
                        let deferred_namespace = deferred_namespace_locals.contains(&local);
                        if let Some(ns_source) = ctx
                            .namespace_import_sources
                            .get(&local)
                            .filter(|_| !deferred_namespace)
                            .cloned()
                        {
                            module.exports.push(Export::NamespaceReExport {
                                source: ns_source,
                                name: exported.clone(),
                            });
                            continue;
                        }

                        let local = default_export_binding::materialize_native_default_alias(
                            ctx,
                            module,
                            &local,
                            named.span.lo.0,
                        );
                        module.exports.push(Export::Named {
                            local: local.clone(),
                            exported: exported.clone(),
                        });

                        // Fix #482 (v0.5.577): when `class Foo {}` is followed by
                        // `export { Foo }` in a separate clause, the class was
                        // lowered with `is_exported = false` (because the decl
                        // wasn't a syntactic `export class Foo {}`). The
                        // CLI-driver's `exported_classes` lookup
                        // (`crates/perry/src/commands/compile.rs:1684`) filters
                        // on `class.is_exported`, so the class never reached
                        // the importer's `imported_classes` registry — `new
                        // Foo()` from another module fell through to the
                        // empty-object placeholder. Flip the class's
                        // is_exported bit when an export clause names it.
                        //
                        // A written class or function declaration is exported
                        // as its mutable local (registered with the variable
                        // exports), so neither declaration is flipped.
                        let written = ctx.declaration_binding_is_written(&local);
                        for class in module.classes.iter_mut() {
                            if class.name == local && !written {
                                class.is_exported = true;
                                break;
                            }
                        }

                        // Fix #588: parallel of the class arm above for function
                        // decls. `function drizzle() {}` followed by `export {
                        // drizzle }` was lowered with `is_exported = false` and
                        // never landed in `module.exported_functions`. The CLI
                        // driver's `exported_func_param_counts` lookup at
                        // compile.rs:1907 filters on `func.is_exported`, and
                        // its fallback at compile.rs:1921 iterates only
                        // `exported_functions` — both miss this function.
                        // Importers then fall back to `args.len()` in
                        // `lower_call.rs:767` and declare the cross-module
                        // function with the wrong arity. The ABI mismatch
                        // causes trailing default-defaulted params to read
                        // stale register state (typically a small
                        // f64::from_bits(N) value, e.g. 1.26e-321), so the
                        // body's `if (p === undefined) p = default` desugar
                        // never fires.
                        if let Some(func_id) = ctx.lookup_func(&local).filter(|_| !written) {
                            for func in module.functions.iter_mut() {
                                if func.id == func_id {
                                    func.is_exported = true;
                                    break;
                                }
                            }
                            if !module
                                .exported_functions
                                .iter()
                                .any(|(n, _)| n == &exported)
                            {
                                module.exported_functions.push((exported.clone(), func_id));
                            }
                        }

                        // Variable exports are registered after all declarations
                        // are lowered, independently of their initializer shape.
                    }
                }
            }
        }
        ast::ModuleDecl::ExportDefaultDecl(export_default) => {
            // export default function foo() {} or export default class Foo {}
            match &export_default.decl {
                ast::DefaultDecl::Fn(fn_expr) => {
                    if let Some(ref ident) = fn_expr.ident {
                        // Named function: `export default function foo() {}`.
                        //
                        // Pre-fix this branch only pushed an `Export::Named`
                        // entry and dropped the body — so the consumer's
                        // `import foo from "./mod"; foo()` resolved to
                        // `ExternFuncRef { name: "default" }` and link/runtime
                        // produced `undefined` because no
                        // `perry_fn_<src>__default` (and no
                        // `perry_fn_<src>__foo`) symbol was ever emitted.
                        //
                        // This was the root cause of the uuid `v4()` smoke-
                        // test failure: `rng.js` is exactly
                        // `export default function rng() { ... }`, so the
                        // imported `rng()` call in `v4.js` returned undefined
                        // and the downstream `.length` access threw.
                        //
                        // Mirror the `ExportDecl::Fn` flow so the function
                        // body is actually emitted under
                        // `perry_fn_<src>__<ident>`, then register the
                        // function under the exported name `"default"`.
                        // codegen's alias-emission pass (codegen.rs ~L2259)
                        // sees `exported_name != f.name` and synthesizes the
                        // `perry_fn_<src>__default` forwarder pointing at
                        // `perry_fn_<src>__<ident>`.
                        let func_name = ident.sym.to_string();
                        if fn_expr.function.body.is_some() {
                            let synth_fn_decl = ast::FnDecl {
                                ident: ident.clone(),
                                declare: false,
                                function: fn_expr.function.clone(),
                            };
                            let mut func = lower_fn_decl(ctx, &synth_fn_decl)?;
                            let written = ctx.declaration_binding_is_written(&func_name);
                            func.is_exported = !written;
                            let func_id = func.id;
                            if !matches!(func.return_type, Type::Any) {
                                ctx.register_func_return_type(
                                    func_name.clone(),
                                    func.return_type.clone(),
                                );
                            }
                            if let Some((mod_name, class)) =
                                native_instance_from_return_type(&func.return_type)
                            {
                                ctx.push_func_return_native_instance((
                                    func_name.clone(),
                                    mod_name.to_string(),
                                    class.to_string(),
                                ));
                            }
                            let defaults: Vec<Option<Expr>> =
                                func.params.iter().map(|p| p.default.clone()).collect();
                            let param_ids: Vec<LocalId> =
                                func.params.iter().map(|p| p.id).collect();
                            let rest_idx = func.params.iter().position(|p| p.is_rest);
                            let has_synth_args = func
                                .params
                                .last()
                                .is_some_and(|p| p.arguments_object.is_some());
                            ctx.func_defaults.push((
                                func.id,
                                defaults,
                                param_ids,
                                rest_idx,
                                has_synth_args,
                            ));
                            push_function_decl_dedup(module, func);
                            // Register under both names: callable locally as
                            // `<ident>` (some modules also `export { foo }`
                            // or call themselves by name) AND as the
                            // module's `default` export so importers resolve
                            // through the wrapper.
                            module.exports.push(Export::Named {
                                local: func_name.clone(),
                                exported: "default".to_string(),
                            });
                            if !written {
                                module
                                    .exported_functions
                                    .push(("default".to_string(), func_id));
                            }
                        } else {
                            // Body-less form (declaration-only) — keep
                            // historical behavior of only recording the
                            // export entry.
                            module.exports.push(Export::Named {
                                local: func_name,
                                exported: "default".to_string(),
                            });
                        }
                    } else if fn_expr.function.body.is_some() {
                        // Anonymous-default-function (zod / vitest blocker):
                        // `export default function () { ... }` arrives as a
                        // `DefaultDecl::Fn(FnExpr)` with `fn_expr.ident == None`.
                        // Pre-fix this branch dropped the body entirely —
                        // codegen never saw the function, so
                        // `perry_fn_<src>__default` was never emitted and
                        // consumers link-failed with `Undefined symbols:
                        // _perry_fn_<src>__default`. The
                        // `__perry_wrap_perry_fn_<src>__default` rename
                        // wrapper added in #837 had nothing to point at
                        // either.
                        //
                        // Synthesize an `FnDecl` with ident `default` so
                        // the HIR function name (and therefore the LLVM
                        // symbol) is `perry_fn_<src>__default`, matching
                        // what consumers ask for. Run the resulting decl
                        // through the same flow as `ExportDecl::Fn`: lower
                        // the body, mark `is_exported`, register defaults
                        // and `exported_functions` so codegen's wrapper-
                        // emission machinery picks it up.
                        //
                        // Scope-narrow: this only changes the
                        // `fn_expr.ident == None` branch. The named-default
                        // case above keeps its existing behavior pending a
                        // separate fix.
                        let synth_ident = ast::Ident::new(
                            "default".to_string().into(),
                            swc_common::DUMMY_SP,
                            Default::default(),
                        );
                        let synth_fn_decl = ast::FnDecl {
                            ident: synth_ident,
                            declare: false,
                            function: fn_expr.function.clone(),
                        };
                        let mut func = lower_fn_decl(ctx, &synth_fn_decl)?;
                        func.is_exported = true;
                        let func_id = func.id;
                        // Defaults registration mirrors the `ExportDecl::Fn`
                        // path so call sites that pad missing args still
                        // resolve user-written defaults.
                        let defaults: Vec<Option<Expr>> =
                            func.params.iter().map(|p| p.default.clone()).collect();
                        let param_ids: Vec<LocalId> = func.params.iter().map(|p| p.id).collect();
                        let rest_idx = func.params.iter().position(|p| p.is_rest);
                        let has_synth_args = func
                            .params
                            .last()
                            .is_some_and(|p| p.arguments_object.is_some());
                        ctx.func_defaults.push((
                            func.id,
                            defaults,
                            param_ids,
                            rest_idx,
                            has_synth_args,
                        ));
                        push_function_decl_dedup(module, func);
                        // Both the named export entry (so the importer's
                        // namespace populator sees `default`) and the
                        // `exported_functions` registry (so codegen's
                        // alias / wrapper emission treats it as a real
                        // exported function) are required.
                        module.exports.push(Export::Named {
                            local: "default".to_string(),
                            exported: "default".to_string(),
                        });
                        module
                            .exported_functions
                            .push(("default".to_string(), func_id));
                    }
                }
                ast::DefaultDecl::Class(class_expr) => {
                    // Issue #4976: pre-fix this arm only recorded the export
                    // name and dropped the class body — the class never
                    // entered `module.classes`, so the importer's
                    // `exported_classes` lookup missed and `import Widget
                    // from 'pkg'; new Widget()` fell through to the
                    // synthetic-default / empty-object placeholder: an
                    // instance whose prototype holds only `constructor`,
                    // with every method and field initializer gone (ink's
                    // `export default class Ink { render() {…} }`).
                    //
                    // Synthesize a `ClassDecl` (ident `default` for the
                    // anonymous `export default class { … }` form, mirroring
                    // the anonymous-default-function branch above) and run
                    // it through the same flow as `ExportDecl::Class` so
                    // methods, field initializers, statics, computed
                    // members, and decorators are all installed normally.
                    let synth_ident = class_expr.ident.clone().unwrap_or_else(|| {
                        ast::Ident::new(
                            "default".to_string().into(),
                            swc_common::DUMMY_SP,
                            Default::default(),
                        )
                    });
                    let synth_class_decl = ast::ClassDecl {
                        ident: synth_ident,
                        declare: false,
                        class: class_expr.class.clone(),
                    };
                    // `export default class X` exports the binding `X`
                    // (16.2.1.6.3: local name X, export name "default"); a
                    // written one is read through its local.
                    let binding_name = class_expr.ident.as_ref().map(|i| i.sym.to_string());
                    let written = binding_name
                        .as_ref()
                        .is_some_and(|name| ctx.declaration_binding_is_written(name));
                    let class = lower_class_decl(ctx, &synth_class_decl, !written)?;
                    super::stmt::push_class_start(ctx, module, &class, class_expr.class.span.lo.0);
                    let class_name = class.name.clone();
                    if let Some(name) = binding_name.as_ref().filter(|_| written) {
                        super::stmt::push_written_class_binding(
                            ctx,
                            module,
                            name,
                            &class,
                            synth_class_decl.ident.span,
                            export_default.span.lo.0,
                        );
                    }
                    // Issue #711: dynamic parent-class registration at the
                    // source position (see non-export class arm for
                    // rationale).
                    if let Some(extends_expr) = &class.extends_expr {
                        module
                            .init
                            .push(Stmt::Expr(Expr::RegisterClassParentDynamic {
                                class_name: class_name.clone(),
                                parent_expr: extends_expr.clone(),
                            }));
                    }
                    let (computed_name_evaluations, _) =
                        crate::lower_decl::prepare_ordered_class_computed_names(
                            &synth_class_decl.class.body,
                            &class,
                            &class.name,
                        );
                    module
                        .init
                        .extend(computed_name_evaluations.into_iter().map(Stmt::Expr));
                    module.init.extend(
                        crate::lower_decl::build_interleaved_static_init_stmts_after_computed_names(
                            &synth_class_decl.class.body,
                            &class_name,
                            &class.static_fields,
                            &class.static_methods,
                        ),
                    );
                    super::stmt::push_class_binding(
                        ctx,
                        module,
                        &class,
                        class_expr.class.span.lo.0,
                    );
                    append_legacy_decorator_init_for_class(ctx, &mut module.init, &class);
                    push_class_dedup(module, class);
                    // The `local != exported` shape lets the #485 alias loop
                    // in compile.rs register the class under `(path,
                    // "default")` so default-importers resolve full class
                    // metadata (same machinery the working `class X {};
                    // export default X` form uses via #665).
                    module.exports.push(Export::Named {
                        local: binding_name.filter(|_| written).unwrap_or(class_name),
                        exported: "default".to_string(),
                    });
                }
                ast::DefaultDecl::TsInterfaceDecl(_) => {
                    module.type_exports.push(TypeExport::Name {
                        exported: "default".to_string(),
                    });
                }
            }
        }
        ast::ModuleDecl::ExportAll(export_all) => {
            // export * from "source"
            let source = export_all.src.value.as_str().unwrap_or("").to_string();
            // The types of a node module link nothing of it.
            let builtin = source.strip_prefix("node:").unwrap_or(&source);
            if export_all.type_only && crate::ir::is_node_builtin_module(builtin) {
                return Ok(());
            }
            module.exports.push(Export::ExportAll { source });
        }
        ast::ModuleDecl::ExportDefaultExpr(export_default_expr) => {
            // export default <expr>
            // `export default T` of a type is `export { T as default }`, which
            // `Module::is_type_only_export_binding` keeps out of the exports.
            if let ast::Expr::Ident(name) = &*export_default_expr.expr {
                if ctx.type_only_namespaces.contains(&*name.sym) {
                    module.type_exports.push(TypeExport::Name {
                        exported: "default".to_string(),
                    });
                    return Ok(());
                }
                if ctx.type_only_names.contains(&*name.sym) {
                    module.exports.push(Export::Named {
                        local: name.sym.to_string(),
                        exported: "default".to_string(),
                    });
                    return Ok(());
                }
            }
            let previous_shape_seed = ctx.prefer_exported_method_shape_seed;
            ctx.prefer_exported_method_shape_seed =
                is_direct_object_literal(&export_default_expr.expr);
            let lowered = lower_expr(ctx, &export_default_expr.expr);
            ctx.prefer_exported_method_shape_seed = previous_shape_seed;
            let lowered = lowered?;

            // If the expression is a FuncRef, add to exported_functions for proper wrapper generation
            if let Expr::FuncRef(func_id) = &lowered {
                // Find the function and add as exported with name "default"
                let func_id = *func_id;
                module
                    .exported_functions
                    .push(("default".to_string(), func_id));
                // Also mark the function as exported
                for func in &mut module.functions {
                    if func.id == func_id {
                        func.is_exported = true;
                        break;
                    }
                }
                // #10434: `export default F` of a declared function exports
                // the binding `F` itself (the `export { F as default }` row),
                // so importers share F's function object.
                let local =
                    default_export_function_binding(ctx, &export_default_expr.expr, func_id)
                        .unwrap_or_else(|| "default".to_string());
                module.exports.push(Export::Named {
                    local,
                    exported: "default".to_string(),
                });
            } else if let Expr::ClassRef(class_name) = &lowered {
                // Issue #665: `export default <ClassName>` where the
                // identifier names a class declared in this module — the
                // shape cjs_wrap emits for `module.exports = ClassName`
                // (e.g. rate-limiter-flexible's `RateLimiterMemory`).
                // Mirror both the `ExportDefaultDecl::Class` path AND the
                // `export { X }` Fix-#482 path: register the class
                // binding as the default export AND flip the class's
                // `is_exported` bit so the CLI driver's
                // `exported_classes` lookup (which filters on
                // `class.is_exported`) carries the class into the
                // importer's `imported_classes` registry. Without this,
                // the importer hits the fallback branch below: a
                // synthetic `default` Any-typed local whose value
                // happens to be the class but whose class identity HIR
                // lost — `new (default-import)(...)` then falls through
                // to the empty-object placeholder with every method
                // undefined.
                module.exports.push(Export::Named {
                    local: class_name.clone(),
                    exported: "default".to_string(),
                });
                for class in module.classes.iter_mut() {
                    if &class.name == class_name {
                        class.is_exported = true;
                        break;
                    }
                }
            } else {
                // For other expressions (closures, calls, etc.), create a synthetic "default" variable
                let id = ctx.define_local("default".to_string(), Type::Any);
                module.init.push(Stmt::Let {
                    lexical: false,
                    byte_offset: 0, /*HPOS*/
                    id,
                    name: "default".to_string(),
                    ty: Type::Any,
                    mutable: false,
                    init: Some(lowered),
                });
                module.exported_objects.push("default".to_string());
                module.exports.push(Export::Named {
                    local: "default".to_string(),
                    exported: "default".to_string(),
                });
            }
        }
        ast::ModuleDecl::TsImportEquals(import_equals) if import_equals.is_export => {
            module.type_exports.push(TypeExport::Name {
                exported: import_equals.id.sym.to_string(),
            });
        }
        ast::ModuleDecl::TsExportAssignment(_) => {
            module.type_exports.push(TypeExport::Assignment);
        }
        _ => {
            // TsImportEquals, TsNamespaceExport - TypeScript specific
        }
    }
    Ok(())
}

/// Record one specifier of an erased `export type { .. }` / `export { type ..
/// }` (`TypeExport`). `source` is the `from` specifier, if any.
fn push_type_export(module: &mut Module, source: Option<&str>, spec: &ast::ExportSpecifier) {
    let name = |name: &ast::ModuleExportName| match name {
        ast::ModuleExportName::Ident(id) => id.sym.to_string(),
        ast::ModuleExportName::Str(s) => s.value.as_str().unwrap_or("").to_string(),
    };
    let entry = match spec {
        ast::ExportSpecifier::Named(named) => {
            let imported = name(&named.orig);
            let exported = named
                .exported
                .as_ref()
                .map_or_else(|| imported.clone(), name);
            match source {
                Some(source) => TypeExport::From {
                    source: source.to_string(),
                    imported,
                    exported,
                },
                None => TypeExport::Name { exported },
            }
        }
        ast::ExportSpecifier::Namespace(ns) => TypeExport::Name {
            exported: name(&ns.name),
        },
        ast::ExportSpecifier::Default(default) => TypeExport::Name {
            exported: default.exported.sym.to_string(),
        },
    };
    module.type_exports.push(entry);
}

#[path = "module_decl/import_equals.rs"]
mod import_equals;
pub(crate) use import_equals::{import_alias_as_var, rewrite_import_equals_aliases};
