//! `declare function` on `--target web-runtime`: the page implements it.
use super::super::CompilationContext;
use std::path::PathBuf;

/// Points each module's calls to its own `declare function`s at a host import.
/// `js_*` / `perry_*` names, `perry.nativeLibrary` symbols and the names the
/// compiler implements itself still link, as on native.
/// Returns whether any module has one.
pub(super) fn bind_declares(
    ctx: &CompilationContext,
    modules: &[PathBuf],
    options: &mut [Result<perry_codegen::CompileOptions, String>],
) -> bool {
    let mut any = false;
    for (path, options) in modules.iter().zip(options) {
        let (Some(module), Ok(options)) = (ctx.native_modules.get(path), options) else {
            continue;
        };
        for (name, ..) in &module.extern_funcs {
            let linked = name.starts_with("js_")
                || name.starts_with("perry_")
                || perry_hir::is_builtin_function(name)
                // The other names `lower_call/extern_func.rs` answers without a symbol.
                || matches!(
                    name.as_str(),
                    "getAppVersion" | "getAppBuildNumber" | "getBundleId"
                )
                || options
                    .native_library_functions
                    .iter()
                    .any(|(symbol, ..)| symbol == name);
            if !linked {
                options
                    .import_function_ffi_aliases
                    .insert(name.clone(), perry_codegen::web_ffi::alias(name));
                any = true;
            }
        }
    }
    any
}
