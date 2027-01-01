//! Does a module hold a function that loads modules by a run-time name?
//!
//! Asked of the lowered module and its resolved imports, so a parameter that
//! happens to be called `self` or `require` is no loader. It answers for the
//! loaders a module shows: an import of a builtin module with a loader API, a
//! computed `require`, `require` as a value, and `getBuiltinModule` read by a
//! known name. A loader reached in another way (a computed key on `process`,
//! an escaped global object, interpreted source) is not seen here; the start
//! check of an importer with folded reads answers for it
//! (`perry-codegen`, `codegen/entry/folded_owners.rs`).

use perry_hir::tdz_check::{for_each_module_expr, for_each_module_stmt_list};
use perry_hir::types::LocalId;
use perry_hir::{CompareOp, Expr, ImportSpecifier, Module, Stmt};

use super::cjs_wrap::run_once_syntax::native_capability;
use super::cjs_wrap::support::SPECIFIER as CJS_SUPPORT;
use super::collect_modules::feature_detect::has_loader;

const GET_BUILTIN: &str = "getBuiltinModule";

/// The loader `module` shows, or `None`.
pub(super) fn visible_loader(module: &Module) -> Option<&'static str> {
    // The wrapper of a CommonJS module and the support module have loader
    // surfaces of their own. They run for the module's `require` only, which
    // is looked at below.
    let wrapped = module.imports.iter().any(|i| i.source == CJS_SUPPORT);
    let imports = module.imports.iter().any(|import| {
        !import.type_only
            && !import.runtime_erased
            && loads_modules(&import.source)
            && (import.specifiers.is_empty() || !import.specifiers.iter().all(is_wrapper_binding))
    });
    let mut exports = module
        .exports
        .iter()
        .filter_map(super::import_cycles::export_source);
    if imports || exports.any(loads_modules) {
        return Some("a builtin module with a loader");
    }
    if wrapped && let Some(reason) = wrapped_require(module) {
        return Some(reason);
    }

    let mut found = None;
    // Reads of `getBuiltinModule`, and those that only test it or call it for
    // a builtin without a loader.
    let (mut reads, mut harmless) = (0usize, 0usize);
    for_each_module_expr(module, &mut |expr| {
        reads += usize::from(reads_get_builtin(expr));
        harmless += harmless_reads(expr);
        found = found.or(match expr {
            Expr::DynamicImport {
                synchronous: true, ..
            } => Some("a computed `require`"),
            Expr::DynamicImport { paths, arg, .. }
                if paths.iter().any(|path| loads_modules(path))
                    || matches!(arg.as_ref(), Expr::String(path) if loads_modules(path)) =>
            {
                Some("a builtin module with a loader")
            }
            Expr::NativeModuleRef(name) | Expr::NativeMethodCall { module: name, .. }
                if !wrapped && loads_modules(name) =>
            {
                Some("a builtin module with a loader")
            }
            Expr::NativeMethodCall { method, args, .. }
                if method == GET_BUILTIN && !names_plain_builtin(args) =>
            {
                Some("`getBuiltinModule`")
            }
            Expr::PropertyGet {
                object, property, ..
            } if property == "require" && matches!(object.as_ref(), Expr::GlobalGet(0)) => {
                Some("`require` as a value")
            }
            Expr::Call { callee, args, .. } if bare_require(callee, args) => {
                Some("`require` as a value")
            }
            _ => None,
        });
    });
    found.or((reads > harmless).then_some("`getBuiltinModule`"))
}

/// A builtin module whose API loads or runs modules. Not `process`: its
/// object is the global `process`, whose one loader is `getBuiltinModule`.
fn loads_modules(source: &str) -> bool {
    let name = source
        .strip_suffix(".default")
        .or_else(|| source.strip_suffix(".namespace"))
        .unwrap_or(source);
    !matches!(name, "process" | "node:process") && native_capability(name)
}

/// A `require` no binding declares: a package's module gets a loader of its
/// own for it, any other ES module looks the name up on the global object.
fn bare_require(callee: &Expr, args: &[Expr]) -> bool {
    matches!(callee, Expr::ExternFuncRef { name, .. }
        if name == "js_module_create_require_devirt"
            || (name == "js_global_get_or_throw_unresolved"
                && matches!(args, [Expr::String(global)] if global == "require")))
}

