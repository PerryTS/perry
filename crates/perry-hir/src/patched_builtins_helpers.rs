//! Stores a function makes into a node-core module it gets as an argument:
//! `wrap(fs, "existsSync")`, the way shimmer, mocks and tracers install a
//! wrapper.
//!
//! The scan keeps, for every function of the program that has any, the stores
//! onto its parameters and the calls that pass a parameter on. A call with a
//! node-core namespace as an argument is then followed through those
//! functions, so only the member the call names becomes generic. A function is
//! found by its NAME (a declaration, a binding, a property or method, a class
//! for its constructor), through renames, and not by scope: a same-named
//! function elsewhere can only add a write that never happens.
//!
//! Not seen: a namespace that reaches the store through a field, an array, a
//! conditional value, a later assignment, a returned value, or a rest,
//! destructured or defaulted parameter; and a function called through `?.`,
//! `super(..)`, an inherited constructor, a private name, `bind` or `apply`.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitWith};

use super::code::{is_this_param, is_type_import};
use super::names::{Binding, Names};
use super::node_ns::{self, NodeBindings, NsPath};
use super::stores::wrapped_target;
use super::{Kept, object_literal_keys, peel, prop_name_key, static_member_name, str_arg};

/// The name of whatever a module exports as its default.
const DEFAULT: &str = "%default";

/// The functions of node:test and bun:test that replace the member their
/// second argument names on their first.
const MOCKS: &[&str] = &["method", "getter", "setter", "spyOn"];

const DEEPEST: usize = 6;

/// The calls and renames [`writes`] follows. `walk(n) { walk(n.left); .. }` over
/// 30 fields has 30^5 of them, and every module of the program asks again.
const MOST_STEPS: usize = 50_000;

/// An argument, or the key of a store. `Param` counts the parameters of the
/// function the record belongs to; its text is the static member path below.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Value {
    Param(usize, String),
    Text(String),
    Module(NsPath),
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Call {
    callee: String,
    args: Vec<Value>,
}

/// What one function does with its parameters.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Uses {
    /// The parameter, the member path below it, and the stored key.
    stores: BTreeSet<(usize, String, Value)>,
    calls: BTreeSet<Call>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Helpers {
    functions: BTreeMap<String, BTreeSet<Uses>>,
    /// `const a = b`, `exports.a = b`, `import { b as a }`: a call of `a` may
    /// run `b`.
    renames: BTreeMap<String, BTreeSet<String>>,
    /// The calls that hand a node-core namespace to a function.
    handed: BTreeSet<Call>,
}

/// Add what `module` has to `parts`, unless a source scanned before, or the
/// module itself in an earlier walk, had the same.
pub(super) fn scan(
    module: &ast::Module,
    names: &Names,
    bindings: &NodeBindings,
    parts: &mut Vec<Kept<Helpers>>,
) {
    let mut own = Helpers::default();
    module.visit_with(&mut Collector {
        out: &mut own,
        names,
        bindings,
        frames: Vec::new(),
    });
    if own != Helpers::default() && parts.iter().all(|part| **part != own) {
        parts.push(own.into());
    }
}

/// The members the program's calls replace, as entries of the patched set.
pub(super) fn writes(parts: &[Kept<Helpers>]) -> BTreeSet<(String, String)> {
    let handed: BTreeSet<&Call> = parts.iter().flat_map(|part| &part.handed).collect();
    if handed.is_empty() {
        return BTreeSet::new();
    }
    Program::of(parts).writes(handed)
}

/// The parts of all scanned sources, by name.
#[derive(Default)]
struct Program<'a> {
    functions: HashMap<&'a str, BTreeSet<&'a Uses>>,
    renames: HashMap<&'a str, BTreeSet<&'a str>>,
}

impl<'a> Program<'a> {
    fn of(parts: &'a [Kept<Helpers>]) -> Self {
        let mut program = Self::default();
        for part in parts {
            for (name, uses) in &part.functions {
                program.functions.entry(name).or_default().extend(uses);
            }
            for (name, others) in &part.renames {
                let others = others.iter().map(String::as_str);
                program.renames.entry(name).or_default().extend(others);
            }
        }
        program
    }

