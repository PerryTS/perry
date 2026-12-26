//! The source positions of bodies copied between modules.
//!
//! A node's byte offsets name its source construct, and the whole-program
//! facts of a module are keyed by them (`folded_call::Site`, the element
//! offsets, the call spans). An offset names one construct only inside one
//! source text: a body inlined from another module that kept its offsets
//! could stand at the offset of an unrelated construct of the destination,
//! and then take the facts proven for that construct.
//!
//! So a copied body gets positions no other construct of the destination
//! has: the span it occupies, moved as a whole past every position the
//! module holds. Two copies of one copied body share their positions (they
//! are one construct), and 0 (no position) stays 0. A moved position lies
//! past the end of the module's own text, so it resolves to no line of it.
use crate::ir::*;

/// Where a provisional span starts ([`ForeignPositions::provisional`]): no
/// module text is this long.
const PROVISIONAL: u32 = 1 << 31;

/// Allocator of the positions past a module's own.
pub struct ForeignPositions {
    next: u32,
    /// The provisional spans handed out, as (start, length), ascending.
    spans: Vec<(u32, u32)>,
    next_provisional: u32,
}

impl ForeignPositions {
    /// Positions past every position `module` holds now.
    pub fn new(module: &mut Module) -> Self {
        let mut max = 0;
        in_module(module, &mut |p| max = max.max(*p));
        Self {
            next: max.saturating_add(1),
            spans: Vec::new(),
            next_provisional: PROVISIONAL,
        }
    }

    /// The positions of copies looked at by themselves, in no module: two
    /// bodies that differ in nothing a copy keeps are equal with them.
    pub fn apart() -> Self {
        Self {
            next: 1,
            spans: Vec::new(),
            next_provisional: PROVISIONAL,
        }
    }

    /// Give the copied `function` positions of its own.
    pub fn function(&mut self, function: &mut Function) {
        relocate(&mut self.next, PROVISIONAL, |f| in_function(function, f));
    }

    /// Give the copied `class` positions of its own.
    pub fn class(&mut self, class: &mut Class) {
        relocate(&mut self.next, PROVISIONAL, |f| in_class(class, f));
    }

    /// Give `function`, which the module may or may not end up holding a
    /// copy of, provisional positions. [`Self::settle`] makes them final, so
    /// a body that was never copied moves no position of the module.
    pub fn provisional(&mut self, function: &mut Function) {
        let start = self.next_provisional;
        relocate(&mut self.next_provisional, u32::MAX, |f| {
            in_function(function, f)
        });
        if self.next_provisional > start {
            self.spans.push((start, self.next_provisional - start));
        }
    }

    /// Make the provisional positions `module` holds final.
    pub fn settle(mut self, module: &mut Module) {
        if self.spans.is_empty() {
            return;
        }
        let spans = std::mem::take(&mut self.spans);
        let span_of = |p: u32| spans.partition_point(|&(start, _)| start <= p) - 1;
        let mut used = vec![false; spans.len()];
        in_module(module, &mut |p| {
            if *p >= PROVISIONAL {
                used[span_of(*p)] = true;
            }
        });
        if !used.contains(&true) {
            return;
        }
        let bases: Vec<Option<u32>> = used
            .into_iter()
            .zip(&spans)
            .map(|(used, &(_, len))| {
                let base = self.next;
                let end = base.checked_add(len).filter(|&e| used && e < PROVISIONAL)?;
                self.next = end;
                Some(base)
            })
            .collect();
        in_module(module, &mut |p| {
            if *p >= PROVISIONAL {
                let i = span_of(*p);
                // No room: the construct has no position, and no facts.
                *p = bases[i].map_or(0, |base| base + (*p - spans[i].0));
            }
        });
    }
}

