//! Rule CJS-END: a module whose body replaces `module.exports` at its top
//! level after statements that run no code is born with that value.
//!
//! Node's loader returns `module.exports` after the module function
//! completes; the initial exports object is observable only to code that runs
//! before the replacement (a require cycle, a callback the body calls, `this`
//! or `exports` of the body). When every statement before the body's first
//! top-level `module.exports = E;` and `E` itself are inert (they run no
//! program code and cannot throw), nothing runs between the record's birth and
//! that statement, so no code can tell the record born with `exports: E` from
//! Node's. The wrapper then evaluates those statements and `E` before the
//! record's birth, births it with `E` and blanks the statement: the initial
//! object never exists, and every require of the module reads what it
//! assigned plus what later stores write (ordinary stores into the field).
//!
//! Inert: a `const` / `let` / `var` declarator with a plain identifier whose
//! initializer is a literal, a template without substitutions, an identifier a
//! declarator before it bound (initialized: no TDZ), `Symbol()`,
//! `Symbol(<string>)` or `Symbol.for(<string>)` (lowered to the intrinsics for
//! the unshadowed global: ECMA-262 20.4.1.1 and 20.4.2.2 run ToString on a
//! String, which runs no code), an array literal of inert elements, or an
//! object literal whose keys are names, strings, numbers or a declarator's
//! primitive binding and whose values are inert (no spread, no `__proto__`, no
//! method or accessor). A directive prologue stays where it is.
//!
//! The initial object is reachable otherwise through the `exports` binding,
//! the body's top-level `this` and `arguments`; a body naming any of them, or
//! binding `module` or `Symbol`, keeps the initial object.
//! `PERRY_FACTS_CJSEND=0` turns the rule off.
use std::collections::HashMap;
use swc_common::Spanned;
use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitWith};

/// Byte ranges (in the source) of what the rule moves and blanks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct EndExports {
    /// The inert statements after the directive prologue, before `S`.
    pub window: (usize, usize),
    /// The statement `module.exports = E;`.
    pub stmt: (usize, usize),
    /// `E`.
    pub value: (usize, usize),
}

pub(super) fn enabled() -> bool {
    !matches!(
        std::env::var("PERRY_FACTS_CJSEND").as_deref(),
        Ok("0") | Ok("off") | Ok("false")
    )
}

fn range(span: swc_common::Span) -> (usize, usize) {
    (
        span.lo.0.saturating_sub(1) as usize,
        span.hi.0.saturating_sub(1) as usize,
    )
}

/// What a window declarator bound: whether its value is a primitive.
type Bound = HashMap<String, bool>;

fn is_symbol_global(e: &ast::Expr) -> bool {
    matches!(e, ast::Expr::Ident(id) if id.sym == *"Symbol")
}

fn string_arg(args: &[ast::ExprOrSpread]) -> bool {
    matches!(args, [a] if a.spread.is_none()
        && matches!(a.expr.as_ref(), ast::Expr::Lit(ast::Lit::Str(_))))
}

