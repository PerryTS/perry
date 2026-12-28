//! Temporal Dead Zone for module-level `let`/`const` bindings (#11826).
//!
//! Module evaluation runs `module.init` once, in order, so a module-level
//! lexical binding `X` declared by the top-level statement at index `d(X)` is
//! uninitialized exactly until that statement completes. The rule is static:
//!
//! 1. A read or write of `X` in top-level code at index `i <= d(X)` that is
//!    not inside a function always runs in the dead zone (the statement at
//!    `d(X)` itself only reaches it from `X`'s own initializer). It becomes the
//!    ReferenceError throw. Nothing at a later index ever sees the dead zone.
//! 2. A function body can run before `d(X)` completes only if it can be
//!    reached by then. Its *reach position* `p` is the first top-level index
//!    from which it can run:
//!    - a closure is created by the statement that contains it (or by the
//!      body that contains it, transitively), so `p` is that statement's index
//!      or the enclosing body's `p`;
//!    - a hoisted function declaration exists from the start, but it can only
//!      run once something refers to it: `p` is the least index of a top-level
//!      statement, or the least `p` of a body, that refers to it. A function
//!      the module exports is reachable from the start when an importer can
//!      run first (an import cycle), and so is a script-global function. A
//!      function value exists only through a reference to it (strict module
//!      code has no `with`, a module's functions are not global properties,
//!      and perry has no runtime `eval` that could name one), so a function
//!      nothing refers to and nothing exports never runs and needs no check;
//!    - a class's members exist from its definition on (reading a class
//!      before its definition is itself a dead-zone access), so its bodies
//!      take the class's position.
//!    Only a body with `p <= d(X)` can observe `X` uninitialized, and only
//!    its reads of `X` get the check (`crate::tdz_check`). Every other read is
//!    left exactly as it was.
//!
//! The check reads the binding's slot, which a backend seeds with the TDZ
//! sentinel; nothing else changes for a binding no check names.
//!
//! A module-level `var` has no dead zone: by the same reach rule, a read
//! that can run before its declarator sees `undefined`. Such a `var` gets
//! the hoisted `let v = undefined` a function body's `var` has, at the
//! module's start, so later passes see that value; a `var` read only after
//! its declarator is left as it was.
//!
//! The module's instantiation, not its body, gives a `var` its `undefined`
//! (16.2.1.7.3.1), and a cycle partner can call a function that stores into
//! the `var` in between. The hoisted declaration of such a `var` is a `let v;`
//! without a value: the binding still starts `undefined`, and the body keeps
//! what was stored (`Hoisted`).

use std::collections::{HashMap, HashSet};

use crate::ir::*;
use crate::tdz_check::{self, Part, for_each_stmt_part};
use crate::types::{FuncId, LocalId};
use crate::walker::{walk_expr_children, walk_expr_children_mut};

/// Facts the lowering knows and the HIR does not carry.
pub(crate) struct ModuleTdzFacts<'a> {
    /// Ids of the module-level `let`/`const` bindings.
    pub lexical_ids: &'a HashSet<LocalId>,
    /// `module.init` length when each top-level class was defined. A class
    /// without an entry is treated as defined at the start.
    pub class_positions: &'a HashMap<String, usize>,
    /// True when an importer of this module can run before its body (the
    /// module takes part in, or may take part in, an import cycle).
    pub exports_may_run_early: bool,
    /// The `var`s declared inside a top-level block, loop, `try` or `switch`
    /// that lowering already gave a hoisted `let v = undefined`.
    pub nested_vars: &'a [LocalId],
}

pub(crate) fn apply(module: &mut Module, facts: &ModuleTdzFacts<'_>) {
    let mut decl: HashMap<LocalId, (usize, String)> = HashMap::new();
    for (index, stmt) in module.init.iter().enumerate() {
        if let Stmt::Let { id, name, .. } = stmt {
            if facts.lexical_ids.contains(id) {
                decl.entry(*id).or_insert_with(|| (index, name.clone()));
            }
        }
    }
    let reach = function_positions(module, facts);
    let early_vars = early_read_vars(module, facts, &reach);
    apply_lexical(module, facts, decl, &reach);
    let hoisted = Hoisted::of(module, facts);
    hoisted.release_nested(module, facts.nested_vars);
    hoist_vars(module, early_vars, &hoisted);
}