/// Move the span of the positions `visit` yields to start at `next`, and
/// `next` past it. A span that would reach `limit` is dropped: its
/// constructs have no position, and no facts.
fn relocate(next: &mut u32, limit: u32, mut visit: impl FnMut(&mut dyn FnMut(&mut u32))) {
    let (mut min, mut max) = (u32::MAX, 0);
    visit(&mut |p| {
        if *p != 0 {
            min = min.min(*p);
            max = max.max(*p);
        }
    });
    if max == 0 {
        return;
    }
    let base = *next;
    match base.checked_add(max - min + 1).filter(|&end| end < limit) {
        Some(end) => {
            *next = end;
            visit(&mut |p| {
                if *p != 0 {
                    *p = *p - min + base;
                }
            });
        }
        None => visit(&mut |p| *p = 0),
    }
}

/// Every source position of `module`'s code.
fn in_module(module: &mut Module, f: &mut dyn FnMut(&mut u32)) {
    f(&mut module.byte_offset);
    in_stmts(&mut module.init, f);
    for function in &mut module.functions {
        in_function(function, f);
    }
    for class in &mut module.classes {
        in_class(class, f);
    }
    for global in &mut module.globals {
        if let Some(init) = &mut global.init {
            in_expr(init, f);
        }
    }
}

fn in_function(function: &mut Function, f: &mut dyn FnMut(&mut u32)) {
    f(&mut function.byte_offset);
    in_params(&mut function.params, f);
    in_decorators(&mut function.decorators, f);
    in_stmts(&mut function.body, f);
}

fn in_params(params: &mut [Param], f: &mut dyn FnMut(&mut u32)) {
    for param in params {
        f(&mut param.byte_offset);
        if let Some(default) = &mut param.default {
            in_expr(default, f);
        }
        in_decorators(&mut param.decorators, f);
    }
}

fn in_decorators(decorators: &mut [Decorator], f: &mut dyn FnMut(&mut u32)) {
    for decorator in decorators {
        f(&mut decorator.byte_offset);
        for arg in &mut decorator.args {
            in_expr(arg, f);
        }
    }
}

fn in_class(class: &mut Class, f: &mut dyn FnMut(&mut u32)) {
    for function in class
        .constructor
        .iter_mut()
        .chain(&mut class.methods)
        .chain(&mut class.static_methods)
        .chain(
            class
                .getters
                .iter_mut()
                .chain(&mut class.setters)
                .map(|(_, f)| f),
        )
        .chain(class.computed_members.iter_mut().map(|m| &mut m.function))
    {
        in_function(function, f);
    }
    if let Some(extends) = &mut class.extends_expr {
        in_expr(extends, f);
    }
    for member in &mut class.computed_members {
        in_expr(&mut member.key_expr, f);
    }
    for field in class.fields.iter_mut().chain(&mut class.static_fields) {
        f(&mut field.byte_offset);
        in_decorators(&mut field.decorators, f);
        for e in field.key_expr.iter_mut().chain(field.init.iter_mut()) {
            in_expr(e, f);
        }
    }
    in_decorators(&mut class.decorators, f);
}

fn in_stmts(body: &mut [Stmt], f: &mut dyn FnMut(&mut u32)) {
    for stmt in body {
        in_stmt(stmt, f);
    }
}

