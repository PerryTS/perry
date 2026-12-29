//! `perry.permissions`: in a file that may do everything, mark the calls that
//! hand a computed text to `eval` or a `Function` constructor through a value.
//!
//! The text of such a call is no part of the checked source, so the runtime
//! runs it only with a mark (`perry-runtime/src/text_rule.rs`). A direct
//! `eval(...)` or `Function(...)` needs none: it does not go through the value.
//!
//! `callee(a, text)` becomes `callee(a, MARK(callee, text))`. [`MARK`] gives
//! `text` back and checks that `callee` is the runtime's own function, so a
//! mark on another function does nothing and this scan may mark too much.

use std::collections::BTreeSet;

use swc_common::DUMMY_SP;
use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitMut, VisitMutWith, VisitWith};

use crate::dynamic_code::constant_source;
use crate::eval_classifier::const_string_of;
use crate::patched_builtins::peel;

/// No source can spell this name.
pub(crate) const MARK: &str = "perry:text";

/// `module` with its marks, or `None` where it needs none.
pub fn mark(module: &ast::Module) -> Option<ast::Module> {
    let mut names = Names::default();
    loop {
        let before = names.bound.len();
        module.visit_with(&mut names);
        if names.bound.len() == before {
            break;
        }
    }
    let mut marked = module.clone();
    let mut marks = Marks {
        names,
        found: false,
    };
    marked.visit_mut_with(&mut marks);
    marks.found.then_some(marked)
}

fn evaluator_name(name: &str) -> bool {
    matches!(name, "eval" | "Function" | "constructor")
}

fn member_name(prop: &ast::MemberProp) -> Option<String> {
    match prop {
        ast::MemberProp::Ident(name) => Some(name.sym.to_string()),
        ast::MemberProp::Computed(name) => const_string_of(&name.expr),
        ast::MemberProp::PrivateName(_) => None,
    }
}

/// The names bound to what may be `eval` or `Function`, whatever their scope.
#[derive(Default)]
struct Names {
    bound: BTreeSet<String>,
    /// The module has its own `Function`, so a call by that name is a call of
    /// a value.
    own_function: bool,
}

impl Names {
    fn may_be(&self, expr: &ast::Expr) -> bool {
        match peel(expr) {
            ast::Expr::Ident(name) => {
                matches!(name.sym.as_ref(), "eval" | "Function")
                    || self.bound.contains(name.sym.as_ref())
            }
            ast::Expr::Member(member) => {
                member_name(&member.prop).is_some_and(|name| evaluator_name(&name))
            }
            ast::Expr::OptChain(chain) => match chain.base.as_ref() {
                ast::OptChainBase::Member(member) => {
                    member_name(&member.prop).is_some_and(|name| evaluator_name(&name))
                }
                ast::OptChainBase::Call(_) => false,
            },
            ast::Expr::Seq(seq) => seq.exprs.last().is_some_and(|last| self.may_be(last)),
            ast::Expr::Cond(cond) => self.may_be(&cond.cons) || self.may_be(&cond.alt),
            ast::Expr::Bin(bin) => {
                matches!(
                    bin.op,
                    ast::BinaryOp::LogicalAnd
                        | ast::BinaryOp::LogicalOr
                        | ast::BinaryOp::NullishCoalescing
                ) && (self.may_be(&bin.left) || self.may_be(&bin.right))
            }
            ast::Expr::Assign(assign) => self.may_be(&assign.right),
            _ => false,
        }
    }

    fn bind(&mut self, target: &ast::Pat, value: &ast::Expr) {
        if let ast::Pat::Ident(name) = target
            && self.may_be(value)
        {
            self.bound.insert(name.sym.to_string());
        }
    }
}

impl Visit for Names {
    fn visit_binding_ident(&mut self, name: &ast::BindingIdent) {
        self.own_function |= name.sym == "Function";
    }
    fn visit_var_declarator(&mut self, declarator: &ast::VarDeclarator) {
        if let Some(init) = &declarator.init {
            self.bind(&declarator.name, init);
        }
        declarator.visit_children_with(self);
    }
    fn visit_assign_pat(&mut self, assign: &ast::AssignPat) {
        self.bind(&assign.left, &assign.right);
        assign.visit_children_with(self);
    }
    fn visit_assign_expr(&mut self, assign: &ast::AssignExpr) {
        if let ast::AssignTarget::Simple(ast::SimpleAssignTarget::Ident(name)) = &assign.left {
            self.bind(&ast::Pat::Ident(name.clone()), &assign.right);
        }
        assign.visit_children_with(self);
    }
    /// `const { constructor: F } = ...`.
    fn visit_key_value_pat_prop(&mut self, prop: &ast::KeyValuePatProp) {
        let key = match &prop.key {
            ast::PropName::Ident(key) => key.sym.to_string(),
            ast::PropName::Str(key) => key.value.to_string_lossy().into_owned(),
            _ => String::new(),
        };
        let target = match prop.value.as_ref() {
            ast::Pat::Assign(assign) => assign.left.as_ref(),
            target => target,
        };
        if let ast::Pat::Ident(name) = target
            && evaluator_name(&key)
        {
            self.bound.insert(name.sym.to_string());
        }
        prop.visit_children_with(self);
    }
    /// `const { constructor } = ...`.
    fn visit_assign_pat_prop(&mut self, prop: &ast::AssignPatProp) {
        if evaluator_name(&prop.key.sym) {
            self.bound.insert(prop.key.sym.to_string());
        }
        prop.visit_children_with(self);
    }
}