fn apply_lexical(
    module: &mut Module,
    facts: &ModuleTdzFacts<'_>,
    decl: HashMap<LocalId, (usize, String)>,
    reach: &HashMap<FuncId, usize>,
) {
    if decl.is_empty() {
        return;
    }
    let last_decl = decl.values().map(|(index, _)| *index).max().unwrap_or(0);
    drop_needless_checks(module, facts, |at| Rw::strips(&decl, at), reach);

    for (index, stmt) in module.init.iter_mut().enumerate() {
        if index > last_decl {
            // Every binding is initialized; closures created here run later.
            break;
        }
        rw_stmt(
            stmt,
            &Rw {
                decl: &decl,
                threshold: index,
                direct_throws: true,
                strip: false,
                placeholders: false,
                reach: None,
            },
            0,
        );
    }
    for function in &mut module.functions {
        // A function nothing refers to never runs (see `function_positions`).
        let Some(&threshold) = reach.get(&function.id) else {
            continue;
        };
        if threshold <= last_decl {
            rw_function(function, &Rw::checks(&decl, threshold));
        }
    }
    for class in &mut module.classes {
        let threshold = facts.class_positions.get(&class.name).copied().unwrap_or(0);
        if threshold <= last_decl {
            rw_class(class, &Rw::checks(&decl, threshold), 0);
        }
    }
    // An importer in an import cycle can read an exported binding before this
    // module's body reaches its declarator, with no check of this module's
    // own naming it. Name each exported binding once, right after its
    // declarator (a no-op there), so its global is seeded with the dead-zone
    // sentinel and its getter throws while the sentinel is still there.
    //
    // A CommonJS module has no such binding: what it exports are properties
    // of `module.exports`, which an importer that runs first finds unset,
    // never in a dead zone. The wrap's `export const X = _cjs.X` only names
    // the property: its getter reads `module.exports` live and the declarator
    // never stores X's global, so a sentinel seeded there would never be
    // cleared and the check would throw after initialization (#11987).
    if facts.exports_may_run_early && !module.is_commonjs_wrap() {
        let exported: HashSet<&str> = module
            .exports
            .iter()
            .filter_map(|export| match export {
                Export::Named { local, .. } => Some(local.as_str()),
                _ => None,
            })
            .collect();
        let mut after: Vec<(usize, LocalId, String, u32)> = module
            .init
            .iter()
            .enumerate()
            .filter_map(|(index, stmt)| match stmt {
                Stmt::Let {
                    id,
                    name,
                    byte_offset,
                    ..
                } if decl.get(id).is_some_and(|(at, _)| *at == index)
                    && exported.contains(name.as_str()) =>
                {
                    Some((index, *id, name.clone(), *byte_offset))
                }
                _ => None,
            })
            .collect();
        after.sort_by_key(|(index, ..)| std::cmp::Reverse(*index));
        for (index, id, name, at) in after {
            if let Stmt::Let {
                init: init @ None, ..
            } = &mut module.init[index]
            {
                *init = Some(Expr::Undefined);
            }
            module
                .init
                .insert(index + 1, Stmt::Expr(tdz_check::check(id, &name, at)));
        }
    }
    // A checked `let x;` must end its dead zone when the declaration runs:
    // give it the `undefined` initializer it means.
    let checked = tdz_check::checked_ids(module);
    for stmt in &mut module.init {
        if let Stmt::Let { id, init, .. } = stmt {
            if init.is_none() && checked.contains(id) && decl.contains_key(id) {
                *init = Some(Expr::Undefined);
            }
        }
    }
}

/// Removes the checks lowering placed (`LoweringContext::guard_builtin_alias`)
/// where the binding is always initialized: lowering places them before the
/// order of the module's statements and functions is known.
fn drop_needless_checks<'a>(
    module: &mut Module,
    facts: &ModuleTdzFacts<'_>,
    strips: impl Fn(usize) -> Rw<'a>,
    reach: &HashMap<FuncId, usize>,
) {
    for (index, stmt) in module.init.iter_mut().enumerate() {
        rw_stmt(stmt, &strips(index), 0);
    }
    for function in &mut module.functions {
        let threshold = reach.get(&function.id).copied().unwrap_or(usize::MAX);
        rw_function(function, &strips(threshold));
    }
    for class in &mut module.classes {
        let threshold = facts.class_positions.get(&class.name).copied().unwrap_or(0);
        rw_class(class, &strips(threshold), 0);
    }
}

/// Removes the checks of classes that the inliner copied to code which runs only
/// after the class is declared.
pub fn drop_needless_class_checks(module: &mut Module) {
    let mut decl: HashMap<LocalId, (usize, String)> = HashMap::new();
    for (index, stmt) in module.init.iter().enumerate() {
        if let Stmt::Let { id, name, .. } = stmt {
            if super::class_tdz::class_of_binding(name).is_some() {
                decl.insert(*id, (index, name.clone()));
            }
        }
    }
    if decl.is_empty() {
        return;
    }
    let facts = ModuleTdzFacts {
        lexical_ids: &HashSet::new(),
        class_positions: &super::class_tdz::starts(module),
        exports_may_run_early: false,
        nested_vars: &[],
    };
    let reach = function_positions(module, &facts);
    let strips = |at| Rw {
        reach: Some(&reach),
        ..Rw::strips(&decl, at)
    };
    drop_needless_checks(module, &facts, strips, &reach);
}

// ─── Module-level `var` ─────────────────────────────────────────────────────