fn reads_get_builtin(expr: &Expr) -> bool {
    match expr {
        Expr::PropertyGet { property, .. } => property == GET_BUILTIN,
        Expr::IndexGet { index, .. } | Expr::RegionOut { index, .. } => {
            matches!(index.as_ref(), Expr::String(key) if key == GET_BUILTIN)
        }
        _ => false,
    }
}

fn names_plain_builtin(args: &[Expr]) -> bool {
    matches!(args, [Expr::String(name)] if !loads_modules(name))
}

/// How many `getBuiltinModule` reads directly inside `expr` end there.
fn harmless_reads(expr: &Expr) -> usize {
    let read = |e: &Expr| usize::from(reads_get_builtin(e));
    match expr {
        Expr::Call { callee, args, .. } if names_plain_builtin(args) => read(callee),
        Expr::TypeOf(value) => read(value),
        Expr::Conditional { condition, .. } => read(condition),
        Expr::Compare {
            op: CompareOp::Eq | CompareOp::Ne | CompareOp::LooseEq | CompareOp::LooseNe,
            left,
            right,
            ..
        } => read(left) + read(right),
        _ => 0,
    }
}

/// Links the builtins that a loader used as a value, or called with a computed
/// name, can load. Their names are run-time strings, so every literal of the
/// program that is a builtin's name counts, in any module: one module can hand
/// its loader, or the name, to another. A native-browser program links no
/// stdlib, so there the load throws when it runs.
pub(super) fn link_builtins_loaded_by_value(ctx: &mut super::CompilationContext) {
    if ctx.native_browser_code_type.is_some() {
        return;
    }
    let wrapped = |module: &Module| module.imports.iter().any(|i| i.source == CJS_SUPPORT);
    let require_is_open = |module: &Module| {
        wrapped(module)
            && (require_uses(module).is_some_and(|uses| uses.as_value || uses.computed)
                || reads_module_require(module))
    };
    // The wrapper of a CommonJS module and the support module hold computed
    // loads of their own. They run for the module's `require`, looked at above;
    // here the wrapped module's other loaders count.
    let computed_load = |(path, module): (&std::path::PathBuf, &Module)| {
        if ctx.cjs_support_path.as_ref() == Some(path) {
            false
        } else if wrapped(module) {
            loads_unresolved(module) || wrapped_loader(module)
        } else {
            loads_unresolved(module) || (ctx.computed_loads.contains(path) && has_loader(module))
        }
    };
    if !ctx.loads_builtins_by_value
        && !ctx.native_modules.iter().any(computed_load)
        && (ctx.cjs_closed || !ctx.native_modules.values().any(require_is_open))
    {
        return;
    }
    // `process` needs no install, but its streams do.
    ctx.reaches_process_stdio = true;
    let mut names = std::collections::BTreeSet::new();
    for module in ctx.native_modules.values() {
        for_each_module_expr(module, &mut |expr| {
            if let Expr::String(text) = expr
                && !perry_hir::is_bare_prefix_only_builtin(text)
            {
                let bare = text.strip_prefix("node:").unwrap_or(text);
                if perry_hir::is_node_builtin_module(bare) {
                    names.insert(bare.to_string());
                }
            }
        });
    }
    // Runtime-only builtins with a part that is linked on demand.
    ctx.uses_dns |= names.contains("dns") || names.contains("dns/promises");
    ctx.uses_dgram |= names.contains("dgram");
    ctx.uses_child_process |= names.contains("child_process") || names.contains("cluster");
    names.retain(|name| perry_hir::requires_stdlib(name));
    ctx.needs_stdlib |= !names.is_empty();
    ctx.native_module_imports.extend(names);
}

/// An `import(n)`, or a `require(n)` or `import.meta.require(n)` outside
/// CommonJS, whose name the compile could not resolve.
fn loads_unresolved(module: &Module) -> bool {
    let mut found = false;
    for_each_module_expr(module, &mut |expr| {
        found |= matches!(expr, Expr::DynamicImport { paths, deferred_error, synchronous, .. }
            if deferred_error.is_some() || (*synchronous && paths.is_empty()));
    });
    found
}