/// `Some(primitive)` when `e` is inert.
fn inert(e: &ast::Expr, bound: &Bound) -> Option<bool> {
    match e {
        ast::Expr::Paren(p) => inert(&p.expr, bound),
        ast::Expr::Lit(
            ast::Lit::Str(_) | ast::Lit::Num(_) | ast::Lit::Bool(_) | ast::Lit::Null(_),
        ) => Some(true),
        ast::Expr::Tpl(t) if t.exprs.is_empty() => Some(true),
        ast::Expr::Ident(id) => bound.get(id.sym.as_ref()).copied(),
        ast::Expr::Call(c) => {
            let ast::Callee::Expr(callee) = &c.callee else {
                return None;
            };
            let ok = match callee.as_ref() {
                f if is_symbol_global(f) => c.args.is_empty() || string_arg(&c.args),
                ast::Expr::Member(m) => {
                    is_symbol_global(&m.obj)
                        && matches!(&m.prop, ast::MemberProp::Ident(p) if p.sym == *"for")
                        && string_arg(&c.args)
                }
                _ => false,
            };
            (ok && c.type_args.is_none()).then_some(true)
        }
        ast::Expr::Array(a) => {
            for el in a.elems.iter().flatten() {
                if el.spread.is_some() {
                    return None;
                }
                inert(&el.expr, bound)?;
            }
            Some(false)
        }
        ast::Expr::Object(o) => {
            for p in &o.props {
                let ast::PropOrSpread::Prop(p) = p else {
                    return None;
                };
                match p.as_ref() {
                    ast::Prop::Shorthand(id) => {
                        bound.get(id.sym.as_ref())?;
                        if id.sym == *"__proto__" {
                            return None;
                        }
                    }
                    ast::Prop::KeyValue(kv) => {
                        match &kv.key {
                            ast::PropName::Ident(id) if id.sym != *"__proto__" => {}
                            ast::PropName::Str(s) if s.value.as_str() != Some("__proto__") => {}
                            ast::PropName::Num(_) => {}
                            ast::PropName::Computed(c) => {
                                // ToPropertyKey of a primitive runs no code.
                                let ast::Expr::Ident(id) = c.expr.as_ref() else {
                                    return None;
                                };
                                if bound.get(id.sym.as_ref()) != Some(&true) {
                                    return None;
                                }
                            }
                            _ => return None,
                        }
                        inert(&kv.value, bound)?;
                    }
                    _ => return None,
                }
            }
            Some(false)
        }
        _ => None,
    }
}

fn reserved(name: &str) -> bool {
    matches!(
        name,
        "module" | "exports" | "require" | "Symbol" | "arguments"
    ) || name.starts_with("__perry")
        || name.starts_with("__cjs")
        || name.starts_with("_req_")
        || name.starts_with("_lazyreq_")
}

/// The window declarations: every declarator binds a plain identifier to an
/// inert value.
fn inert_decl(d: &ast::VarDecl, bound: &mut Bound) -> bool {
    for v in &d.decls {
        let ast::Pat::Ident(id) = &v.name else {
            return false;
        };
        if id.type_ann.is_some() || reserved(id.id.sym.as_ref()) {
            return false;
        }
        let Some(init) = &v.init else {
            return false;
        };
        let Some(prim) = inert(init, bound) else {
            return false;
        };
        bound.insert(id.id.sym.to_string(), prim);
    }
    true
}

/// `module.exports = E` as a statement: `E`.
fn replaces_exports(s: &ast::Stmt) -> Option<&ast::Expr> {
    let ast::Stmt::Expr(es) = s else {
        return None;
    };
    let ast::Expr::Assign(a) = es.expr.as_ref() else {
        return None;
    };
    if a.op != ast::AssignOp::Assign {
        return None;
    }
    let ast::AssignTarget::Simple(ast::SimpleAssignTarget::Member(m)) = &a.left else {
        return None;
    };
    let module = matches!(m.obj.as_ref(), ast::Expr::Ident(id) if id.sym == *"module");
    let exports = matches!(&m.prop, ast::MemberProp::Ident(p) if p.sym == *"exports");
    (module && exports).then_some(a.right.as_ref())
}

/// Reaches of the initial object besides the record and the body's
/// top-level receiver ([`top_level_receiver_uses`]): `exports`; bindings of
/// `module` or `Symbol`.
#[derive(Default)]
struct Reach {
    found: bool,
}

impl Visit for Reach {
    fn visit_ident(&mut self, id: &ast::Ident) {
        if id.sym == *"exports" {
            self.found = true;
        }
    }
    fn visit_binding_ident(&mut self, b: &ast::BindingIdent) {
        if matches!(b.id.sym.as_ref(), "module" | "Symbol" | "exports") {
            self.found = true;
        }
        b.visit_children_with(self);
    }
    fn visit_fn_decl(&mut self, f: &ast::FnDecl) {
        if matches!(f.ident.sym.as_ref(), "module" | "Symbol" | "exports") {
            self.found = true;
        }
        f.visit_children_with(self);
    }
    fn visit_class_decl(&mut self, c: &ast::ClassDecl) {
        if matches!(c.ident.sym.as_ref(), "module" | "Symbol" | "exports") {
            self.found = true;
        }
        c.visit_children_with(self);
    }
}

