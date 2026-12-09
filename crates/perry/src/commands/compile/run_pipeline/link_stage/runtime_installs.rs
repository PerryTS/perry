//! The runtime-installs object that registers the program's optional runtime
//! and stdlib features.

use super::super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn emit(
    component_host_lib: &Option<PathBuf>,
    ctx: &CompilationContext,
    family_live: Option<u64>,
    format: OutputFormat,
    obj_cleanup_paths: &mut Vec<PathBuf>,
    obj_fingerprints: &mut Vec<Option<String>>,
    obj_paths: &mut Vec<PathBuf>,
    object_output_dir: &PathBuf,
    optimized_libs: &OptimizedLibs,
    stdlib_lib_resolved: &Option<PathBuf>,
    target: &Option<String>,
    verbose: u8,
    wasm_host_lib_resolved: &Option<PathBuf>,
    native_worker_image: bool,
) -> Result<()> {
    {
        let (runtime_symbols, runtime_never) =
            crate::commands::stdlib_installs::runtime_installer_callees_by_fact(
                &optimized_libs.runtime_installs,
                family_live,
            );
        let stdlib_symbols = (ctx.needs_stdlib && stdlib_lib_resolved.is_some()).then(|| {
            crate::commands::stdlib_installs::installer_callees(&optimized_libs.stdlib_installs)
        });
        if matches!(format, OutputFormat::Text) && verbose > 0 {
            eprintln!("  runtime installs: {}", runtime_symbols.join(", "));
            eprintln!("  runtime families claimed never: {runtime_never:#x}");
            if let Some(stdlib) = &stdlib_symbols {
                eprintln!("  stdlib installs: {}", stdlib.join(", "));
            }
        }
        // The wasm host registers its entry points with the runtime before
        // `main` (`perry_abi::wasm_host`), so `js_runtime_install_wasm_host`
        // finds them.
        let mut registrations: Vec<String> = wasm_host_lib_resolved
            .is_some()
            .then(|| crate::commands::stdlib_installs::WASM_HOST_REGISTER_SYMBOL.to_string())
            .into_iter()
            .collect();
        if component_host_lib.is_some() {
            registrations.push(super::super::super::component_host::REGISTER.to_string());
        }
        let installer_bytes = perry_codegen::stubs::generate_feature_installer_object(
            &runtime_symbols,
            stdlib_symbols.as_deref(),
            &registrations,
            runtime_never,
            !native_worker_image,
            target.as_deref(),
        )?;
        let installer_path = object_output_dir.join("_perry_feature_installs.o");
        fs::write(&installer_path, &installer_bytes)?;
        obj_cleanup_paths.push(installer_path.clone());
        obj_paths.push(installer_path);
        obj_fingerprints.push(None);
    }
    Ok(())
}