    fn writes(&self, handed: BTreeSet<&Call>) -> BTreeSet<(String, String)> {
        let mut writes = BTreeSet::new();
        let mut seen: BTreeSet<Call> = handed.iter().copied().cloned().collect();
        // In order of depth: what is left at the limit is the deep end.
        let mut work: VecDeque<Call> = handed.into_iter().cloned().collect();
        let mut steps = 0;
        while let Some(call) = work.pop_front() {
            if steps > MOST_STEPS {
                writes.extend(call.args.iter().filter_map(anything_below));
                continue;
            }
            let mut store = |target: &Value, path: &str, key: &Value| {
                if let Value::Module(ns) = below(target, path) {
                    let key = match key {
                        Value::Text(key) => Some(key.as_str()),
                        _ => None,
                    };
                    writes.insert(node_ns::entry(&ns, key));
                }
            };
            let arg = |i: usize| call.args.get(i).unwrap_or(&Value::Unknown);
            if MOCKS.contains(&call.callee.as_str()) {
                store(arg(0), "", arg(1));
            }
            let resolve = |value: &Value| match value {
                Value::Param(i, path) => below(arg(*i), path),
                other => other.clone(),
            };
            for name in self.names_of(&call.callee, &mut steps) {
                for uses in self.functions.get(name).into_iter().flatten() {
                    steps += 1 + uses.stores.len() + uses.calls.len();
                    for (i, path, key) in &uses.stores {
                        store(arg(*i), path, &resolve(key));
                    }
                    for inner in &uses.calls {
                        let inner = Call {
                            callee: inner.callee.clone(),
                            args: inner.args.iter().map(resolve).collect(),
                        };
                        if inner.hands_a_module() && seen.insert(inner.clone()) {
                            work.push_back(inner);
                        }
                    }
                }
            }
        }
        writes
    }

    fn names_of<'n>(&'n self, name: &'n str, steps: &mut usize) -> BTreeSet<&'n str> {
        let mut names = BTreeSet::from([name]);
        let mut work = vec![name];
        while let Some(name) = work.pop() {
            *steps += 1;
            for &other in self.renames.get(name).into_iter().flatten() {
                *steps += 1;
                if names.insert(other) {
                    work.push(other);
                }
            }
        }
        names
    }
}

impl Call {
    fn hands_a_module(&self) -> bool {
        self.args.iter().any(|a| matches!(a, Value::Module(_)))
    }
}

/// The value at member path `path` of `value`. No module has a member path of
/// [`DEEPEST`] names, and the bound ends `f(m) { f(m.next) }`.
fn below(value: &Value, path: &str) -> Value {
    match value {
        Value::Module(ns) if !path.is_empty() => {
            let ns = node_ns::entry(ns, Some(path));
            match ns.1.split('.').count() < DEEPEST {
                true => Value::Module(ns),
                false => Value::Unknown,
            }
        }
        Value::Module(_) => value.clone(),
        Value::Text(_) if path.is_empty() => value.clone(),
        _ => Value::Unknown,
    }
}

/// The write that stands for every store a call may make into `value`. It
/// names the first member of the path only, so that there are few of them.
fn anything_below(value: &Value) -> Option<(String, String)> {
    let Value::Module((module, path)) = value else {
        return None;
    };
    let first = path.split('.').next().unwrap_or_default();
    Some(node_ns::entry(&(module.clone(), first.into()), None))
}

/// A function being visited: its parameters, with the declarations made from
/// them.
struct Frame {
    params: BTreeMap<Binding, (usize, String)>,
    uses: Uses,
}

struct Collector<'a> {
    out: &'a mut Helpers,
    names: &'a Names,
    bindings: &'a NodeBindings,
    frames: Vec<Frame>,
}

