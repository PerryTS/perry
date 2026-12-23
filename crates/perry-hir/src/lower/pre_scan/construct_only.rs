//! Functions whose every reference is the callee of a `new` expression.
//!
//! A sloppy function's `this` is the global object only when the function can
//! be called with an undefined receiver. A function declaration whose binding
//! is read nowhere except as `new F(...)` is never called any other way, so
//! its `this` is always a fresh object. Feature detection reads the fact
//! (`Function::construct_only`, `Expr::Closure::construct_only`) to decide
//! whether a sloppy `this` handed to code lets the global object escape.
//!
//! The proof runs on the module with its bindings resolved (swc `resolver`),
//! so a shadowing parameter or local is another binding. It is deliberately
//! over-approximate (a false "no" costs only the old behaviour):
//!
//! - only a declaration directly in a module or function body counts (a
//!   block-level declaration has an Annex B outer `var` copy);
//! - any other occurrence of the binding disqualifies it: a call, `F.call`,
//!   `F.prototype`, an export (`export function F`, `export { F }`,
//!   `module.exports = F`), an assignment, an argument, `extends F`;
//! - a module with a direct `eval`, an `arguments.callee`, a `.constructor`
//!   property or a `"constructor"` string anywhere (an instance's
//!   `constructor` is the function, and a detached call of it has no
//!   receiver) claims nothing;
//! - a candidate whose instance can be the receiver of a property read with a
//!   non-literal key (`o[k]`, `{ [k]: f } = o`, `Reflect.get(o, k)`), where
//!   `k` may be assembled at run time to spell `"constructor"`, is dropped
//!   ([`reach`] decides which receivers those instances reach; an unrelated
//!   `arr[i]` leaves the fact in place).
//!
//! The result is the set of function spans `(lo, hi)`, the key lowering uses
//! for run-once classes as well.

use std::collections::{HashMap, HashSet};
use swc_common::{Globals, Mark, SyntaxContext, GLOBALS};
use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitMutWith, VisitWith};

mod reach;

pub(crate) fn construct_only_fn_spans(ast_module: &ast::Module) -> HashSet<(u32, u32)> {
    // Cheap by-name gate: most modules declare no function that is called
    // with `new`, and the resolver walk is the expensive part.
    let mut gate = Gate::default();
    ast_module.visit_with(&mut gate);
    if !gate.has_new_ident || gate.poisoned {
        return HashSet::new();
    }
    GLOBALS.set(&Globals::new(), || {
        let unresolved = Mark::new();
        let mut module = ast_module.clone();
        module.visit_mut_with(&mut swc_ecma_transforms_base::resolver(
            unresolved,
            Mark::new(),
            false,
        ));
        let mut scan = Scan::default();
        scan.scope_items(&module.body);
        let candidates: HashMap<ast::Id, (u32, u32)> = scan
            .candidates
            .into_iter()
            .filter(|(id, _)| !scan.other_use.contains(id))
            .collect();
        if candidates.is_empty() {
            return HashSet::new();
        }
        let reached = reach::reached_candidates(
            &module,
            &candidates,
            SyntaxContext::empty().apply_mark(unresolved),
        );
        candidates
            .into_iter()
            .filter(|(id, _)| !reached.contains(id))
            .map(|(_, span)| span)
            .collect()
    })
}

/// A computed key that is a literal: it cannot be assembled at run time, and
/// a string spelling `"constructor"` is caught by `Gate::visit_str`.
fn is_literal_key(mut e: &ast::Expr) -> bool {
    loop {
        match e {
            ast::Expr::Paren(p) => e = &p.expr,
            ast::Expr::TsAs(t) => e = &t.expr,
            ast::Expr::TsNonNull(t) => e = &t.expr,
            ast::Expr::TsTypeAssertion(t) => e = &t.expr,
            ast::Expr::TsSatisfies(t) => e = &t.expr,
            ast::Expr::TsConstAssertion(t) => e = &t.expr,
            ast::Expr::Lit(_) => return true,
            ast::Expr::Tpl(t) => return t.exprs.is_empty(),
            _ => return false,
        }
    }
}

#[derive(Default)]
struct Gate {
    has_new_ident: bool,
    poisoned: bool,
}

