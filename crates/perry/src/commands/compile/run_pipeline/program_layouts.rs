//! Constructor contracts and the program's layout families, shared by every
//! module's codegen.

use super::*;

/// Constructor contracts and layout families every module shares.
pub(super) struct Layouts {
    pub(super) constructor_contracts: perry_codegen::ResolvedConstructorContracts,
    pub(super) program_layouts: std::sync::Arc<perry_codegen::ProgramLayouts>,
}

pub(super) fn compute(
    args: &CompileArgs,
    ctx: &CompilationContext,
    prepare_module: &impl Fn(
        &PathBuf,
        &perry_hir::Module,
        bool,
    ) -> Result<perry_codegen::CompileOptions, String>,
) -> Result<Layouts> {
    // Retain one compact edge/count per class, never every module's options.
    // Classless modules and context-free constructors need no import prepass.
    let mut constructor_contracts = perry_codegen::ConstructorContracts::default();
    for (path, module) in &ctx.native_modules {
        if module.classes.is_empty() {
            continue;
        }
        let prefix = compute_module_prefix(
            &path.to_string_lossy(),
            &ctx.project_root,
            &ctx.module_prefix_overrides,
        );
        if module
            .classes
            .iter()
            .all(|class| perry_codegen::context_free_ctor_param_count(class).is_some())
        {
            constructor_contracts.record(&prefix, module, &[]);
        } else {
            let opts = prepare_module(path, module, true).map_err(|error| anyhow!(error))?;
            constructor_contracts.record(&prefix, module, &opts.imported_classes);
        }
    }
    let constructor_contracts = constructor_contracts.resolve();
    // Object model case 2c: the program's static class families and global
    // key colouring, one value for every module (its digest keys the object
    // cache). `PERRY_LAYOUT_REPORT=1` prints the colouring's slot cost.
    // Re-exports have no HIR Import row. Use the driver's resolved graph,
    // including package/symlink identity, rather than reconstructing paths.
    let mut layout_reexports = std::collections::BTreeMap::new();
    for (path, module) in &ctx.native_modules {
        for export in &module.exports {
            let source = match export {
                perry_hir::Export::ReExport { source, .. }
                | perry_hir::Export::ExportAll { source }
                | perry_hir::Export::NamespaceReExport { source, .. } => source,
                _ => continue,
            };
            if let Some((resolved, _)) = resolve_import_with_context(source, path, &ctx) {
                layout_reexports.insert(
                    (path.to_string_lossy().into_owned(), source.clone()),
                    resolved.to_string_lossy().into_owned(),
                );
            }
        }
    }
    // A `--native-dynamic-layouts` image shares the application image's
    // agent and owns none of its static layouts: it colours no keys (the
    // agent's one colouring is the application's).
    let program_layouts = std::sync::Arc::new(perry_codegen::layout_families::compute_image(
        ctx.native_modules
            .iter()
            .map(|(path, m)| (path.to_str().expect("module path"), m)),
        args.output_type == "executable",
        !args.native_dynamic_layouts,
        &layout_reexports,
    ));
    Ok(Layouts {
        constructor_contracts,
        program_layouts,
    })
}
