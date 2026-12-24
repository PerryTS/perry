//! Closures made while a class is defined (in a static initializer, a computed
//! key or the heritage) are held twice: by the statement that defines the class
//! and by the class itself. Both have one function id, so one body is compiled
//! for them. `shared_mutable_capture` rewrites the body that declares the
//! captured bindings; the class's copy has to follow it.

use std::collections::{HashMap, HashSet};

use super::shared_mutable_capture::{class_member_fns, for_each_child_stmt, for_each_top_expr};
use crate::ir::*;
use crate::types::FuncId;
use crate::walker::{walk_expr_children, walk_expr_children_mut};

pub(super) fn follow_declaring_bodies(module: &mut Module) {
    let mut wanted = HashSet::new();
    for class in &mut module.classes {
        definition_exprs(class, &mut |e| collect(e, &mut wanted));
    }
    if wanted.is_empty() {
        return;
    }
    let mut find = Find {
        wanted,
        found: HashMap::new(),
    };
    let functions = module.functions.iter();
    for f in functions.chain(module.classes.iter().flat_map(class_member_fns)) {
        f.body.iter().for_each(|s| find.stmt(s));
    }
    module.init.iter().for_each(|s| find.stmt(s));
    for class in &mut module.classes {
        definition_exprs(class, &mut |e| replace(e, &find.found));
    }
}

/// What runs when `class` is defined.
fn definition_exprs(class: &mut Class, f: &mut dyn FnMut(&mut Expr)) {
    for field in &mut class.static_fields {
        field.init.iter_mut().for_each(&mut *f);
    }
    let keys = class.fields.iter_mut().chain(&mut class.static_fields);
    keys.filter_map(|field| field.key_expr.as_mut())
        .for_each(&mut *f);
    for member in &mut class.computed_members {
        f(&mut member.key_expr);
    }
    if let Some(parent) = &mut class.extends_expr {
        f(parent);
    }
}

fn collect(e: &Expr, wanted: &mut HashSet<FuncId>) {
    if let Expr::Closure { func_id, .. } = e {
        wanted.insert(*func_id);
        return;
    }
    walk_expr_children(e, &mut |child| collect(child, wanted));
}

fn replace(e: &mut Expr, found: &HashMap<FuncId, Expr>) {
    if let Expr::Closure { func_id, .. } = e {
        if let Some(closure) = found.get(func_id) {
            *e = closure.clone();
        }
        return;
    }
    walk_expr_children_mut(e, &mut |child| replace(child, found));
}

struct Find {
    wanted: HashSet<FuncId>,
    found: HashMap<FuncId, Expr>,
}

impl Find {
    fn stmt(&mut self, s: &Stmt) {
        for_each_top_expr(s, &mut |e| self.expr(e));
        for_each_child_stmt(s, &mut |child| self.stmt(child));
    }

    fn expr(&mut self, e: &Expr) {
        if let Expr::Closure { func_id, body, .. } = e {
            if self.wanted.contains(func_id) {
                self.found.entry(*func_id).or_insert_with(|| e.clone());
            }
            body.iter().for_each(|s| self.stmt(s));
        }
        walk_expr_children(e, &mut |child| self.expr(child));
    }
}