/// The body's own receiver at its top level: `this`, `arguments` and
/// `new.target` outside every non-arrow function and class body (a class's
/// `extends` and computed keys are the top level). In the factory these are
/// the module function's call; at module scope (the flat emission) `this` is
/// the module's stand-in and `arguments` is free.
#[derive(Default)]
struct Receiver {
    found: bool,
    /// Depth of non-arrow functions and class bodies.
    depth: u32,
}

impl Visit for Receiver {
    fn visit_ident(&mut self, id: &ast::Ident) {
        if self.depth == 0 && id.sym == *"arguments" {
            self.found = true;
        }
    }
    fn visit_this_expr(&mut self, _: &ast::ThisExpr) {
        if self.depth == 0 {
            self.found = true;
        }
    }
    fn visit_meta_prop_expr(&mut self, m: &ast::MetaPropExpr) {
        if self.depth == 0 && m.kind == ast::MetaPropKind::NewTarget {
            self.found = true;
        }
    }
    fn visit_function(&mut self, f: &ast::Function) {
        self.depth += 1;
        f.visit_children_with(self);
        self.depth -= 1;
    }
    fn visit_class(&mut self, c: &ast::Class) {
        // `extends` and computed keys are evaluated in the enclosing scope.
        if let Some(s) = &c.super_class {
            s.visit_with(self);
        }
        for member in &c.body {
            let key = match member {
                ast::ClassMember::Method(m) => Some(&m.key),
                ast::ClassMember::ClassProp(p) => Some(&p.key),
                _ => None,
            };
            if let Some(ast::PropName::Computed(k)) = key {
                k.visit_with(self);
            }
        }
        self.depth += 1;
        c.body.visit_with(self);
        self.depth -= 1;
    }
    fn visit_getter_prop(&mut self, g: &ast::GetterProp) {
        self.depth += 1;
        g.visit_children_with(self);
        self.depth -= 1;
    }
    fn visit_setter_prop(&mut self, s: &ast::SetterProp) {
        self.depth += 1;
        s.visit_children_with(self);
        self.depth -= 1;
    }
}

/// Whether the body reads its own receiver at its top level (`Receiver`):
/// the CJS-END window and the flat emission (R-CJS-FLAT, eligibility E2)
/// both refuse such a body.
pub(super) fn top_level_receiver_uses(module: &ast::Module) -> bool {
    let mut receiver = Receiver::default();
    module.visit_with(&mut receiver);
    receiver.found
}