/// Does a wrapped CommonJS module use a loader other than its `require`:
/// `getBuiltinModule` with a computed name or as a value, or `node:module`?
fn wrapped_loader(module: &Module) -> bool {
    let mut found = require_uses(module).is_some_and(|uses| uses.node_module)
        || module.imports.iter().any(|import| {
            is_node_module(&import.source)
                && !import.type_only
                && !import.runtime_erased
                && !import.specifiers.iter().all(is_wrapper_binding)
        });
    let (mut reads, mut harmless) = (0usize, 0usize);
    for_each_module_expr(module, &mut |expr| {
        reads += usize::from(reads_get_builtin(expr));
        harmless += harmless_reads(expr);
        found |= matches!(expr, Expr::NativeMethodCall { method, args, .. }
            if method == GET_BUILTIN && !names_plain_builtin(args));
    });
    found || reads > harmless
}

fn is_node_module(source: &str) -> bool {
    matches!(source, "module" | "node:module")
}

/// A binding that the CommonJS wrapper adds to a module.
fn is_wrapper_binding(specifier: &ImportSpecifier) -> bool {
    let (ImportSpecifier::Named { local, .. }
    | ImportSpecifier::Default { local }
    | ImportSpecifier::Namespace { local }) = specifier;
    local.starts_with("__perry_cjs")
}

/// `module.require` and `require.main.require`: the wrapper only writes them.
fn reads_module_require(module: &Module) -> bool {
    let mut found = false;
    for_each_module_expr(module, &mut |expr| {
        found |= matches!(expr, Expr::PropertyGet { property, .. } if property == "require");
    });
    found
}

/// A wrapped CommonJS module calls its `require` with a literal, and nothing
/// else reads it.
fn wrapped_require(module: &Module) -> Option<&'static str> {
    let uses = require_uses(module)?;
    if uses.loader_builtin {
        Some("a builtin module with a loader")
    } else if uses.computed {
        Some("a computed `require`")
    } else {
        uses.as_value.then_some("`require` as a value")
    }
}

/// What a wrapped CommonJS module does with its `require`.
struct RequireUses {
    /// It loads a builtin that has a loader.
    loader_builtin: bool,
    /// It loads `node:module`.
    node_module: bool,
    /// It names a module by a run-time value.
    computed: bool,
    /// It is read other than to call it.
    as_value: bool,
}

/// The wrapper stores the loader's own properties on `require`
/// (`require.resolve`, `require.cache`) and calls it in `module.require`.
/// `None` for a module of a closed program.
fn require_uses(module: &Module) -> Option<RequireUses> {
    let mut require: Option<LocalId> = None;
    for_each_module_stmt_list(module, &mut |list| {
        for stmt in list {
            if let Stmt::Let {
                id,
                name,
                init: Some(Expr::Closure { body, .. }),
                ..
            } = stmt
                && name == "require"
                && body.iter().any(calls_require_computed)
            {
                require = Some(*id);
            }
        }
    });
    // A closed program has no computed `require` (`cjs_link`).
    let require = require?;
    let is = |e: &Expr| usize::from(matches!(e, Expr::LocalGet(id) if *id == require));
    let (mut reads, mut accounted, mut computed) = (0usize, 0usize, 0usize);
    let (mut builtin, mut node_module) = (false, false);
    for_each_module_expr(module, &mut |expr| {
        reads += is(expr);
        match expr {
            Expr::Call { callee, args, .. } if is(callee) == 1 => {
                accounted += 1;
                match args.as_slice() {
                    [Expr::String(source)] => {
                        builtin |= loads_modules(source);
                        node_module |= is_node_module(source);
                    }
                    _ => computed += 1,
                }
            }
            Expr::PropertyGet { object, .. } => accounted += is(object),
            Expr::PutValueSet {
                target,
                key,
                receiver,
                ..
            } if matches!(key.as_ref(), Expr::String(_)) => {
                accounted += is(target) + is(receiver);
            }
            Expr::PropertySet { object, .. } => accounted += is(object),
            Expr::TypeOf(value) => accounted += is(value),
            _ => {}
        }
    });
    Some(RequireUses {
        loader_builtin: builtin,
        node_module,
        // One is the wrapper's own `module.require`.
        computed: computed > 1,
        as_value: reads > accounted,
    })
}

