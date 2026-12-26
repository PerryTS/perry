//! File-level variables that a perry/thread worker reaches through calls.
//!
//! Codegen checks the closure passed to `spawn` / `parallelMap` /
//! `parallelFilter` itself (`lower_call/closure_analysis.rs`). This follows the
//! calls out of it that the compiler resolves exactly, over the whole program,
//! and refuses a function that writes a file-level variable or touches one
//! that holds a heap object. A call it does not resolve is no error: compiled
//! code refuses the access at run time (`perry-codegen` `thread_guard`).

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;

use anyhow::{bail, Result};
use perry_hir::types::{LocalId, Type};
use perry_hir::{Class, Expr, Function, Module, Stmt};

use super::import_consts::{ProgramExports, ProgramScopes};
use super::CompilationContext;

const HELP: &str = "File-level variables belong to the main thread and are not shared with \
     workers. Return values from the worker and combine them on the main thread, or share memory \
     explicitly with a SharedArrayBuffer and Atomics. \
     See docs/src/threading/overview.md#no-shared-mutable-state.";

/// A file-level binding: its name, and whether every value it is given is
/// structurally a heap value.
struct Binding {
    name: String,
    heap: bool,
}

struct Facts<'a> {
    module: &'a Module,
    bindings: HashMap<LocalId, Binding>,
    /// Locals of type number.
    numbers: HashSet<LocalId>,
}

type ClassRef<'a> = (&'a Path, &'a Class);

/// A body the worker runs.
struct Reached<'a> {
    path: &'a Path,
    params: Vec<&'a Expr>,
    body: &'a [Stmt],
    /// The exact class of `this`, and whether `this` is the class itself.
    this: Option<(ClassRef<'a>, bool)>,
    /// `spawn` and the calls that lead here.
    trace: Vec<String>,
}

struct Reach<'a> {
    facts: HashMap<&'a Path, Facts<'a>>,
    exports: ProgramExports<'a>,
    /// Property names the program assigns: a method of that name may have been
    /// replaced, so a call of it is not resolved.
    assigned: HashSet<&'a str>,
    /// Property names the program gives a value that may be no heap value.
    maybe_plain: HashSet<&'a str>,
    /// The program may assign a property whose name the source does not show:
    /// no method and no value of a static field is known.
    any_name: bool,
    seen: HashSet<(usize, Option<(usize, bool)>)>,
    queue: VecDeque<Reached<'a>>,
}

pub(super) fn check(ctx: &CompilationContext, wasm: bool) -> Result<()> {
    let mut roots = Vec::new();
    for (path, module) in &ctx.native_modules {
        perry_hir::tdz_check::for_each_module_expr(module, &mut |expr| {
            let Expr::NativeMethodCall {
                module,
                method,
                args,
                ..
            } = expr
            else {
                return;
            };
            if module != "perry/thread" || (wasm && method == "spawn") {
                return;
            }
            let callback = match method.as_str() {
                "spawn" => args.first(),
                "parallelMap" | "parallelFilter" => args.get(1),
                _ => None,
            };
            if let Some(Expr::Closure { body, .. }) = callback {
                roots.push((path.as_path(), method.as_str(), body.as_slice()));
            }
        });
    }
    if roots.is_empty() {
        return Ok(());
    }
    let mut assigned = HashSet::new();
    let mut maybe_plain = HashSet::new();
    let mut any_name = false;
    let mut facts = HashMap::new();
    for (path, module) in &ctx.native_modules {
        let facts_of_module = Facts::of(module);
        perry_hir::tdz_check::for_each_module_expr(module, &mut |expr| match expr {
            Expr::PropertySet {
                property: name,
                value,
                ..
            }
            | Expr::StaticFieldSet {
                field_name: name,
                value,
                ..
            } => {
                assigned.insert(name.as_str());
                if !is_heap_value(value) {
                    maybe_plain.insert(name.as_str());
                }
            }
            Expr::PropertyUpdate { property, .. } => {
                assigned.insert(property.as_str());
                maybe_plain.insert(property.as_str());
            }
            Expr::PutValueSet { key, .. }
            | Expr::IndexSet { index: key, .. }
            | Expr::IndexUpdate { index: key, .. }
            | Expr::ObjectDefineProperty(_, key, _)
            | Expr::ReflectSet { key, .. }
            | Expr::ReflectDefineProperty { key, .. } => match key.as_ref() {
                Expr::String(name) => {
                    assigned.insert(name.as_str());
                    maybe_plain.insert(name.as_str());
                }
                key => any_name |= !facts_of_module.is_numeric(key),
            },
            Expr::ObjectAssign { .. }
            | Expr::ObjectDefineProperties(..)
            | Expr::ObjectSetPrototypeOf(..)
            | Expr::ReflectSetPrototypeOf { .. }
            | Expr::SetFunctionPrototype { .. }
            | Expr::JsSetProperty { .. } => any_name = true,
            _ => {}
        });
        facts.insert(path.as_path(), facts_of_module);
    }
    let scopes = ProgramScopes::of(ctx);
    let mut reach = Reach {
        facts,
        exports: scopes.exports(),
        assigned,
        maybe_plain,
        any_name,
        seen: HashSet::new(),
        queue: VecDeque::new(),
    };
    for (path, method, body) in roots {
        let root = Reached {
            path,
            params: Vec::new(),
            body,
            this: None,
            trace: vec![method.to_string()],
        };
        reach.visit(&root)?;
    }
    while let Some(next) = reach.queue.pop_front() {
        reach.visit(&next)?;
    }
    Ok(())
}

