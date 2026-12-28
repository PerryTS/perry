//! The HIR shape of a Temporal Dead Zone check on a module-level lexical
//! binding (#11826).
//!
//! A module-level `let`/`const` lives in a module global. A read that can run
//! before the declarator has initialized the binding carries a check in the
//! HIR itself, so every later pass and the backend see it in the tree:
//!
//! - `Call(ExternFuncRef(TDZ_CHECK), [LocalGet(id), String(name)])` throws
//!   `ReferenceError: Cannot access '<name>' before initialization` while the
//!   binding still holds the `TAG_TDZ` sentinel and evaluates to `undefined`
//!   otherwise. A guarded read is `Sequence([check, <read of id>])`.
//! - `Call(ExternFuncRef(TDZ_CHECK_THEN), [LocalGet(id), String(name), value])`
//!   evaluates `value` first, then performs the same check, and evaluates to
//!   `value`. A guarded write is `LocalSet(id, check_then)`: the right-hand
//!   side runs before PutValue throws, as the spec orders it.
//!
//! The `LocalGet(id)` argument names the binding whose slot is tested; it is
//! never a value read. A pass that rewrites reads (constant folding, copy
//! propagation) must leave it alone, because it must observe the slot
//! itself. A backend reads the slot's raw bits; the module global of every id
//! named by a check is seeded with `TAG_TDZ` instead of `undefined`.
//!
//! Reads that provably run after initialization carry no check. Which reads
//! need one is decided by `lower::module_tdz`.

use std::collections::HashSet;

use crate::ir::{Class, Expr, Function, Module, Stmt};
use crate::types::{LocalId, Type};
use crate::walker::walk_expr_children;

/// Check the binding, evaluate to `undefined`.
pub const TDZ_CHECK: &str = "js_tdz_check_binding";
/// Evaluate the value, check the binding, evaluate to the value.
pub const TDZ_CHECK_THEN: &str = "js_tdz_check_binding_then";
/// The unconditional throw a read that always runs in the dead zone becomes.
pub const TDZ_THROW: &str = "js_throw_reference_error_tdz";

pub(crate) fn extern_call(name: &str, args: Vec<Expr>, byte_offset: u32) -> Expr {
    Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::ExternFuncRef {
            name: name.to_string(),
            param_types: Vec::new(),
            return_type: Type::Any,
        }),
        args,
        type_args: Vec::new(),
        byte_offset,
        callee_text: None,
    }
}

/// `check(id)`: throws while `id` is uninitialized.
pub fn check(id: LocalId, name: &str, byte_offset: u32) -> Expr {
    extern_call(
        TDZ_CHECK,
        vec![Expr::LocalGet(id), Expr::String(name.to_string())],
        byte_offset,
    )
}

/// `check_then(id, value)`: evaluates `value`, then throws while `id` is
/// uninitialized, else yields `value`.
pub fn check_then(id: LocalId, name: &str, value: Expr, byte_offset: u32) -> Expr {
    extern_call(
        TDZ_CHECK_THEN,
        vec![Expr::LocalGet(id), Expr::String(name.to_string()), value],
        byte_offset,
    )
}

/// The ReferenceError a dead-zone access throws.
pub fn throw(name: &str, byte_offset: u32) -> Expr {
    extern_call(TDZ_THROW, vec![Expr::String(name.to_string())], byte_offset)
}

/// The binding a check expression tests, when `expr` is one.
pub fn checked_binding(expr: &Expr) -> Option<LocalId> {
    let (Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. }) = expr else {
        return None;
    };
    let Expr::ExternFuncRef { name, .. } = callee.as_ref() else {
        return None;
    };
    if name != TDZ_CHECK && name != TDZ_CHECK_THEN {
        return None;
    }
    match args.first() {
        Some(Expr::LocalGet(id)) => Some(*id),
        _ => None,
    }
}