/// The module-level `var`s a read can reach before their declarator: they
/// hold `undefined` until it runs (a `var` has no dead zone). Reach is the
/// lexical rule's: a top-level statement at an index `<= d(X)`, or a
/// function or class body whose reach position is `<= d(X)`.
fn early_read_vars(
    module: &Module,
    facts: &ModuleTdzFacts<'_>,
    reach: &HashMap<FuncId, usize>,
) -> Vec<(usize, Stmt)> {
    let mut decl: HashMap<LocalId, (usize, Stmt)> = HashMap::new();
    for (index, stmt) in module.init.iter().enumerate() {
        if let Stmt::Let {
            id,
            name,
            ty,
            mutable: true,
            ..
        } = stmt
        {
            if !facts.lexical_ids.contains(id) {
                decl.entry(*id).or_insert_with(|| {
                    let placeholder = Stmt::Let {
                        lexical: false,
                        byte_offset: 0, /*HPOS*/
                        id: *id,
                        name: name.clone(),
                        ty: ty.clone(),
                        mutable: true,
                        init: Some(Expr::Undefined),
                    };
                    (index, placeholder)
                });
            }
        }
    }
    // A function binding initialized at link time is no `var`: it holds its
    // function before any statement runs (16.2.1.7.3.1), never `undefined`.
    for (id, _) in module.link_time_function_bindings() {
        decl.remove(&id);
    }
    if decl.is_empty() {
        return Vec::new();
    }
    let mut early: HashSet<LocalId> = HashSet::new();
    let mut note = |accessed: &mut Accessed, position: usize| {
        for id in accessed.out.drain(..) {
            if decl.get(&id).is_some_and(|(index, _)| position <= *index) {
                early.insert(id);
            }
        }
    };
    let mut accessed = Accessed::default();
    for (index, stmt) in module.init.iter().enumerate() {
        accessed.stmt(stmt);
        note(&mut accessed, index);
    }
    for function in &module.functions {
        if let Some(&position) = reach.get(&function.id) {
            accessed.function(function);
            note(&mut accessed, position);
        }
    }
    for class in &module.classes {
        let position = facts.class_positions.get(&class.name).copied().unwrap_or(0);
        accessed.class(class);
        note(&mut accessed, position);
    }
    let mut out: Vec<(usize, Stmt)> = decl
        .into_iter()
        .filter(|(id, _)| early.contains(id))
        .map(|(_, entry)| entry)
        .collect();
    out.sort_by_key(|(index, _)| *index);
    out
}

/// A function body's `var` gets a hoisted `let v = undefined` before its
/// declarator; a module-level one a read can reach early gets the same at the
/// module's start, so every later pass sees the `undefined` it holds.
fn hoist_vars(module: &mut Module, vars: Vec<(usize, Stmt)>, hoisted: &Hoisted) {
    for (at, (_, mut placeholder)) in vars.into_iter().enumerate() {
        hoisted.release(&mut placeholder);
        module.init.insert(at, placeholder);
    }
}

/// The bindings that can hold a value before the module's body starts: a
/// module an importer can run before (an import cycle), and a function or
/// class body of it that writes the binding. Every such binding is a module
/// global, whose storage starts `undefined`.
struct Hoisted {
    stored_early: HashSet<LocalId>,
}

impl Hoisted {
    fn of(module: &Module, facts: &ModuleTdzFacts<'_>) -> Self {
        let mut accessed = Accessed::default();
        if facts.exports_may_run_early {
            for function in &module.functions {
                accessed.function(function);
            }
            for class in &module.classes {
                accessed.class(class);
            }
        }
        Hoisted {
            stored_early: accessed.written,
        }
    }

    /// Take the value from a hoisted `let v = undefined` whose binding can
    /// already hold one. The declaration stays: it says that the binding
    /// can be `undefined`.
    fn release(&self, placeholder: &mut Stmt) {
        if let Stmt::Let { id, name, init, .. } = placeholder {
            // Without a value these two names mean the target's constants.
            if self.stored_early.contains(id)
                && !matches!(name.as_str(), "__platform__" | "__plugins__")
                && matches!(init, Some(Expr::Undefined))
            {
                *init = None;
            }
        }
    }

    /// The hoisted declaration is the first one of its binding.
    fn release_nested(&self, module: &mut Module, nested: &[LocalId]) {
        for var in nested {
            let first = module
                .init
                .iter_mut()
                .find(|stmt| matches!(stmt, Stmt::Let { id, .. } if id == var));
            if let Some(placeholder) = first {
                self.release(placeholder);
            }
        }
    }
}

/// Every binding a piece of HIR accesses (`accessed_binding`), including in
/// the bodies of the closures it creates.
#[derive(Default)]
struct Accessed {
    out: Vec<LocalId>,
    /// The ones an assignment or an update gives a new value.
    written: HashSet<LocalId>,
}

impl Accessed {
    fn expr(&mut self, expr: &Expr) {
        if let Some(id) = accessed_binding(expr) {
            self.out.push(id);
        }
        if let Expr::LocalSet(id, _) | Expr::Update { id, .. } = expr {
            self.written.insert(*id);
        }
        if let Expr::Closure { params, body, .. } = expr {
            for param in params {
                if let Some(default) = &param.default {
                    self.expr(default);
                }
            }
            self.stmts(body);
        }
        walk_expr_children(expr, &mut |child| self.expr(child));
    }

    fn stmts(&mut self, stmts: &[Stmt]) {
        for stmt in stmts {
            self.stmt(stmt);
        }
    }

    fn stmt(&mut self, stmt: &Stmt) {
        for_each_stmt_part(stmt, &mut |part| match part {
            Part::Expr(expr) => self.expr(expr),
            Part::Stmts(stmts) => self.stmts(stmts),
        });
    }

