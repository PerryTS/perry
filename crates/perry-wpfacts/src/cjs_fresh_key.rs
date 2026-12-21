//! Rule CJS-FRESH-KEY: the compiled modules whose `require.cache` slot never
//! holds a record the runtime makes itself.
//!
//! `require_path` (perry-runtime `module_require.rs`) makes such a record
//! (`cache_exports`) for a file name only where the path registry does not
//! answer it, and then only for
//! - a `.node` addon,
//! - an embedded text module, whose name no compiled CommonJS module has (a
//!   file has one loader, and a text module registers no path),
//! - a `.json` file read from disk;
//!
//! every other name throws MODULE_NOT_FOUND. So the name of a compiled
//! module is never one of them, whether or not the module has run yet, unless
//! it ends in `.json`: a compiled JSON module that is evaluated at startup has
//! no row in the module table, and a `require` of its path before that reads
//! the file. Those names (and `.node`) are left out of the list, so a read of
//! such a slot sees the runtime's record too.
//!
//! The list is the program text's: every constant absolute path a module
//! passes to `registerPathModule` / `registerPathModulePartial`, walked or
//! not. Whether the solver has walked a body yet is a fact about the solve,
//! not about the program. A name missing here (a path no constant spells,
//! another unit's module) only makes the runtime's record visible in one more
//! slot.

use perry_hir::{Expr, Module};

/// The constant absolute path a path registration names.
fn registered_path(e: &Expr) -> Option<&str> {
    let Expr::NativeMethodCall { method, args, .. } = e else {
        return None;
    };
    if method != "registerPathModule" && method != "registerPathModulePartial" {
        return None;
    }
    match args.first() {
        Some(Expr::String(p)) if std::path::Path::new(p.as_str()).is_absolute() => Some(p.as_str()),
        _ => None,
    }
}

/// Whether the runtime may load a file of this name itself.
fn runtime_loads(path: &str) -> bool {
    matches!(
        std::path::Path::new(path)
            .extension()
            .and_then(|e| e.to_str()),
        Some("json" | "node")
    )
}

/// The excluded names, sorted. `wrong` is the negative control
/// `PERRY_FACTS_SABOTAGE=cjsfreshkey`: it also excludes the names the runtime
/// does load itself.
pub(crate) fn compiled_names(sorted: &[(&str, &Module)], wrong: bool) -> Vec<String> {
    let mut names = std::collections::BTreeSet::new();
    for (_, module) in sorted {
        perry_hir::walker::module_for_each_expr(module, &mut |e| {
            if let Some(p) = registered_path(e) {
                if wrong || !runtime_loads(p) {
                    names.insert(p.to_string());
                }
            }
        });
    }
    names.into_iter().collect()
}