impl Visit for Gate {
    fn visit_new_expr(&mut self, n: &ast::NewExpr) {
        if matches!(&*n.callee, ast::Expr::Ident(_)) {
            self.has_new_ident = true;
        }
        n.visit_children_with(self);
    }
    fn visit_call_expr(&mut self, n: &ast::CallExpr) {
        if let ast::Callee::Expr(e) = &n.callee {
            if matches!(&**e, ast::Expr::Ident(i) if &*i.sym == "eval") {
                self.poisoned = true;
            }
        }
        n.visit_children_with(self);
    }
    fn visit_member_expr(&mut self, n: &ast::MemberExpr) {
        if matches!(&n.prop, ast::MemberProp::Ident(p) if &*p.sym == "constructor" || &*p.sym == "callee")
        {
            self.poisoned = true;
        }
        n.visit_children_with(self);
    }
    fn visit_super_prop_expr(&mut self, n: &ast::SuperPropExpr) {
        if matches!(&n.prop, ast::SuperProp::Ident(p) if &*p.sym == "constructor" || &*p.sym == "callee")
        {
            self.poisoned = true;
        }
        n.visit_children_with(self);
    }
    // A string key reaches the property from any position: `o["constructor"]`,
    // `{ "constructor": f } = o`, `Reflect.get(o, "constructor")`, a const key.
    fn visit_str(&mut self, s: &ast::Str) {
        if &*s.value == "constructor" || &*s.value == "callee" {
            self.poisoned = true;
        }
    }
    // The cooked value: `` `\u0063onstructor` `` is the key `"constructor"`.
    fn visit_tpl_element(&mut self, t: &ast::TplElement) {
        let cooked = t.cooked.as_ref().and_then(|c| c.as_str());
        if cooked.is_some_and(|c| c == "constructor" || c == "callee")
            || &*t.raw == "constructor"
            || &*t.raw == "callee"
        {
            self.poisoned = true;
        }
    }
    // `{ constructor }` destructuring reads the property too.
    fn visit_key_value_pat_prop(&mut self, n: &ast::KeyValuePatProp) {
        if matches!(&n.key, ast::PropName::Ident(i) if &*i.sym == "constructor") {
            self.poisoned = true;
        }
        n.visit_children_with(self);
    }
    fn visit_assign_pat_prop(&mut self, n: &ast::AssignPatProp) {
        if &*n.key.sym == "constructor" {
            self.poisoned = true;
        }
        n.visit_children_with(self);
    }
}

#[derive(Default)]
struct Scan {
    /// Declarations directly in a module or function body.
    candidates: HashMap<ast::Id, (u32, u32)>,
    /// Bindings with any occurrence other than the declaration or a `new` callee.
    other_use: HashSet<ast::Id>,
}

impl Scan {
    fn scope_items(&mut self, items: &[ast::ModuleItem]) {
        for item in items {
            match item {
                ast::ModuleItem::Stmt(s) => self.scope_stmt(s),
                other => other.visit_with(self),
            }
        }
    }
    fn scope_stmt(&mut self, stmt: &ast::Stmt) {
        if let ast::Stmt::Decl(ast::Decl::Fn(f)) = stmt {
            let span = f.function.span;
            self.candidates
                .insert(f.ident.to_id(), (span.lo.0, span.hi.0));
            f.function.visit_with(self);
        } else {
            stmt.visit_with(self);
        }
    }
}