fn in_stmt(stmt: &mut Stmt, f: &mut dyn FnMut(&mut u32)) {
    match stmt {
        Stmt::Let {
            init, byte_offset, ..
        } => {
            f(byte_offset);
            if let Some(e) = init {
                in_expr(e, f);
            }
        }
        Stmt::Expr(e) | Stmt::Throw(e) => in_expr(e, f),
        Stmt::Return(e, byte_offset) => {
            f(byte_offset);
            if let Some(e) = e {
                in_expr(e, f);
            }
        }
        Stmt::If {
            condition,
            then_branch,
            else_branch,
        } => {
            in_expr(condition, f);
            in_stmts(then_branch, f);
            if let Some(b) = else_branch {
                in_stmts(b, f);
            }
        }
        Stmt::While { condition, body } | Stmt::DoWhile { body, condition } => {
            in_expr(condition, f);
            in_stmts(body, f);
        }
        Stmt::For {
            init,
            condition,
            update,
            body,
        } => {
            if let Some(s) = init {
                in_stmt(s, f);
            }
            for e in condition.iter_mut().chain(update.iter_mut()) {
                in_expr(e, f);
            }
            in_stmts(body, f);
        }
        Stmt::Labeled { body, .. } => in_stmt(body, f),
        Stmt::Try {
            body,
            catch,
            finally,
            byte_offset,
            ..
        } => {
            f(byte_offset);
            in_stmts(body, f);
            if let Some(c) = catch {
                in_stmts(&mut c.body, f);
            }
            if let Some(b) = finally {
                in_stmts(b, f);
            }
        }
        Stmt::Switch {
            discriminant,
            cases,
            byte_offset,
        } => {
            f(byte_offset);
            in_expr(discriminant, f);
            for case in cases {
                if let Some(test) = &mut case.test {
                    in_expr(test, f);
                }
                in_stmts(&mut case.body, f);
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

fn in_expr(e: &mut Expr, f: &mut dyn FnMut(&mut u32)) {
    at_node(e, f);
    if let Expr::Closure { params, body, .. } = e {
        in_params(params, f);
        in_stmts(body, f);
        return;
    }
    crate::walker::walk_expr_children_mut(e, &mut |child| in_expr(child, f));
}

/// The positions `e` itself carries.
fn at_node(e: &mut Expr, f: &mut dyn FnMut(&mut u32)) {
    match e {
        Expr::Binary { byte_offset, .. }
        | Expr::Compare { byte_offset, .. }
        | Expr::Logical { byte_offset, .. }
        | Expr::Conditional { byte_offset, .. }
        | Expr::NativeMethodCall { byte_offset, .. }
        | Expr::Yield { byte_offset, .. }
        | Expr::StaticFieldSet { byte_offset, .. }
        | Expr::RefreshClassExprCaptures { byte_offset, .. }
        | Expr::StaticMethodCall { byte_offset, .. }
        | Expr::ObjectSuperMethodCall { byte_offset, .. }
        | Expr::ErrorNewWithCause { byte_offset, .. }
        | Expr::ErrorNewWithOptions { byte_offset, .. }
        | Expr::AggregateErrorNew { byte_offset, .. }
        | Expr::DynamicImport { byte_offset, .. }
        | Expr::Closure { byte_offset, .. }
        | Expr::Await(_, byte_offset)
        | Expr::SuperCall(_, byte_offset)
        | Expr::ErrorNew(_, byte_offset)
        | Expr::TypeErrorNew(_, byte_offset)
        | Expr::RangeErrorNew(_, byte_offset)
        | Expr::ReferenceErrorNew(_, byte_offset)
        | Expr::SyntaxErrorNew(_, byte_offset) => f(byte_offset),
        Expr::Call {
            byte_offset,
            byte_end,
            ..
        }
        | Expr::CallSpread {
            byte_offset,
            byte_end,
            ..
        }
        | Expr::PropertyGet {
            byte_offset,
            byte_end,
            ..
        }
        | Expr::PropertySet {
            byte_offset,
            byte_end,
            ..
        }
        | Expr::PropertyUpdate {
            byte_offset,
            byte_end,
            ..
        }
        | Expr::New {
            byte_offset,
            byte_end,
            ..
        }
        | Expr::NewDynamic {
            byte_offset,
            byte_end,
            ..
        }
        | Expr::NewDynamicSpread {
            byte_offset,
            byte_end,
            ..
        } => {
            f(byte_offset);
            f(byte_end);
        }
        Expr::IndexGet {
            byte_offset,
            byte_end,
            element_offset,
            ..
        }
        | Expr::IndexSet {
            byte_offset,
            byte_end,
            element_offset,
            ..
        }
        | Expr::IndexUpdate {
            byte_offset,
            byte_end,
            element_offset,
            ..
        }
        | Expr::PutValueSet {
            byte_offset,
            byte_end,
            element_offset,
            ..
        } => {
            f(byte_offset);
            f(byte_end);
            f(element_offset);
        }
        Expr::BufferIndexGet { element_offset, .. }
        | Expr::BufferIndexSet { element_offset, .. }
        | Expr::Uint8ArrayGet { element_offset, .. }
        | Expr::Uint8ArraySet { element_offset, .. } => f(element_offset),
        _ => {}
    }
}

#[cfg(test)]
#[path = "source_positions_tests.rs"]
mod tests;
