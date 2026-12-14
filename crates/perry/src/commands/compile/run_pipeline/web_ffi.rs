//! `declare function` on `--target web-runtime`: the page implements it.
use super::super::CompilationContext;
use std::path::PathBuf;

/// Points each module's calls to its own `declare function`s at a host import.
/// `js_*` / `perry_*` names and `perry.nativeLibrary` symbols still link.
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
        for (name, params, _) in &module.extern_funcs {
            let linked = name.starts_with("js_")
                || name.starts_with("perry_")
                || options
                    .native_library_functions
                    .iter()
                    .any(|(symbol, ..)| symbol == name);
            if !linked {
                options.import_function_ffi_aliases.insert(
                    name.clone(),
                    perry_codegen::web_ffi::symbol(name, params.len()),
                );
                any = true;
            }
        }
    }
    any
}