/// The access a guarded read performs: `access` when `expr` is
/// `Sequence([check(id), access])` or `Sequence([LocalGet(id), access])` (the
/// read of a cell checks by itself), `expr` itself otherwise (repeated, so a
/// chain of lifted checks is seen through). A check adds only a throw, never a
/// value, so an analysis that asks what an expression evaluates to (a static
/// path, a call target) looks through it; an analysis about effects or about
/// the binding's slot must not.
pub fn without_checks(mut expr: &Expr) -> &Expr {
    while let Expr::Sequence(parts) = expr {
        match parts.as_slice() {
            [read, access] if is_read_check(read) || matches!(read, Expr::LocalGet(_)) => {
                expr = access
            }
            _ => break,
        }
    }
    expr
}

/// True when `expr` is a dead-zone operation (`check`, `check_then` or
/// `throw`): an operation of its own kind, told by its runtime callee, not a
/// call of the program (a check inside `f(x)` and the call `f(x)` are two
/// sites that share a start).
pub fn is_dead_zone_op(expr: &Expr) -> bool {
    matches!(expr, Expr::Call { callee, .. } | Expr::RegionCall { callee, .. }
        if is_dead_zone_callee(callee))
}

/// True when `callee` is the runtime callee of a dead-zone operation
/// (`check`, `check_then` or `throw`). A call through it is no call of the
/// program, even where it starts at the offset of one.
pub fn is_dead_zone_callee(callee: &Expr) -> bool {
    matches!(callee, Expr::ExternFuncRef { name, .. }
        if name == TDZ_CHECK || name == TDZ_CHECK_THEN || name == TDZ_THROW)
}

/// True when `expr` is a read check `check(id)` (not `check_then`).
pub fn is_read_check(expr: &Expr) -> bool {
    matches!(expr, Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. }
        if args.len() == 2
            && matches!(callee.as_ref(), Expr::ExternFuncRef { name, .. } if name == TDZ_CHECK)
            && matches!(args.first(), Some(Expr::LocalGet(_))))
}

/// Visit the value operand of a `check_then` (the only operand that is an
/// ordinary expression). Returns false when `expr` is not a check.
pub fn for_each_check_value_mut(expr: &mut Expr, f: &mut dyn FnMut(&mut Expr)) -> bool {
    if checked_binding(expr).is_none() {
        return false;
    }
    if let Expr::Call { args, .. } | Expr::RegionCall { args, .. } = expr {
        for arg in args.iter_mut().skip(2) {
            f(arg);
        }
    }
    true
}

/// Every binding some check in `module` names: the module globals a backend
/// seeds with the TDZ sentinel.
pub fn checked_ids(module: &Module) -> HashSet<LocalId> {
    let mut ids = HashSet::new();
    for_each_module_expr(module, &mut |expr| {
        if let Some(id) = checked_binding(expr) {
            ids.insert(id);
        }
    });
    ids
}

/// Visit every expression of `module` (module init, functions, class
/// members, closure bodies), parents before children.
/// Every expression of an item, nested closure bodies included (the
/// pieces of [`for_each_module_expr`]).
pub fn for_each_expr_in<'a>(e: &'a Expr, f: &mut dyn FnMut(&'a Expr)) {
    f(e);
    if let Expr::Closure { body, .. } = e {
        for_each_stmts_expr(body, f);
    }
    walk_expr_children(e, &mut |child| for_each_expr_in(child, f));
}
pub fn for_each_stmts_expr<'a>(list: &'a [Stmt], f: &mut dyn FnMut(&'a Expr)) {
    for stmt in list {
        for_each_stmt_part(stmt, &mut |part| match part {
            Part::Expr(e) => for_each_expr_in(e, f),
            Part::Stmts(inner) => for_each_stmts_expr(inner, f),
        });
    }
}
pub fn for_each_function_expr<'a>(func: &'a Function, f: &mut dyn FnMut(&'a Expr)) {
    for param in &func.params {
        if let Some(default) = &param.default {
            for_each_expr_in(default, f);
        }
    }
    for_each_stmts_expr(&func.body, f);
}
pub fn for_each_class_expr<'a>(c: &'a Class, f: &mut dyn FnMut(&'a Expr)) {
    for decorator in &c.decorators {
        for arg in &decorator.args {
            for_each_expr_in(arg, f);
        }
    }
    if let Some(extends) = &c.extends_expr {
        for_each_expr_in(extends, f);
    }
    if let Some(ctor) = &c.constructor {
        for_each_function_expr(ctor, f);
    }
    for m in c.methods.iter().chain(&c.static_methods) {
        for_each_function_expr(m, f);
    }
    for (_, m) in c.getters.iter().chain(&c.setters) {
        for_each_function_expr(m, f);
    }
    for member in &c.computed_members {
        for_each_expr_in(&member.key_expr, f);
        for_each_function_expr(&member.function, f);
    }
    for field in c.fields.iter().chain(&c.static_fields) {
        if let Some(key) = &field.key_expr {
            for_each_expr_in(key, f);
        }
        if let Some(init) = &field.init {
            for_each_expr_in(init, f);
        }
    }
}

