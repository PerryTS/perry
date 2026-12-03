//! Object-literal method candidates for generic library modules (#8775).

use super::*;

/// Exported object-literal methods a generic library module may receive, and
/// the module paths their prefixes name.
pub(super) struct MethodCandidates {
    pub(super) native_module_paths_by_prefix: HashMap<String, PathBuf>,
    pub(super) object_literal_method_candidates:
        std::sync::Arc<HashMap<String, Vec<perry_codegen::ObjectLiteralMethodCandidate>>>,
}

pub(super) fn collect(
    ctx: &CompilationContext,
    exported_object_literals: &BTreeMap<
        (String, String),
        perry_codegen::ExportedObjectLiteralCapability,
    >,
) -> MethodCandidates {
    // ImportedClass stores a defining-module symbol prefix, while scoped type
    // aliases must be resolved against that module's HIR. Build the inverse
    // once rather than rescanning every module for every transitive class in
    // every parallel codegen job.
    let native_module_paths_by_prefix: std::collections::HashMap<String, PathBuf> = ctx
        .native_modules
        .keys()
        .map(|path| {
            (
                compute_module_prefix(
                    &path.to_string_lossy(),
                    &ctx.project_root,
                    &ctx.module_prefix_overrides,
                ),
                path.clone(),
            )
        })
        .collect();
    // #8775: a generic library module can receive an exported adapter object
    // through a parameter without importing its defining module. Publish the
    // producer's exact immutable object/method facts to every codegen job so a
    // dynamic property call can select it with runtime identity + shape + live
    // closure guards. This is the object-literal analogue of the reverse-flow
    // short-spread registry above.
    let mut object_literal_method_candidates: std::collections::HashMap<
        String,
        Vec<perry_codegen::ObjectLiteralMethodCandidate>,
    > = std::collections::HashMap::new();
    for ((source_path, source_export_name), capability) in exported_object_literals.iter() {
        // Structural construction facts use the layout/slot/callee route,
        // not the older global-identity + key-probe candidate route.
        if capability.final_shape.is_some() {
            continue;
        }
        let source_prefix =
            compute_module_prefix(source_path, &ctx.project_root, &ctx.module_prefix_overrides);
        for method in &capability.methods {
            object_literal_method_candidates
                .entry(method.name.clone())
                .or_default()
                .push(perry_codegen::ObjectLiteralMethodCandidate {
                    class_id: capability.class_id,
                    source_prefix: source_prefix.clone(),
                    source_export_name: source_export_name.clone(),
                    source_global_id: capability.global_id,
                    shape_id_global: capability.shape_id_global.clone(),
                    method: method.clone(),
                });
        }
    }
    for candidates in object_literal_method_candidates.values_mut() {
        candidates.sort_unstable_by(|a, b| {
            a.source_prefix
                .cmp(&b.source_prefix)
                .then_with(|| a.source_global_id.cmp(&b.source_global_id))
                .then_with(|| a.method.field_index.cmp(&b.method.field_index))
                .then_with(|| a.method.func_id.cmp(&b.method.func_id))
        });
        candidates.dedup_by(|a, b| {
            a.source_prefix == b.source_prefix
                && a.source_global_id == b.source_global_id
                && a.method.field_index == b.method.field_index
                && a.method.func_id == b.method.func_id
        });
    }
    let object_literal_method_candidates = std::sync::Arc::new(object_literal_method_candidates);
    MethodCandidates {
        native_module_paths_by_prefix,
        object_literal_method_candidates,
    }
}