impl Visit for Scan {
    fn visit_ident(&mut self, i: &ast::Ident) {
        self.other_use.insert(i.to_id());
    }
    fn visit_new_expr(&mut self, n: &ast::NewExpr) {
        // The callee identifier itself is the one allowed occurrence.
        if !matches!(&*n.callee, ast::Expr::Ident(_)) {
            n.callee.visit_with(self);
        }
        n.args.visit_with(self);
        n.type_args.visit_with(self);
    }
    fn visit_function(&mut self, f: &ast::Function) {
        f.params.visit_with(self);
        f.decorators.visit_with(self);
        if let Some(body) = &f.body {
            for stmt in &body.stmts {
                self.scope_stmt(stmt);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::construct_only_fn_spans;

    fn spans_for(src: &str) -> usize {
        let ast = perry_parser::parse_typescript(src, "t.ts").expect("parses");
        construct_only_fn_spans(&ast).len()
    }

    const E: &str = "function E() { return this; }";

    #[test]
    fn runtime_assembled_constructor_key_poisons_construct_only() {
        assert_eq!(
            spans_for(&format!("{E} const e = new E(); console.log(e);")),
            1
        );
        for tail in [
            // A run-time key on an instance recovers `E` (#15155).
            r#"const f = (new E())["constr" + "uctor"]; console.log(typeof f()["htaM".split("").reverse().join("")].abs);"#,
            r#"const k = "constr" + "uctor"; const { [k]: f } = new E(); console.log(f());"#,
            r#"const f = Reflect.get(new E(), "constr" + "uctor"); console.log(f());"#,
            r#"const f = (new E())[`constr${"uctor"}`]; console.log(f());"#,
            r#"const e = new E(); const a = e; const f = a["constr" + "uctor"]; console.log(f());"#,
            r#"const e = new E(); console.log(e); function pick(o, k) { return o[k]; } console.log(pick([], "x"));"#,
            r#"const o = { m() { return this[process.argv[2]]; } }; new E(); console.log(o.m());"#,
            r#"with (globalThis) { new E(); }"#,
        ] {
            assert_eq!(spans_for(&format!("{E} {tail}")), 0, "{tail}");
        }
    }

    /// Spellings and flows by which a run-time key reaches an instance.
    #[test]
    fn indirect_reach_of_an_instance_poisons_construct_only() {
        let tails = [
            // An escaped template is the same compile-time key.
            r#"const f = (new E())[`\u0063onstructor`]; console.log(f());"#,
            // A parenthesized `"__proto__"` still reads the prototype.
            r#"const p = (new E())[("__proto__")]; const f = p["constr" + "uctor"]; console.log(f());"#,
            // `Reflect["get"]` is `Reflect.get`.
            r#"const f = Reflect["get"](new E(), "constr" + "uctor"); console.log(f());"#,
            // `valueOf` hands its receiver back.
            r#"const f = (new E()).valueOf()["constr" + "uctor"]; console.log(f());"#,
            r#"const f = (new E())?.valueOf()["constr" + "uctor"]; console.log(f());"#,
            // ... also when the result is indexed after flowing elsewhere.
            r#"const v = (new E()).valueOf(); const w = v; const f = w["constr" + "uctor"]; console.log(f());"#,
            r#"const v = (new E())?.valueOf(); const f = v["constr" + "uctor"]; console.log(f());"#,
            r#"const v = (new E()).valueOf().valueOf(); const f = v["constr" + "uctor"]; console.log(f());"#,
            // An object literal's prototype initializer.
            r#"const o = { __proto__: new E() }; const f = o["constr" + "uctor"]; console.log(f());"#,
            r#"const o = { "__proto__": new E() }; const f = o["constr" + "uctor"]; console.log(f());"#,
            // A logical assignment may yield the target's old value.
            r#"let e = new E(); const f = (e ||= {})["constr" + "uctor"]; console.log(f());"#,
            r#"let e = new E(); const f = (e &&= {})["constr" + "uctor"]; console.log(f());"#,
            r#"let e = new E(); const f = (e ??= {})["constr" + "uctor"]; console.log(f());"#,
            // A wrapped `Reflect` receiver is still `Reflect`.
            r#"const f = (Reflect as any).get(new E(), "constr" + "uctor"); console.log(f());"#,
            // A wrapped assignment target is still the binding.
            r#"let e; (e) = new E(); const f = e["constr" + "uctor"]; console.log(f());"#,
            r#"let e: any; (e as any) = new E(); const f = e["constr" + "uctor"]; console.log(f());"#,
            // `super[k]` reads a home object's prototype, which is not tracked.
            r#"const o = { __proto__: new E(), m() { return super["constr" + "uctor"]; } }; const f = o.m(); console.log(f());"#,
            r#"const o = { __proto__: new E(), m() { return super.constructor; } }; const f = o.m(); console.log(f());"#,
        ];
        let kept: Vec<&str> = tails
            .into_iter()
            .filter(|tail| spans_for(&format!("{E} {tail}")) != 0)
            .collect();
        assert!(kept.is_empty(), "construct_only kept for: {kept:#?}");
    }

    /// Each `Reflect.get` target is evaluated once, so nesting is linear
    /// work, not 2^depth evaluations of the innermost target.
    #[test]
    fn nested_reflect_get_is_linear() {
        let depth = 40;
        let mut target = "new E()".to_string();
        for _ in 0..depth {
            target = format!("Reflect.get({target}, k)");
        }
        let src = format!("{E} const k = process.argv[2]; console.log({target});");
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || tx.send(spans_for(&src)));
        let spans = rx
            .recv_timeout(std::time::Duration::from_secs(30))
            .expect("nested Reflect.get scan finishes");
        assert_eq!(spans, 0);
    }

    /// A method call does not escape its receiver: with a `top` sink in the
    /// module (`o[k]` on a parameter), an instance used only as a receiver,
    /// whose call result no run-time key reads, keeps the fact.
    #[test]
    fn method_call_receiver_keeps_construct_only() {
        const PICK: &str = r#"function pick(o, k) { return o[k]; } console.log(pick([], "x"));"#;
        for tail in [
            "const e = new E(); e.valueOf(); console.log(typeof e.toString());",
            "const e = new E(); const v = e?.valueOf(); console.log(typeof v, v === e);",
            r#"const e = new E(); console.log(typeof (e.valueOf())["x"]);"#,
        ] {
            assert_eq!(spans_for(&format!("{E} {PICK} {tail}")), 1, "{tail}");
        }
    }

    /// Only the candidates a non-literal key can reach lose the fact.
    #[test]
    fn unrelated_computed_key_keeps_construct_only() {
        for tail in [
            "const e = new E(); const xs = [1, 2]; for (let i = 0; i < 2; i++) console.log(xs[i]); console.log(e);",
            "const e = new E(); function sum(xs) { let s = 0; for (let i = 0; i < xs.length; i++) s += xs[i]; return s; } console.log(sum([1, 2]), typeof e);",
            "const e = new E(); const t = { a: 1 }; console.log(t[process.argv[2]], e.x);",
        ] {
            assert_eq!(spans_for(&format!("{E} {tail}")), 1, "{tail}");
        }
        // Two candidates: only the one whose instance is indexed is dropped.
        assert_eq!(
            spans_for(
                r#"function A() { return this; } function B() { return this; } const a = new A(); const b = new B(); console.log(typeof a, b["constr" + "uctor"]);"#
            ),
            1
        );
    }
}
