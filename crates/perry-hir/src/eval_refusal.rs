//! `perry.eval = "error"`: every place of a module that hands a text to the
//! interpreter through `eval` or a `Function` constructor.
//!
//! [`scan`] works on resolved names, so a program's own `eval` or `Function` is
//! none and an alias is followed to its binding. A text that is not constant is
//! refused there. Whether a constant one is compiled is known only when the
//! call is lowered: `eval_classifier::check_site` refuses the ones spelled
//! `eval` / `Function`, and the ones under another spelling wait in `PENDING`
//! until a fold reports them with [`compiled`].
//!
//! The setting is a check of the source, no sandbox: a constructor reached
//! through a value whose origin is not in the module, `node:vm` and the like
//! are listed in `docs/src/language/limitations.md`.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashSet};

use swc_common::{Mark, Span};
use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitWith};

use crate::deferral::DeferredRefusal;
use crate::eval_classifier::{const_string_of, eval_strict_mode};
use crate::patched_builtins::peel;

/// What to do about a refusal, printed once for all of them.
pub const HOW_TO_ALLOW: &str = "To allow it, take `perry.eval = \"error\"` (or `perry.strict`) \
     out of package.json or perry.toml, or set PERRY_ALLOW_EVAL=1 for one build.";

thread_local! {
    static REFUSED: RefCell<Vec<DeferredRefusal>> = const { RefCell::new(Vec::new()) };
    /// Lines that the CommonJS wrapper puts before the module's own text.
    static WRAPPER_LINES: Cell<usize> = const { Cell::new(0) };
    static PENDING: RefCell<BTreeMap<u32, DeferredRefusal>> = const { RefCell::new(BTreeMap::new()) };
    /// The constant texts met by the running [`texts`].
    static CONSTANT: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
}

/// The program texts that a module runs.
pub(crate) struct Texts {
    pub(crate) constant: Vec<String>,
    /// One more is known only at run time.
    pub(crate) computed: bool,
}

/// The texts of `module`, whatever the setting is. Leaves the refusals alone.
pub(crate) fn texts(module: &ast::Module) -> Texts {
    let refused = REFUSED.with(RefCell::take);
    let pending = PENDING.with(RefCell::take);
    CONSTANT.with(|constant| constant.replace(Some(Vec::new())));
    scan_module(module, "", None, HashSet::new());
    PENDING.with(|kept| kept.replace(pending));
    Texts {
        constant: CONSTANT.with(RefCell::take).unwrap_or_default(),
        computed: !REFUSED.with(|kept| kept.replace(refused)).is_empty(),
    }
}

fn refusal(what: &str, path: &str, span: Span) -> DeferredRefusal {
    let line = crate::ir::current_module_line_at(span.lo.0)
        .and_then(|line| line.checked_sub(WRAPPER_LINES.get()));
    let location = match line {
        Some(line) if line > 0 => format!("{path}:{line}"),
        _ => path.to_string(),
    };
    DeferredRefusal {
        module: String::new(),
        line: None,
        message: format!(
            "{location}: {what} is refused at compile time, because it runs a text that Perry \
             does not have or cannot compile."
        ),
        hint: Some(HOW_TO_ALLOW),
    }
}

pub(crate) fn refuse(what: &str, path: &str, span: Span) {
    let refusal = refusal(what, path, span);
    REFUSED.with(|refused| {
        let mut refused = refused.borrow_mut();
        // Lowering meets again a call with a constant body and unknown names.
        if !refused.contains(&refusal) {
            refused.push(refusal);
        }
    });
}

/// The constant text of the call at `span` became program code.
pub(crate) fn compiled(span: Span) {
    PENDING.with(|pending| pending.borrow_mut().remove(&span.lo.0));
}

/// The refusals since the last call, for the module just lowered.
pub fn take() -> Vec<DeferredRefusal> {
    let mut refused = REFUSED.with(RefCell::take);
    refused.extend(PENDING.with(RefCell::take).into_values());
    refused
}

