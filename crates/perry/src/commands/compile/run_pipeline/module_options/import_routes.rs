//! The import route tables for one module: how each import binds to its source
//! module's symbols.

use super::*;

mod native;
mod node_submodules;
mod v8;

/// How each of this module's imports routes to its source symbols.
#[derive(Default)]
pub(super) struct ImportRoutes {
    /// Build import → source-prefix table for cross-module
    /// ExternFuncRef calls. For each Named import in this
    /// module, look up the source module's HIR by resolved
    /// path and capture its name. The LLVM codegen uses this
    /// to generate `perry_fn_<source_prefix>__<name>`.
    pub(super) import_function_prefixes: HashMap<String, String>,
    /// Issue #5621: ergonomic camelCase binding → snake_case
    /// `js_<pkg>_*` FFI symbol. A `perry.nativeLibrary` package may
    /// expose spec-faithful camelCase exports (`requestAdapter`)
    /// over its manifest symbols (`js_webgpu_request_adapter`). When
    /// a specifier matches a manifest function via the standard
    /// `js_<pkg>_<snake>` ⇒ camelCase derivation (rather than a
    /// byte-for-byte name match), we skip the wrapper registration
    /// below AND record the alias here so the call site
    /// (`lower_call`) rewrites the binding to its manifest symbol.
    pub(super) import_function_ffi_aliases: HashMap<String, String>,
    /// Issue #678: parallel to `import_function_prefixes`. When the
    /// import traverses a re-export rename (`export { default as render
    /// } from './render.js'`), the consumer sees `render` but the
    /// origin module emits the symbol with its own export name
    /// (`default`). This map captures the consumer-name → origin-name
    /// override so every `perry_fn_<src>__<suffix>` construction site
    /// can pick the right suffix. Absent entries (the common case)
    /// mean no rename — the consumer name is the origin name.
    pub(super) import_function_origin_names: HashMap<String, String>,
    /// Issue #678 followup: imports landing in `ModuleKind::Interpreted`
    /// (V8 fallback). The codegen probes this map BEFORE
    /// `perry_fn_<src>__<name>` symbol formation and routes hits
    /// through `js_call_v8_export(specifier, name, args, argc)`.
    /// Pre-fix, V8-backed imports were silently dropped from
    /// `import_function_prefixes`, so the consumer's call
    /// emitted a bare `call double @<name>` against an
    /// undefined symbol — every `import { render } from "ink"`
    /// (or similar where the package fell back to V8) failed at
    /// link time with `Undefined symbols: _perry_fn_..._render`.
    pub(super) import_function_v8_specifiers: HashMap<String, String>,
    /// Issue #841: named-import → (submodule_key, exported_name)
    /// for the five recognized Node submodules with no perry-stdlib
    /// backing. Populated by a dedicated pass below; consumed by
    /// codegen's `Expr::ExternFuncRef` value-form catch-all.
    pub(super) import_function_node_submodule: HashMap<String, (String, String)>,
    /// Issue #841 companion: local-namespace → submodule_key for
    /// `import * as ns from "node:<submod>"`.
    pub(super) namespace_node_submodules: HashMap<String, String>,
    /// Issue #678 followup (namespace branch): local-namespace →
    /// V8 module specifier for `import * as ns from "<v8-module>"`.
    /// Populated in the V8-imports pass below at the same site that
    /// would otherwise no-op on `ImportSpecifier::Namespace`. Used
    /// by codegen's StaticMethodCall / namespace-member-call
    /// lowering to route `ns.member(args)` through
    /// `js_call_v8_export` when nothing else seeded
    /// `import_function_prefixes` for the member.
    pub(super) namespace_v8_specifiers: HashMap<String, String>,
    /// Issue #680: per-namespace member resolution. Disambiguates
    /// `random.make` vs `tracer.make` when multiple namespaces
    /// export the same member name. Keyed by `(namespace_local,
    /// member_name)` → `source_prefix`.
    pub(super) namespace_member_prefixes: HashMap<(String, String), String>,
    /// Issue #5924 (companion to #680/#678): per-namespace origin-name
    /// resolution. `import_function_origin_names` is flat (keyed by
    /// bare member name), so when two namespaces imported into the
    /// same file both have a member with the same name and only ONE
    /// of them is a re-export rename, the rename's origin-name
    /// override clobbers the other namespace's (correct, unrenamed)
    /// suffix. Keyed by `(namespace_local, member_name)` →
    /// `origin_name`, mirroring `namespace_member_prefixes`.
    pub(super) namespace_member_origin_names: HashMap<(String, String), String>,
    pub(super) namespace_imports: Vec<String>,
    pub(super) deferred_namespace_imports: HashSet<String>,
    pub(super) namespace_source_prefixes: HashMap<String, String>,
    pub(super) cjs_interop_namespaces: HashSet<String>,
    /// #7189: members of a namespace whose value is ITSELF a module
    /// namespace, from `export * as ns from "./m.ts"` in the imported
    /// module. They resolve to `@__perry_ns_<target>` rather than to a
    /// `perry_fn_<mod>__<name>` symbol, because no such symbol exists —
    /// the member is a whole module, not a binding in one.
    pub(super) namespace_member_nested: HashSet<(String, String)>,
    pub(super) imported_classes: Vec<perry_codegen::ImportedClass>,
    pub(super) imported_enums: Vec<(String, Vec<(String, perry_hir::EnumValue)>)>,
    pub(super) imported_param_counts: HashMap<String, usize>,
    pub(super) imported_return_types: HashMap<String, perry_hir::types::Type>,
    /// Issue #608 — set of imported function names whose source-side
    /// signature has a trailing `...rest` parameter. Built alongside
    /// `imported_param_counts` from the source module's
    /// `exported_func_has_rest` table; consulted by the cross-module
    /// call site in `lower_call.rs` to bundle trailing args into a
    /// single rest array. Sparse set (only `true` entries stored).
    pub(super) imported_has_rest: HashSet<String>,
    /// #1816: imported functions whose trailing param is the synthesized
    /// `arguments` rest — the cross-module call must bundle ALL args into
    /// it, not just trailing. Built alongside `imported_has_rest`.
    pub(super) imported_synthetic_arguments: HashSet<String>,
    /// Imported functions with a real `...rest` AND a synthesized `arguments`
    /// slot: the cross-module call bundles both arrays.
    pub(super) imported_rest_and_arguments: HashSet<String>,
    pub(super) imported_receivers: HashMap<String, perry_codegen::ExportReceiver>,
    pub(super) imported_vars: HashSet<String>,
}