    fn function(&mut self, function: &Function) {
        for param in &function.params {
            if let Some(default) = &param.default {
                self.expr(default);
            }
        }
        self.stmts(&function.body);
    }

    fn class(&mut self, class: &Class) {
        if let Some(extends) = &class.extends_expr {
            self.expr(extends);
        }
        let bodies = class
            .constructor
            .iter()
            .chain(&class.methods)
            .chain(&class.static_methods)
            .chain(class.getters.iter().map(|(_, f)| f))
            .chain(class.setters.iter().map(|(_, f)| f))
            .chain(class.computed_members.iter().map(|m| &m.function));
        for function in bodies {
            self.function(function);
        }
        for member in &class.computed_members {
            self.expr(&member.key_expr);
        }
        for field in class.fields.iter().chain(&class.static_fields) {
            if let Some(key) = &field.key_expr {
                self.expr(key);
            }
            if let Some(init) = &field.init {
                self.expr(init);
            }
        }
    }
}

// ─── Reach positions ────────────────────────────────────────────────────────

/// The reach position of every function and closure that can run at all. A
/// function without an entry is never referred to, exported or global: it never
/// runs. The inliner copies closures and their copies share one body in the
/// executable, so a closure's position is that of its earliest copy.
pub(super) fn function_positions(
    module: &Module,
    facts: &ModuleTdzFacts<'_>,
) -> HashMap<FuncId, usize> {
    let mut by_name: HashMap<&str, Vec<FuncId>> = HashMap::new();
    for function in &module.functions {
        by_name
            .entry(function.name.as_str())
            .or_default()
            .push(function.id);
    }
    let mut reach: HashMap<FuncId, usize> = HashMap::new();
    let mut work: Vec<FuncId> = Vec::new();
    fn lower(id: FuncId, pos: usize, reach: &mut HashMap<FuncId, usize>, work: &mut Vec<FuncId>) {
        if reach.get(&id).map_or(true, |old| pos < *old) {
            reach.insert(id, pos);
            work.push(id);
        }
    }

    if facts.exports_may_run_early {
        for function in &module.functions {
            let exported = function.is_exported
                || module
                    .exported_functions
                    .iter()
                    .any(|(_, id)| *id == function.id)
                || module.exports.iter().any(|export| {
                    matches!(export, Export::Named { local, .. } if *local == function.name)
                });
            if exported {
                lower(function.id, 0, &mut reach, &mut work);
            }
        }
    }
    for (_, id) in &module.script_global_functions {
        lower(*id, 0, &mut reach, &mut work);
    }
    for (index, stmt) in module.init.iter().enumerate() {
        let mut refs = Refs::new(&by_name);
        refs.stmt(stmt);
        for id in refs.out {
            lower(id, index, &mut reach, &mut work);
        }
    }
    for class in &module.classes {
        let pos = facts.class_positions.get(&class.name).copied().unwrap_or(0);
        let mut refs = Refs::new(&by_name);
        refs.class(class);
        refs.out
            .extend(class.static_accessor_fn_ids.iter().copied());
        for id in refs.out {
            lower(id, pos, &mut reach, &mut work);
        }
    }
    // What each body refers to; a closure's, over all its copies.
    let mut bodies: HashMap<FuncId, Vec<FuncId>> = HashMap::new();
    for function in &module.functions {
        let mut refs = Refs::new(&by_name);
        refs.function(function);
        bodies.entry(function.id).or_default().extend(refs.out);
    }
    tdz_check::for_each_module_expr(module, &mut |expr| {
        if let Expr::Closure { func_id, body, .. } = expr {
            let mut refs = Refs::new(&by_name);
            refs.stmts(body);
            bodies.entry(*func_id).or_default().extend(refs.out);
        }
    });
    while let Some(id) = work.pop() {
        let pos = reach[&id];
        for callee in bodies.get(&id).into_iter().flatten() {
            lower(*callee, pos, &mut reach, &mut work);
        }
    }
    reach
}

/// Every function a piece of HIR refers to and every closure it creates, not
/// what the closures' own bodies refer to.
struct Refs<'a> {
    by_name: &'a HashMap<&'a str, Vec<FuncId>>,
    out: Vec<FuncId>,
}

impl<'a> Refs<'a> {
    fn new(by_name: &'a HashMap<&'a str, Vec<FuncId>>) -> Self {
        Refs {
            by_name,
            out: Vec::new(),
        }
    }

    fn name(&mut self, name: &str) {
        if let Some(ids) = self.by_name.get(name) {
            self.out.extend(ids.iter().copied());
        }
    }

    fn expr(&mut self, expr: &Expr) {
        match expr {
            Expr::FuncRef(id) => self.out.push(*id),
            Expr::ExternFuncRef { name, .. } => self.name(name),
            Expr::Closure { func_id, .. } => self.out.push(*func_id),
            _ => {}
        }
        walk_expr_children(expr, &mut |child| self.expr(child));
    }

    fn stmts(&mut self, stmts: &[Stmt]) {
        for stmt in stmts {
            self.stmt(stmt);
        }
    }

    fn stmt(&mut self, stmt: &Stmt) {
        for_each_stmt_part(stmt, &mut |part| match part {
            Part::Expr(expr) => self.expr(expr),
            Part::Stmts(stmts) => self.stmts(stmts),
        });
    }

