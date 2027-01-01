//! The loaders of `node:module` and `node:process`, reached as values.
//!
//! `createRequire(..)`, `Module._load(..)`, a `Module` record's `require` and
//! `getBuiltinModule(..)` load a builtin that only a run-time string names.
//! The direct call `createRequire(url)` has an entry of its own that arms the
//! install-all hooks. A loader read as a value (a namespace used as a value, a
//! destructured or re-exported binding, `import("node:module")`) has not, and
//! the builtin it loads would come without its install: `events` and `stream`
//! constructors without their static methods.
//!
//! A namespace import used as a value has a synthetic module that reads every
//! export through [`EXPORT_READ`], so its loaders are found there.
use perry_hir::walker::walk_expr_children;
use perry_hir::{Export, Expr, Module};

/// The read of one export of a builtin: a named import used as a value.
const EXPORT_READ: &str = "js_native_module_named_esm_export_value";

fn bare(name: &str) -> &str {
    name.strip_prefix("node:").unwrap_or(name)
}

fn is_module(name: &str) -> bool {
    matches!(bare(name), "module" | "module.default")
}

/// The exports that load a module, or hand out one that does.
fn is_loader(module: &str, name: &str) -> bool {
    match bare(module) {
        "module" | "module.default" => matches!(
            name,
            "createRequire" | "_load" | "Module" | "default" | "prototype"
        ),
        "process" => name == "getBuiltinModule",
        _ => false,
    }
}

/// `node:module` itself, or its default export: the same members.
fn whole_module(expr: &Expr) -> bool {
    match expr {
        Expr::NativeModuleRef(name) => is_module(name),
        Expr::PropertyGet {
            object, property, ..
        } => property == "default" && whole_module(object),
        _ => false,
    }
}

fn loads(expr: &Expr) -> bool {
    match expr {
        // One named member: `Module.isBuiltin` reaches no loader.
        Expr::PropertyGet {
            object, property, ..
        } if whole_module(object) => return is_loader("module", property),
        Expr::PropertyGet { property, .. } if property == "createRequire" => return true,
        // The direct `createRequire(url)` arms the hooks itself.
        Expr::NativeMethodCall { module, method, .. }
            if is_module(module) && method != "createRequire" && is_loader(module, method) =>
        {
            return true;
        }
        Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. }
            if matches!(callee.as_ref(), Expr::ExternFuncRef { name, .. }
                if name == EXPORT_READ) =>
        {
            return matches!(args.as_slice(), [Expr::String(module), Expr::String(name)]
                if is_loader(module, name));
        }
        Expr::DynamicImport { paths, arg, .. }
            if paths.iter().any(|path| is_module(path))
                || matches!(arg.as_ref(), Expr::String(path) if is_module(path)) =>
        {
            return true;
        }
        // `import.meta.require(name)`: its call site arms no hook.
        Expr::DynamicImport {
            synchronous: true,
            paths,
            ..
        } if paths.is_empty() => return true,
        Expr::Closure { body, .. } if super::stmts_any_expr(body, &mut loads) => return true,
        expr if whole_module(expr) => return true,
        _ => {}
    }
    let mut found = false;
    walk_expr_children(expr, &mut |child| found |= loads(child));
    found
}

/// Whether the module reaches such a loader other than by a direct call.
pub(super) fn by_value(module: &Module) -> bool {
    module.exports.iter().any(|export| match export {
        Export::ExportAll { source } | Export::NamespaceReExport { source, .. } => {
            is_module(source) || bare(source) == "process"
        }
        Export::ReExport {
            source, imported, ..
        } => is_loader(source, imported),
        Export::Named { .. } => false,
    }) || super::module_any_expr(module, &mut loads)
}

#[cfg(test)]
mod tests {
    use super::by_value;
    use crate::commands::compile::collect_modules::native_esm_namespace::rewrite_static;

    /// `source` as `collect_modules` lowers it: a namespace import used as a
    /// value reads the synthetic module, and so does `export * from` a builtin:
    /// its loaders are found when that module is collected.
    fn found(source: &str) -> bool {
        let ast = perry_parser::parse_typescript(source, "entry.ts").expect("parse");
        let cache = tempfile::tempdir().expect("cache directory");
        let ast = rewrite_static(&ast, cache.path())
            .expect("rewrite")
            .unwrap_or(ast);
        let module =
            perry_hir::lower_module(&ast, "entry", "/tmp/module-loads/entry.ts").expect("lower");
        by_value(&module)
    }

    #[test]
    fn a_loader_used_as_a_value_is_found() {
        for source in [
            "import * as m from 'node:module'; (m as any).createRequire('/a')('events');",
            "import * as m from 'node:module'; const { createRequire } = m; createRequire('/a');",
            "import { createRequire } from 'module'; const make = [createRequire]; make[0]('/a');",
            "import { _load } from 'node:module'; const load = _load; load('events');",
            "import Module from 'node:module'; Module._load('events');",
            "import Module from 'node:module'; Module.prototype.require.call({}, 'events');",
            "import Module from 'node:module'; const m = Module; m[process.argv[2]]('/a');",
            "import { Module } from 'node:module'; new Module('/a').require('events');",
            "import { Module } from 'node:module'; class A extends Module {} new A('/a');",
            "import { Module } from 'node:module'; export { Module };",
            "import Module from 'node:module'; export default Module;",
            "class A { m() { return import('node:module'); } } new A().m();",
            "export * as M from 'node:module';",
            "export { createRequire } from 'node:module';",
            "import { getBuiltinModule } from 'node:process'; const g = [getBuiltinModule]; g[0]('fs');",
            "export { getBuiltinModule } from 'node:process';",
            "import.meta.require(process.argv[2]);",
        ] {
            assert!(found(source), "{source}");
        }
    }

    #[test]
    fn a_direct_call_and_other_members_reach_no_loader() {
        for source in [
            "import { createRequire } from 'node:module'; createRequire('/a')('fs');",
            "import * as m from 'node:module'; const req = m.createRequire('/a'); req('fs');",
            "import { isBuiltin } from 'node:module'; isBuiltin('fs');",
            "import Module from 'node:module'; console.log(Module.builtinModules.length);",
            "import * as fs from 'node:fs'; const f = fs; f.existsSync('/a');",
            "import { cwd } from 'node:process'; const f = [cwd]; f[0]();",
            "class A { _load(i: number) { return i; } } new A()._load(1);",
            "export { isBuiltin } from 'node:module';",
            "import.meta.require('fs').existsSync('/a');",
            "console.log(1);",
        ] {
            assert!(!found(source), "{source}");
        }
    }
}