/// Record the places of `module` that strict mode refuses. `wrapper_lines` are
/// the lines before the module's own text in the source that was parsed.
pub fn scan(module: &ast::Module, path: &str, wrapper_lines: u32) {
    take();
    WRAPPER_LINES.set(wrapper_lines as usize);
    if eval_strict_mode() {
        scan_module(module, path, None, HashSet::new());
    }
}

fn scan_module(
    module: &ast::Module,
    path: &str,
    inside: Option<Span>,
    outer: HashSet<(String, Kind)>,
) {
    crate::realm_reach::with_resolved(module, |module, unresolved| {
        let mut names = Names {
            unresolved,
            outer,
            kinds: HashSet::new(),
        };
        loop {
            let before = names.kinds.len();
            module.visit_with(&mut names);
            if names.kinds.len() == before {
                break;
            }
        }
        module.visit_with(&mut Sites {
            names: &names,
            path,
            inside,
            extends_function: false,
        });
    });
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Kind {
    Eval,
    /// `Function`, or the constructor of async or generator functions.
    Function,
    Global,
    /// A function whose `constructor` is therefore a [`Kind::Function`].
    Callable,
}

/// What each binding of the module can hold. A binding written more than once
/// can have several kinds.
struct Names {
    unresolved: Mark,
    /// For the text of a direct `eval`: the bindings around the call, by name.
    outer: HashSet<(String, Kind)>,
    kinds: HashSet<(ast::Id, Kind)>,
}

const KINDS: [Kind; 4] = [Kind::Eval, Kind::Function, Kind::Global, Kind::Callable];

fn member_name(prop: &ast::MemberProp) -> Option<String> {
    match prop {
        ast::MemberProp::Ident(name) => Some(name.sym.to_string()),
        ast::MemberProp::Computed(name) => const_string_of(&name.expr),
        ast::MemberProp::PrivateName(_) => None,
    }
}

fn global_kind(name: &str) -> Option<Kind> {
    match name {
        "eval" => Some(Kind::Eval),
        "Function" => Some(Kind::Function),
        _ => crate::dynamic_code::is_global_object_name(name).then_some(Kind::Global),
    }
}

/// The text of `eval("this")` or `Function("return this")`.
fn returns_global(text: Option<&str>) -> bool {
    text.is_some_and(|text| {
        let text = text.trim().trim_end_matches(';').trim_end();
        matches!(text, "this" | "return this")
    })
}

impl Names {
    fn visible(&self) -> HashSet<(String, Kind)> {
        let own = self
            .kinds
            .iter()
            .map(|(id, kind)| (id.0.to_string(), *kind));
        own.chain(self.outer.iter().cloned()).collect()
    }

    fn is_unresolved(&self, ident: &ast::Ident, name: &str) -> bool {
        ident.sym.as_ref() == name && ident.ctxt.outer() == self.unresolved
    }

    fn is(&self, expr: &ast::Expr, kind: Kind) -> bool {
        match peel(expr) {
            ast::Expr::Ident(ident) => {
                (ident.ctxt.outer() == self.unresolved
                    && (global_kind(&ident.sym) == Some(kind)
                        || self.outer.contains(&(ident.sym.to_string(), kind))))
                    || self.kinds.contains(&(ident.to_id(), kind))
            }
            ast::Expr::Fn(_) | ast::Expr::Arrow(_) => kind == Kind::Callable,
            ast::Expr::Class(class) => {
                kind == Kind::Callable || kind == Kind::Function && self.forwards(&class.class)
            }
            ast::Expr::Member(member) => self.member_is(&member.obj, &member.prop, kind),
            ast::Expr::OptChain(chain) => match chain.base.as_ref() {
                ast::OptChainBase::Member(member) => {
                    self.member_is(&member.obj, &member.prop, kind)
                }
                ast::OptChainBase::Call(_) => false,
            },
            ast::Expr::Seq(seq) => seq.exprs.last().is_some_and(|last| self.is(last, kind)),
            ast::Expr::Assign(assign) => self.is(&assign.right, kind),
            ast::Expr::Cond(cond) => self.is(&cond.cons, kind) || self.is(&cond.alt, kind),
            ast::Expr::Bin(bin) => match bin.op {
                ast::BinaryOp::LogicalAnd => self.is(&bin.right, kind),
                ast::BinaryOp::LogicalOr | ast::BinaryOp::NullishCoalescing => {
                    self.is(&bin.left, kind) || self.is(&bin.right, kind)
                }
                _ => false,
            },
            ast::Expr::Call(call) => self.call_is(call, kind),
            _ => false,
        }
    }

    fn member_is(&self, object: &ast::Expr, prop: &ast::MemberProp, kind: Kind) -> bool {
        let Some(name) = member_name(prop) else {
            return false;
        };
        let function = || self.is(object, Kind::Callable) || self.is(object, Kind::Function);
        match name.as_str() {
            "constructor" if kind == Kind::Function => function() || self.is(object, Kind::Eval),
            "__proto__" => kind == Kind::Callable && function(),
            "prototype" => kind == Kind::Callable && self.is(object, Kind::Function),
            name => global_kind(name) == Some(kind) && self.is(object, Kind::Global),
        }
    }

    fn call_is(&self, call: &ast::CallExpr, kind: Kind) -> bool {
        let ast::Callee::Expr(callee) = &call.callee else {
            return false;
        };
        let text = |args: &[ast::ExprOrSpread]| args.last().and_then(|a| const_string_of(&a.expr));
        match peel(callee) {
            // `Object.getPrototypeOf(async function () {})`.
            ast::Expr::Member(member)
                if matches!(peel(&member.obj), ast::Expr::Ident(object)
                    if self.is_unresolved(object, "Object") || self.is_unresolved(object, "Reflect"))
                    && member_name(&member.prop).as_deref() == Some("getPrototypeOf") =>
            {
                let of = call.args.first().map(|a| a.expr.as_ref());
                kind == Kind::Callable && of.is_some_and(|of| self.is(of, Kind::Callable))
            }
            // `Function("return this")()`.
            ast::Expr::Call(inner) => {
                kind == Kind::Global
                    && matches!(&inner.callee, ast::Callee::Expr(maker)
                        if self.is(maker, Kind::Function))
                    && returns_global(text(&inner.args).as_deref())
            }
            callee => {
                kind == Kind::Global
                    && self.is(callee, Kind::Eval)
                    && returns_global(text(&call.args).as_deref())
            }
        }
    }

    /// Does `new` of this class hand its arguments to `Function`?
    fn forwards(&self, class: &ast::Class) -> bool {
        let explicit =
            |member: &ast::ClassMember| matches!(member, ast::ClassMember::Constructor(_));
        !class.body.iter().any(explicit)
            && class
                .super_class
                .as_ref()
                .is_some_and(|parent| self.is(parent, Kind::Function))
    }

    fn bind(&mut self, target: &ast::Pat, value: &ast::Expr) {
        match target {
            ast::Pat::Ident(name) => {
                for kind in KINDS {
                    if self.is(value, kind) {
                        self.kinds.insert((name.to_id(), kind));
                    }
                }
            }
            ast::Pat::Object(object) if self.is(value, Kind::Global) => {
                for prop in &object.props {
                    let (name, target) = match prop {
                        ast::ObjectPatProp::KeyValue(kv) => match (&kv.key, kv.value.as_ref()) {
                            (ast::PropName::Ident(key), ast::Pat::Ident(target)) => {
                                (key.sym.to_string(), target.to_id())
                            }
                            _ => continue,
                        },
                        ast::ObjectPatProp::Assign(name) => {
                            (name.key.sym.to_string(), name.key.to_id())
                        }
                        ast::ObjectPatProp::Rest(_) => continue,
                    };
                    if let Some(kind) = global_kind(&name) {
                        self.kinds.insert((target, kind));
                    }
                }
            }
            _ => {}
        }
    }
}

impl Visit for Names {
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
        match &assign.left {
            ast::AssignTarget::Simple(ast::SimpleAssignTarget::Ident(name)) => {
                self.bind(&ast::Pat::Ident(name.clone()), &assign.right)
            }
            ast::AssignTarget::Pat(ast::AssignTargetPat::Object(object)) => {
                self.bind(&ast::Pat::Object(object.clone()), &assign.right)
            }
            _ => {}
        }
        assign.visit_children_with(self);
    }
    fn visit_fn_decl(&mut self, function: &ast::FnDecl) {
        self.kinds.insert((function.ident.to_id(), Kind::Callable));
        function.visit_children_with(self);
    }
    fn visit_class_decl(&mut self, class: &ast::ClassDecl) {
        self.kinds.insert((class.ident.to_id(), Kind::Callable));
        if self.forwards(&class.class) {
            self.kinds.insert((class.ident.to_id(), Kind::Function));
        }
        class.visit_children_with(self);
    }
}

