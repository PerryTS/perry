//! The top level of a CommonJS source, read from its parsed statements: the
//! bindings, classes and functions that become locals of the wrapper's
//! factory, and which statement reads or writes which of them. The class hoist
//! (`hoist_classes`) moves a class out of the factory only when everything it
//! reads means the same there, so a binding or a read missing here severs a
//! class from its binding (`ReferenceError`).
use std::collections::HashSet;
use std::ops::Range;
use std::path::Path;
use swc_common::{GLOBALS, Globals, Mark, Span, SyntaxContext};
use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitMutWith, VisitWith};

/// A class declaration. All ranges are byte offsets in the source.
pub(super) struct ClassDecl {
    pub name: String,
    pub range: Range<usize>,
    /// `extends <Name>` of a bare name.
    pub parent: Option<String>,
    /// Evaluating the declaration runs no code of the module and reads nothing
    /// another statement can change, so it may run before the statements above
    /// it: every static field, computed key and parent is [`Fixed`].
    pub fixed: bool,
}

pub(super) struct FunctionDecl {
    pub name: String,
    pub range: Range<usize>,
}

pub(super) struct Binding {
    pub name: String,
    pub at: usize,
}

impl Binding {
    fn of(id: &ast::Ident) -> Self {
        Self {
            name: id.sym.to_string(),
            at: range(id.span).start,
        }
    }
}

/// `const name = <literal>`: a primitive the source text fixes, so a copy of
/// the declaration is the same value.
pub(super) struct LiteralConst {
    pub name: String,
    pub start: usize,
    /// The value as JavaScript source.
    pub literal: String,
}

/// The statement `module.exports = class Name? { .. }`.
pub(super) struct DefaultClass {
    pub name: Option<String>,
    pub statement: Range<usize>,
    pub class: Range<usize>,
    /// Past the name, or past `class` when there is none.
    pub after_name: usize,
}

/// One use of a name that no scope inside the statement binds.
struct Use {
    name: String,
    at: usize,
    kind: UseKind,
}

#[derive(Clone, Copy, PartialEq)]
enum UseKind {
    /// The callee of a call or of `new`.
    Call,
    Value,
    Write,
}

#[derive(Default)]
pub(super) struct TopLevel {
    pub classes: Vec<ClassDecl>,
    /// The function declarations with a body and a name of their own.
    pub functions: Vec<FunctionDecl>,
    /// Every other name the factory binds: `let`, `const`, `using`, `var` at
    /// any block depth, a function in a block (Annex B.3.2), and a function
    /// declared twice.
    pub bindings: Vec<Binding>,
    /// The members of `bindings` a literal `const` binds.
    pub literals: Vec<LiteralConst>,
    pub default_class: Option<DefaultClass>,
    /// How many top-level statements assign `module.exports`.
    pub default_writes: usize,
    /// Sorted by position.
    uses: Vec<Use>,
    function_names: HashSet<String>,
    /// The classes whose construction only fills in the new object
    /// ([`Fixed::construction`]).
    inert_classes: HashSet<String>,
    /// A `with` statement or a use of `eval`: the source text does not decide
    /// which binding a name means.
    dynamic: bool,
}

impl TopLevel {
    /// `None` when the source does not parse: nothing is known about it, so
    /// nothing may leave its factory. Only a module with a class asks, so any
    /// other source is not parsed.
    pub(super) fn of(source: &str, path: &Path) -> Option<Self> {
        if !source.contains("class") {
            return Some(Self::default());
        }
        let filename = super::analysis_filename(path, "toplevel");
        let mut module =
            perry_parser::parse_typescript_with_warnings(source, &filename, &mut Vec::new())
                .ok()?;
        let mut top = Self::default();
        for item in &module.body {
            match item {
                ast::ModuleItem::Stmt(ast::Stmt::Decl(decl)) => top.declaration(source, decl),
                ast::ModuleItem::Stmt(ast::Stmt::Expr(statement)) => {
                    top.default_write(source, statement)
                }
                other => top.nested(other),
            }
        }
        GLOBALS.set(&Globals::new(), || {
            let (unresolved, top_level) = (Mark::new(), Mark::new());
            module.visit_mut_with(&mut swc_ecma_transforms_base::resolver(
                unresolved,
                top_level,
                filename.ends_with("ts") || filename.ends_with("tsx"),
            ));
            let mut found = Uses {
                free: [unresolved, top_level].map(|m| SyntaxContext::empty().apply_mark(m)),
                declares: false,
                top: &mut top,
            };
            module.visit_with(&mut found);
        });
        top.uses.sort_by_key(|u| u.at);
        top.dynamic |= top.uses.iter().any(|u| u.name == "eval");
        let written: HashSet<String> = top.written().map(str::to_string).collect();
        top.literals.retain(|l| !written.contains(&l.name));
        if top.dynamic {
            top.literals.clear();
        }
        Some(top)
    }