impl<'a> Facts<'a> {
    fn of(module: &'a Module) -> Self {
        let mut bindings: HashMap<LocalId, Binding> = HashMap::new();
        file_level_lets(&module.init, &mut |id, name, init| {
            let heap = init.is_some_and(is_heap_value);
            bindings
                .entry(id)
                .and_modify(|b| b.heap &= heap)
                .or_insert(Binding {
                    name: name.to_string(),
                    heap,
                });
        });
        perry_hir::tdz_check::for_each_module_expr(module, &mut |expr| {
            let (id, heap) = match expr {
                Expr::LocalSet(id, value) => (id, is_heap_value(value)),
                Expr::Update { id, .. } => (id, false),
                _ => return,
            };
            if let Some(binding) = bindings.get_mut(id) {
                binding.heap &= heap;
            }
        });
        let mut numbers = HashSet::new();
        let mut lets = |stmt: &Stmt| {
            if let Stmt::Let {
                id,
                ty: Type::Number | Type::Int32,
                ..
            } = stmt
            {
                numbers.insert(*id);
            }
        };
        let bodies = module
            .functions
            .iter()
            .chain(module.classes.iter().flat_map(|c| {
                c.methods
                    .iter()
                    .chain(&c.static_methods)
                    .chain(&c.constructor)
            }));
        for body in bodies.map(|f| &f.body).chain([&module.init]) {
            for stmt in body {
                stmt_exprs(stmt, &mut lets, &mut |_| {});
            }
        }
        perry_hir::tdz_check::for_each_module_expr(module, &mut |expr| {
            if let Expr::Closure { body, .. } = expr {
                for stmt in body {
                    stmt_exprs(stmt, &mut lets, &mut |_| {});
                }
            }
        });
        for f in &module.functions {
            numbers.extend(
                f.params
                    .iter()
                    .filter(|p| matches!(p.ty, Type::Number | Type::Int32))
                    .map(|p| p.id),
            );
        }
        Self {
            module,
            bindings,
            numbers,
        }
    }

    /// Is `key` a number, so that a store through it names an element?
    fn is_numeric(&self, key: &Expr) -> bool {
        match key {
            Expr::Number(_) | Expr::Integer(_) => true,
            Expr::LocalGet(id) | Expr::Update { id, .. } => self.numbers.contains(id),
            Expr::Binary { left, right, .. } => self.is_numeric(left) && self.is_numeric(right),
            _ => false,
        }
    }
}