struct Sites<'a> {
    names: &'a Names,
    path: &'a str,
    /// The call whose constant text is being scanned: the place to name.
    inside: Option<Span>,
    /// In a class that extends `Function`, where `super(text)` is a call of it.
    extends_function: bool,
}

/// The elements of an array literal argument, as the call receives them.
fn listed(arg: Option<&ast::ExprOrSpread>) -> Option<Vec<ast::ExprOrSpread>> {
    match arg.filter(|arg| arg.spread.is_none()) {
        None => arg.is_none().then(Vec::new),
        Some(arg) => match peel(&arg.expr) {
            ast::Expr::Array(array) => array.elems.iter().cloned().collect(),
            _ => None,
        },
    }
}

impl Sites<'_> {
    fn evaluator(&self, expr: &ast::Expr) -> Option<Kind> {
        [Kind::Eval, Kind::Function]
            .into_iter()
            .find(|&kind| self.names.is(expr, kind))
    }

    /// A call of `kind` with `args` (`None`: a list made at run time).
    /// `by_name` is a call spelled `eval` or `Function`.
    fn text(
        &self,
        kind: Kind,
        what: &str,
        args: Option<&[ast::ExprOrSpread]>,
        by_name: bool,
        span: Span,
    ) {
        if args.is_some_and(<[_]>::is_empty) {
            return;
        }
        let eval = kind == Kind::Eval;
        let constant = args.and_then(|args| {
            crate::dynamic_code::constant_source(if eval { &args[..1] } else { args }, eval)
        });
        match constant {
            Some(source) => self.constant_text(kind, what, source, by_name, span),
            None => refuse(what, self.path, self.inside.unwrap_or(span)),
        }
    }

    fn constant_text(&self, kind: Kind, what: &str, source: String, by_name: bool, span: Span) {
        let place = self.inside.unwrap_or(span);
        CONSTANT.with(|constant| {
            if let Some(constant) = constant.borrow_mut().as_mut() {
                constant.push(source.clone());
            }
        });
        let refusals = || REFUSED.with(|refused| refused.borrow().len());
        let before = refusals();
        if let Ok(body) = perry_parser::parse_typescript(&source, "<constant text>.cjs") {
            let outer = if kind == Kind::Eval && by_name {
                self.names.visible()
            } else {
                HashSet::new()
            };
            scan_module(&body, self.path, Some(place), outer);
        }
        if by_name || refusals() != before {
            return;
        }
        if CONSTANT.with(|constant| constant.borrow().is_some()) {
            return;
        }
        if self.inside.is_some() {
            return refuse(what, self.path, place);
        }
        PENDING.with(|pending| {
            let refusal = refusal(what, self.path, span);
            pending.borrow_mut().insert(span.lo.0, refusal);
        });
    }

    /// `value.constructor("text")`, where `value` may be a function: [`texts`]
    /// lists a constant text, and nothing is refused.
    fn constructor(&self, callee: &ast::Expr, args: &[ast::ExprOrSpread], span: Span) {
        let member = match peel(callee) {
            ast::Expr::Member(member) => member,
            ast::Expr::OptChain(chain) => match chain.base.as_ref() {
                ast::OptChainBase::Member(member) => member,
                ast::OptChainBase::Call(_) => return,
            },
            _ => return,
        };
        let listing = CONSTANT.with(|constant| constant.borrow().is_some());
        if listing
            && member_name(&member.prop).as_deref() == Some("constructor")
            && !args.is_empty()
            && let Some(source) = crate::dynamic_code::constant_source(args, false)
        {
            self.constant_text(Kind::Function, "`constructor(...)`", source, false, span);
        }
    }

    fn call(&self, callee: &ast::Expr, args: &[ast::ExprOrSpread], span: Span) {
        if let Some(kind) = self.evaluator(callee) {
            let by_name = |name| {
                matches!(crate::dynamic_code::peel(callee), ast::Expr::Ident(ident)
                    if self.names.is_unresolved(ident, name))
            };
            let (what, by_name) = match kind {
                Kind::Eval => ("`eval(...)`", by_name("eval")),
                _ => ("`Function(...)`", by_name("Function")),
            };
            return self.text(kind, what, Some(args), by_name, span);
        }
        self.constructor(callee, args, span);
        let ast::Expr::Member(member) = peel(callee) else {
            return;
        };
        let name = member_name(&member.prop);
        let name = name.as_deref().unwrap_or("");
        let object = peel(&member.obj);
        if let Some(kind) = self.evaluator(object) {
            let what = match kind {
                Kind::Eval => format!("`eval.{name}(...)`"),
                _ => format!("`Function.{name}(...)`"),
            };
            match name {
                "call" => self.text(kind, &what, args.get(1..).or(Some(&[])), false, span),
                "apply" => self.text(kind, &what, listed(args.get(1)).as_deref(), false, span),
                "bind" => self.text(kind, &what, None, false, span),
                _ => {}
            }
        } else if matches!(object, ast::Expr::Ident(object)
            if self.names.is_unresolved(object, "Reflect"))
        {
            let list = match name {
                "apply" => args.get(2),
                "construct" => args.get(1),
                _ => return,
            };
            if let Some(kind) = args.first().and_then(|target| self.evaluator(&target.expr)) {
                let what = format!("`Reflect.{name}(...)`");
                self.text(kind, &what, listed(list).as_deref(), false, span);
            }
        }
    }
}