/// Rule CJS-END on a module's source (`None`: the module keeps its initial
/// exports object).
pub(super) fn end_exports(source: &str, path: &std::path::Path) -> Option<EndExports> {
    if !enabled() {
        return None;
    }
    let module =
        perry_parser::parse_typescript(source, &super::analysis_filename(path, "end")).ok()?;
    let mut reach = Reach::default();
    module.visit_with(&mut reach);
    if reach.found || top_level_receiver_uses(&module) {
        return None;
    }
    let stmts: Vec<&ast::Stmt> = module
        .body
        .iter()
        .map(|item| match item {
            ast::ModuleItem::Stmt(s) => Some(s),
            ast::ModuleItem::ModuleDecl(_) => None,
        })
        .collect::<Option<_>>()?;
    let directives = stmts
        .iter()
        .take_while(|s| {
            matches!(s, ast::Stmt::Expr(e) if matches!(e.expr.as_ref(), ast::Expr::Lit(ast::Lit::Str(_))))
        })
        .count();
    let mut bound = Bound::new();
    for (i, s) in stmts.iter().enumerate().skip(directives) {
        if let ast::Stmt::Decl(ast::Decl::Var(d)) = s {
            if inert_decl(d, &mut bound) {
                continue;
            }
            return None;
        }
        let value = replaces_exports(s)?;
        inert(value, &bound)?;
        let start = range(stmts[directives.min(i)].span()).0;
        let stmt = range(s.span());
        return Some(EndExports {
            window: (start, stmt.0),
            stmt,
            value: range(value.span()),
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text<'a>(src: &'a str, r: (usize, usize)) -> &'a str {
        &src[r.0..r.1]
    }

    #[test]
    fn a_symbols_module_is_born_with_its_literal() {
        let src = "'use strict'\nconst a = Symbol('a')\nconst b = Symbol.for('b')\nconst n = 1\nmodule.exports = { a, b, [a]: n, k: [n, 'x'] }\n";
        let e = end_exports(src, std::path::Path::new("m.cjs")).expect("inert window");
        assert_eq!(text(src, e.value), "{ a, b, [a]: n, k: [n, 'x'] }");
        assert!(text(src, e.window).starts_with("const a = Symbol('a')"));
        assert!(text(src, e.stmt).starts_with("module.exports ="));
    }

    #[test]
    fn code_before_the_replacement_keeps_the_initial_object() {
        for src in [
            "const x = require('./y')\nmodule.exports = { x }\n",
            "const a = f()\nmodule.exports = { a }\n",
            "const a = Symbol(o)\nmodule.exports = { a }\n",
            "const o = {}\nmodule.exports = { [o]: 1 }\n",
            "const a = 1\nmodule.exports = { a }\nexports.b = 2\n",
            "const a = 1\nmodule.exports = { a }\nconsole.log(this)\n",
            "var module = {}\nconst a = 1\nmodule.exports = { a }\n",
            "const a = 1\nif (a) module.exports = { a }\n",
            "const a = b\nconst b = 1\nmodule.exports = { a }\n",
            "const a = 1\nmodule.exports = { ...a }\n",
            "const a = 1\nmodule.exports = { get a() { return 1 } }\n",
        ] {
            assert_eq!(
                end_exports(src, std::path::Path::new("m.cjs")),
                None,
                "{src}"
            );
        }
    }

    fn wrapped(source: &str) -> String {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("x.cjs"), "module.exports = { value: 1 };").unwrap();
        let result = super::super::wrap::wrap_commonjs(source, &dir.path().join("m.cjs"));
        perry_parser::parse_typescript(&result, "wrapped.ts").expect("wrapper parses");
        result
    }

    #[test]
    fn the_record_is_born_with_what_the_module_assigned() {
        let w = wrapped(
            "'use strict'\nconst a = Symbol('a')\nconst b = Symbol.for('b')\nmodule.exports = { a, b }\nconsole.log(1)\n",
        );
        assert!(w.contains("const __perry_cjs_end = ({ a, b });"), "{w}");
        assert!(w.contains("exports: __perry_cjs_end,"), "{w}");
        assert!(!w.contains("module.exports = { a, b }"), "{w}");
        assert!(!w.contains("__perry_declared_keys_object"), "{w}");
        let end = w.find("const __perry_cjs_end").unwrap();
        assert!(w.find("const a = Symbol('a')").unwrap() < end, "{w}");
        assert!(end < w.find("const __cjs_module").unwrap(), "{w}");
        assert!(w.contains("console.log(1)"), "{w}");
    }

    #[test]
    fn a_module_that_replaces_its_exports_declares_no_keys_of_the_replacement() {
        let w = wrapped("const x = require('./x.cjs')\nmodule.exports = { a: x, b: 2 }\n");
        assert!(w.contains("exports: {},"), "{w}");
        assert!(!w.contains("__perry_cjs_end"), "{w}");
        let alias = wrapped("exports.c = 1\nmodule.exports = { c: 2, d: 3 }\n");
        assert!(
            alias.contains("exports: __perry_declared_keys_object(\"c\"),"),
            "{alias}"
        );
        let plain = wrapped("exports.c = 1\nexports.d = require('./x.cjs')\n");
        assert!(
            plain.contains("__perry_declared_keys_object(\"c\", \"d\")"),
            "{plain}"
        );
    }

    #[test]
    fn this_inside_a_function_is_not_the_module_s() {
        let src = "const a = 1\nmodule.exports = { a }\nfunction f() { return this }\n";
        assert!(end_exports(src, std::path::Path::new("m.cjs")).is_some());
        let alone = "module.exports = { a: 1 }\n";
        let e = end_exports(alone, std::path::Path::new("m.cjs")).expect("no window");
        assert_eq!(e.window, (0, 0));
    }
}