    fn decorators(&mut self, decorators: &[Decorator]) {
        for decorator in decorators {
            self.name(&decorator.name);
            for arg in &decorator.args {
                self.expr(arg);
            }
        }
    }

    fn function(&mut self, function: &Function) {
        self.decorators(&function.decorators);
        for param in &function.params {
            self.decorators(&param.decorators);
            if let Some(default) = &param.default {
                self.expr(default);
            }
        }
        self.stmts(&function.body);
    }

    fn field(&mut self, field: &ClassField) {
        self.decorators(&field.decorators);
        if let Some(key) = &field.key_expr {
            self.expr(key);
        }
        if let Some(init) = &field.init {
            self.expr(init);
        }
    }

    fn class(&mut self, class: &Class) {
        self.decorators(&class.decorators);
        if let Some(extends) = &class.extends_expr {
            self.expr(extends);
        }
        if let Some(ctor) = &class.constructor {
            self.function(ctor);
        }
        for function in class.methods.iter().chain(&class.static_methods) {
            self.function(function);
        }
        for (_, function) in class.getters.iter().chain(&class.setters) {
            self.function(function);
        }
        for member in &class.computed_members {
            self.expr(&member.key_expr);
            self.function(&member.function);
        }
        for field in class.fields.iter().chain(&class.static_fields) {
            self.field(field);
        }
    }
}

/// Whether an importer of this module can run before the module's body: true
/// when the module imports or re-exports another source module (an import
/// cycle needs an edge out of the module), or loads one at run time.
pub(crate) fn may_be_in_import_cycle(module: &Module) -> bool {
    if module
        .imports
        .iter()
        .any(|import| !import.type_only && !import.runtime_erased && !import.is_native)
    {
        return true;
    }
    if module.exports.iter().any(|export| {
        matches!(
            export,
            Export::ReExport { .. } | Export::ExportAll { .. } | Export::NamespaceReExport { .. }
        )
    }) {
        return true;
    }
    fn loads(expr: &Expr) -> bool {
        let mut found = matches!(expr, Expr::DynamicImport { .. });
        if let Expr::Closure { body, .. } = expr {
            found |= body.iter().any(stmt_loads);
        }
        walk_expr_children(expr, &mut |child| found |= loads(child));
        found
    }
    fn stmt_loads(stmt: &Stmt) -> bool {
        let mut found = false;
        for_each_stmt_part(stmt, &mut |part| match part {
            Part::Expr(expr) => found |= loads(expr),
            Part::Stmts(stmts) => found |= stmts.iter().any(stmt_loads),
        });
        found
    }
    let in_function = |function: &Function| {
        function.body.iter().any(stmt_loads)
            || function
                .params
                .iter()
                .any(|param| param.default.as_ref().is_some_and(loads))
    };
    module.init.iter().any(stmt_loads)
        || module.functions.iter().any(in_function)
        || module.classes.iter().any(|class| {
            class
                .constructor
                .iter()
                .chain(&class.methods)
                .chain(&class.static_methods)
                .chain(class.getters.iter().map(|(_, f)| f))
                .chain(class.setters.iter().map(|(_, f)| f))
                .chain(class.computed_members.iter().map(|m| &m.function))
                .any(in_function)
                || class
                    .fields
                    .iter()
                    .chain(&class.static_fields)
                    .any(|field| field.init.as_ref().is_some_and(loads))
        })
}

// ─── Rewrite ────────────────────────────────────────────────────────────────

struct Rw<'a> {
    decl: &'a HashMap<LocalId, (usize, String)>,
    /// A binding declared at index `>= threshold` may be uninitialized here.
    threshold: usize,
    /// True in top-level code outside any function: an access there always
    /// runs in the dead zone, so it throws without a check.
    direct_throws: bool,
    /// True when the walk removes the checks this position no longer needs
    /// (`apply_outside_cycles`) instead of adding the ones it does.
    strip: bool,
    /// True when `decl` holds only `lower::dead_zone` placeholders: each
    /// access throws, also in a synthesized closure, which must not capture
    /// the placeholder.
    placeholders: bool,
    /// The closures' reach positions, once the inliner may have copied them.
    reach: Option<&'a HashMap<FuncId, usize>>,
}

/// The accesses to the placeholder locals of `lower::dead_zone`, each of which
/// always runs in the dead zone of the binding the placeholder stands for.
pub(super) struct DeadAccesses(HashMap<LocalId, (usize, String)>);

impl DeadAccesses {
    pub(super) fn new(names: HashMap<LocalId, String>) -> Self {
        DeadAccesses(
            names
                .into_iter()
                .map(|(id, name)| (id, (0, name)))
                .collect(),
        )
    }

    fn rw(&self) -> Rw<'_> {
        Rw {
            direct_throws: true,
            placeholders: true,
            ..Rw::checks(&self.0, 0)
        }
    }

    pub(super) fn throw_in_stmts(&self, stmts: &mut [Stmt]) {
        rw_stmts(stmts, &self.rw(), 0);
    }

    pub(super) fn throw_in_expr(&self, expr: &mut Expr) {
        rw_expr(expr, &self.rw(), 0);
    }

    pub(super) fn throw_in_class(&self, class: &mut Class) {
        rw_class(class, &self.rw(), 0);
    }
}

