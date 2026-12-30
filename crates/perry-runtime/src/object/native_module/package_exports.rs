//! Export values of an npm package that a native extension archive serves.
//!
//! The runtime cannot name an extension's symbols: most programs do not link
//! them. The archive registers a provider instead, and the first read of an
//! export asks it for the value.

use super::*;
use std::sync::RwLock;

/// Writes the export `name` to `out` and returns 1, or returns 0 when the
/// package has no such export.
pub type PackageExportProvider =
    unsafe extern "C" fn(name: *const u8, name_len: usize, out: *mut f64) -> i32;

static PROVIDERS: RwLock<Vec<(&'static str, PackageExportProvider)>> = RwLock::new(Vec::new());

/// Serve the exports of `module` from `provider`.
///
/// # Safety
/// `module` names `module_len` bytes of UTF-8 that live as long as the process.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_register_package_exports(
    module: *const u8,
    module_len: usize,
    provider: PackageExportProvider,
) {
    let bytes = unsafe { std::slice::from_raw_parts(module, module_len) };
    let module = std::str::from_utf8(bytes).expect("package name");
    let mut providers = PROVIDERS.write().unwrap();
    if !providers.iter().any(|(name, _)| *name == module) {
        providers.push((module, provider));
    }
}

/// The value of `module.property` from the package's provider. The export cell
/// keeps it: every read on one thread gives the same function.
pub(crate) fn package_export(module: &str, property: &str) -> Option<f64> {
    let provider = {
        let providers = PROVIDERS.read().unwrap();
        providers.iter().find(|(name, _)| *name == module)?.1
    };
    if let Some(value) = native_esm_export_cell(module, property) {
        return Some(value);
    }
    let mut value = f64::from_bits(crate::value::TAG_UNDEFINED);
    if unsafe { provider(property.as_ptr(), property.len(), &mut value) } == 0 {
        return None;
    }
    NATIVE_ESM_EXPORT_VALUES.with(|values| {
        values
            .borrow_mut()
            .insert([module, property].join("\0"), value.to_bits());
    });
    Some(value)
}

/// `namespace.method(...)` for an export that a package's provider serves.
///
/// # Safety
/// `args` holds `args_len` live values.
pub(crate) unsafe fn call_package_export(
    module: &str,
    method: &str,
    args: *const f64,
    args_len: usize,
) -> Option<f64> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let args = match args_len {
        0 => &[],
        _ => unsafe { std::slice::from_raw_parts(args, args_len) },
    };
    let args = scope.root_nanbox_f64_slice(args);
    let callable = package_export(module, method)?;
    let args: Vec<f64> = args.iter().map(|arg| arg.get_nanbox_f64()).collect();
    Some(unsafe {
        crate::closure::js_native_call_value(
            callable,
            crate::closure::plain_call_receiver(),
            args.as_ptr(),
            args.len(),
        )
    })
}
