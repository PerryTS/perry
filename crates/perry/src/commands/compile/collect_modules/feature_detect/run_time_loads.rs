//! Loads of a builtin by a run-time string.
//!
//! The helpers of `events` (`once`, `on`, `listenerCount`, ..) live in
//! perry-stdlib. An import, a `require` and a quoted `node:events` select them
//! by that name. A computed name names nothing, and `events` without the
//! prefix can be any string.
use super::module_scans::{module_any_expr, stmts_any_expr};
use perry_hir::walker::walk_expr_children;
use perry_hir::{Expr, Module};

fn names_loader(name: &str) -> bool {
    matches!(name, "createRequire" | "getBuiltinModule")
}

/// A loader that can take a run-time string: `createRequire`,
/// `getBuiltinModule`, or an `import()` whose targets the compile could not
/// resolve.
fn loader(expr: &Expr) -> bool {
    match expr {
        Expr::NativeMethodCall { method, .. } if names_loader(method) => return true,
        Expr::PropertyGet { property, .. } if names_loader(property) => return true,
        Expr::String(name) if names_loader(name) => return true,
        Expr::ExternFuncRef { name, .. } if name == "js_module_create_require_devirt" => {
            return true;
        }
        Expr::DynamicImport {
            deferred_error: Some(_),
            ..
        } => return true,
        Expr::Closure { body, .. } if stmts_any_expr(body, &mut loader) => return true,
        _ => {}
    }
    let mut found = false;
    walk_expr_children(expr, &mut |child| found = found || loader(child));
    found
}

/// Whether the lowered module still holds such a loader. A CommonJS wrapper
/// that needed none has dropped its own.
pub(crate) fn has_loader(module: &Module) -> bool {
    module_any_expr(module, &mut loader)
}

#[cfg(test)]
mod tests {
    use crate::commands::compile::CompilationContext;
    use std::path::PathBuf;

    /// Whether a program of one module links the `events` helpers.
    /// `computed`: its source loads a module by a name that is no constant.
    fn links_events(source: &str, computed: bool) -> bool {
        let ast = perry_parser::parse_typescript(source, "entry.ts").expect("parse");
        let path = PathBuf::from("/tmp/run-time-loads/entry.ts");
        let module =
            perry_hir::lower_module(&ast, "entry", &path.to_string_lossy()).expect("lower");
        let mut ctx = CompilationContext::new(PathBuf::from("/tmp"));
        ctx.native_modules.insert(path.clone(), module);
        if computed {
            ctx.possible_events_loads.insert(path);
        }
        super::super::detect_program_optional_feature_usage(&mut ctx).unwrap();
        let links = ctx.native_module_imports.contains("events");
        assert!(!links || ctx.needs_stdlib, "{source}");
        links
    }

    #[test]
    fn a_computed_load_links_the_events_helpers() {
        for source in [
            "process.getBuiltinModule(process.argv[2]);",
            "const p = process; p.getBuiltinModule(process.argv[2]);",
            "import { createRequire } from 'node:module'; createRequire('/a')(process.argv[2]);",
            "import M from 'node:module'; const r = M.createRequire('/a'); r(process.argv[2]);",
            "function f() { return () => process.getBuiltinModule(process.argv[2]); } f();",
        ] {
            assert!(links_events(source, true), "{source}");
        }
        // The name of the loader is computed too.
        assert!(links_events(
            "(process as any)[process.argv[2]](process.argv[3]);",
            false
        ));
    }

    #[test]
    fn other_programs_do_not_link_them_for_a_load() {
        assert!(!links_events(
            "process.getBuiltinModule('node:path');",
            false
        ));
        // No loader is left: a wrapper that needed none, or an `import()`
        // whose targets the compile resolved.
        assert!(!links_events("console.log(process.argv[2]);", true));
    }
}
