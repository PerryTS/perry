//! Program-wide export tables: exported classes, functions, variables and
//! module export maps, with re-exports propagated to a fixpoint.

use super::super::pass_results::{PassResult, PassResults};
use super::*;
use edges::{Declared, ModuleEdges};
use std::sync::Arc;

mod declared;
mod edges;
mod first_reexports;
mod function_reexports;
mod module_reexports;
mod object_literal_writes;
#[cfg(test)]
mod tests;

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

/// The program-wide export tables that re-exports add to, by the path of the
/// exporting module and the exported name.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Tables {
    /// Where the exported classes are declared.
    pub(super) classes: BTreeMap<(String, String), ClassAt>,
    pub(super) exported_func_param_counts: BTreeMap<(String, String), usize>,
    /// Issue #608: which exported functions have a trailing `...rest`
    /// parameter. Cross-module call sites consult this to bundle trailing args
    /// into a `js_array_alloc(n)` rest array before the call, mirroring the
    /// same-module fast path that uses `func_signatures`'s has_rest bit.
    /// Without this map, `import { sql } from "pkg"` followed by
    /// `sql\`hello ${x}\`` (which the HIR desugars to `sql(stringsArr, x)`)
    /// emits a 2-arg call whose callee reads `params` as the raw 2nd arg
    /// instead of `[x]`.
    pub(super) exported_func_has_rest: BTreeMap<(String, String), bool>,
    /// #1816: exported functions whose trailing param is the HIR-synthesized
    /// `arguments` rest (a body that references `arguments`). These need the
    /// cross-module call to bundle ALL passed args into that param (matching
    /// `arguments.length` spec semantics), not just the trailing ones, distinct
    /// from a real `...rest`. effect's `pipe`/`dual` are the load-bearing case.
    pub(super) exported_func_synthetic_arguments: BTreeSet<(String, String)>,
    pub(super) exported_func_rest_and_arguments: BTreeSet<(String, String)>,
    /// What each exported function does with `this`: the namespace, when a
    /// consumer calls it as `ns.f()`.
    pub(super) exported_func_receivers: BTreeMap<(String, String), perry_codegen::ExportReceiver>,
    pub(super) exported_func_return_types: BTreeMap<(String, String), perry_hir::types::Type>,
    /// All exports of each module, by module path and name, with the path of
    /// the module that declares them. Namespace imports (`import * as X from
    /// './module'`) resolve their members here.
    pub(super) all_module_exports: BTreeMap<String, BTreeMap<String, String>>,
    /// Issue #678: parallel map carrying the *origin name* alongside the
    /// origin path. When `ink/build/index.js` says `export { default as
    /// render } from './render.js'`, `all_module_exports[ink_path]["render"]
    /// = render_js_path` and `all_module_export_origin_names[ink_path]
    /// ["render"] = "default"`. The codegen consumer of an import that
    /// resolves through this chain forms `perry_fn_<render_js>__default`
    /// instead of `perry_fn_<render_js>__render`; without it the linker
    /// fails on the missing `_perry_fn_<render_js>__render` symbol.
    pub(super) all_module_export_origin_names: BTreeMap<String, BTreeMap<String, String>>,
}

/// A class by the position of its module in the program and its own position
/// in that module. It means the same class in every program with the same
/// modules, where an address does not.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ClassAt {
    module: usize,
    class: usize,
}

impl Tables {
    /// Carry every entry through `export *`, re-export and named chains, to a
    /// fixpoint.
    fn propagate(mut self, modules: &[ModuleEdges]) -> Self {
        module_reexports::propagate(
            modules,
            &mut self.all_module_export_origin_names,
            &mut self.all_module_exports,
        );
        function_reexports::propagate_signatures(modules, &mut self);
        first_reexports::propagate(modules, &mut self.exported_func_return_types);
        first_reexports::propagate(modules, &mut self.classes);
        self
    }
}

/// The tables after propagation, from the build before. All the modules make
/// one result, so it is held under one name.
pub(crate) type KeptTables = PassResults<Arc<Declared>, (), Arc<Tables>>;