/// Every statement of `list`, nested statement lists, `for` initializers,
/// labeled bodies and closure bodies included, each once (the declaration
/// census of perry-wpfacts `decl_units`).
pub fn for_each_stmt_deep(list: &[Stmt], f: &mut dyn FnMut(&Stmt)) {
    for stmt in list {
        stmt_deep(stmt, f);
    }
}
/// The statements inside expression `e` (closure bodies), each once.
pub fn for_each_expr_stmt_deep(e: &Expr, f: &mut dyn FnMut(&Stmt)) {
    if let Expr::Closure { body, .. } = e {
        for_each_stmt_deep(body, f);
    }
    walk_expr_children(e, &mut |child| for_each_expr_stmt_deep(child, f));
}
fn stmt_deep(stmt: &Stmt, f: &mut dyn FnMut(&Stmt)) {
    f(stmt);
    match stmt {
        Stmt::Labeled { body, .. } => return stmt_deep(body, f),
        Stmt::For {
            init: Some(init), ..
        } => f(init),
        _ => {}
    }
    for_each_stmt_part(stmt, &mut |part| match part {
        Part::Expr(e) => for_each_expr_stmt_deep(e, f),
        Part::Stmts(inner) => for_each_stmt_deep(inner, f),
    });
}

/// Every statement of `list` and of its nested statement lists, closure
/// bodies NOT included: the statements that run in the list's own function.
pub fn for_each_stmt_shallow(list: &[Stmt], f: &mut dyn FnMut(&Stmt)) {
    for stmt in list {
        f(stmt);
        if let Stmt::Labeled { body, .. } = stmt {
            for_each_stmt_shallow(std::slice::from_ref(&**body), f);
            continue;
        }
        if let Stmt::For {
            init: Some(init), ..
        } = stmt
        {
            f(init);
        }
        for_each_stmt_part(stmt, &mut |part| {
            if let Part::Stmts(inner) = part {
                for_each_stmt_shallow(inner, f);
            }
        });
    }
}

/// Every expression of `list` that runs in the list's own function:
/// closure bodies NOT entered (the closure expression itself is visited).
pub fn for_each_stmts_expr_shallow(list: &[Stmt], f: &mut dyn FnMut(&Expr)) {
    fn expr(e: &Expr, f: &mut dyn FnMut(&Expr)) {
        f(e);
        walk_expr_children(e, &mut |child| expr(child, f));
    }
    for stmt in list {
        for_each_stmt_part(stmt, &mut |part| match part {
            Part::Expr(e) => expr(e, f),
            Part::Stmts(inner) => for_each_stmts_expr_shallow(inner, f),
        });
    }
}

/// Every statement list of `list` itself and of its nested lists (closure
/// bodies included), each once: the lists whose statements are lowered in
/// sequence, so a statement can look at the ones after it.
pub fn for_each_stmt_list_deep(list: &[Stmt], f: &mut dyn FnMut(&[Stmt])) {
    f(list);
    for stmt in list {
        for_each_stmt_part(stmt, &mut |part| match part {
            Part::Expr(e) => for_each_expr_stmt_list(e, f),
            Part::Stmts(inner) => for_each_stmt_list_deep(inner, f),
        });
    }
}
fn for_each_expr_stmt_list(e: &Expr, f: &mut dyn FnMut(&[Stmt])) {
    if let Expr::Closure { body, .. } = e {
        for_each_stmt_list_deep(body, f);
    }
    walk_expr_children(e, &mut |child| for_each_expr_stmt_list(child, f));
}
fn for_each_function_stmt_list(func: &Function, f: &mut dyn FnMut(&[Stmt])) {
    for param in &func.params {
        if let Some(default) = &param.default {
            for_each_expr_stmt_list(default, f);
        }
    }
    for_each_stmt_list_deep(&func.body, f);
}