pub(super) fn collect(
    env: &ModuleOptionsEnv<'_>,
    hir_module: &perry_hir::Module,
) -> Result<ImportRoutes, String> {
    let mut namespace_imports: Vec<String> = Vec::new();
    // Lexical bindings exist before any import metadata is scanned.
    // Only implicit flat class metadata yields to them; explicit namespace
    // routes must never be discarded because their origin was also seen
    // by the implicit scan.
    let specifier_bound_names =
        super::super::super::class_imports::explicit_import_names(&hir_module.imports);

    // Issue #629: register namespace imports BEFORE the main
    // resolution loop so unresolved-source bindings still flow
    // to the codegen's `namespace_imports` set. Without this,
    // the early `continue` for unresolved imports below means
    // `import * as fsp from "node:fs/promises"` (when
    // fs/promises has no perry-stdlib backing) leaves `fsp`
    // off the namespace list — the catch-all in
    // `Expr::ExternFuncRef` then returns TAG_TRUE and
    // `typeof fsp === "boolean"`. Registering here lets the
    // catch-all route through `js_unresolved_namespace_stub`
    // (typeof "object", missing properties → undefined).
    //
    // Issue #684: skip WHOLE-DECL type-only imports
    // (`import type * as X from "..."`). They're erased at
    // runtime — the local binding never appears in any
    // value-position expression, so registering it as a
    // namespace would only widen the per-namespace member
    // map below. Per-specifier type-only (`import { type Foo,
    // bar }`) is still handled because the same import has
    // value specifiers; the whole-decl flag is the one that
    // makes the entire import a no-op.
    // Names this module binds by a named or default import. A bare call
    // of one of them means that import, so a namespace import's member of
    // the same name must not enter the flat maps below: effect's
    // Schema.ts imports `{ format }` from Formatter.ts (2 params) and
    // `* as Duration_` (whose `format` takes 1); the member's flat entry
    // overwrote the arity and `format(source)` lost its `undefined`
    // padding, so `options` read a stale register.
    let mut bound_import_locals: std::collections::HashSet<&str> = std::collections::HashSet::new();
    for import in &hir_module.imports {
        if import.type_only || import.runtime_erased {
            continue;
        }
        for spec in &import.specifiers {
            match spec {
                perry_hir::ImportSpecifier::Namespace { local } => {
                    if !namespace_imports.contains(local) {
                        namespace_imports.push(local.clone());
                    }
                }
                perry_hir::ImportSpecifier::Named { local, .. }
                | perry_hir::ImportSpecifier::Default { local } => {
                    bound_import_locals.insert(local.as_str());
                }
            }
        }
    }

    let mut routes = ImportRoutes {
        namespace_imports,
        ..Default::default()
    };
    native::add(
        env,
        &bound_import_locals,
        hir_module,
        &specifier_bound_names,
        &mut routes,
    )?;

    v8::add(hir_module, &mut routes);

    node_submodules::add(hir_module, &mut routes);
    Ok(routes)
}