impl Visit for Sites<'_> {
    fn visit_call_expr(&mut self, call: &ast::CallExpr) {
        match &call.callee {
            ast::Callee::Expr(callee) => self.call(callee, &call.args, call.span),
            ast::Callee::Super(_) if self.extends_function => self.text(
                Kind::Function,
                "`super(...)` of `Function`",
                Some(&call.args),
                false,
                call.span,
            ),
            _ => {}
        }
        call.visit_children_with(self);
    }
    fn visit_opt_call(&mut self, call: &ast::OptCall) {
        self.call(&call.callee, &call.args, call.span);
        call.visit_children_with(self);
    }
    fn visit_new_expr(&mut self, new: &ast::NewExpr) {
        if self.names.is(&new.callee, Kind::Function) {
            let by_name = matches!(new.callee.as_ref(), ast::Expr::Ident(ident)
                if self.names.is_unresolved(ident, "Function"));
            let args = new.args.as_deref().unwrap_or(&[]);
            self.text(
                Kind::Function,
                "`new Function(...)`",
                Some(args),
                by_name,
                new.span,
            );
        } else {
            self.constructor(&new.callee, new.args.as_deref().unwrap_or(&[]), new.span);
        }
        new.visit_children_with(self);
    }
    fn visit_tagged_tpl(&mut self, tagged: &ast::TaggedTpl) {
        if self.names.is(&tagged.tag, Kind::Function) {
            self.text(
                Kind::Function,
                "`Function` as a tag",
                None,
                false,
                tagged.span,
            );
        }
        tagged.visit_children_with(self);
    }
    fn visit_class(&mut self, class: &ast::Class) {
        let parent = class.super_class.as_ref();
        let extends = parent.is_some_and(|parent| self.names.is(parent, Kind::Function));
        let outer = std::mem::replace(&mut self.extends_function, extends);
        class.visit_children_with(self);
        self.extends_function = outer;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The places strict mode refuses in `source`, after lowering it.
    fn refused(source: &str) -> Vec<String> {
        let path = "m.cjs";
        crate::ir::set_current_module_source(source.to_string());
        crate::eval_classifier::set_eval_strict_mode(true);
        let module = perry_parser::parse_typescript(source, path).unwrap();
        scan(&module, path, 0);
        let lowered = crate::lower_module(&module, "m", path);
        crate::eval_classifier::set_eval_strict_mode(false);
        crate::ir::clear_current_module_source();
        lowered.unwrap();
        take().into_iter().map(|refusal| refusal.message).collect()
    }

    #[test]
    fn a_text_known_only_at_run_time_is_refused_in_every_spelling() {
        for source in [
            "eval(s)",
            "eval?.(s)",
            "(0, eval)(s)",
            "const e = eval; e(s)",
            "let e; e = eval; e(s)",
            "globalThis.eval(s)",
            "globalThis['eval'](s)",
            "const { eval: e } = globalThis; e(s)",
            "const g = typeof window === 'undefined' ? globalThis : window; g.eval(s)",
            "eval.call(null, s)",
            "eval.bind(null)",
            "Reflect.apply(eval, null, [s])",
            "Function(s)",
            "Function('a', s)",
            "Function(p, 'return 1')",
            "Function(...s)",
            "new Function(s)",
            "const F = Function; new F(s)",
            "function f(F = Function) { return F(s); }",
            "Function.apply(null, s)",
            "Function.call(null, 'a', s)",
            "Reflect.construct(Function, [s])",
            "const root = Function('return this')(); root.Function(s)",
            "(function () {}).constructor(s)",
            "new (async () => {}).constructor(s)",
            "function f() {} f.constructor(s)",
            "const A = Object.getPrototypeOf(async function () {}).constructor; new A(s)",
            "Function.prototype.constructor(s)",
            "class X extends Function {} new X(s)",
            "class X extends Function { constructor(t) { super(t); } } new X(s)",
            "Function('s', 'return eval(s)')",
            "Function.call(null, 's', 'return eval(s)')",
            "const e = eval; eval('e(s)')",
            "const F = Function; eval(\"eval('new F(s)')\")",
            "Function.apply(null, ['s', 'return eval(s)'])",
            "Reflect.construct(Function, ['s', 'return eval(s)'])",
            "const F = Function; new F('s', 'return eval(s)')",
            "(async () => {}).constructor('s', 'return eval(s)')",
            "Function.call(null, 's', 'return Function.call(null, \"t\", \"return eval(t)\")')",
        ] {
            let text = format!("const s = process.argv[2], p = s;\n{source};");
            let found = refused(&text);
            assert_eq!(found.len(), 1, "{source}: {found:?}");
            assert!(found[0].starts_with("m.cjs:2: "), "{source}: {found:?}");
        }
    }

    #[test]
    fn a_constant_text_perry_compiles_and_other_names_are_not_refused() {
        for source in [
            "Function('return this')()",
            "new Function('a', 'b', 'return a + b')",
            "eval('1 + 1')",
            "(0, eval)('this')",
            "Function.call(null, 'return 1')",
            "Function.apply(null, ['a', 'return a'])",
            "const A = (async function () {}).constructor; A('return 1')",
            "eval(); Function(); new Function()",
            "redis.eval(s)",
            "function f(eval, Function) { eval(s); return new Function(s); }",
            "{ const eval = (x) => x; eval(s); }",
            "class C { m() { return this.constructor(s); } }",
            "const t = { f: Function, e: eval }",
            "Function.prototype.call.call(redis, s)",
            "s instanceof Function",
        ] {
            let text = format!("const s = process.argv[2], redis = {{ eval() {{}} }};\n{source};");
            assert_eq!(refused(&text), [""; 0], "{source}");
        }
    }

    #[test]
    fn a_constant_text_left_to_the_interpreter_is_refused() {
        for source in ["const F = Function; F('return 1');", "(0, eval)('1 + 1');"] {
            assert_eq!(refused(source).len(), 1, "{source}");
        }
    }

    #[test]
    fn without_the_setting_nothing_is_recorded() {
        crate::eval_classifier::set_eval_strict_mode(false);
        let module = perry_parser::parse_typescript("eval(s)", "m.cjs").unwrap();
        scan(&module, "m.cjs", 0);
        assert!(take().is_empty());
    }
}