/// The name of a plain or a defaulted parameter.
fn param_name(p: &ast::Pat) -> Option<&ast::BindingIdent> {
    match p {
        ast::Pat::Assign(a) => a.left.as_ident(),
        p => p.as_ident(),
    }
}

fn unparen(e: &ast::Expr) -> &ast::Expr {
    match peel(e) {
        ast::Expr::Seq(s) => s.exprs.last().map_or(e, |last| unparen(last)),
        other => other,
    }
}

/// The name a function value is called by: `f`, `x.f`, `require(..)`.
fn value_name(e: &ast::Expr) -> Option<String> {
    match unparen(e) {
        ast::Expr::Ident(id) => Some(id.sym.to_string()),
        ast::Expr::Member(m) => static_member_name(&m.prop),
        ast::Expr::Call(c) => match &c.callee {
            ast::Callee::Expr(f) => matches!(peel(f), ast::Expr::Ident(id) if id.sym == "require")
                .then(|| DEFAULT.to_string()),
            _ => None,
        },
        _ => None,
    }
}

impl Collector<'_> {
    /// `value`, as the parameter of the innermost frame that has it.
    fn param(&self, e: &ast::Expr) -> Option<(usize, usize, String)> {
        let e = unparen(e);
        if let Some(m) = super::member_of(e) {
            let name = static_member_name(&m.prop)?;
            let (depth, index, path) = self.param(&m.obj)?;
            let path = match path.is_empty() {
                true => name,
                false => format!("{path}.{name}"),
            };
            return Some((depth, index, path));
        }
        match e {
            ast::Expr::Ident(id) => {
                let binding = self.names.binding(id)?;
                let (depth, (index, path)) = self
                    .frames
                    .iter()
                    .enumerate()
                    .rev()
                    .find_map(|(d, f)| Some((d, f.params.get(&binding)?)))?;
                Some((depth, *index, path.clone()))
            }
            _ => None,
        }
    }

    /// `e` as the function at `depth` sees it.
    fn value(&self, e: &ast::Expr, depth: Option<usize>) -> Value {
        if let Some(text) = str_arg(e) {
            return Value::Text(text);
        }
        match self.param(e) {
            Some((d, index, path)) if Some(d) == depth => Value::Param(index, path),
            Some(_) => Value::Unknown,
            None => node_ns::resolve(unparen(e), self.names, self.bindings)
                .map_or(Value::Unknown, Value::Module),
        }
    }

    fn store(&mut self, target: &ast::Expr, key: impl Fn(&Self, usize) -> Value) {
        if let Some((depth, index, path)) = self.param(target) {
            let key = key(self, depth);
            let stores = &mut self.frames[depth].uses.stores;
            stores.insert((index, path, key));
        }
    }

    fn store_member(&mut self, m: &ast::MemberExpr) {
        // `o.#x = v` names no property.
        if matches!(m.prop, ast::MemberProp::PrivateName(_)) {
            return;
        }
        self.store(&m.obj, |c, depth| match &m.prop {
            ast::MemberProp::Computed(k) => c.value(&k.expr, Some(depth)),
            prop => static_member_name(prop).map_or(Value::Unknown, Value::Text),
        });
    }

    /// `e` as the target of a store, under any parentheses and type operators.
    fn store_target(&mut self, e: &ast::Expr) {
        if let Some(m) = super::member_of(e) {
            self.store_member(m);
        }
    }

    fn call(&mut self, callee: Option<String>, args: &[ast::ExprOrSpread]) {
        let Some(callee) = callee else { return };
        let known = args.iter().position(|a| a.spread.is_some());
        let args = &args[..known.unwrap_or(args.len())];
        let record = |c: &Self, depth| Call {
            callee: callee.clone(),
            args: args.iter().map(|a| c.value(&a.expr, depth)).collect(),
        };
        let direct = record(self, None);
        if direct.hands_a_module() {
            self.out.handed.insert(direct);
        }
        let depths: BTreeSet<usize> = args
            .iter()
            .filter_map(|a| Some(self.param(&a.expr)?.0))
            .collect();
        for depth in depths {
            let call = record(self, Some(depth));
            self.frames[depth].uses.calls.insert(call);
        }
    }

    /// Visit a function's body with its parameters in a frame, and keep what
    /// it does under each of `names`.
    fn function<'p>(
        &mut self,
        names: Vec<String>,
        params: impl Iterator<Item = Option<&'p ast::BindingIdent>>,
        body: impl FnOnce(&mut Self),
    ) {
        let named = params
            .enumerate()
            .filter_map(|(i, p)| Some((self.names.binding(&p?.id)?, (i, String::new()))));
        let params = named.collect();
        self.frames.push(Frame {
            params,
            uses: Uses::default(),
        });
        body(self);
        let Some(Frame { uses, .. }) = self.frames.pop() else {
            return;
        };
        if uses == Uses::default() {
            return;
        }
        for name in names {
            let known = self.out.functions.entry(name).or_default();
            known.insert(uses.clone());
        }
    }

    /// `name` holds the value of `e`: a function gets the name, and the name
    /// of another value is kept as a rename.
    fn named(&mut self, name: Option<String>, e: &ast::Expr) {
        let names = name.iter().cloned().collect::<Vec<_>>();
        match (peel(e), name) {
            (ast::Expr::Fn(f), _) => self.fn_expr(names, f),
            (ast::Expr::Arrow(a), _) => self.arrow(names, a),
            (ast::Expr::Class(c), _) => self.class(names, c.ident.as_ref(), &c.class),
            (_, name) => {
                if let (Some(name), Some(value)) = (name, value_name(e)) {
                    self.rename(name, value);
                }
                e.visit_with(self);
            }
        }
    }

    fn rename(&mut self, name: String, value: String) {
        if name != value {
            self.out.renames.entry(name).or_default().insert(value);
        }
    }

    fn fn_expr(&mut self, mut names: Vec<String>, f: &ast::FnExpr) {
        names.extend(f.ident.iter().map(|i| i.sym.to_string()));
        self.plain_function(names, &f.function);
    }

    fn plain_function(&mut self, names: Vec<String>, f: &ast::Function) {
        let params = f
            .params
            .iter()
            .filter(|p| !is_this_param(p))
            .map(|p| param_name(&p.pat));
        self.function(names, params, |c| f.visit_children_with(c));
    }

    fn arrow(&mut self, names: Vec<String>, a: &ast::ArrowExpr) {
        self.function(names, a.params.iter().map(param_name), |c| {
            a.visit_children_with(c)
        });
    }

    fn class(&mut self, mut names: Vec<String>, ident: Option<&ast::Ident>, class: &ast::Class) {
        names.extend(ident.map(|i| i.sym.to_string()));
        for member in &class.body {
            let ast::ClassMember::Constructor(ctor) = member else {
                continue;
            };
            let params = ctor.params.iter().map(|p| match p {
                ast::ParamOrTsParamProp::Param(p) => param_name(&p.pat),
                ast::ParamOrTsParamProp::TsParamProp(p) => match &p.param {
                    ast::TsParamPropParam::Ident(id) => Some(id),
                    ast::TsParamPropParam::Assign(a) => a.left.as_ident(),
                },
            });
            self.function(names.clone(), params, |c| ctor.visit_children_with(c));
        }
        class.visit_with(self);
    }
}