    /// Every class declared at the top level, hoistable or not.
    pub(super) fn declares_class(&self, name: &str) -> bool {
        self.classes.iter().any(|class| class.name == name)
    }

    /// Does the factory bind `name`?
    pub(super) fn binds(&self, name: &str) -> bool {
        self.declares_class(name)
            || self.function_names.contains(name)
            || self.bindings.iter().any(|binding| binding.name == name)
    }

    /// Does any statement use `name` for something it does not bind itself?
    pub(super) fn uses_name(&self, name: &str) -> bool {
        self.uses.iter().any(|u| u.name == name)
    }

    /// The names that code in `range` takes from outside itself.
    pub(super) fn reads(&self, range: &Range<usize>) -> impl Iterator<Item = &str> {
        let from = self.uses.partition_point(|u| u.at < range.start);
        let to = self.uses.partition_point(|u| u.at < range.end);
        self.uses[from..to].iter().map(|u| u.name.as_str())
    }

    /// The names a statement assigns, their declarations aside.
    pub(super) fn written(&self) -> impl Iterator<Item = &str> {
        self.named(|kind| kind == UseKind::Write)
    }

    /// The names used for anything but a call: a copy of such a function would
    /// not be the function the rest of the module sees (`helper.cache = ..`,
    /// `const f = helper`).
    pub(super) fn not_only_called(&self) -> impl Iterator<Item = &str> {
        self.named(|kind| kind != UseKind::Call)
    }

    fn named(&self, of: impl Fn(UseKind) -> bool) -> impl Iterator<Item = &str> {
        self.uses
            .iter()
            .filter(move |u| of(u.kind))
            .map(|u| u.name.as_str())
    }

    /// The names a statement binds in the factory from inside a block.
    fn nested(&mut self, node: &impl VisitWith<Bindings>) {
        let mut found = Bindings::default();
        node.visit_with(&mut found);
        self.bindings.append(&mut found.names);
    }

    fn pattern(&mut self, pattern: &ast::Pat) {
        let mut found = Bindings {
            binding: true,
            ..Default::default()
        };
        pattern.visit_with(&mut found);
        self.bindings.append(&mut found.names);
    }

    fn declaration(&mut self, source: &str, decl: &ast::Decl) {
        match decl {
            ast::Decl::Class(class) => self.class(source, class),
            ast::Decl::Fn(function) => self.function(source, function),
            ast::Decl::Var(vars) => {
                for declarator in &vars.decls {
                    // The initializer cannot bind a name of the factory.
                    self.pattern(&declarator.name);
                    if vars.kind == ast::VarDeclKind::Const {
                        self.literal(source, declarator);
                    }
                }
            }
            ast::Decl::Using(using) => using.decls.iter().for_each(|d| self.pattern(&d.name)),
            ast::Decl::TsEnum(e) => self.bindings.push(Binding::of(&e.id)),
            ast::Decl::TsModule(m) => {
                if let ast::TsModuleName::Ident(id) = &m.id {
                    self.bindings.push(Binding::of(id));
                }
            }
            ast::Decl::TsInterface(_) | ast::Decl::TsTypeAlias(_) => {}
        }
    }

