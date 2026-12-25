//! The two objects behind a run-time `import()` of a builtin, kept in the
//! export table of this thread, which is a scanned root.
use super::*;

/// The table the namespace reads, and the namespace. No export name holds a
/// NUL, so the keys are no member's.
#[derive(Clone, Copy)]
pub(crate) enum BuiltinImport {
    Exports,
    Namespace,
}

const EXPORTS_SUFFIX: &str = "\0import()\0exports";

fn key(module: &str, part: BuiltinImport) -> String {
    let suffix = match part {
        BuiltinImport::Exports => EXPORTS_SUFFIX,
        BuiltinImport::Namespace => "\0import()\0namespace",
    };
    [module, suffix].concat()
}

pub(crate) fn builtin_import(module: &str, part: BuiltinImport) -> Option<f64> {
    let key = key(module, part);
    NATIVE_CALLABLE_EXPORTS
        .with(|cache| cache.borrow().get(&key).copied())
        .map(f64::from_bits)
}

pub(crate) fn set_builtin_import(module: &str, part: BuiltinImport, value: f64) {
    let key = key(module, part);
    NATIVE_CALLABLE_EXPORTS.with(|cache| {
        cache.borrow_mut().insert(key, value.to_bits());
    });
}

/// The builtins a run-time `import()` has loaded in this thread.
pub(crate) fn imported_builtins() -> Vec<String> {
    NATIVE_CALLABLE_EXPORTS.with(|cache| {
        cache
            .borrow()
            .keys()
            .filter_map(|key| key.strip_suffix(EXPORTS_SUFFIX))
            .map(str::to_owned)
            .collect()
    })
}

/// The value a static import of `module` has read for its export `name`. A
/// default import reads none by itself: a module that replaces a function on it
/// reads the original first (`init_replaced_default_cells` in perry-hir).
pub(crate) fn builtin_esm_export(module: &str, name: &str) -> Option<f64> {
    native_esm_export_cell(module, name).or_else(|| {
        native_esm_export_cell(perry_dispatch::cjs_default_namespace_name(module)?, name)
    })
}