/// Every statement list of `module` (module init, functions, class members),
/// nested lists and closure bodies included.
pub fn for_each_module_stmt_list(module: &Module, f: &mut dyn FnMut(&[Stmt])) {
    for_each_stmt_list_deep(&module.init, f);
    for func in &module.functions {
        for_each_function_stmt_list(func, f);
    }
    for c in &module.classes {
        if let Some(extends) = &c.extends_expr {
            for_each_expr_stmt_list(extends, f);
        }
        if let Some(ctor) = &c.constructor {
            for_each_function_stmt_list(ctor, f);
        }
        for m in c.methods.iter().chain(&c.static_methods) {
            for_each_function_stmt_list(m, f);
        }
        for (_, m) in c.getters.iter().chain(&c.setters) {
            for_each_function_stmt_list(m, f);
        }
        for member in &c.computed_members {
            for_each_expr_stmt_list(&member.key_expr, f);
            for_each_function_stmt_list(&member.function, f);
        }
        for field in c.fields.iter().chain(&c.static_fields) {
            if let Some(key) = &field.key_expr {
                for_each_expr_stmt_list(key, f);
            }
            if let Some(init) = &field.init {
                for_each_expr_stmt_list(init, f);
            }
        }
    }
}

pub fn for_each_module_expr<'a>(module: &'a Module, f: &mut dyn FnMut(&'a Expr)) {
    for_each_stmts_expr(&module.init, f);
    for func in &module.functions {
        for_each_function_expr(func, f);
    }
    for c in &module.classes {
        for_each_class_expr(c, f);
    }
}

pub(crate) enum Part<'a> {
    Expr(&'a Expr),
    Stmts(&'a [Stmt]),
}

/// Visit a statement's expressions and nested statement lists, in order.
pub(crate) fn for_each_stmt_part<'a>(stmt: &'a Stmt, f: &mut dyn FnMut(Part<'a>)) {
    match stmt {
        Stmt::Let { init, .. } => {
            if let Some(init) = init {
                f(Part::Expr(init));
            }
        }
        Stmt::Expr(expr) | Stmt::Throw(expr) => f(Part::Expr(expr)),
        Stmt::Return(expr, _) => {
            if let Some(expr) = expr {
                f(Part::Expr(expr));
            }
        }
        Stmt::If {
            condition,
            then_branch,
            else_branch,
        } => {
            f(Part::Expr(condition));
            f(Part::Stmts(then_branch));
            if let Some(else_branch) = else_branch {
                f(Part::Stmts(else_branch));
            }
        }
        Stmt::While { condition, body } => {
            f(Part::Expr(condition));
            f(Part::Stmts(body));
        }
        Stmt::DoWhile { body, condition } => {
            f(Part::Stmts(body));
            f(Part::Expr(condition));
        }
        Stmt::For {
            init,
            condition,
            update,
            body,
        } => {
            if let Some(init) = init {
                for_each_stmt_part(init, f);
            }
            if let Some(condition) = condition {
                f(Part::Expr(condition));
            }
            f(Part::Stmts(body));
            if let Some(update) = update {
                f(Part::Expr(update));
            }
        }
        Stmt::Labeled { body, .. } => for_each_stmt_part(body, f),
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            f(Part::Stmts(body));
            if let Some(catch) = catch {
                f(Part::Stmts(&catch.body));
            }
            if let Some(finally) = finally {
                f(Part::Stmts(finally));
            }
        }
        Stmt::Switch {
            discriminant,
            cases,
            ..
        } => {
            f(Part::Expr(discriminant));
            for case in cases {
                if let Some(test) = &case.test {
                    f(Part::Expr(test));
                }
                f(Part::Stmts(&case.body));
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