/// The bindings codegen gives a process-wide slot: top-level statements and the
/// `try` scaffolding of a destructuring declaration.
fn file_level_lets(stmts: &[Stmt], f: &mut dyn FnMut(LocalId, &str, Option<&Expr>)) {
    for stmt in stmts {
        match stmt {
            Stmt::Let { id, name, init, .. } => f(*id, name, init.as_ref()),
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                file_level_lets(body, f);
                if let Some(catch) = catch {
                    file_level_lets(&catch.body, f);
                }
                if let Some(finally) = finally {
                    file_level_lets(finally, f);
                }
            }
            _ => {}
        }
    }
}

fn is_heap_value(expr: &Expr) -> bool {
    match expr {
        Expr::New { class_name, .. } => class_name != "SharedArrayBuffer",
        Expr::Object(_)
        | Expr::ObjectSpread { .. }
        | Expr::Array(..)
        | Expr::ArraySpread(_)
        | Expr::Closure { .. }
        | Expr::MapNew
        | Expr::SetNew
        | Expr::DateNew(_)
        | Expr::ErrorNew(..)
        | Expr::Uint8ArrayNew(_)
        | Expr::TypedArrayNew { .. } => true,
        _ => false,
    }
}

impl<'a> Reach<'a> {
    fn visit(&mut self, at: &Reached<'a>) -> Result<()> {
        let root = at.trace.len() == 1;
        // `const c = new C()` in this body, never assigned again.
        let mut exact: HashMap<LocalId, Option<&'a str>> = HashMap::new();
        let mut found: Vec<&'a Expr> = Vec::new();
        for param in &at.params {
            exprs_run_by(param, root, &mut found);
        }
        for stmt in at.body {
            stmt_exprs(
                stmt,
                &mut |s| {
                    if let Stmt::Let { id, init, .. } = s {
                        let class = match init {
                            Some(Expr::New { class_name, .. }) => Some(class_name.as_str()),
                            _ => None,
                        };
                        exact.entry(*id).and_modify(|c| *c = None).or_insert(class);
                    }
                },
                &mut |e| exprs_run_by(e, root, &mut found),
            );
        }
        for expr in &found {
            if let Expr::LocalSet(id, _) | Expr::Update { id, .. } = expr {
                exact.insert(*id, None);
            }
        }
        for expr in found {
            self.refuse(at, expr)?;
            self.follow(at, expr, &exact);
        }
        Ok(())
    }

    /// Is `expr` an access a worker may not make?
    fn refuse(&self, at: &Reached<'a>, expr: &Expr) -> Result<()> {
        // The closure's own accesses to variables of its module are codegen's to
        // refuse (it names them by role); imports and static fields are not.
        let none = HashMap::new();
        let bindings = if at.trace.len() == 1 {
            &none
        } else {
            &self.facts[at.path].bindings
        };
        let writes = match expr {
            Expr::LocalSet(id, _) | Expr::Update { id, .. } => bindings.get(id),
            _ => None,
        };
        if let Some(binding) = writes {
            return self.error(
                at,
                "writes",
                &format!("file-level variable `{}`", binding.name),
            );
        }
        let touched = match expr {
            Expr::LocalGet(id)
            | Expr::ArrayPush { array_id: id, .. }
            | Expr::ArrayPushSpread { array_id: id, .. }
            | Expr::ArrayUnshift { array_id: id, .. }
            | Expr::ArraySplice { array_id: id, .. }
            | Expr::ArrayCopyWithin { array_id: id, .. }
            | Expr::ArrayPop(id)
            | Expr::ArrayShift(id)
            | Expr::SetAdd { set_id: id, .. } => bindings.get(id).filter(|b| b.heap),
            _ => None,
        };
        if let Some(binding) = touched {
            return self.error(
                at,
                "uses",
                &format!(
                    "file-level variable `{}`, which holds a heap object of the main thread",
                    binding.name
                ),
            );
        }
        if let Expr::ExternFuncRef { name, .. } = expr {
            if let Some((path, local)) = self.exports.import(at.path, name) {
                let held = self
                    .facts
                    .get(path)
                    .and_then(|facts| facts.bindings.values().find(|b| b.name == local && b.heap));
                if held.is_some() {
                    return self.error(
                        at,
                        "uses",
                        &format!(
                            "imported file-level variable `{name}`, which holds a heap object of \
                             the main thread"
                        ),
                    );
                }
            }
        }
        let (class, field, write) = match expr {
            Expr::StaticFieldSet {
                class_name,
                field_name,
                ..
            } => (self.class(at.path, class_name), field_name, true),
            Expr::StaticFieldGet {
                class_name,
                field_name,
            } => (self.class(at.path, class_name), field_name, false),
            Expr::PropertySet {
                object, property, ..
            }
            | Expr::PropertyUpdate {
                object, property, ..
            } => (self.class_value(at, object), property, true),
            Expr::PropertyGet {
                object, property, ..
            } => (self.class_value(at, object), property, false),
            _ => return Ok(()),
        };
        let Some((_, class)) = class else {
            return Ok(());
        };
        let Some(declared) = class
            .static_fields
            .iter()
            .find(|f| f.key_expr.is_none() && f.name == *field)
        else {
            return Ok(());
        };
        if write {
            self.error(
                at,
                "writes",
                &format!("static field `{}.{field}`", class.name),
            )
        } else if declared.init.as_ref().is_some_and(is_heap_value)
            && !self.any_name
            && !self.maybe_plain.contains(field.as_str())
        {
            self.error(
                at,
                "uses",
                &format!(
                    "static field `{}.{field}`, which holds a heap object of the main thread",
                    class.name
                ),
            )
        } else {
            Ok(())
        }
    }

