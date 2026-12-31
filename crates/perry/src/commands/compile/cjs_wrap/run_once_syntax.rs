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
/// Whether the source names the cache of the CommonJS loader: `Module._cache`,
/// or the `cache` of `require` or of a name declared with it or with a
/// `createRequire` call.
pub(super) fn names_module_cache(module: &ast::Module) -> bool {
    #[derive(Default)]
    struct Cache {
        requires: std::collections::HashSet<String>,
        found: bool,
    }
    impl Cache {
        fn is_require(&self, e: &ast::Expr) -> bool {
            match e {
                ast::Expr::Ident(i) => i.sym == *"require" || self.requires.contains(&*i.sym),
                ast::Expr::Call(c) => c.callee.as_expr().is_some_and(|f| match f.as_ref() {
                    ast::Expr::Ident(i) => i.sym == *"createRequire",
                    ast::Expr::Member(m) => name(m).as_deref() == Some("createRequire"),
                    _ => false,
                }),
                _ => false,
            }
        }
    }
    impl Visit for Cache {
        fn visit_var_declarator(&mut self, d: &ast::VarDeclarator) {
            if d.init.as_deref().is_some_and(|e| self.is_require(e)) {
                match &d.name {
                    ast::Pat::Ident(i) => {
                        self.requires.insert(i.id.sym.to_string());
                    }
                    ast::Pat::Object(_) => self.found = true,
                    _ => {}
                }
            }
            d.visit_children_with(self);
        }
        fn visit_member_expr(&mut self, m: &ast::MemberExpr) {
            self.found |= match name(m).as_deref() {
                Some("_cache") => true,
                Some("cache") => self.is_require(&m.obj),
                _ => false,
            };
            m.visit_children_with(self);
        }
    }
    // Two passes: a function can name a `require` that a later line declares.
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
        ] {
            assert!(names(source), "{source}");
        }
        for source in [
            "class K { constructor() { this.cache = {}; } }",
            "const c = require('./lru'); delete c.cache[k];",
            "require('./m'); require.resolve('./m');",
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
