//! Program-wide export tables: exported classes, functions, variables and
//! module export maps, with re-exports propagated to a fixpoint.

use super::*;

mod class_reexports;
mod declared;
mod function_reexports;
mod module_reexports;
mod object_literal_writes;

/// The entries of `table` for the exports of `module`, in name order.
fn of_module<'t, V>(
    table: &'t BTreeMap<(String, String), V>,
    module: &'t str,
) -> impl Iterator<Item = (&'t String, &'t V)> {
    table
        .range((module.to_owned(), String::new())..)
        .take_while(move |((path, _), _)| path == module)
        .map(|((_, name), value)| (name, value))
}

/// The export tables codegen reads; class entries borrow the final HIR.
pub(super) struct ExportTables<'a> {
    pub(super) exported_classes: BTreeMap<(String, String), &'a perry_hir::Class>,
    pub(super) class_canonical_path: HashMap<usize, String>,
    pub(super) exported_var_names: BTreeSet<(String, String)>,
    /// Those a self-append of their own module writes.
    pub(super) exported_append_names: BTreeSet<(String, String)>,
    pub(super) exported_func_param_counts: BTreeMap<(String, String), usize>,
    pub(super) exported_func_has_rest: BTreeMap<(String, String), bool>,
    pub(super) exported_func_synthetic_arguments: BTreeSet<(String, String)>,
    pub(super) exported_func_rest_and_arguments: BTreeSet<(String, String)>,
    pub(super) exported_func_receivers: BTreeMap<(String, String), perry_codegen::ExportReceiver>,
    pub(super) exported_func_return_types: BTreeMap<(String, String), perry_hir::types::Type>,
    pub(super) exported_return_shapes: BTreeMap<(String, String), &'a perry_hir::Class>,
    pub(super) all_module_exports: BTreeMap<String, BTreeMap<String, String>>,
    pub(super) all_module_export_origin_names: BTreeMap<String, BTreeMap<String, String>>,
}

