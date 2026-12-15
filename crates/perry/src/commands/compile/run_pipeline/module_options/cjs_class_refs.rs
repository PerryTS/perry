//! R-CLASS-REF-NEW / R-CLASS-REF-EXTENDS: the classes a module reaches as
//! `require(source).key` of a compiled CommonJS module.
//!
//! The importer's HIR names `(source, key)` on a `new` (`NewDynamic::
//! cjs_class_ref`) and on a class's heritage (`Class::cjs_parent_ref`). The
//! wrap exports a hoisted class under its key (`export { K }`) only when
//! every store of `exports.K` is the class binding and the binding is never
//! reassigned, so the export is the candidate. It is only a candidate:
//! codegen compares the evaluated value with the class's shared class object
//! and takes today's dynamic path when they differ (a replaced export, a
//! reload, a Proxy). The class is registered under a namespace key no source
//! binding can spell, so it adds no lexical name to the importing module.

use super::*;

/// Every `(source, key)` the module names, in first-seen order.
fn named_refs(hir_module: &perry_hir::Module) -> Vec<(String, String)> {
    let mut refs: Vec<(String, String)> = Vec::new();
    let mut push = |source: &String, key: &String| {
        if !refs.iter().any(|(s, k)| s == source && k == key) {
            refs.push((source.clone(), key.clone()));
        }
    };
    perry_hir::walker::module_for_each_expr(hir_module, &mut |expr| {
        if let perry_hir::Expr::NewDynamic {
            cjs_class_ref: Some(class_ref),
            ..
        } = expr
        {
            push(&class_ref.0, &class_ref.1);
        }
    });
    refs
}

/// The class `require(source).key` names, when `source` is a compiled
/// module of the program that exports a class under `key`. A class with
/// instance captures is refused: their values are factory locals the
/// importer cannot read.
fn exported_class<'a>(
    env: &ModuleOptionsEnv<'a>,
    hir_module: &perry_hir::Module,
    source: &str,
    key: &str,
) -> Option<(&'a perry_hir::Class, String)> {
    let resolved = hir_module
        .imports
        .iter()
        .find(|import| {
            import.source == source && import.module_kind == perry_hir::ModuleKind::NativeCompiled
        })
        .and_then(|import| import.resolved_path.clone())?;
    let class = *env
        .exported_classes
        .get(&(resolved.clone(), key.to_string()))?;
    if class
        .fields
        .iter()
        .any(|field| perry_hir::cap_fields::is_cap_field_name(&field.name))
    {
        return None;
    }
    let origin = env
        .all_module_exports
        .get(&resolved)
        .and_then(|exports| exports.get(key))
        .cloned()
        .unwrap_or_else(|| resolved.clone());
    let prefix = compute_module_prefix(
        &origin,
        &env.ctx.project_root,
        &env.ctx.module_prefix_overrides,
    );
    let prefix = canonical_class_source_prefix(
        class,
        env.class_canonical_path,
        &env.ctx.project_root,
        &env.ctx.module_prefix_overrides,
        &prefix,
    );
    Some((class, prefix))
}

/// Register each named class under its `(source, key)` namespace key.
pub(super) fn add(
    env: &ModuleOptionsEnv<'_>,
    hir_module: &perry_hir::Module,
    imported_classes: &mut Vec<perry_codegen::ImportedClass>,
) {
    for (source, key) in named_refs(hir_module) {
        let Some((class, prefix)) = exported_class(env, hir_module, &source, &key) else {
            continue;
        };
        let mut imported = imported_class_from_hir(
            class,
            prefix,
            Some(key.clone()),
            proven_this_methods_for_import(class, env.class_proven_this_methods),
            proven_this_methods_for_import(class, env.class_proven_this_tower_methods),
        );
        imported.namespace = Some(perry_codegen::cjs_class_ref_namespace(&source));
        imported_classes.push(imported);
    }
}
