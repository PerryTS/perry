//! Post-initialization writes into exported object literals, nominated through
//! the same layout seed path.

use super::super::*;

pub(super) fn nominate<'a>(
    native_modules: &'a BTreeMap<PathBuf, perry_hir::Module>,
    all_module_export_origin_names: &BTreeMap<String, BTreeMap<String, String>>,
    all_module_exports: &BTreeMap<String, BTreeMap<String, String>>,
    exported_object_literals: &mut BTreeMap<
        (String, String),
        perry_codegen::ExportedObjectLiteralCapability,
    >,
    object_literal_writes: BTreeMap<PathBuf, Vec<(String, String)>>,
) {
    // A spilled builder can gain a source-named key in an importing module
    // (a declared-but-uninitialized export is absent until its first write).
    // Nominate that post-initialization content through the SAME layout seed
    // path. This is a prediction, not an execution/order proof: exact layout
    // equality at every call rejects an untaken or differently ordered add.
    for (path, writes) in &object_literal_writes {
        let Some(module) = native_modules.get(path) else {
            continue;
        };
        for (binding, key) in writes {
            for import in &module.imports {
                if import.type_only || import.runtime_erased {
                    continue;
                }
                let Some(resolved) = &import.resolved_path else {
                    continue;
                };
                let imported = import
                    .specifiers
                    .iter()
                    .find_map(|specifier| match specifier {
                        perry_hir::ImportSpecifier::Named { imported, local }
                            if local == binding =>
                        {
                            Some(imported.as_str())
                        }
                        perry_hir::ImportSpecifier::Default { local } if local == binding => {
                            Some("default")
                        }
                        _ => None,
                    });
                let Some(imported) = imported else {
                    continue;
                };
                let origin = all_module_exports
                    .get(resolved)
                    .and_then(|m| m.get(imported))
                    .unwrap_or(resolved);
                let name = all_module_export_origin_names
                    .get(resolved)
                    .and_then(|m| m.get(imported))
                    .map(String::as_str)
                    .unwrap_or(imported);
                let Some(capability) =
                    exported_object_literals.get_mut(&(origin.clone(), name.to_string()))
                else {
                    continue;
                };
                let Some(shape) = capability.final_shape.as_mut() else {
                    continue;
                };
                // The physical inline bound is already full; appended keys
                // are boxed spill lanes and cannot alter its representation.
                if shape.live >= shape.key_count || capability.field_names.contains(key) {
                    continue;
                }
                shape.keys.extend_from_slice(key.as_bytes());
                shape.keys.push(0);
                shape.key_count += 1;
                capability.field_names.push(key.clone());
            }
        }
    }
}