/// The callee to give to [`MARK`]: `callee` where reading it again has no
/// effect, `true` for the constructor of a function written in place.
fn again(callee: &ast::Expr) -> Option<ast::Expr> {
    let is_function = |object: &ast::Expr| {
        matches!(
            crate::dynamic_code::peel(object),
            ast::Expr::Fn(_) | ast::Expr::Arrow(_)
        )
    };
    match crate::dynamic_code::peel(callee) {
        ast::Expr::Member(member)
            if is_function(&member.obj)
                && member_name(&member.prop).as_deref() == Some("constructor") =>
        {
            Some(ast::Expr::Lit(ast::Lit::Bool(true.into())))
        }
        ast::Expr::Seq(seq) => seq.exprs.last().and_then(|last| again(last)),
        callee => reads_only(callee).then(|| callee.clone()),
    }
}

fn reads_only(expr: &ast::Expr) -> bool {
    match crate::dynamic_code::peel(expr) {
        ast::Expr::Ident(_) | ast::Expr::This(_) | ast::Expr::Lit(_) => true,
        ast::Expr::Member(member) => member_name(&member.prop).is_some() && reads_only(&member.obj),
        ast::Expr::OptChain(chain) => match chain.base.as_ref() {
            ast::OptChainBase::Member(member) => {
                member_name(&member.prop).is_some() && reads_only(&member.obj)
            }
            ast::OptChainBase::Call(_) => false,
        },
        ast::Expr::Cond(cond) => {
            reads_only(&cond.test) && reads_only(&cond.cons) && reads_only(&cond.alt)
        }
        ast::Expr::Bin(bin) => reads_only(&bin.left) && reads_only(&bin.right),
        ast::Expr::Unary(unary) => {
            matches!(unary.op, ast::UnaryOp::TypeOf | ast::UnaryOp::Bang) && reads_only(&unary.arg)
        }
        _ => false,
    }
}

struct Marks {
    names: Names,
    found: bool,
}

impl Marks {
    /// `texts` goes to `callee` as its text, or as the list of its arguments.
    fn wrap(&mut self, callee: ast::Expr, texts: &mut ast::ExprOrSpread) {
        let text = std::mem::replace(
            &mut *texts.expr,
            ast::Expr::Invalid(ast::Invalid { span: DUMMY_SP }),
        );
        let argument = |expr| ast::ExprOrSpread {
            spread: None,
            expr: Box::new(expr),
        };
        *texts.expr = ast::Expr::Call(ast::CallExpr {
            callee: ast::Callee::Expr(Box::new(ast::Expr::Ident(ast::Ident::new_no_ctxt(
                MARK.into(),
                DUMMY_SP,
            )))),
            args: vec![argument(callee), argument(text)],
            ..Default::default()
        });
        self.found = true;
    }

    /// `callee(...args)`, with the arguments from `first` on for `callee`.
    fn texts(&mut self, callee: &ast::Expr, args: &mut [ast::ExprOrSpread], first: usize) {
        let given = args.get(first..).unwrap_or_default();
        if given.is_empty() || constant_source(given, false).is_some() {
            return;
        }
        if let (Some(callee), Some(last)) = (again(callee), args.last_mut()) {
            self.wrap(callee, last);
        }
    }

    /// `callee` gets the elements of `args[at]`.
    fn list(&mut self, callee: &ast::Expr, args: &mut [ast::ExprOrSpread], at: usize) {
        if args.iter().take(at + 1).any(|arg| arg.spread.is_some()) {
            return;
        }
        let Some(list) = args.get_mut(at) else {
            return;
        };
        if let ast::Expr::Array(array) = peel(&list.expr) {
            let elements: Option<Vec<_>> = array.elems.iter().cloned().collect();
            if elements.is_some_and(|elements| constant_source(&elements, false).is_some()) {
                return;
            }
        }
        if let Some(callee) = again(callee) {
            self.wrap(callee, list);
        }
    }