impl<'a> Rw<'a> {
    fn checks(decl: &'a HashMap<LocalId, (usize, String)>, threshold: usize) -> Self {
        Rw {
            decl,
            threshold,
            direct_throws: false,
            strip: false,
            placeholders: false,
            reach: None,
        }
    }

    fn strips(decl: &'a HashMap<LocalId, (usize, String)>, threshold: usize) -> Self {
        Rw {
            strip: true,
            ..Rw::checks(decl, threshold)
        }
    }

    fn in_closure(&self, id: FuncId) -> Self {
        let earliest = self.reach.and_then(|reach| reach.get(&id).copied());
        Rw {
            threshold: earliest.map_or(self.threshold, |at| at.min(self.threshold)),
            reach: self.reach,
            strip: self.strip,
            direct_throws: self.placeholders,
            placeholders: self.placeholders,
            ..Rw::checks(self.decl, 0)
        }
    }

    /// True when a check of `id` here is one the position does not need: the
    /// binding is a module-level one declared before `threshold`.
    fn needless(&self, id: LocalId) -> bool {
        self.decl.contains_key(&id) && self.hit(id).is_none()
    }

    /// The binding's name when an access to `id` here can be in its dead zone.
    fn hit(&self, id: LocalId) -> Option<&'a str> {
        self.decl
            .get(&id)
            .filter(|(index, _)| *index >= self.threshold)
            .map(|(_, name)| name.as_str())
    }
}

fn rw_stmts(stmts: &mut [Stmt], rw: &Rw<'_>, at: u32) {
    for stmt in stmts {
        rw_stmt(stmt, rw, at);
    }
}

fn rw_stmt(stmt: &mut Stmt, rw: &Rw<'_>, at: u32) {
    let at = innermost(stmt.byte_offset(), at);
    match stmt {
        Stmt::Let { init, .. } => {
            if let Some(init) = init {
                rw_expr(init, rw, at);
            }
        }
        Stmt::Expr(expr) | Stmt::Throw(expr) => rw_expr(expr, rw, at),
        Stmt::Return(expr, _) => {
            if let Some(expr) = expr {
                rw_expr(expr, rw, at);
            }
        }
        Stmt::If {
            condition,
            then_branch,
            else_branch,
        } => {
            rw_expr(condition, rw, at);
            rw_stmts(then_branch, rw, at);
            if let Some(else_branch) = else_branch {
                rw_stmts(else_branch, rw, at);
            }
        }
        Stmt::While { condition, body } | Stmt::DoWhile { body, condition } => {
            rw_expr(condition, rw, at);
            rw_stmts(body, rw, at);
        }
        Stmt::For {
            init,
            condition,
            update,
            body,
        } => {
            if let Some(init) = init {
                rw_stmt(init, rw, at);
            }
            if let Some(condition) = condition {
                rw_expr(condition, rw, at);
            }
            if let Some(update) = update {
                rw_expr(update, rw, at);
            }
            rw_stmts(body, rw, at);
        }
        Stmt::Labeled { body, .. } => rw_stmt(body, rw, at),
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            rw_stmts(body, rw, at);
            if let Some(catch) = catch {
                rw_stmts(&mut catch.body, rw, at);
            }
            if let Some(finally) = finally {
                rw_stmts(finally, rw, at);
            }
        }
        Stmt::Switch {
            discriminant,
            cases,
            ..
        } => {
            rw_expr(discriminant, rw, at);
            for case in cases {
                if let Some(test) = &mut case.test {
                    rw_expr(test, rw, at);
                }
                rw_stmts(&mut case.body, rw, at);
            }
        }
        Stmt::Break
        | Stmt::Continue
        | Stmt::LabeledBreak(_)
        | Stmt::LabeledContinue(_)
        | Stmt::PreallocateBoxes(_)
        | Stmt::PreallocateTdzBoxes(_)
        | Stmt::ReleaseBoxes(_) => {}
    }
}

fn rw_decorators(decorators: &mut [Decorator], rw: &Rw<'_>, at: u32) {
    for arg in decorators.iter_mut().flat_map(|d| &mut d.args) {
        rw_expr(arg, rw, at);
    }
}

fn rw_function(function: &mut Function, rw: &Rw<'_>) {
    let at = function.byte_offset;
    rw_decorators(&mut function.decorators, rw, at);
    for param in &mut function.params {
        rw_decorators(&mut param.decorators, rw, at);
        if let Some(default) = &mut param.default {
            rw_expr(default, rw, at);
        }
    }
    rw_stmts(&mut function.body, rw, at);
}

