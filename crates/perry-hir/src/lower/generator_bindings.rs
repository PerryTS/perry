//! `[...g()]` and `Array.from(g())` where `g` is a local that only ever holds
//! sync generator functions.
//!
//! Such a call returns a generator, which is its own iterator, so it is drained
//! without asking for one, as a call of a top-level `function*` is. That needs
//! every write of the local, and one can stand after the call or in a closure:
//! the calls are rewritten when the whole module is lowered. A local that is
//! read for anything but a call does not qualify: through the value the program
//! can reach the generators' prototype and give it another `@@iterator`.

use std::collections::{HashMap, HashSet};

use super::loop_head_cells::{each_part_mut, Part};
use crate::ir::*;
use crate::types::{FuncId, LocalId};
use crate::walker::{module_for_each_code_root_mut, walk_expr_children_mut};

pub(super) fn drain_generator_calls(module: &mut Module) {
    let mut bindings = Bindings {
        declarations: module
            .functions
            .iter()
            .filter(|f| f.is_generator && !f.is_async)
            .map(|f| f.id)
            .collect(),
        ..Bindings::default()
    };
    module_for_each_code_root_mut(module, &mut |root| {
        stmts(root.stmts, &mut |node| bindings.note(node))
    });
    if bindings.generator.is_empty() {
        return;
    }
    // A parameter holds what the caller passes until its redeclaration runs.
    for class in &module.classes {
        let accessors = class.getters.iter().chain(&class.setters).map(|(_, f)| f);
        let computed = class.computed_members.iter().map(|m| &m.function);
        let methods = class.constructor.iter().chain(&class.methods);
        let methods = methods.chain(&class.static_methods);
        for f in methods.chain(accessors).chain(computed) {
            bindings.other.extend(f.params.iter().map(|p| p.id));
        }
    }
    for f in &module.functions {
        bindings.other.extend(f.params.iter().map(|p| p.id));
    }
    let Bindings {
        mut generator,
        other,
        escapes,
        ..
    } = bindings;
    generator.retain(|id| !other.contains(id) && escapes.get(id).is_none_or(|&n| n == 0));
    let generators = generator;
    if generators.is_empty() {
        return;
    }
    module_for_each_code_root_mut(module, &mut |root| {
        stmts(root.stmts, &mut |node| {
            if let Node::Expr(e) = node {
                drain(e, &generators);
            }
        })
    });
}

#[derive(Default)]
struct Bindings {
    /// The sync `function*` declarations that are functions of the module.
    declarations: HashSet<FuncId>,
    /// Locals some write gives a sync generator function.
    generator: HashSet<LocalId>,
    /// Locals some write gives anything else.
    other: HashSet<LocalId>,
    /// How often a local is read, less how often it is called.
    escapes: HashMap<LocalId, i32>,
}

impl Bindings {
    fn note(&mut self, node: Node<'_>) {
        match node {
            Node::Stmt(Stmt::Let {
                id,
                init: Some(value),
                ..
            }) => self.write(*id, value),
            Node::Stmt(Stmt::Try { catch: Some(c), .. }) => {
                self.other.extend(c.param.iter().map(|(id, _)| *id));
            }
            Node::Expr(Expr::LocalSet(id, value)) => self.write(*id, value),
            Node::Expr(Expr::Update { id, .. }) => {
                self.other.insert(*id);
            }
            Node::Expr(Expr::Closure { params, .. }) => {
                self.other.extend(params.iter().map(|p| p.id));
            }
            Node::Expr(Expr::WithSet {
                fallback: WithSetFallback::Local(id) | WithSetFallback::SloppyImplicit(id),
                ..
            }) => {
                self.other.insert(*id);
            }
            Node::Expr(Expr::LocalGet(id)) => *self.escapes.entry(*id).or_default() += 1,
            Node::Expr(Expr::Call { callee, .. } | Expr::RegionCall { callee, .. }) => {
                if let Expr::LocalGet(id) = callee.as_ref() {
                    *self.escapes.entry(*id).or_default() -= 1;
                }
            }
            _ => {}
        }
    }

    fn write(&mut self, id: LocalId, value: &Expr) {
        let is_generator = match value {
            Expr::Closure {
                is_generator,
                is_async,
                ..
            } => *is_generator && !*is_async,
            Expr::FuncRef(id) => self.declarations.contains(id),
            // The slot of a `var`: a call of it throws before any iteration.
            Expr::Undefined => return,
            _ => false,
        };
        if is_generator {
            self.generator.insert(id);
        } else {
            self.other.insert(id);
        }
    }
}

fn drain(e: &mut Expr, generators: &HashSet<LocalId>) {
    let is_generator_call = |e: &Expr| {
        matches!(e, Expr::Call { callee, .. } | Expr::RegionCall { callee, .. }
            if matches!(callee.as_ref(), Expr::LocalGet(id) if generators.contains(id)))
    };
    match e {
        Expr::ArraySpread(elements) => {
            for element in elements {
                if let ArrayElement::Spread(call) = element
                    && is_generator_call(call)
                {
                    let inner = std::mem::replace(call, Expr::Undefined);
                    *call = Expr::IteratorToArray(Box::new(inner));
                }
            }
        }
        Expr::ArrayFrom(source, _) if is_generator_call(source) => {
            let inner = std::mem::replace(source.as_mut(), Expr::Undefined);
            *e = Expr::IteratorToArray(Box::new(inner));
        }
        _ => {}
    }
}

enum Node<'a> {
    Stmt(&'a Stmt),
    Expr(&'a mut Expr),
}

/// Hand every statement and expression of `list` to `f`, closure bodies too.
fn stmts(list: &mut [Stmt], f: &mut dyn FnMut(Node<'_>)) {
    for stmt in list {
        f(Node::Stmt(stmt));
        let mut inner = &*stmt;
        while let Stmt::Labeled { body, .. } = inner {
            inner = body;
            f(Node::Stmt(inner));
        }
        if let Stmt::For {
            init: Some(init), ..
        } = inner
        {
            f(Node::Stmt(init));
        }
        each_part_mut(stmt, &mut |part| match part {
            Part::List(list) => stmts(list, f),
            Part::Expr(e) => expr(e, f),
        });
    }
}

fn expr(e: &mut Expr, f: &mut dyn FnMut(Node<'_>)) {
    f(Node::Expr(e));
    if let Expr::Closure { body, .. } = e {
        stmts(body, f);
    }
    walk_expr_children_mut(e, &mut |child| expr(child, f));
}