const WHOLE_PROGRAM: &str = "the export tables";

/// The tables of `declared` after propagation: those of the build before when
/// everything they rest on is the same.
fn propagated(kept: Option<&KeptTables>, declared: Declared) -> Result<Arc<Tables>> {
    let Some(kept) = kept else {
        return Ok(Arc::new(declared.tables.propagate(&declared.modules)));
    };
    let declared = Arc::new(declared);
    let tables = kept.result(
        Path::new(WHOLE_PROGRAM),
        declared.clone(),
        |()| true,
        || {
            let tables = declared.tables.clone().propagate(&declared.modules);
            Ok(PassResult {
                questions: (),
                result: Arc::new(tables),
            })
        },
    )?;
    kept.finish("export tables", |_| true);
    Ok(tables)
}

/// The export tables codegen reads; class entries borrow the final HIR.
pub(super) struct ExportTables<'a> {
    pub(super) exported_classes: BTreeMap<(String, String), &'a perry_hir::Class>,
    pub(super) class_canonical_path: HashMap<usize, String>,
    /// The exported VARIABLES (not functions). Used to distinguish variable
    /// getters from function references when an ExternFuncRef appears as a value
    /// in an importing module.
    pub(super) exported_var_names: BTreeSet<(String, String)>,
    /// Those a self-append of their own module writes.
    pub(super) exported_append_names: BTreeSet<(String, String)>,
    /// #7170 R2: final-HIR return-shape facts for directly exported native
    /// functions. Values are content-addressed anonymous-record class names;
    /// keys use the declaring path + exported symbol name, exactly like the
    /// function return-type metadata beside it. Import resolution later walks
    /// aliases/re-exports to this origin key before installing a consumer fact.
    ///
    /// Harvested from all modules before rayon starts codegen so the result is
    /// independent of module compile order.
    pub(super) exported_return_shapes: BTreeMap<(String, String), &'a perry_hir::Class>,
    pub(super) tables: Arc<Tables>,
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
    let mut exported_var_names: BTreeSet<(String, String)> = BTreeSet::new();
    let mut exported_return_shapes: BTreeMap<(String, String), &perry_hir::Class> = BTreeMap::new();
    let mut tables = Tables::default();
    declared::classes(
        native_modules,
        &mut class_canonical_path,
        &mut tables.classes,
    );
    declared::functions(
        ctx,
        native_modules,
        &mut tables,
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
        &mut tables.all_module_export_origin_names,
        &mut tables.all_module_exports,
    );

    let modules = edges::of_program(native_modules, |source, importer| {
        resolve_import_with_context(source, importer, ctx).map(|(target, _)| target)
    });
    // A module declares its `export { T }` of an import `T` as a value: that `T`
    // is only a type is known in the module that declares it.
    for module in &modules {
        let Some(exports) = tables.all_module_exports.get_mut(&module.path) else {
            continue;
        };
        let named = |type_only: bool| {
            module.exports.iter().filter_map(move |edge| match edge {
                edges::Edge::Named {
                    exported,
                    type_only: t,
                    ..
                } if *t == type_only => Some(exported),
                _ => None,
            })
        };
        for exported in named(true) {
            if !named(false).any(|value| value == exported) {
                exports.remove(exported);
            }
        }
    }
    let kept = ctx.pass_results.as_deref().map(|kept| &kept.exports);
    let tables = propagated(kept, Declared { modules, tables })?;

    object_literal_writes::nominate(
        native_modules,
        &tables.all_module_export_origin_names,
        &tables.all_module_exports,
        exported_object_literals,
        object_literal_writes,
    );

    let modules: Vec<&perry_hir::Module> = native_modules.values().collect();
    let class = |(key, at): (&(String, String), &ClassAt)| {
        (key.clone(), &modules[at.module].classes[at.class])
    };
    Ok(ExportTables {
        exported_classes: tables.classes.iter().map(class).collect(),
        class_canonical_path,
        exported_var_names,
        exported_append_names,
        exported_return_shapes,
        tables,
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