    fn default_write(&mut self, source: &str, statement: &ast::ExprStmt) {
        let ast::Expr::Assign(assign) = statement.expr.as_ref() else {
            return;
        };
        let ast::AssignTarget::Simple(ast::SimpleAssignTarget::Member(target)) = &assign.left
        else {
            return;
        };
        let key = match &target.prop {
            ast::MemberProp::Ident(key) => key.sym == *"exports",
            ast::MemberProp::Computed(key) => {
                matches!(key.expr.as_ref(), ast::Expr::Lit(ast::Lit::Str(s)) if s.value == *"exports")
            }
            ast::MemberProp::PrivateName(_) => false,
        };
        if !key || !target.obj.is_ident_ref_to("module") {
            return;
        }
        self.default_writes += 1;
        let ast::Expr::Class(class) = assign.right.as_ref() else {
            return;
        };
        let text_range = range(class.class.span);
        if assign.op != ast::AssignOp::Assign
            || !(source.get(text_range.clone())).is_some_and(|text| text.starts_with("class"))
        {
            return;
        }
        let after_name = match &class.ident {
            Some(name) => range(name.span).end,
            None => text_range.start + "class".len(),
        };
        self.default_class = Some(DefaultClass {
            name: class.ident.as_ref().map(|name| name.sym.to_string()),
            statement: range(statement.span),
            class: text_range,
            after_name,
        });
    }

    fn class(&mut self, source: &str, decl: &ast::ClassDecl) {
        let name = decl.ident.sym.to_string();
        let range = range(decl.class.span);
        // `abstract class` and a decorated class start with another token.
        let plain = source
            .get(range.clone())
            .is_some_and(|text| text.starts_with("class") && text.ends_with('}'));
        if !plain {
            self.bindings.push(Binding::of(&decl.ident));
        }
        let parent = match decl.class.super_class.as_deref() {
            Some(ast::Expr::Ident(parent)) => Some(parent.sym.to_string()),
            _ => None,
        };
        if Fixed(self).construction(&decl.class) {
            self.inert_classes.insert(name.clone());
        }
        let fixed = Fixed(self).class(&decl.class);
        self.classes.push(ClassDecl {
            name,
            range,
            parent,
            fixed,
        });
    }

    fn function(&mut self, source: &str, decl: &ast::FnDecl) {
        let name = decl.ident.sym.to_string();
        let range = range(decl.function.span);
        let text = source.get(range.clone()).unwrap_or_default();
        // The last of two declarations is the binding's value, and a copy of
        // either one would have to name it: the name stays a local.
        let twice = !self.function_names.insert(name.clone());
        let whole = decl.function.body.is_some()
            && (text.starts_with("function") || text.starts_with("async"))
            && text.ends_with('}');
        if twice || !whole {
            self.bindings.push(Binding::of(&decl.ident));
            return;
        }
        self.functions.push(FunctionDecl { name, range });
    }

    fn literal(&mut self, source: &str, declarator: &ast::VarDeclarator) {
        let (ast::Pat::Ident(name), Some(init)) = (&declarator.name, &declarator.init) else {
            return;
        };
        let undefined = || !self.bindings.iter().any(|b| b.name == "undefined");
        let literal = match init.as_ref() {
            ast::Expr::Lit(ast::Lit::Str(text)) => source
                .get(range(text.span))
                // An octal escape is an error in the module scope's strict code.
                .filter(|text| !has_octal_escape(text))
                .map(str::to_string),
            ast::Expr::Lit(ast::Lit::Bool(b)) => Some(b.value.to_string()),
            ast::Expr::Lit(ast::Lit::Null(_)) => Some("null".to_string()),
            ast::Expr::Ident(id) if id.sym == *"undefined" && undefined() => {
                Some("undefined".to_string())
            }
            // `f64`'s `Display` is the shortest text that reads back as the
            // same value, and never an exponent JavaScript would not accept.
            init => self
                .number(init)
                .filter(|n| n.is_finite())
                .map(|n| n.to_string()),
        };
        if let Some(literal) = literal {
            self.literals.push(LiteralConst {
                name: name.id.sym.to_string(),
                start: range(declarator.span).start,
                literal,
            });
        }
    }

    /// Arithmetic of number literals and of literal consts before it, in IEEE
    /// doubles as JavaScript computes it (`%` is `fmod`, as Rust's `f64 %`).
    fn number(&self, e: &ast::Expr) -> Option<f64> {
        use ast::BinaryOp as Op;
        match e {
            ast::Expr::Lit(ast::Lit::Num(n)) => Some(n.value),
            ast::Expr::Paren(p) => self.number(&p.expr),
            ast::Expr::Ident(id) => {
                let known = self.literals.iter().find(|l| l.name == *id.sym)?;
                known.literal.parse().ok()
            }
            ast::Expr::Unary(u) => match u.op {
                ast::UnaryOp::Minus => Some(-self.number(&u.arg)?),
                ast::UnaryOp::Plus => self.number(&u.arg),
                _ => None,
            },
            ast::Expr::Bin(b) => {
                let (l, r) = (self.number(&b.left)?, self.number(&b.right)?);
                match b.op {
                    Op::Add => Some(l + r),
                    Op::Sub => Some(l - r),
                    Op::Mul => Some(l * r),
                    Op::Div => Some(l / r),
                    Op::Mod => Some(l % r),
                    _ => None,
                }
            }
            _ => None,
        }
    }
}

