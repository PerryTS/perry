//! The runtime-installs object that registers the program's optional runtime
//! and stdlib features.

use super::super::*;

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
        let (mut runtime_symbols, runtime_never) =
            crate::commands::stdlib_installs::runtime_installer_callees_by_fact(
                &optimized_libs.runtime_installs,
                family_live,
            );
        if ctx.declares_tools {
            runtime_symbols.push("js_runtime_install_mcp_server".to_string());
        }
        // The archive that serves `sharp` registers the package's exports. A
        // program that compiles the npm package instead does not link it.
        let links_ext_sharp = |path: &PathBuf| {
            path.file_name()
                .is_some_and(|name| name.to_string_lossy().contains("perry_ext_sharp"))
        };
        if optimized_libs.well_known_libs.iter().any(links_ext_sharp) {
            runtime_symbols.push("js_sharp_install_exports".to_string());
        }
        let stdlib_symbols = (ctx.needs_stdlib && stdlib_lib_resolved.is_some()).then(|| {
            let mut callees = crate::commands::stdlib_installs::member_installer_callees(
                &optimized_libs.stdlib_installs,
                ctx.crypto_names_open || objects_reach_crypto_by_name(obj_paths),
            );
            if crate::commands::stdlib_features::reaches_bs3_owner(ctx.native_module_imports.iter())
            {
                crate::commands::stdlib_installs::install_bs3_owner(&mut callees);
            }
            let imports_readline =
                |name: &String| name.strip_prefix("node:").unwrap_or(name) == "readline";
            if ctx.native_module_imports.iter().any(imports_readline) {
                crate::commands::stdlib_installs::install_readline(&mut callees);
            }
            callees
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

/// The runtime entries through which compiled code reaches a `node:crypto`
/// member by name, so through perry-stdlib's crypto routers: the namespace
/// install codegen emits wherever it materializes the namespace
/// (`nm_install::nm_install_symbol`), the install-all fallback of a builtin
/// required by a run-time name, and a member's export value
/// (`perry_dispatch::native_callable_exports::export_value_symbol`: a member
/// read as a value, captured, spread or called through a value), whose calls
/// resolve the member by name.
const CRYPTO_NAMESPACE_INSTALLS: &[&str] = &[
    "js_nm_install_crypto",
    "js_nm_install_all",
    "js_nm_enable_install_all",
];

/// Whether a compiled object references a route of
/// [`CRYPTO_NAMESPACE_INSTALLS`] or an export value of `node:crypto` or one of
/// its sub-namespaces (`crypto.webcrypto`, ...). These are the objects the link
/// uses, cached or not, so the answer is what the program's code names. An
/// object that cannot be read counts as reaching them.
fn objects_reach_crypto_by_name(paths: &[PathBuf]) -> bool {
    use object::{Object, ObjectSymbol};
    let hex = |text: &str| text.bytes().map(|b| format!("{b:02x}")).collect::<String>();
    let export_prefix = format!("js_native_export_{}", hex("crypto"));
    paths
        .iter()
        .filter(|path| {
            path.extension()
                .is_some_and(|ext| ext == "o" || ext == "obj")
        })
        .any(|path| {
            let Ok(bytes) = fs::read(path) else {
                return true;
            };
            let Ok(file) = object::File::parse(&*bytes) else {
                return true;
            };
            file.symbols().any(|symbol| {
                symbol.is_undefined()
                    && symbol.name().is_ok_and(|name| {
                        let name = name
                            .strip_prefix('_')
                            .filter(|n| n.starts_with("js_"))
                            .unwrap_or(name);
                        CRYPTO_NAMESPACE_INSTALLS.contains(&name)
                            || name.starts_with(&export_prefix)
                    })
            })
        })
}
