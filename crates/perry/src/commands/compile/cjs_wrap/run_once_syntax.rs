//! A closed-world refusal census over ORIGINAL source. A loader value,
//! module record, global object or dynamic-code capability can expose the
//! CommonJS cache/factory; such programs keep per-evaluation classes.
use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitWith};
fn name(m: &ast::MemberExpr) -> Option<String> {
    perry_hir::patched_builtins::static_member_name(&m.prop)
}
/// A loader, module record or dynamic-code capability named by a module
/// specifier. A `.node` addon is not one: only compile-time authenticated
/// addons load, and their reach is a program fact (an addon reaches what its
/// Node-API imports reach; an open one is a dynamic-code site,
/// `bootstrap::admit_open_native_addons`).
pub(in crate::commands::compile) fn native_capability(source: &str) -> bool {
    source.starts_with("data:")
        || matches!(
            source,
            "module"
                | "node:module"
                | "vm"
                | "node:vm"
                | "process"
                | "node:process"
                | "inspector"
                | "node:inspector"
                | "inspector/promises"
                | "node:inspector/promises"
                | "repl"
                | "node:repl"
                | "bun:ffi"
        )
}
pub(super) fn loader_property(name: &str) -> bool {
    matches!(
        name,
        "cache"
            | "_cache"
            | "require"
            | "mainModule"
            | "getBuiltinModule"
            | "createRequire"
            | "binding"
            | "_linkedBinding"
            | "constructor"
            | "__proto__"
            | "getPrototypeOf"
            | "getOwnPropertyDescriptor"
            | "getOwnPropertyDescriptors"
    )
}
#[derive(Default)]
struct Uses(u32);
impl Visit for Uses {
    fn visit_import_decl(&mut self, i: &ast::ImportDecl) {
        if native_capability(i.src.value.to_string_lossy().as_ref()) {
            self.0 += 1;
        }
        i.visit_children_with(self);
    }
    fn visit_call_expr(&mut self, c: &ast::CallExpr) {
        // A dynamic import or native addon can expose code/capabilities
        // outside the compiled module bodies. Keep evaluations fresh.
        if matches!(c.callee, ast::Callee::Import(_)) {
            self.0 += 1;
        }
        // A proven non-loader builtin does not expose module records. An
        // unknown/computed name still visits the process capability below.
        if let ast::Callee::Expr(callee) = &c.callee
            && let ast::Expr::Member(m) = callee.as_ref()
            && matches!(m.obj.as_ref(), ast::Expr::Ident(i) if i.sym == *"process")
            && name(m).as_deref() == Some("getBuiltinModule")
            && let [arg] = c.args.as_slice()
            && arg.spread.is_none()
            && let ast::Expr::Lit(ast::Lit::Str(source)) = arg.expr.as_ref()
            && !native_capability(source.value.to_string_lossy().as_ref())
        {
            return;
        }
        // The only unescaped require value: an ordinary literal call. Its
        // module result cannot expose the loader except the module/vm APIs.
        if matches!(&c.callee, ast::Callee::Expr(e) if matches!(e.as_ref(), ast::Expr::Ident(i) if i.sym == *"require"))
            && let [arg] = c.args.as_slice()
            && arg.spread.is_none()
            && let ast::Expr::Lit(ast::Lit::Str(s)) = arg.expr.as_ref()
        {
            if native_capability(s.value.to_string_lossy().as_ref()) {
                self.0 += 1;
            }
            return;
        }
        c.visit_children_with(self);
    }
    fn visit_member_expr(&mut self, m: &ast::MemberExpr) {
        // Ordinary CJS publication and ordinary argv/timer/output reads do
        // not expose a loader. Accessing their constructor still refuses at
        // the outer member below.
        if matches!(m.obj.as_ref(), ast::Expr::Ident(i) if i.sym == *"module")
            && name(m).as_deref() == Some("exports")
        {
            return;
        }
        // A named `process` property other than a loader capability
        // (`mainModule`, `binding`, `getBuiltinModule`, …) cannot reach a
        // module record. A computed key can. `dlopen` loads only the
        // authenticated addons, whose reach is the program's (see
        // `native_capability`).
        if matches!(m.obj.as_ref(), ast::Expr::Ident(i) if i.sym == *"process")
            && name(m).as_deref().is_some_and(|n| !loader_property(n))
        {
            return;
        }
        if name(m).as_deref().is_some_and(loader_property) {
            self.0 += 1;
        }
        m.visit_children_with(self);
    }
    fn visit_object_pat_prop(&mut self, p: &ast::ObjectPatProp) {
        // Pattern keys are IdentName, not identifier reads: the ordinary
        // identifier visitor never sees `{createRequire: alias}`.
        let reaches = match p {
            ast::ObjectPatProp::KeyValue(kv) => match &kv.key {
                ast::PropName::Ident(i) => loader_property(i.sym.as_ref()),
                ast::PropName::Str(s) => loader_property(s.value.to_string_lossy().as_ref()),
                ast::PropName::Computed(c) => match c.expr.as_ref() {
                    ast::Expr::Lit(ast::Lit::Str(s)) => {
                        loader_property(s.value.to_string_lossy().as_ref())
                    }
                    ast::Expr::Lit(_) => false,
                    _ => true, // An unknown key may select a loader capability.
                },
                _ => false,
            },
            ast::ObjectPatProp::Assign(a) => loader_property(a.key.id.sym.as_ref()),
            ast::ObjectPatProp::Rest(_) => false,
        };
        self.0 += u32::from(reaches);
        p.visit_children_with(self);
    }
    fn visit_ident(&mut self, i: &ast::Ident) {
        if matches!(
            i.sym.as_ref(),
            "require"
                | "module"
                | "process"
                | "globalThis"
                | "global"
                | "window"
                | "self"
                | "eval"
                | "Function"
                | "Reflect"
                | "createRequire"
                | "getBuiltinModule"
                | "mainModule"
                | "Bun"
                | "Deno"
        ) {
            self.0 += 1;
        }
    }
}
pub(super) fn module_capability_uses(module: &ast::Module) -> u32 {
    let mut uses = Uses::default();
    module.visit_with(&mut uses);
    uses.0
}
/// A direct intrinsic descriptor call is eligible for the HIR provenance
/// proof. An aliased/reflected method remains an ordinary capability use.
pub(super) fn descriptor_capability_uses(module: &ast::Module) -> u32 {
    #[derive(Default)]
    struct Candidates {
        count: u32,
    }
    impl Visit for Candidates {
        fn visit_call_expr(&mut self, c: &ast::CallExpr) {
            if let ast::Callee::Expr(e) = &c.callee
                && let ast::Expr::Member(m) = e.as_ref()
                && matches!(m.obj.as_ref(), ast::Expr::Ident(i) if i.sym == *"Object")
                && name(m).as_deref() == Some("getOwnPropertyDescriptor")
                && c.args.len() == 2
                && c.args.iter().all(|a| a.spread.is_none())
            {
                self.count += 1;
            }
            c.visit_children_with(self);
        }
    }
    let mut candidates = Candidates::default();
    module.visit_with(&mut candidates);
    candidates.count
}
/// Whether the source names the cache of the CommonJS loader: the `_cache` of
/// the `module` builtin, or the `cache` of `require`, each also through a name
/// that a declaration, an assignment or an import gives it. The `cache` or
/// `_cache` of any other object is not it.
pub(super) fn names_module_cache(module: &ast::Module) -> bool {
    use std::collections::HashSet;
    #[derive(Default)]
    struct Cache {
        requires: HashSet<String>,
        modules: HashSet<String>,
        found: bool,
    }
    fn is_module_builtin(source: &ast::Str) -> bool {
        matches!(&*source.value.to_string_lossy(), "module" | "node:module")
    }
    fn unwrapped(e: &ast::Expr) -> &ast::Expr {
        match e {
            ast::Expr::Paren(p) => unwrapped(&p.expr),
            ast::Expr::TsAs(a) => unwrapped(&a.expr),
            ast::Expr::TsNonNull(n) => unwrapped(&n.expr),
            e => e,
        }
    }
    impl Cache {
        fn is_require(&self, e: &ast::Expr) -> bool {
            match unwrapped(e) {
                ast::Expr::Ident(i) => i.sym == *"require" || self.requires.contains(&*i.sym),
                ast::Expr::Member(m) => {
                    name(m).as_deref() == Some("require")
                        && matches!(unwrapped(&m.obj), ast::Expr::Ident(i) if i.sym == *"module")
                }
                ast::Expr::Call(c) => c.callee.as_expr().is_some_and(|f| match unwrapped(f) {
                    ast::Expr::Ident(i) => i.sym == *"createRequire",
                    ast::Expr::Member(m) => name(m).as_deref() == Some("createRequire"),
                    _ => false,
                }),
                _ => false,
            }
        }
        /// The `module` builtin, its class, or an interop helper's record of it.
        fn is_module(&self, e: &ast::Expr) -> bool {
            match unwrapped(e) {
                ast::Expr::Ident(i) => i.sym == *"Module" || self.modules.contains(&*i.sym),
                ast::Expr::Member(m) => match name(m).as_deref() {
                    Some("default" | "Module") => self.is_module(&m.obj),
                    Some("constructor") => match unwrapped(&m.obj) {
                        ast::Expr::Ident(i) => i.sym == *"module",
                        ast::Expr::Member(m) => {
                            matches!(name(m).as_deref(), Some("main" | "mainModule" | "parent"))
                        }
                        _ => false,
                    },
                    _ => false,
                },
                ast::Expr::Call(c) => c.args.iter().any(|arg| {
                    matches!(&*arg.expr, ast::Expr::Lit(ast::Lit::Str(s)) if is_module_builtin(s))
                        || self.is_module(&arg.expr)
                }),
                _ => false,
            }
        }
        fn bind(&mut self, to: &ast::Pat, value: &ast::Expr) {
            let (is_require, is_module) = (self.is_require(value), self.is_module(value));
            match to {
                ast::Pat::Ident(i) if is_require => {
                    self.requires.insert(i.id.sym.to_string());
                }
                ast::Pat::Ident(i) if is_module => {
                    self.modules.insert(i.id.sym.to_string());
                }
                ast::Pat::Object(o) if is_require || is_module => {
                    let cache = if is_require { "cache" } else { "_cache" };
                    for prop in &o.props {
                        let (key, local) = match prop {
                            ast::ObjectPatProp::Assign(a) => (Some(a.key.id.sym.to_string()), None),
                            ast::ObjectPatProp::KeyValue(kv) => (
                                match &kv.key {
                                    ast::PropName::Ident(i) => Some(i.sym.to_string()),
                                    ast::PropName::Str(s) => {
                                        Some(s.value.to_string_lossy().into_owned())
                                    }
                                    _ => None,
                                },
                                kv.value.as_ident(),
                            ),
                            ast::ObjectPatProp::Rest(_) => (None, None),
                        };
                        match (key.as_deref(), local) {
                            (None, _) => self.found = true,
                            (Some(key), _) if key == cache => self.found = true,
                            (Some("Module" | "default"), Some(local)) => {
                                self.modules.insert(local.id.sym.to_string());
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
    }
    impl Visit for Cache {
        fn visit_import_decl(&mut self, i: &ast::ImportDecl) {
            if !is_module_builtin(&i.src) {
                return;
            }
            for specifier in &i.specifiers {
                let local = match specifier {
                    ast::ImportSpecifier::Named(n) => {
                        let imported = match &n.imported {
                            Some(ast::ModuleExportName::Ident(i)) => i.sym.to_string(),
                            Some(ast::ModuleExportName::Str(s)) => {
                                s.value.to_string_lossy().into_owned()
                            }
                            None => n.local.sym.to_string(),
                        };
                        self.found |= imported == "_cache";
                        if !matches!(&*imported, "Module" | "default") {
                            continue;
                        }
                        &n.local
                    }
                    ast::ImportSpecifier::Default(d) => &d.local,
                    ast::ImportSpecifier::Namespace(n) => &n.local,
                };
                self.modules.insert(local.sym.to_string());
            }
        }
        fn visit_var_declarator(&mut self, d: &ast::VarDeclarator) {
            if let Some(value) = d.init.as_deref() {
                self.bind(&d.name, value);
            }
            d.visit_children_with(self);
        }
        fn visit_assign_expr(&mut self, a: &ast::AssignExpr) {
            if let ast::AssignTarget::Simple(ast::SimpleAssignTarget::Ident(i)) = &a.left {
                self.bind(&ast::Pat::Ident(i.clone()), &a.right);
            }
            a.visit_children_with(self);
        }
        fn visit_member_expr(&mut self, m: &ast::MemberExpr) {
            self.found |= match name(m).as_deref() {
                Some("_cache") => self.is_module(&m.obj),
                Some("cache") => self.is_require(&m.obj),
                _ => false,
            };
            m.visit_children_with(self);
        }
    }
    // Two passes: a function can use a name that a later line declares.
    let mut cache = Cache::default();
    module.visit_with(&mut cache);
    module.visit_with(&mut cache);
    cache.found
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_cache_of_the_loader_is_no_other_cache() {
        let names =
            |s: &str| names_module_cache(&perry_parser::parse_typescript(s, "cache.cjs").unwrap());
        for source in [
            "delete require.cache[require.resolve('./m')];",
            "function f(p) { delete r['cache'][p]; } const r = createRequire(import.meta.url);",
            "const load = module.createRequire(p); load.cache = {};",
            "const { cache } = require;",
            "delete require('module')._cache[p];",
            "import M from 'node:module'; delete M._cache[p];",
            "const m = __importDefault(require('module')); delete m.default._cache[p];",
            "let M; M = require('module').Module; delete M._cache[p];",
            "const { Module: M } = require('module'); delete M._cache[p];",
            "const { _cache: loaded } = require('module');",
            "delete module.constructor._cache[p];",
            "delete module.require.cache[p];",
        ] {
            assert!(names(source), "{source}");
        }
        for source in [
            "class K { constructor() { this.cache = {}; } }",
            "const c = require('./lru'); delete c.cache[k];",
            "require('./m'); require.resolve('./m');",
            "class K { get(k) { return this._cache[k]; } }",
            "const c = require('./lru'); delete c._cache[k];",
            "const { resolve } = require; const { builtinModules } = require('module');",
        ] {
            assert!(!names(source), "{source}");
        }
    }
    fn uses(s: &str) -> u32 {
        module_capability_uses(&perry_parser::parse_typescript(s, "proof.cjs").unwrap())
    }
    #[test]
    fn closed_calls_and_cache_or_loader_escape_are_distinct() {
        assert_eq!(
            uses(
                "const {Base} = require('./base'); class C extends Base {} module.exports = C; console.log(process.argv[2]);"
            ),
            0
        );
        assert_eq!(
            uses(
                "const fs = require('node:fs'); const path = require('node:path'); process.getBuiltinModule('fs');"
            ),
            0
        );
        assert_eq!(
            uses(
                "process.exitCode = 1; process.on('exit', f); process.nextTick(g); console.log(process.platform, process.versions.node);"
            ),
            0
        );
        for source in [
            "delete require.cache[require.resolve('./child')];",
            "const r = require; r('./child');",
            "require['cache'];",
            "const {cache} = require;",
            "require('module');",
            "import {createRequire} from 'node:module';",
            "module.parent.require('./child');",
            "process.getBuiltinModule('module');",
            "globalThis.process;",
            "Object.getPrototypeOf(function(){});",
            "({}).__proto__;",
            "import('./plugin.js');",
            "Bun.dlopen('x');",
            "const key = 'get' + 'BuiltinModule'; process[key]('module');",
            "const key = process.argv[2]; process[key]('module');",
            "const {createRequire: cr} = host; cr('x');",
            "host.createRequire('x');",
            "const {['createRequire']: cr} = host; cr('x');",
            "const {[key]: cr} = host; cr('x');",
            "const {_cache: cache} = host; delete cache[k];",
            "import x from 'data:text/javascript,export default 1';",
            "require('node:repl');",
            "process.binding('fs');",
            "process.mainModule.require('./x');",
            "process[name];",
            "f(process);",
        ] {
            assert!(uses(source) > 0, "{source}");
        }
    }
    /// An authenticated addon load is an exact edge, not a loader: an addon
    /// reaches what its Node-API imports reach, a program fact.
    #[test]
    fn native_addon_loads_are_not_loader_capabilities() {
        for source in [
            "require('./addon.node');",
            "import native from './addon.node';",
            "const direct = { exports: {} }; process.dlopen(direct, 'fixture-addon/addon.node');",
            "module.exports = require('./native.node');",
        ] {
            assert_eq!(uses(source), 0, "{source}");
        }
    }
    /// Design CJS_LINK §2.5: each listed capability makes the program not
    /// closed; a program requiring only builtins is closed.
    #[test]
    fn each_loader_capability_makes_the_program_not_closed() {
        assert_eq!(
            uses(
                "const fs = require('fs'); const p = require('node:path'); module.exports = fs.existsSync(p.sep);"
            ),
            0
        );
        for source in [
            // loader capabilities
            "require('module');",
            "require('node:module').createRequire(__filename);",
            "import Module from 'node:module'; Module._cache;",
            "import Module from 'module'; Module._load('x');",
            "import Module from 'module'; Module.prototype.require;",
            "require('vm');",
            "require('node:inspector');",
            "require('repl');",
            "process.getBuiltinModule('node:module');",
            "import('data:text/javascript,1');",
            "import('./x.js');",
            // cache and extensions writes or escapes
            "require.cache[k] = m;",
            "delete require.cache[k];",
            "require.cache = {};",
            "require.extensions['.txt'] = f;",
            "f(require.cache);",
            "f(require.extensions);",
            // computed require
            "require(name);",
            "require('./' + name);",
            // require or module leaving as a value
            "const r = require; r('./x');",
            "holder.r = require;",
            "f(require);",
            "holder.m = module;",
            "f(module);",
        ] {
            assert!(uses(source) > 0, "{source}");
        }
    }
}