/// What evaluates to the same at the start of the module as at its place.
/// Classes and consts count only when `self.0` has them, which are those above
/// the class in question.
struct Fixed<'a>(&'a TopLevel);

impl Fixed<'_> {
    fn class(&self, class: &ast::Class) -> bool {
        let parent = match class.super_class.as_deref() {
            None => true,
            Some(ast::Expr::Ident(parent)) => {
                self.0.declares_class(&parent.sym)
                    || super::wrap::is_runtime_global_name(&parent.sym)
            }
            Some(_) => false,
        };
        parent && class.decorators.is_empty() && class.body.iter().all(|m| self.member(m))
    }

    /// Does `new` of the class with [`Fixed`] arguments run nothing but
    /// `this.name = <parameter or fixed value>`? A setter could run code.
    fn construction(&self, class: &ast::Class) -> bool {
        use ast::ClassMember as M;
        let fills = |body: &ast::FunctionBody, parameters: &[&str]| {
            body.stmts.iter().all(|statement| {
                let ast::Stmt::Expr(statement) = statement else {
                    return false;
                };
                let ast::Expr::Assign(a) = statement.expr.as_ref() else {
                    return false;
                };
                let own = matches!(&a.left,
                    ast::AssignTarget::Simple(ast::SimpleAssignTarget::Member(m))
                        if m.obj.is_this() && !m.prop.is_computed());
                let parameter =
                    |e: &ast::Expr| matches!(e, ast::Expr::Ident(id) if parameters.contains(&&*id.sym));
                a.op == ast::AssignOp::Assign && own && (parameter(&a.right) || self.value(&a.right))
            })
        };
        class.super_class.is_none()
            && class.body.iter().all(|member| match member {
                M::Constructor(c) => {
                    let names: Option<Vec<&str>> = (c.params.iter())
                        .map(|p| match p {
                            ast::ParamOrTsParamProp::Param(ast::Param {
                                pat: ast::Pat::Ident(name),
                                ..
                            }) => Some(&*name.id.sym),
                            _ => None,
                        })
                        .collect();
                    names.is_some_and(|names| c.body.as_ref().is_none_or(|b| fills(b, &names)))
                }
                M::Method(m) => m.kind != ast::MethodKind::Setter,
                M::PrivateMethod(m) => m.kind != ast::MethodKind::Setter,
                M::ClassProp(p) => p.is_static || self.initializer(p.value.as_deref()),
                M::PrivateProp(p) => p.is_static || self.initializer(p.value.as_deref()),
                M::AutoAccessor(_) => false,
                M::StaticBlock(_) | M::TsIndexSignature(_) | M::Empty(_) => true,
            })
    }

    fn member(&self, member: &ast::ClassMember) -> bool {
        use ast::ClassMember as M;
        match member {
            M::Constructor(_) | M::PrivateMethod(_) | M::TsIndexSignature(_) | M::Empty(_) => true,
            M::Method(m) => self.key(&m.key),
            M::ClassProp(p) => {
                self.key(&p.key) && (!p.is_static || self.initializer(p.value.as_deref()))
            }
            M::PrivateProp(p) => !p.is_static || self.initializer(p.value.as_deref()),
            M::StaticBlock(block) => block.body.stmts.is_empty(),
            M::AutoAccessor(_) => false,
        }
    }

    fn initializer(&self, value: Option<&ast::Expr>) -> bool {
        value.is_none_or(|value| self.value(value))
    }

    fn key(&self, key: &ast::PropName) -> bool {
        match key {
            ast::PropName::Computed(key) => {
                let symbol =
                    |m: &ast::MemberExpr| m.obj.is_ident_ref_to("Symbol") && m.prop.is_ident();
                matches!(key.expr.as_ref(), ast::Expr::Member(m) if symbol(m))
                    || self.primitive(&key.expr)
            }
            _ => true,
        }
    }

    fn primitive(&self, e: &ast::Expr) -> bool {
        match e {
            ast::Expr::Lit(lit) => !matches!(lit, ast::Lit::Regex(_)),
            ast::Expr::Paren(p) => self.primitive(&p.expr),
            ast::Expr::Tpl(t) => t.exprs.iter().all(|e| self.primitive(e)),
            ast::Expr::Unary(u) => u.op != ast::UnaryOp::Delete && self.primitive(&u.arg),
            ast::Expr::Bin(b) => self.primitive(&b.left) && self.primitive(&b.right),
            ast::Expr::Ident(id) => {
                ["undefined", "NaN", "Infinity"].contains(&&*id.sym)
                    || self.0.literals.iter().any(|l| l.name == *id.sym)
            }
            _ => false,
        }
    }

    fn value(&self, e: &ast::Expr) -> bool {
        match e {
            ast::Expr::Lit(_) | ast::Expr::Fn(_) | ast::Expr::Arrow(_) => true,
            ast::Expr::Paren(p) => self.value(&p.expr),
            ast::Expr::Ident(id) => self.0.declares_class(&id.sym) || self.primitive(e),
            ast::Expr::Class(c) => self.class(&c.class),
            ast::Expr::Array(a) => (a.elems.iter().flatten())
                .all(|element| element.spread.is_none() && self.value(&element.expr)),
            ast::Expr::Object(o) => o.props.iter().all(|p| match p {
                ast::PropOrSpread::Prop(p) => match p.as_ref() {
                    ast::Prop::KeyValue(p) => self.key(&p.key) && self.value(&p.value),
                    ast::Prop::Method(p) => self.key(&p.key),
                    ast::Prop::Getter(p) => self.key(&p.key),
                    ast::Prop::Setter(p) => self.key(&p.key),
                    _ => false,
                },
                ast::PropOrSpread::Spread(_) => false,
            }),
            ast::Expr::New(n) => {
                let ast::Expr::Ident(class) = n.callee.as_ref() else {
                    return false;
                };
                let mut args = n.args.iter().flatten();
                if self.0.inert_classes.contains(&*class.sym) {
                    return args.all(|a| a.spread.is_none() && self.value(&a.expr));
                }
                // An empty collection.
                ["Map", "Set", "WeakMap", "WeakSet"].contains(&&*class.sym) && args.next().is_none()
            }
            ast::Expr::Call(c) => {
                let symbol =
                    matches!(&c.callee, ast::Callee::Expr(e) if e.is_ident_ref_to("Symbol"));
                symbol && (c.args.iter()).all(|a| a.spread.is_none() && self.primitive(&a.expr))
            }
            _ => self.primitive(e),
        }
    }
}