fn rw_class(class: &mut Class, rw: &Rw<'_>, at: u32) {
    rw_decorators(&mut class.decorators, rw, at);
    if let Some(extends) = &mut class.extends_expr {
        rw_expr(extends, rw, at);
    }
    if let Some(ctor) = &mut class.constructor {
        rw_function(ctor, rw);
    }
    for function in class
        .methods
        .iter_mut()
        .chain(class.static_methods.iter_mut())
    {
        rw_function(function, rw);
    }
    for (_, function) in class.getters.iter_mut().chain(class.setters.iter_mut()) {
        rw_function(function, rw);
    }
    for member in &mut class.computed_members {
        rw_expr(&mut member.key_expr, rw, at);
        rw_function(&mut member.function, rw);
    }
    for field in class
        .fields
        .iter_mut()
        .chain(class.static_fields.iter_mut())
    {
        rw_decorators(&mut field.decorators, rw, at);
        if let Some(key) = &mut field.key_expr {
            rw_expr(key, rw, at);
        }
        if let Some(init) = &mut field.init {
            rw_expr(init, rw, at);
        }
    }
}

fn rw_expr(expr: &mut Expr, rw: &Rw<'_>, at: u32) {
    let at = innermost(expr.byte_offset(), at);
    if let Expr::Closure {
        func_id,
        params,
        body,
        captures,
        mutable_captures,
        ..
    } = expr
    {
        // A closure body runs when the closure is called, not where it is
        // created: it is checked, never a static throw.
        let inner = rw.in_closure(*func_id);
        if rw.placeholders {
            captures.retain(|id| !rw.decl.contains_key(id));
            mutable_captures.retain(|id| !rw.decl.contains_key(id));
        }
        for param in params.iter_mut() {
            if let Some(default) = &mut param.default {
                rw_expr(default, &inner, at);
            }
        }
        rw_stmts(body, &inner, at);
        return;
    }
    if rw.strip {
        strip_expr(expr, rw, at);
        return;
    }
    // An existing check's binding operand tests the slot; it is not a read.
    if tdz_check::for_each_check_value_mut(expr, &mut |value| rw_expr(value, rw, at)) {
        return;
    }
    walk_expr_children_mut(expr, &mut |child| rw_expr(child, rw, at));
    guard(expr, rw, at);
    lift_check(expr);
}

/// Removes the checks `rw` finds needless: `Sequence([check(x), access])`
/// becomes `access` and `check_then(x, value)` becomes `value`, the HIR the
/// access had before it was guarded.
fn strip_expr(expr: &mut Expr, rw: &Rw<'_>, at: u32) {
    if let Some(id) = tdz_check::checked_binding(expr) {
        tdz_check::for_each_check_value_mut(expr, &mut |value| rw_expr(value, rw, at));
        if rw.needless(id) {
            let taken = std::mem::replace(expr, Expr::Undefined);
            // A read check evaluates to `undefined`, `check_then` to its value.
            if let Expr::Call { mut args, .. } | Expr::RegionCall { mut args, .. } = taken {
                if args.len() > 2 {
                    *expr = args.swap_remove(2);
                }
            }
        }
        return;
    }
    // A sequence that held no check keeps its shape, also with one part: a
    // class definition holds its steps in one (`shared_first_evaluation`).
    let mut stripped = false;
    if let Expr::Sequence(parts) = expr {
        let whole = parts.len();
        let last = whole.saturating_sub(1);
        let mut index = 0;
        parts.retain(|part| {
            let keep = index == last
                || !(tdz_check::is_read_check(part)
                    && tdz_check::checked_binding(part).is_some_and(|id| rw.needless(id)));
            index += 1;
            keep
        });
        stripped = parts.len() < whole;
    }
    walk_expr_children_mut(expr, &mut |child| rw_expr(child, rw, at));
    if let Expr::Sequence(parts) = expr {
        if stripped && parts.len() == 1 {
            *expr = parts.pop().expect("one part");
        }
    }
}

/// Removes every check of a module-level binding from the functions of a
/// native file: native globals are static data, which has its first value
/// before any code runs.
pub(crate) fn remove_checks(module: &mut Module) {
    let decl: HashMap<LocalId, (usize, String)> = module
        .init
        .iter()
        .filter_map(|stmt| match stmt {
            Stmt::Let { id, name, .. } => Some((*id, (0, name.clone()))),
            _ => None,
        })
        .collect();
    for function in &mut module.functions {
        rw_function(function, &Rw::strips(&decl, usize::MAX));
    }
}