    fn error(&self, at: &Reached<'a>, verb: &str, what: &str) -> Result<()> {
        let caller = at.trace.last().expect("a trace starts at the primitive");
        if at.trace.len() == 1 {
            bail!("perry/thread: the closure passed to `{caller}` {verb} {what}. {HELP}");
        }
        bail!(
            "perry/thread: function `{caller}` {verb} {what}, and a worker thread calls it \
             ({}). {HELP}",
            at.trace.join(" -> "),
        )
    }

    fn follow(
        &mut self,
        at: &Reached<'a>,
        expr: &'a Expr,
        exact: &HashMap<LocalId, Option<&'a str>>,
    ) {
        match expr {
            Expr::Call { callee, .. } | Expr::RegionCall { callee, .. } => match callee.as_ref() {
                Expr::FuncRef(id) => {
                    let module = self.facts[at.path].module;
                    if let Some(f) = module.functions.iter().find(|f| f.id == *id) {
                        self.enter(at, at.path, f, None, f.name.clone());
                    }
                }
                Expr::ExternFuncRef { name, .. } => {
                    let Some((path, local)) = self.exports.import(at.path, name) else {
                        return;
                    };
                    let Some((path, facts)) = self.facts.get_key_value(path) else {
                        return;
                    };
                    let (path, module) = (*path, facts.module);
                    let mut named = module.functions.iter().filter(|f| f.name == local);
                    if let (Some(f), None) = (named.next(), named.next()) {
                        self.enter(at, path, f, None, f.name.clone());
                    }
                }
                Expr::PropertyGet {
                    object, property, ..
                } => {
                    let receiver = match object.as_ref() {
                        Expr::New { class_name, .. } => self.class(at.path, class_name),
                        Expr::LocalGet(id) => exact
                            .get(id)
                            .copied()
                            .flatten()
                            .and_then(|name| self.class(at.path, name)),
                        Expr::This => at.this.filter(|(_, is_static)| !is_static).map(|t| t.0),
                        _ => None,
                    };
                    if let Some(receiver) = receiver {
                        self.call_method(at, receiver, property, false);
                    } else if let Some(class) = self.class_value(at, object) {
                        self.call_method(at, class, property, true);
                    }
                }
                _ => {}
            },
            Expr::StaticMethodCall {
                class_name,
                method_name,
                ..
            } => {
                if let Some(class) = self.class(at.path, class_name) {
                    self.call_method(at, class, method_name, true);
                }
            }
            Expr::New { class_name, .. } => {
                let Some(class) = self.class(at.path, class_name) else {
                    return;
                };
                for (path, base) in self.chain(class) {
                    let this = Some((class, false));
                    let name = format!("new {}", base.name);
                    for field in &base.fields {
                        if let Some(init) = &field.init {
                            let key = (std::ptr::from_ref(init) as usize, this_key(this));
                            if self.seen.insert(key) {
                                self.queue.push_back(Reached {
                                    path,
                                    params: vec![init],
                                    body: &[],
                                    this,
                                    trace: extended(&at.trace, name.clone()),
                                });
                            }
                        }
                    }
                    if let Some(constructor) = &base.constructor {
                        self.enter(at, path, constructor, this, name);
                    }
                }
            }
            _ => {}
        }
    }