fn range(span: Span) -> Range<usize> {
    span.lo.0.saturating_sub(1) as usize..span.hi.0.saturating_sub(1) as usize
}

fn has_octal_escape(text: &str) -> bool {
    let mut bytes = text.bytes();
    while let Some(b) = bytes.next() {
        if b == b'\\' && bytes.next().is_some_and(|next| next.is_ascii_digit()) {
            return true;
        }
    }
    false
}

/// The names a statement or a pattern binds in the enclosing function: `var`
/// at any block depth and functions declared in a block. It enters no other
/// function and no class.
#[derive(Default)]
struct Bindings {
    names: Vec<Binding>,
    binding: bool,
}

impl Visit for Bindings {
    fn visit_var_decl(&mut self, decl: &ast::VarDecl) {
        let outer = std::mem::replace(&mut self.binding, decl.kind == ast::VarDeclKind::Var);
        decl.visit_children_with(self);
        self.binding = outer;
    }
    fn visit_binding_ident(&mut self, b: &ast::BindingIdent) {
        if self.binding {
            self.names.push(Binding::of(&b.id));
        }
    }
    fn visit_fn_decl(&mut self, decl: &ast::FnDecl) {
        self.names.push(Binding::of(&decl.ident));
    }
    fn visit_function(&mut self, _: &ast::Function) {}
    fn visit_arrow_expr(&mut self, _: &ast::ArrowExpr) {}
    fn visit_class(&mut self, _: &ast::Class) {}
    fn visit_getter_prop(&mut self, _: &ast::GetterProp) {}
    fn visit_setter_prop(&mut self, _: &ast::SetterProp) {}
}