impl Visit for Collector<'_> {
    only_code!();
    aliases_are_vars!();

    fn visit_import_decl(&mut self, import: &ast::ImportDecl) {
        for s in import.specifiers.iter().filter(|s| !is_type_import(s)) {
            match s {
                ast::ImportSpecifier::Default(d) => {
                    self.rename(d.local.sym.to_string(), DEFAULT.into());
                }
                ast::ImportSpecifier::Named(n) => {
                    if let Some(ast::ModuleExportName::Ident(name)) = &n.imported {
                        let name = match name.sym.as_ref() {
                            "default" => DEFAULT,
                            name => name,
                        };
                        self.rename(n.local.sym.to_string(), name.into());
                    }
                }
                ast::ImportSpecifier::Namespace(_) => {}
            }
        }
    }

    fn visit_export_named_specifier(&mut self, s: &ast::ExportNamedSpecifier) {
        if let (ast::ModuleExportName::Ident(from), Some(ast::ModuleExportName::Ident(to))) =
            (&s.orig, &s.exported)
        {
            let to = match to.sym.as_ref() {
                "default" => DEFAULT,
                name => name,
            };
            self.rename(to.into(), from.sym.to_string());
        }
    }

    fn visit_export_default_expr(&mut self, e: &ast::ExportDefaultExpr) {
        self.named(Some(DEFAULT.into()), &e.expr);
    }

    fn visit_export_default_decl(&mut self, d: &ast::ExportDefaultDecl) {
        let names = vec![DEFAULT.to_string()];
        match &d.decl {
            ast::DefaultDecl::Fn(f) => self.fn_expr(names, f),
            ast::DefaultDecl::Class(c) => self.class(names, c.ident.as_ref(), &c.class),
            ast::DefaultDecl::TsInterfaceDecl(_) => {}
        }
    }

    fn visit_var_declarator(&mut self, d: &ast::VarDeclarator) {
        let Some(init) = &d.init else { return };
        match &d.name {
            ast::Pat::Ident(name) => {
                if let (Some((depth, index, path)), Some(binding)) =
                    (self.param(init), self.names.binding(&name.id))
                {
                    let params = &mut self.frames[depth].params;
                    params.insert(binding, (index, path));
                }
                let name = name.id.sym.to_string();
                self.named(Some(name), init);
            }
            ast::Pat::Object(o) => {
                for p in &o.props {
                    if let ast::ObjectPatProp::KeyValue(kv) = p {
                        if let (Some(from), ast::Pat::Ident(to)) =
                            (prop_name_key(&kv.key), &*kv.value)
                        {
                            self.rename(to.id.sym.to_string(), from);
                        }
                    }
                }
                init.visit_with(self);
            }
            _ => init.visit_with(self),
        }
    }

    fn visit_assign_expr(&mut self, a: &ast::AssignExpr) {
        let target = match &a.left {
            ast::AssignTarget::Simple(t) => wrapped_target(t).map(peel),
            ast::AssignTarget::Pat(_) => None,
        };
        let member = match (&a.left, target) {
            (ast::AssignTarget::Simple(ast::SimpleAssignTarget::Member(m)), _) => Some(m),
            (_, Some(ast::Expr::Member(m))) => Some(m),
            _ => None,
        };
        let name = match (&a.left, target) {
            _ if member.is_some() => member.and_then(|m| {
                self.store_member(m);
                m.visit_children_with(self);
                match (static_member_name(&m.prop), peel(&m.obj)) {
                    (Some(name), ast::Expr::Ident(o)) if name == "exports" && o.sym == "module" => {
                        Some(DEFAULT.into())
                    }
                    (name, _) => name,
                }
            }),
            (ast::AssignTarget::Simple(ast::SimpleAssignTarget::Ident(id)), _) => {
                Some(id.id.sym.to_string())
            }
            (_, Some(ast::Expr::Ident(id))) => Some(id.sym.to_string()),
            (left, _) => {
                left.visit_with(self);
                None
            }
        };
        self.named(name, &a.right);
    }

    fn visit_unary_expr(&mut self, u: &ast::UnaryExpr) {
        if u.op == ast::UnaryOp::Delete {
            self.store_target(&u.arg);
        }
        u.visit_children_with(self);
    }

    fn visit_update_expr(&mut self, u: &ast::UpdateExpr) {
        self.store_target(&u.arg);
        u.visit_children_with(self);
    }

    /// An element of a destructuring assignment, or the head of a `for`.
    fn visit_pat(&mut self, p: &ast::Pat) {
        if let ast::Pat::Expr(e) = p {
            self.store_target(e);
        }
        p.visit_children_with(self);
    }

    fn visit_key_value_prop(&mut self, p: &ast::KeyValueProp) {
        p.key.visit_with(self);
        self.named(prop_name_key(&p.key), &p.value);
    }

    fn visit_method_prop(&mut self, m: &ast::MethodProp) {
        self.plain_function(prop_name_key(&m.key).into_iter().collect(), &m.function);
    }

    fn visit_class_method(&mut self, m: &ast::ClassMethod) {
        self.plain_function(prop_name_key(&m.key).into_iter().collect(), &m.function);
    }

    fn visit_class_prop(&mut self, p: &ast::ClassProp) {
        if let Some(value) = &p.value {
            self.named(prop_name_key(&p.key), value);
        }
    }

    /// Read by [`Self::class`], under the name of its class.
    fn visit_constructor(&mut self, _: &ast::Constructor) {}

    fn visit_class_decl(&mut self, c: &ast::ClassDecl) {
        self.class(Vec::new(), Some(&c.ident), &c.class);
    }

    fn visit_class_expr(&mut self, c: &ast::ClassExpr) {
        self.class(Vec::new(), c.ident.as_ref(), &c.class);
    }

    fn visit_fn_decl(&mut self, f: &ast::FnDecl) {
        self.plain_function(vec![f.ident.sym.to_string()], &f.function);
    }

    fn visit_fn_expr(&mut self, f: &ast::FnExpr) {
        self.fn_expr(Vec::new(), f);
    }

    fn visit_arrow_expr(&mut self, a: &ast::ArrowExpr) {
        self.arrow(Vec::new(), a);
    }

    fn visit_new_expr(&mut self, n: &ast::NewExpr) {
        self.call(value_name(&n.callee), n.args.as_deref().unwrap_or(&[]));
        n.visit_children_with(self);
    }

    fn visit_call_expr(&mut self, call: &ast::CallExpr) {
        call.visit_children_with(self);
        let ast::Callee::Expr(callee) = &call.callee else {
            return;
        };
        let callee = unparen(callee);
        let args = &call.args[..];
        // An immediately called function: its parameters are these arguments.
        if matches!(callee, ast::Expr::Fn(_) | ast::Expr::Arrow(_)) {
            let name = format!("%iife{}", call.span.lo.0);
            if args
                .iter()
                .any(|a| matches!(self.value(&a.expr, None), Value::Module(_)))
            {
                self.named(Some(name.clone()), callee);
                self.call(Some(name), args);
            }
            return;
        }
        let ast::Expr::Member(m) = callee else {
            return self.call(value_name(callee), args);
        };
        let Some(method) = static_member_name(&m.prop) else {
            return;
        };
        let owner = match peel(&m.obj) {
            ast::Expr::Ident(id) => id.sym.as_ref(),
            _ => "",
        };
        let target = args.first().filter(|a| a.spread.is_none());
        match (owner, method.as_str(), target) {
            ("Object" | "Reflect", "defineProperty", Some(target))
            | ("Reflect", "set" | "deleteProperty", Some(target)) => {
                if let Some(key) = args.get(1) {
                    self.store(&target.expr, |c, depth| c.value(&key.expr, Some(depth)));
                }
            }
            ("Object", "assign" | "defineProperties", Some(target)) => {
                for source in &args[1..] {
                    match object_literal_keys(&source.expr).filter(|_| source.spread.is_none()) {
                        Some(keys) => {
                            for key in keys {
                                self.store(&target.expr, |_, _| Value::Text(key.clone()));
                            }
                        }
                        None => self.store(&target.expr, |_, _| Value::Unknown),
                    }
                }
            }
            ("Object" | "Reflect", _, _) => {}
            (_, "call", Some(_)) => self.call(value_name(&m.obj), &args[1..]),
            _ => self.call(Some(method), args),
        }
    }
}