    fn call_method(&mut self, at: &Reached<'a>, class: ClassRef<'a>, name: &str, is_static: bool) {
        if self.any_name || self.assigned.contains(name) {
            return;
        }
        for (path, holder) in self.chain(class) {
            let (methods, fields) = if is_static {
                (&holder.static_methods, &holder.static_fields)
            } else {
                (&holder.methods, &holder.fields)
            };
            if fields.iter().any(|f| f.name == name) {
                return;
            }
            if let Some(method) = methods.iter().find(|m| m.name == name) {
                let shown = format!("{}.{name}", holder.name);
                self.enter(at, path, method, Some((class, is_static)), shown);
                return;
            }
        }
    }

    fn enter(
        &mut self,
        at: &Reached<'a>,
        path: &'a Path,
        f: &'a Function,
        this: Option<(ClassRef<'a>, bool)>,
        name: String,
    ) {
        if !self
            .seen
            .insert((std::ptr::from_ref(f) as usize, this_key(this)))
        {
            return;
        }
        self.queue.push_back(Reached {
            path,
            params: f.params.iter().filter_map(|p| p.default.as_ref()).collect(),
            body: &f.body,
            this,
            trace: extended(&at.trace, name),
        });
    }

    /// The class `name` names in the module at `path`.
    fn class(&self, path: &Path, name: &str) -> Option<ClassRef<'a>> {
        let (path, facts) = self.facts.get_key_value(path)?;
        let own = |module: &'a Module, name: &str| {
            let mut named = module.classes.iter().filter(|c| c.name == name);
            match (named.next(), named.next()) {
                (Some(class), None) => Some(class),
                _ => None,
            }
        };
        if let Some(class) = own(facts.module, name) {
            return Some((path, class));
        }
        let (owner, local) = self.exports.import(path, name)?;
        let (owner, facts) = self.facts.get_key_value(owner)?;
        Some((owner, own(facts.module, local)?))
    }

    /// The class `expr` evaluates to: a class by name, or `this` of a static
    /// method called on it.
    fn class_value(&self, at: &Reached<'a>, expr: &Expr) -> Option<ClassRef<'a>> {
        match expr {
            Expr::ClassRef(name) => self.class(at.path, name),
            Expr::This => at.this.filter(|(_, is_static)| *is_static).map(|t| t.0),
            _ => None,
        }
    }

    /// `class` and its bases, as far as each is a class of the program.
    fn chain(&self, class: ClassRef<'a>) -> Vec<ClassRef<'a>> {
        let mut out: Vec<ClassRef<'a>> = vec![class];
        while let Some((path, last)) = out.last().copied() {
            let base = last
                .extends_name
                .as_deref()
                .and_then(|name| self.class(path, name));
            match base {
                Some(base) if !out.iter().any(|c| std::ptr::eq(c.1, base.1)) => out.push(base),
                _ => break,
            }
        }
        out
    }
}

fn this_key(this: Option<(ClassRef<'_>, bool)>) -> Option<(usize, bool)> {
    this.map(|((_, class), is_static)| (std::ptr::from_ref(class) as usize, is_static))
}

fn extended(trace: &[String], name: String) -> Vec<String> {
    let mut trace = trace.to_vec();
    trace.push(name);
    trace
}

/// `expr` and every expression that runs when it is evaluated. The body of a
/// closure counts when the closure is called in place or is the callback of a
/// built-in array operation, or everywhere with `every_closure` (the worker
/// closure itself: what it creates runs on the worker).
fn exprs_run_by<'a>(expr: &'a Expr, every_closure: bool, out: &mut Vec<&'a Expr>) {
    let closure_runs = |child: &Expr| match expr {
        Expr::Call { callee, .. } | Expr::RegionCall { callee, .. } => {
            std::ptr::eq(callee.as_ref(), child)
        }
        Expr::ArrayForEach { .. }
        | Expr::ArrayMap { .. }
        | Expr::ArrayFilter { .. }
        | Expr::ArrayFind { .. }
        | Expr::ArrayFindIndex { .. }
        | Expr::ArrayFindLast { .. }
        | Expr::ArrayFindLastIndex { .. }
        | Expr::ArraySome { .. }
        | Expr::ArrayEvery { .. }
        | Expr::ArrayFlatMap { .. }
        | Expr::ArrayReduce { .. }
        | Expr::ArrayReduceRight { .. } => true,
        _ => false,
    };
    let enter = |closure: &'a Expr, out: &mut Vec<&'a Expr>| {
        if let Expr::Closure { body, .. } = closure {
            for stmt in body {
                stmt_exprs(stmt, &mut |_| {}, &mut |e| {
                    exprs_run_by(e, every_closure, out)
                });
            }
        }
    };
    out.push(expr);
    if matches!(expr, Expr::Closure { .. }) {
        if every_closure {
            enter(expr, out);
        }
        return;
    }
    perry_hir::walker::walk_expr_children(expr, &mut |child| {
        if !every_closure && matches!(child, Expr::Closure { .. }) && closure_runs(child) {
            enter(child, out);
        } else {
            exprs_run_by(child, every_closure, out);
        }
    });
}

/// `stmt` and the statements in it to `each`, their own expressions to `f`. A
/// closure that is a whole expression of a statement is only created there.
fn stmt_exprs<'a>(stmt: &'a Stmt, each: &mut dyn FnMut(&'a Stmt), f: &mut dyn FnMut(&'a Expr)) {
    each(stmt);
    let mut list = |stmts: &'a [Stmt], f: &mut dyn FnMut(&'a Expr)| {
        for s in stmts {
            stmt_exprs(s, each, f);
        }
    };
    match stmt {
        Stmt::Let { init, .. } => init.iter().for_each(&mut *f),
        Stmt::Expr(e) | Stmt::Return(Some(e), _) | Stmt::Throw(e) => f(e),
        Stmt::Return(None, _)
        | Stmt::Break
        | Stmt::Continue
        | Stmt::LabeledBreak(_)
        | Stmt::LabeledContinue(_)
        | Stmt::PreallocateBoxes(_)
        | Stmt::PreallocateTdzBoxes(_)
        | Stmt::ReleaseBoxes(_) => {}
        Stmt::If {
            condition,
            then_branch,
            else_branch,
        } => {
            f(condition);
            list(then_branch, f);
            list(else_branch.as_deref().unwrap_or_default(), f);
        }
        Stmt::While { condition, body } | Stmt::DoWhile { condition, body } => {
            f(condition);
            list(body, f);
        }
        Stmt::For {
            init,
            condition,
            update,
            body,
        } => {
            if let Some(init) = init.as_deref() {
                list(std::slice::from_ref(init), f);
            }
            condition.iter().chain(update).for_each(&mut *f);
            list(body, f);
        }
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            list(body, f);
            if let Some(catch) = catch {
                list(&catch.body, f);
            }
            list(finally.as_deref().unwrap_or_default(), f);
        }
        Stmt::Switch {
            discriminant,
            cases,
            ..
        } => {
            f(discriminant);
            for case in cases {
                case.test.iter().for_each(&mut *f);
                list(&case.body, f);
            }
        }
        Stmt::Labeled { body, .. } => list(std::slice::from_ref(body.as_ref()), f),
    }
}
