//! Static plugin registry for pre-compiled extensions
//!
//! When Perry compiles with --bundle-extensions, extension modules are compiled
//! into the binary. This registry maps source paths to their default exports
//! so the host can resolve pre-compiled plugins without dynamic loading.

use std::cell::RefCell;
use std::collections::HashMap;

use crate::string::{StringHeader, string_as_str};

/// NaN-boxed undefined value
const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;

// `perry_thread_local!` (see `async_context::ACTIVE_CONTEXT`): no accessor
// pointer survives into an out-of-line `LocalKey::with`.
crate::perry_thread_local! {
    static STATIC_PLUGINS: RefCell<HashMap<String, f64>> = RefCell::new(HashMap::new());
}

/// Register a pre-compiled plugin by its canonical source path.
/// Called from the entry module's init function for each bundled extension.
#[unsafe(no_mangle)]
pub extern "C" fn perry_register_static_plugin(path: *const StringHeader, export_value: f64) {
    let path_str = string_as_str(path).to_string();
    crate::gc::gc_register_mutable_root_scanner_named_once("static_plugins", scan_static_plugins);
    STATIC_PLUGINS.with(|m| m.borrow_mut().insert(path_str, export_value));
}

fn scan_static_plugins(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    STATIC_PLUGINS.with(|m| {
        for value in m.borrow_mut().values_mut() {
            visitor.visit_nanbox_f64_slot(value);
        }
    });
}

/// Look up a pre-compiled plugin by its canonical source path.
/// Returns the plugin's default export (NaN-boxed value) or undefined.
#[unsafe(no_mangle)]
pub extern "C" fn perry_resolve_static_plugin(path: *const StringHeader) -> f64 {
    let path_str = string_as_str(path);
    STATIC_PLUGINS.with(|m| {
        m.borrow()
            .get(&*path_str)
            .copied()
            .unwrap_or(f64::from_bits(TAG_UNDEFINED))
    })
}