/// Collects every [`Use`] of a resolved module: a name whose syntax context is
/// the top level's or no binding's at all.
struct Uses<'a> {
    free: [SyntaxContext; 2],
    /// In the pattern of a declaration, whose names are no writes.
    declares: bool,
    top: &'a mut TopLevel,
}

impl Uses<'_> {
    fn record(&mut self, id: &ast::Ident, kind: UseKind) {
        if self.free.contains(&id.ctxt) {
            self.top.uses.push(Use {
                name: id.sym.to_string(),
                at: range(id.span).start,
                kind,
            });
        }
    }

    fn callee(&mut self, e: &ast::Expr) {
        match e {
            ast::Expr::Ident(id) => self.record(id, UseKind::Call),
            other => other.visit_with(self),
        }
    }

    /// `(name) = ..` and `name++`; the target of a member assignment is read.
    fn target(&mut self, e: &ast::Expr) {
        match e {
            ast::Expr::Ident(id) => self.record(id, UseKind::Write),
            ast::Expr::Paren(p) => self.target(&p.expr),
            ast::Expr::TsAs(a) => self.target(&a.expr),
            ast::Expr::TsNonNull(n) => self.target(&n.expr),
            ast::Expr::TsSatisfies(s) => self.target(&s.expr),
            ast::Expr::TsTypeAssertion(a) => self.target(&a.expr),
            other => other.visit_with(self),
        }
    }

    fn declaring(&mut self, declares: bool, visit: impl FnOnce(&mut Self)) {
        let outer = std::mem::replace(&mut self.declares, declares);
        visit(self);
        self.declares = outer;
    }
}

impl Visit for Uses<'_> {
    fn visit_ident(&mut self, id: &ast::Ident) {
        self.record(id, UseKind::Value);
    }
    fn visit_binding_ident(&mut self, b: &ast::BindingIdent) {
        if !self.declares {
            self.record(&b.id, UseKind::Write);
        }
    }
    fn visit_var_declarator(&mut self, d: &ast::VarDeclarator) {
        self.declaring(true, |uses| d.name.visit_with(uses));
        self.declaring(false, |uses| d.init.visit_with(uses));
    }
    fn visit_assign_expr(&mut self, a: &ast::AssignExpr) {
        self.declaring(false, |uses| {
            match &a.left {
                ast::AssignTarget::Simple(ast::SimpleAssignTarget::Paren(p)) => {
                    uses.target(&p.expr)
                }
                ast::AssignTarget::Simple(ast::SimpleAssignTarget::TsAs(t)) => uses.target(&t.expr),
                ast::AssignTarget::Simple(ast::SimpleAssignTarget::TsNonNull(t)) => {
                    uses.target(&t.expr)
                }
                left => left.visit_with(uses),
            }
            a.right.visit_with(uses);
        });
    }
    fn visit_update_expr(&mut self, u: &ast::UpdateExpr) {
        self.target(&u.arg);
    }
    fn visit_call_expr(&mut self, call: &ast::CallExpr) {
        match &call.callee {
            ast::Callee::Expr(callee) => self.callee(callee),
            other => other.visit_with(self),
        }
        call.args.visit_with(self);
    }
    fn visit_new_expr(&mut self, new: &ast::NewExpr) {
        self.callee(&new.callee);
        new.args.visit_with(self);
    }
    fn visit_fn_decl(&mut self, decl: &ast::FnDecl) {
        self.declaring(false, |uses| decl.function.visit_with(uses));
    }
    fn visit_class_decl(&mut self, decl: &ast::ClassDecl) {
        self.declaring(false, |uses| decl.class.visit_with(uses));
    }
    fn visit_with_stmt(&mut self, with: &ast::WithStmt) {
        self.top.dynamic = true;
        with.visit_children_with(self);
    }
    // A label is no binding, a type is no read.
    fn visit_labeled_stmt(&mut self, labeled: &ast::LabeledStmt) {
        labeled.body.visit_with(self);
    }
    fn visit_break_stmt(&mut self, _: &ast::BreakStmt) {}
    fn visit_continue_stmt(&mut self, _: &ast::ContinueStmt) {}
    fn visit_ts_type_ann(&mut self, _: &ast::TsTypeAnn) {}
}