pub(super) fn build<'a>(
    ctx: &CompilationContext,
    native_modules: &'a perry_hir::ModuleMap,
    exported_object_literals: &mut BTreeMap<
        (String, String),
        perry_codegen::ExportedObjectLiteralCapability,
    >,
    object_literal_writes: BTreeMap<PathBuf, Vec<(String, String)>>,
) -> Result<ExportTables<'a>> {
    // Build a map of all exported classes from all modules
    // Key: (resolved_path, class_name) -> Class reference
    let mut exported_classes: BTreeMap<(String, String), &perry_hir::Class> = BTreeMap::new();
    // Issue #489 followup: canonical defining path keyed by HIR class object
    // identity. The
    // re-export propagation loop below adds extra `(re_export_path,
    // class_name)` entries pointing at the same class, and the transitive
    // parent-class closure later picks `exported_classes`'s first BTreeMap
    // match by name — which is whichever path sorts earliest, often a
    // barrel `index.js` rather than the actual defining file. That gives
    // the imported parent class a `source_prefix` of the barrel, and the
    // codegen later emits dispatch references to
    // `perry_method_<barrel>__<Class>__<method>` while the source module
    // defines the symbol under `perry_method_<origin>__<Class>__<method>`
    // — undefined-symbol link error. Drizzle hits this:
    // `mysql-proxy/session.js` calls `.then` on a Promise; perry's name-
    // based dispatch picks `QueryPromise.then` from the transitive parent
    // closure (`MySqlPreparedQuery extends QueryPromise`), but the
    // canonical path is `query-promise.js`, not `index.js` which
    // re-exports it via `export *`.
    // Cached/parallel lowering can reuse a ClassId. An id/name key is still
    // ambiguous for platform siblings with identical class names (OpenTUI's
    // node/bun BoxRenderable variants), while the references stored in
    // `exported_classes` point directly into `native_modules` and therefore
    // have unambiguous addresses for this pipeline run.
    let mut class_canonical_path: std::collections::HashMap<usize, String> =
        std::collections::HashMap::new();
    // Set of exported VARIABLES (not functions) — keyed by (module_path, name).
    // Used to distinguish variable getters from function references when an
    // ExternFuncRef appears as a value in an importing module.
    let mut exported_var_names: BTreeSet<(String, String)> = BTreeSet::new();
    // Build a map of all exported functions with their param counts from all modules
    let mut exported_func_param_counts: BTreeMap<(String, String), usize> = BTreeMap::new();
    // Issue #608 — parallel map: which exported functions have a trailing
    // `...rest` parameter. Cross-module call sites consult this to bundle
    // trailing args into a `js_array_alloc(n)` rest array before the call,
    // mirroring the same-module fast path that uses `func_signatures`'s
    // has_rest bit. Without this map, `import { sql } from "pkg"` followed
    // by `sql\`hello ${x}\`` (which the HIR desugars to `sql(stringsArr, x)`)
    // emits a 2-arg call whose callee reads `params` as the raw 2nd arg
    // instead of `[x]`. Sparse map (only `true` entries stored).
    let mut exported_func_has_rest: BTreeMap<(String, String), bool> = BTreeMap::new();
    // #1816: exported functions whose trailing param is the HIR-synthesized
    // `arguments` rest (a body that references `arguments`). These need the
    // cross-module call to bundle ALL passed args into that param (matching
    // `arguments.length` spec semantics), not just the trailing ones — distinct
    // from a real `...rest`. effect's `pipe`/`dual` are the load-bearing case.
    let mut exported_func_synthetic_arguments: BTreeSet<(String, String)> = BTreeSet::new();
    let mut exported_func_rest_and_arguments: BTreeSet<(String, String)> = BTreeSet::new();
    // What each exported function does with `this`: the namespace, when a
    // consumer calls it as `ns.f()`.
    let mut exported_func_receivers: BTreeMap<(String, String), perry_codegen::ExportReceiver> =
        BTreeMap::new();
    // Build a map of all exported functions with their return types from all modules
    let mut exported_func_return_types: BTreeMap<(String, String), perry_hir::types::Type> =
        BTreeMap::new();
    // #7170 R2: final-HIR return-shape facts for directly exported native
    // functions. Values are content-addressed anonymous-record class names;
    // keys use the declaring path + exported symbol name, exactly like the
    // function return-type metadata beside it. Import resolution later walks
    // aliases/re-exports to this origin key before installing a consumer fact.
    //
    // Harvest all modules before rayon starts codegen so the result is
    // independent of module compile order.
    let mut exported_return_shapes: BTreeMap<(String, String), &perry_hir::Class> = BTreeMap::new();
    // Build a map of all exports from all modules: module_path -> HashMap<export_name, origin_module_path>
    // This is used for namespace imports (`import * as X from './module'`) to resolve all exports
    let mut all_module_exports: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    // Issue #678: parallel map carrying the *origin name* alongside the
    // origin path. When `ink/build/index.js` says `export { default as
    // render } from './render.js'`, `all_module_exports[ink_path]["render"]
    // = render_js_path` and `all_module_export_origin_names[ink_path]
    // ["render"] = "default"`. The codegen consumer of an import that
    // resolves through this chain forms `perry_fn_<render_js>__default`
    // instead of `perry_fn_<render_js>__render` — without it the linker
    // fails on the missing `_perry_fn_<render_js>__render` symbol.
    let mut all_module_export_origin_names: BTreeMap<String, BTreeMap<String, String>> =
        BTreeMap::new();
    declared::classes(
        native_modules,
        &mut class_canonical_path,
        &mut exported_classes,
    );
    declared::functions(
        ctx,
        native_modules,
        &mut exported_func_has_rest,
        &mut exported_func_param_counts,
        &mut exported_func_return_types,
        &mut exported_func_synthetic_arguments,
        &mut exported_func_rest_and_arguments,
        &mut exported_func_receivers,
        &mut exported_return_shapes,
    )?;
    declared::variables(native_modules, &mut exported_var_names);
    let exported_append_names = native_modules
        .iter()
        .flat_map(|(path, hir_module)| {
            let path = path.to_string_lossy().to_string();
            perry_codegen::exported_append_targets(hir_module)
                .into_iter()
                .map(move |name| (path.clone(), name))
        })
        .filter(|key| exported_var_names.contains(key))
        .collect();
    declared::module_exports(
        native_modules,
        &mut all_module_export_origin_names,
        &mut all_module_exports,
    );

    module_reexports::propagate(
        ctx,
        native_modules,
        &mut all_module_export_origin_names,
        &mut all_module_exports,
    );

    object_literal_writes::nominate(
        native_modules,
        &all_module_export_origin_names,
        &all_module_exports,
        exported_object_literals,
        object_literal_writes,
    );

    function_reexports::propagate_signatures(
        ctx,
        native_modules,
        &mut exported_func_has_rest,
        &mut exported_func_param_counts,
        &mut exported_func_synthetic_arguments,
        &mut exported_func_rest_and_arguments,
        &mut exported_func_receivers,
    );

    function_reexports::propagate_return_types(
        ctx,
        native_modules,
        &mut exported_func_return_types,
    );

    class_reexports::propagate(ctx, native_modules, &mut exported_classes);
    Ok(ExportTables {
        exported_classes,
        class_canonical_path,
        exported_var_names,
        exported_append_names,
        exported_func_param_counts,
        exported_func_has_rest,
        exported_func_synthetic_arguments,
        exported_func_rest_and_arguments,
        exported_func_receivers,
        exported_func_return_types,
        exported_return_shapes,
        all_module_exports,
        all_module_export_origin_names,
    })
}

/// Whether `import x from` the module at `path` binds its namespace
/// (`perry_hir::default_import_binds_namespace`, the test the program facts
/// bind the same import by). `exports`, the names the symbol tables hold,
/// agree with it.
pub(super) fn default_import_binds_namespace(
    ctx: &CompilationContext,
    path: &str,
    exports: &BTreeMap<String, BTreeMap<String, String>>,
) -> bool {
    let binds = perry_hir::default_import_binds_namespace(
        &PathBuf::from(path),
        &|p: &PathBuf| ctx.native_modules.get(p),
        &|p: &PathBuf, source: &str| {
            resolve_import_with_context(source, p, ctx).map(|(target, _)| target)
        },
    );
    debug_assert_eq!(
        binds,
        !exports.get(path).is_some_and(|e| e.contains_key("default")),
        "the export table of {path} disagrees about `default`"
    );
    binds
}