    fn call(&mut self, callee: &ast::Expr, args: &mut [ast::ExprOrSpread]) {
        if self.names.may_be(callee) {
            let by_name = match crate::dynamic_code::peel(callee) {
                ast::Expr::Ident(name) => match name.sym.as_ref() {
                    "eval" => true,
                    "Function" => {
                        !self.names.own_function && args.iter().all(|arg| arg.spread.is_none())
                    }
                    _ => false,
                },
                _ => false,
            };
            if !by_name {
                self.texts(callee, args, 0);
            }
            return;
        }
        let ast::Expr::Member(member) = peel(callee) else {
            return;
        };
        let name = member_name(&member.prop);
        let name = name.as_deref().unwrap_or("");
        if self.names.may_be(&member.obj) {
            match name {
                "call" => self.texts(&member.obj, args, 1),
                "apply" => self.list(&member.obj, args, 1),
                _ => {}
            }
        } else if matches!(peel(&member.obj), ast::Expr::Ident(object) if object.sym == "Reflect") {
            let at = match name {
                "apply" => 2,
                "construct" => 1,
                _ => return,
            };
            let target = args.first().map(|target| target.expr.clone());
            if let Some(target) = target.filter(|target| self.names.may_be(target)) {
                self.list(&target, args, at);
            }
        }
    }
}

impl VisitMut for Marks {
    fn visit_mut_call_expr(&mut self, call: &mut ast::CallExpr) {
        call.visit_mut_children_with(self);
        if let ast::Callee::Expr(callee) = &call.callee {
            self.call(callee, &mut call.args);
        }
    }
    fn visit_mut_opt_call(&mut self, call: &mut ast::OptCall) {
        call.visit_mut_children_with(self);
        self.call(&call.callee, &mut call.args);
    }
    fn visit_mut_new_expr(&mut self, new: &mut ast::NewExpr) {
        new.visit_mut_children_with(self);
        if let Some(args) = &mut new.args {
            self.call(&new.callee, args);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marks(source: &str) -> usize {
        let source = format!("const s = process.argv[2];\n{source};");
        let module = perry_parser::parse_typescript(&source, "m.cjs").unwrap();
        mark(&module).map_or(0, |marked| {
            let lowered = crate::lower_module(&marked, "m", "m.cjs").unwrap();
            format!("{lowered:?}").matches("\"js_text_mark\"").count()
        })
    }

    #[test]
    fn a_computed_text_given_to_a_value_is_marked() {
        for source in [
            "(0, eval)(s)",
            "globalThis.eval(s)",
            "const e = eval; e(s)",
            "const F = Function; F(s)",
            "const F = Function; new F('a', s)",
            "let F; F = Function; new F(s)",
            "function f(F = Function) { return F(s); }",
            "function f(context) { var Function = context.Function; return Function('a', s); }",
            "const F = s ? Function : null; new F(s)",
            "Function(...s)",
            "new Function(...s)",
            "Function.call(null, 'a', s)",
            "Function.apply(null, s)",
            "Function.apply(null, ['a', s])",
            "Reflect.construct(Function, [s])",
            "Reflect.apply(Function, null, s)",
            "(async () => {}).constructor(s)",
            "const A = Object.getPrototypeOf(async function () {}).constructor; new A(s)",
            "const { constructor: F } = () => {}; F(s)",
            "const { constructor } = () => {}; constructor(s)",
        ] {
            assert_eq!(marks(source), 1, "{source}");
        }
    }

    #[test]
    fn a_direct_call_a_constant_text_and_another_function_are_not_marked() {
        for source in [
            "eval(s)",
            "Function(s)",
            "new Function('a', s)",
            "const F = Function; F('return 1')",
            "Function.apply(null, ['a', 'return a'])",
            "console.log(s)",
            "Math.max.apply(null, s)",
            "Reflect.construct(Date, [s])",
        ] {
            assert_eq!(marks(source), 0, "{source}");
        }
    }

    /// The driver marks what `static_dynamic_code::specialize` gives, which
    /// writes out the texts that a call with constants makes.
    #[test]
    fn a_text_that_the_build_can_write_out_is_not_marked() {
        let source = "const F = Function;
            const make = function (code) { try { return F('return (' + code + ').constructor;')(); } catch (e) {} };
            make('async function () {}');";
        let module = perry_parser::parse_typescript(source, "m.cjs").unwrap();
        assert!(mark(&module).is_some());
        let specialized = crate::static_dynamic_code::specialize(&module).unwrap();
        assert!(mark(&specialized).is_none());
    }

    /// The mark reads the callee a second time, so one with an effect gets none.
    #[test]
    fn a_callee_that_does_something_is_not_marked() {
        assert_eq!(
            marks("function f() { return Function; } f().constructor(s)"),
            0
        );
    }
}