/// R-TDZ-DONE: the checks of a module outside every import cycle of the
/// whole program.
///
/// Lowering sees one module, so it assumes an importer may run before the
/// body whenever the module imports anything (`may_be_in_import_cycle`):
/// every exported function, and every function it reaches, gets checks.
/// While a module's body runs, no other module's code runs unless the module
/// loads, directly or through others, a module that loads it back: a cycle of
/// the program's load graph (static, deferred and dynamic edges alike). The
/// driver has that graph and calls this for every module outside every
/// cycle. It makes the HIR lowering would have made had it known: the export
/// checks right after their declarators go, and a function keeps a check of
/// `x` only when its reach position (`function_positions` without the
/// importer root) is at or before `x`'s declarator. A function that no
/// statement of the module reaches runs only from an importer, after the
/// whole body has run: it keeps none. Top-level code and class bodies do not
/// depend on importers and are left as they are.
pub fn apply_outside_cycles(module: &mut Module) {
    // A check right after its own declarator never throws; outside a cycle no
    // importer reads the binding before it, so it needs no sentinel either.
    let mut index = 1;
    while index < module.init.len() {
        let after_own_declarator = match (&module.init[index - 1], &module.init[index]) {
            (Stmt::Let { id, .. }, Stmt::Expr(check)) => {
                tdz_check::is_read_check(check) && tdz_check::checked_binding(check) == Some(*id)
            }
            _ => false,
        };
        if after_own_declarator {
            module.init.remove(index);
            super::class_tdz::shift_decl_stmts(module, index, -1);
        } else {
            index += 1;
        }
    }
    let mut decl: HashMap<LocalId, (usize, String)> = HashMap::new();
    for (index, stmt) in module.init.iter().enumerate() {
        if let Stmt::Let { id, name, .. } = stmt {
            if super::class_tdz::class_of_binding(name).is_none() {
                decl.entry(*id).or_insert_with(|| (index, name.clone()));
            }
        }
    }
    if decl.is_empty() {
        return;
    }
    // A class body runs from its declaration on; its start marker is the
    // earliest statement of the declaration (a class without one counts from
    // the start).
    let class_positions = super::class_tdz::starts(module);
    let no_lexical = HashSet::new();
    let reach = function_positions(
        module,
        &ModuleTdzFacts {
            lexical_ids: &no_lexical,
            class_positions: &class_positions,
            exports_may_run_early: false,
            nested_vars: &[],
        },
    );
    for function in &mut module.functions {
        let threshold = reach.get(&function.id).copied().unwrap_or(usize::MAX);
        let strips = Rw {
            reach: Some(&reach),
            ..Rw::strips(&decl, threshold)
        };
        rw_function(function, &strips);
    }
}

/// The binding an expression accesses by id (the read or write itself, not a
/// sub-expression).
fn accessed_binding(expr: &Expr) -> Option<LocalId> {
    match expr {
        Expr::LocalGet(id)
        | Expr::LocalSet(id, _)
        | Expr::Update { id, .. }
        | Expr::ArrayPop(id)
        | Expr::ArrayShift(id)
        | Expr::ArrayPush { array_id: id, .. }
        | Expr::ArrayPushSpread { array_id: id, .. }
        | Expr::ArrayUnshift { array_id: id, .. }
        | Expr::ArraySplice { array_id: id, .. }
        | Expr::ArrayCopyWithin { array_id: id, .. }
        | Expr::SetAdd { set_id: id, .. } => Some(*id),
        _ => None,
    }
}

/// The offset a check built for an access takes: the innermost construct
/// around the access that has one (a local's read or write has none).
fn innermost(own: Option<u32>, at: u32) -> u32 {
    own.filter(|&o| o != 0).unwrap_or(at)
}

/// `at`: the innermost construct's offset around the access (`innermost`).
fn guard(expr: &mut Expr, rw: &Rw<'_>, at: u32) {
    let Some(id) = accessed_binding(expr) else {
        return;
    };
    let Some(name) = rw.hit(id) else {
        return;
    };
    let taken = std::mem::replace(expr, Expr::Undefined);
    *expr = match (taken, rw.direct_throws) {
        // PutValue throws after the right-hand side has been evaluated.
        (Expr::LocalSet(_, value), true) => {
            Expr::Sequence(vec![*value, tdz_check::throw(name, at)])
        }
        (Expr::LocalSet(id, value), false) => {
            Expr::LocalSet(id, Box::new(tdz_check::check_then(id, name, *value, at)))
        }
        // Every other access reads the binding before anything else runs.
        (_, true) => tdz_check::throw(name, at),
        (access, false) => Expr::Sequence(vec![tdz_check::check(id, name, at), access]),
    };
}

/// `object.p`, `object[k]` and `callee(args)` evaluate their first operand
/// before anything else, so a check on that operand can precede the whole
/// expression: `(check, x).p` becomes `(check, x.p)`. This keeps the access
/// itself in the shape later passes recognize (a member read or a call of a
/// binding), and repeats up a chain like `x.a.b(c)`.
///
/// `delete x.p` evaluates the reference `x.p` first as well, and its operand
/// must stay a reference: `delete (check, x.p)` deletes nothing and returns
/// true, so the check is lifted to `(check, delete x.p)`.
fn lift_check(expr: &mut Expr) {
    let first = match expr {
        Expr::PropertyGet { object, .. }
        | Expr::IndexGet { object, .. }
        | Expr::RegionOut { object, .. } => object.as_mut(),
        Expr::Delete(operand) => operand.as_mut(),
        Expr::Call { callee, .. }
        | Expr::RegionCall { callee, .. }
        | Expr::CallSpread { callee, .. } => callee.as_mut(),
        _ => return,
    };
    let Expr::Sequence(parts) = first else {
        return;
    };
    let is_plain_check = parts.len() == 2
        && matches!(&parts[0], Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. }
            if args.len() == 2
                && matches!(callee.as_ref(), Expr::ExternFuncRef { name, .. } if name == tdz_check::TDZ_CHECK));
    if !is_plain_check {
        return;
    }
    let inner = parts.pop().expect("two parts");
    let check = parts.pop().expect("two parts");
    *first = inner;
    let access = std::mem::replace(expr, Expr::Undefined);
    *expr = Expr::Sequence(vec![check, access]);
}

#[cfg(test)]
#[path = "module_tdz_tests.rs"]
mod tests;