fn calls_require_computed(stmt: &Stmt) -> bool {
    let mut found = false;
    perry_hir::tdz_check::for_each_stmts_expr(std::slice::from_ref(stmt), &mut |expr| {
        found |= matches!(expr, Expr::ExternFuncRef { name, .. }
            if name == "__perry_cjs_require_computed");
    });
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loader(source: &str) -> Option<&'static str> {
        let ast = perry_parser::parse_typescript(source, "/p/m.ts").unwrap();
        let module = perry_hir::lower_module(&ast, "m", "/p/m.ts").unwrap();
        visible_loader(&module)
    }

    /// In a package `require` is a loader although nothing declares it.
    #[test]
    fn a_package_module_has_a_require() {
        for (source, shown) in [
            ("export const f = (n: string) => require(n);", true),
            (
                "const r = require; export const f = (n: string) => r(n);",
                true,
            ),
            (
                "export const f = (n: string) => import.meta.require(n);",
                true,
            ),
            ("export const f = (require: any) => require('x');", false),
            ("export const f = () => typeof Number;", false),
        ] {
            let ast = perry_parser::parse_typescript(source, "/p/m.ts").unwrap();
            let (module, _) = perry_hir::lower_module_full(
                &ast,
                "m",
                "/p/m.ts",
                1,
                perry_hir::LowerOptions {
                    is_external_module: true,
                    ..perry_hir::LowerOptions::default()
                },
            )
            .unwrap();
            assert_eq!(visible_loader(&module).is_some(), shown, "{source}");
        }
    }

    #[test]
    fn each_visible_loader_is_seen() {
        for source in [
            "import { createRequire } from 'node:module'; createRequire(import.meta.url)('./x.ts');",
            "import * as m from 'module'; export const r = m;",
            "import 'node:module';",
            "export { createRequire } from 'node:module';",
            "export * from 'node:module';",
            "import vm from 'node:vm'; vm.runInThisContext('1');",
            "export const f = () => import('node:module');",
            "export const f = (n: string) => (process as any).getBuiltinModule(n);",
            "export const f = () => (process as any).getBuiltinModule('module');",
            "export const f = () => (globalThis as any).process?.getBuiltinModule?.('node:module');",
            "export const f = (o: any) => o['getBuiltinModule'];",
            "export const f = (o: any) => { const g = o.getBuiltinModule; return g('fs'); };",
            "export const f = (o: any) => { const { getBuiltinModule: g } = o; return g; };",
            "const r = require; export const f = (n: string) => r(n);",
            "export const f = (n: string) => require(n);",
            "export const f = (g: any) => g(require);",
        ] {
            assert!(loader(source).is_some(), "{source}");
        }
    }

    #[test]
    fn a_name_alone_is_no_loader() {
        for source in [
            "export const f = (self: any, module: any, require: any) => self.x + module + require(self);",
            "export const f = (a: any) => globalThis.Number.isNaN(a);",
            "export const f = (o: any, k: string) => Reflect.get(o, k);",
            "export const f = (o: any) => o.constructor.name + o.cache + o.require;",
            "export const f = (o: any) => Object.getPrototypeOf(o).__proto__;",
            "export const g = globalThis; export const p = process;",
            "import process from 'node:process'; export const p = () => process.argv;",
            "import type { Module } from 'node:module'; export const f = (m: Module) => m;",
            "import * as fs from 'node:fs'; export const f = () => fs.existsSync('x');",
            "export const f = () => (process as any).getBuiltinModule('fs');",
            "export const f = () => \
             (globalThis as any).process?.getBuiltinModule?.('node:async_hooks')?.AsyncResource;",
            "export const f = (o: any) => typeof o.getBuiltinModule === 'function';",
            "export const f = (n: string) => import(n);",
        ] {
            assert_eq!(loader(source), None, "{source}");
        }
    }

    /// A CommonJS module through the wrapper, in a program that is not closed.
    fn wrapped(source: &str) -> Option<&'static str> {
        visible_loader(&wrapped_module(source))
    }

    fn wrapped_module(source: &str) -> Module {
        wrapped_module_of(source, false)
    }

    fn wrapped_module_of(source: &str, closed: bool) -> Module {
        let text = super::super::cjs_wrap::wrap_commonjs(source, std::path::Path::new("/p/m.cjs"));
        let ast = perry_parser::parse_typescript(&text, "/p/m.cjs").unwrap();
        let mut module = perry_hir::lower_module(&ast, "m", "/p/m.cjs").unwrap();
        super::super::cjs_link::resolve_open_sites(&mut module, closed).unwrap();
        module
    }

    #[test]
    fn a_loader_used_as_a_value_links_the_builtins_the_program_names() {
        let linked = |by_value: bool, sources: &[&str]| {
            let mut ctx = super::super::CompilationContext::new("/p".into());
            ctx.loads_builtins_by_value = by_value;
            for (i, source) in sources.iter().enumerate() {
                let path = std::path::PathBuf::from(format!("/p/{i}.cjs"));
                ctx.native_modules.insert(path, wrapped_module(source));
            }
            link_builtins_loaded_by_value(&mut ctx);
            assert_eq!(ctx.needs_stdlib, !ctx.native_module_imports.is_empty());
            ctx.native_module_imports.into_iter().collect::<Vec<_>>()
        };
        for source in [
            "const load = require; load('zlib');",
            "const o = { r: require }; o.r('node:zlib');",
            "function f(r) { return r('zlib'); } f(require);",
            "['zlib', 'pg', 'path'].map(require);",
            "const m = module; m.require('zlib');",
            "const load = (n) => require.main.require(n); load('zlib');",
        ] {
            assert_eq!(linked(false, &[source]), ["zlib"], "{source}");
        }
        let names = "exports.f = (load) => load('zlib');";
        // The name comes from another module.
        let computed = "exports.f = (n) => require(n);";
        assert_eq!(linked(false, &[computed, names]), ["zlib"]);
        assert_eq!(linked(false, &["exports.r = require;", names]), ["zlib"]);
        assert_eq!(linked(true, &[names]), ["zlib"]);
        // Without `node:` these are names of packages, or plain words.
        let words = "exports.o = { client: 'sqlite', kind: 'test' };";
        assert!(linked(false, &[computed, words]).is_empty());
        let prefixed = "exports.o = 'node:sqlite';";
        assert_eq!(linked(false, &[computed, prefixed]), ["sqlite"]);
        assert!(linked(false, &[names]).is_empty());
        assert!(linked(false, &["require('./zlib.cjs'); module.exports = 'zlib';"]).is_empty());
    }

    #[test]
    fn a_computed_load_links_the_builtins_that_another_module_names() {
        let linked_for = |browser, computed: bool, source: &str| {
            let mut ctx = super::super::CompilationContext::new("/p".into());
            ctx.native_browser_code_type = browser;
            for (path, text) in [("/p/a.ts", source), ("/p/b.ts", "f('zlib'); f('path');")] {
                let ast = perry_parser::parse_typescript(text, path).unwrap();
                let module = perry_hir::lower_module(&ast, path, path).unwrap();
                ctx.native_modules.insert(path.into(), module);
            }
            if computed {
                ctx.computed_loads.insert("/p/a.ts".into());
            }
            link_builtins_loaded_by_value(&mut ctx);
            assert_eq!(ctx.needs_stdlib, !ctx.native_module_imports.is_empty());
            ctx.native_module_imports.into_iter().collect::<Vec<_>>()
        };
        let linked = |computed, source| linked_for(None, computed, source);
        for source in [
            "export const load = process.getBuiltinModule;",
            "export const f = (n: string) => process.getBuiltinModule(n);",
            "import { createRequire } from 'node:module'; export const r = createRequire('/p/a.ts');",
        ] {
            assert_eq!(linked(true, source), ["zlib"], "{source}");
            // No stdlib to link: a need of it refuses the compile.
            let browser = Some(perry_hir::BrowserCodeType::Module);
            assert!(linked_for(browser, true, source).is_empty(), "{source}");
        }
        // A constant name, and a computed load that the lowering resolved.
        assert!(linked(false, "process.getBuiltinModule('fs');").is_empty());
        assert!(linked(true, "console.log(1);").is_empty());
    }

    /// The support module and the wrappers of an open program, one that reads a
    /// loader's cache, have computed loads of their own.
    #[test]
    fn a_commonjs_program_links_builtins_only_for_a_computed_load() {
        let linked_when = |closed: bool, source: &str| {
            let mut ctx = super::super::CompilationContext::new("/p".into());
            let text = super::super::cjs_wrap::support::source(&["/p/0.cjs".into()], true);
            let ast = perry_parser::parse_typescript(&text, "/p/support.mjs").unwrap();
            let mut support = perry_hir::lower_module(&ast, "s", "/p/support.mjs").unwrap();
            super::super::cjs_link::resolve_open_sites(&mut support, closed).unwrap();
            assert!(closed || has_loader(&support));
            let names = if closed {
                "exports.kinds = ['vm', 'zlib'];"
            } else {
                "exports.size = Object.keys(require.cache).length; exports.kinds = ['vm', 'zlib'];"
            };
            let mut module = wrapped_module_of(source, closed);
            // As the collection leaves an `import()` that it cannot resolve.
            perry_hir::for_each_dynamic_import_mut(&mut module, &mut |expr| {
                if let Expr::DynamicImport { deferred_error, .. } = expr {
                    *deferred_error = Some("computed".into());
                }
            });
            for (path, module) in [
                ("/p/0.cjs", wrapped_module_of(names, closed)),
                ("/p/1.cjs", module),
                ("/p/support.mjs", support),
            ] {
                ctx.computed_loads.insert(path.into());
                ctx.native_modules.insert(path.into(), module);
            }
            ctx.cjs_support_path = Some("/p/support.mjs".into());
            ctx.cjs_closed = closed;
            link_builtins_loaded_by_value(&mut ctx);
            ctx.native_module_imports
        };
        // A function of the program that takes the word, as a parser's does.
        let own_call = "exports.x = eat('module');";
        assert!(linked_when(true, own_call).is_empty());
        let linked = |source| linked_when(false, source);
        for source in [
            "exports.x = 1;",
            "exports.x = require('node:path').sep;",
            "exports.x = process.getBuiltinModule('fs').existsSync;",
            own_call,
        ] {
            assert!(linked(source).is_empty(), "{source}");
        }
        for source in [
            "exports.f = (n) => require(n);",
            "exports.f = (n) => import(n);",
            "exports.f = (n) => process.getBuiltinModule(n);",
            "exports.f = process.getBuiltinModule;",
            "exports.f = (n) => require('node:module').createRequire(__filename)(n);",
            "const { createRequire } = require('module'); exports.f = createRequire(__filename);",
        ] {
            assert!(linked(source).contains("zlib"), "{source}");
        }
    }

    /// Neither has another loader in the module, and the scan of the source
    /// does not know `import.meta.require`.
    #[test]
    fn an_unresolved_synchronous_load_links_the_builtins_the_program_names() {
        let lower = |text: &str, external: bool| {
            let ast = perry_parser::parse_typescript(text, "/p/m.ts").unwrap();
            let options = perry_hir::LowerOptions {
                is_external_module: external,
                ..perry_hir::LowerOptions::default()
            };
            perry_hir::lower_module_full(&ast, "m", "/p/m.ts", 1, options)
                .unwrap()
                .0
        };
        for (source, external, links) in [
            ("export const f = (n: string) => require(n);", true, true),
            (
                "export const f = (n: string) => import.meta.require(n);",
                true,
                true,
            ),
            (
                "export const f = (n: string) => import.meta.require(n);",
                false,
                true,
            ),
            (
                "export const f = (require: any, n: string) => require(n);",
                true,
                false,
            ),
        ] {
            let mut ctx = super::super::CompilationContext::new("/p".into());
            ctx.native_modules
                .insert("/p/a.ts".into(), lower(source, external));
            ctx.native_modules
                .insert("/p/b.ts".into(), lower("f('zlib');", false));
            link_builtins_loaded_by_value(&mut ctx);
            assert_eq!(
                ctx.native_module_imports.contains("zlib"),
                links,
                "{source}"
            );
        }
    }

    #[test]
    fn a_commonjs_module_shows_what_its_own_require_does() {
        for source in [
            "exports.f = (self) => self.x;",
            "const p = require('node:path'); exports.f = () => require('./x.cjs').y + p.sep;",
            "exports.f = (self) => typeof globalThis.Number + self.constructor.name;",
            "exports.f = (o) => o.cache; module.exports.g = require.main === module;",
        ] {
            assert_eq!(wrapped(source), None, "{source}");
        }
        for source in [
            "const r = require; exports.f = (n) => r(n);",
            "exports.f = (n) => require(n);",
            "exports.f = (n) => require('./' + n);",
            "exports.f = (g) => g(require);",
            "const { createRequire } = require('node:module'); exports.c = createRequire;",
            "exports.f = () => process.getBuiltinModule('module');",
        ] {
            assert!(wrapped(source).is_some(), "{source}");
        }
    }
}
