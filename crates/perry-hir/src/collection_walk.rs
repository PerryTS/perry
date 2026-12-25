//! A for-of over a source annotated `Map` or `Set` asks the value at its
//! entry whether its entries may be read by index (`lower::collection_walk`).
//! For the loops the facts prove (`perry_wpfacts` `collection_walks`) the
//! answer is known: `take_index_walks` leaves the question, the iterator's arm
//! and the completion state out, and the loop is the plain index loop.
use crate::ir::{Expr, Function, Module, Stmt, UnaryOp};
use crate::iterator_record::walk_stmt;
use crate::types::LocalId;
use crate::walker::walk_expr_children_mut;
use std::collections::BTreeSet;

const RUNTIME: &str = "__perry_runtime";
const QUESTION: &str = "collectionWalkIterator";

/// Take the index walk in each loop of `module` whose source offset is in
/// `proven`; returns their number. `check` keeps the question as
/// `collectionWalkProven`, which stops the program on a wrong answer. A loop
/// another pass has taken apart (a generator's) keeps its question.
pub fn take_index_walks(module: &mut Module, proven: &BTreeSet<u32>, check: bool) -> usize {
    if proven.is_empty() {
        return 0;
    }
    let mut pick = Pick {
        proven,
        check,
        taken: 0,
    };
    pick.list(&mut module.init);
    for global in &mut module.globals {
        global.init.iter_mut().for_each(|e| pick.expr(e));
    }
    for f in &mut module.functions {
        pick.function(f);
    }
    for class in &mut module.classes {
        class.extends_expr.iter_mut().for_each(|e| pick.expr(e));
        for field in class.fields.iter_mut().chain(&mut class.static_fields) {
            let exprs = field.key_expr.iter_mut().chain(&mut field.init);
            exprs.for_each(|e| pick.expr(e));
        }
        let accessors = class.getters.iter_mut().chain(&mut class.setters);
        class
            .constructor
            .iter_mut()
            .chain(&mut class.methods)
            .chain(&mut class.static_methods)
            .chain(accessors.map(|(_, f)| f))
            .chain(class.computed_members.iter_mut().map(|m| &mut m.function))
            .for_each(|f| pick.function(f));
    }
    pick.taken
}

struct Pick<'a> {
    proven: &'a BTreeSet<u32>,
    check: bool,
    taken: usize,
}

impl Pick<'_> {
    fn function(&mut self, f: &mut Function) {
        for p in &mut f.params {
            p.default.iter_mut().for_each(|e| self.expr(e));
        }
        self.list(&mut f.body);
    }

    fn expr(&mut self, e: &mut Expr) {
        if let Expr::Closure { body, .. } = e {
            self.list(body);
        }
        walk_expr_children_mut(e, &mut |c| self.expr(c));
    }

    fn list(&mut self, list: &mut Vec<Stmt>) {
        let mut at = 0;
        while at < list.len() {
            if let Some((len, walk)) = self.index_walk(&list[at..]) {
                list.splice(at..at + len, walk);
                self.taken += 1;
            }
            at += 1;
        }
        list.iter_mut().for_each(|s| self.stmt(s));
    }

    fn stmt(&mut self, s: &mut Stmt) {
        match s {
            Stmt::Let { init: Some(e), .. }
            | Stmt::Expr(e)
            | Stmt::Throw(e)
            | Stmt::Return(Some(e), _) => self.expr(e),
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.expr(condition);
                self.list(then_branch);
                else_branch.iter_mut().for_each(|b| self.list(b));
            }
            Stmt::While { condition, body } | Stmt::DoWhile { condition, body } => {
                self.expr(condition);
                self.list(body);
            }
            Stmt::For {
                init,
                condition,
                update,
                body,
            } => {
                init.iter_mut().for_each(|s| self.stmt(s));
                condition.iter_mut().for_each(|e| self.expr(e));
                update.iter_mut().for_each(|e| self.expr(e));
                self.list(body);
            }
            Stmt::Labeled { body, .. } => self.stmt(body),
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                self.list(body);
                catch.iter_mut().for_each(|c| self.list(&mut c.body));
                finally.iter_mut().for_each(|b| self.list(b));
            }
            Stmt::Switch {
                discriminant,
                cases,
                ..
            } => {
                self.expr(discriminant);
                for case in cases {
                    case.test.iter_mut().for_each(|e| self.expr(e));
                    self.list(&mut case.body);
                }
            }
            _ => {}
        }
    }

    /// The statements of a proven walk that starts `list` (its length there,
    /// and what replaces it), if they are the ones `CollectionWalk` makes:
    /// the question, `foreign`, then declarations up to the guarded loop.
    fn index_walk(&self, list: &[Stmt]) -> Option<(usize, Vec<Stmt>)> {
        let [Stmt::Let {
            id: iterator,
            init: Some(question),
            ..
        }, Stmt::Let {
            id: foreign,
            init: Some(Expr::Compare { left, .. }),
            ..
        }, ..] = list
        else {
            return None;
        };
        let Expr::NativeMethodCall {
            module,
            method,
            byte_offset,
            ..
        } = question
        else {
            return None;
        };
        if module != RUNTIME
            || method != QUESTION
            || !self.proven.contains(byte_offset)
            || !matches!(left.as_ref(), Expr::LocalGet(id) if id == iterator)
        {
            return None;
        }
        let end = list.iter().position(|s| !matches!(s, Stmt::Let { .. }))?;
        let Stmt::Try {
            body,
            catch: Some(catch),
            finally,
            forof_completion: Some(state),
            ..
        } = &list[end]
        else {
            return None;
        };
        // The completion state, and the flag try/finally lowering adds, only
        // steer the close of an iterator.
        let mut flags = BTreeSet::from([*state]);
        flags.extend(body.iter().filter_map(|s| match s {
            Stmt::Let { id, name, .. } if name.starts_with("__finally_exited_") => Some(*id),
            _ => None,
        }));
        let settled = |list: &[Stmt]| {
            let mut list = list.to_vec();
            settle(&mut list, *foreign, &flags);
            list
        };
        let (error, _) = catch.param.as_ref()?;
        let finally = settled(finally.as_deref().unwrap_or_default());
        if !finally.is_empty() || !rethrows(&settled(&catch.body), *error) {
            return None;
        }
        let mut walk = settled(&list[2..end]);
        walk.extend(settled(body));
        // The iterator's locals are left without a use. A flag may still be
        // read by a snapshot another pass took of it.
        let mut gone = BTreeSet::from([*iterator, *foreign]);
        let mut used = BTreeSet::new();
        walk.retain(|s| match s {
            Stmt::Let { id, name, .. }
                if name.starts_with("__walk_next_") || name.starts_with("__walk_value_") =>
            {
                gone.insert(*id);
                false
            }
            _ => true,
        });
        for s in &mut walk {
            walk_stmt(s, &mut |e| locals(e, &mut used));
        }
        if !used.is_disjoint(&gone) {
            return None;
        }
        walk.retain(
            |s| !matches!(s, Stmt::Let { id, .. } if flags.contains(id) && !used.contains(id)),
        );
        if self.check {
            let mut proven = question.clone();
            if let Expr::NativeMethodCall { method, .. } = &mut proven {
                *method = "collectionWalkProven".to_string();
            }
            walk.insert(0, Stmt::Expr(proven));
        }
        Some((end + 1, walk))
    }
}

/// `list` when `foreign` is false: each choice on it is its other arm, and what
/// is left only to write a flag is dropped.
fn settle(list: &mut Vec<Stmt>, foreign: LocalId, flags: &BTreeSet<LocalId>) {
    let mut out = Vec::with_capacity(list.len());
    for mut s in list.drain(..) {
        if let Stmt::If {
            condition: Expr::LocalGet(id),
            else_branch,
            ..
        } = &mut s
        {
            if *id == foreign {
                let mut own = else_branch.take().unwrap_or_default();
                settle(&mut own, foreign, flags);
                out.append(&mut own);
                continue;
            }
        }
        settle_stmt(&mut s, foreign, flags);
        let entry = matches!(&s, Stmt::Let { name, init: Some(Expr::Undefined), .. }
            if name.starts_with("__walk_entry_"));
        if !entry && !inert(&s, flags) {
            out.push(s);
        }
    }
    *list = out;
}

fn settle_stmt(s: &mut Stmt, foreign: LocalId, flags: &BTreeSet<LocalId>) {
    let each = |list: &mut Vec<Stmt>| settle(list, foreign, flags);
    let own = |e: &mut Expr| own_arm(e, foreign);
    match s {
        Stmt::Let { init: Some(e), .. }
        | Stmt::Expr(e)
        | Stmt::Throw(e)
        | Stmt::Return(Some(e), _) => own(e),
        Stmt::If {
            condition,
            then_branch,
            else_branch,
        } => {
            own(condition);
            each(then_branch);
            else_branch.iter_mut().for_each(each);
        }
        Stmt::While { condition, body } | Stmt::DoWhile { condition, body } => {
            own(condition);
            each(body);
        }
        Stmt::For {
            init,
            condition,
            update,
            body,
        } => {
            if let Some(init) = init {
                settle_stmt(init, foreign, flags);
            }
            condition.iter_mut().chain(update).for_each(own);
            each(body);
        }
        Stmt::Labeled { body, .. } => settle_stmt(body, foreign, flags),
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            each(body);
            catch.iter_mut().for_each(|c| each(&mut c.body));
            finally.iter_mut().for_each(each);
        }
        Stmt::Switch {
            discriminant,
            cases,
            ..
        } => {
            own(discriminant);
            for case in cases {
                case.test.iter_mut().for_each(own);
                each(&mut case.body);
            }
        }
        _ => {}
    }
}

/// Does `s` only read locals and write constants or locals to `flags`?
fn inert(s: &Stmt, flags: &BTreeSet<LocalId>) -> bool {
    match s {
        Stmt::Expr(Expr::LocalSet(id, value)) => flags.contains(id) && quiet(value),
        Stmt::If {
            condition,
            then_branch,
            else_branch,
        } => {
            reads_flag(condition, flags)
                && then_branch
                    .iter()
                    .chain(else_branch.iter().flatten())
                    .all(|s| inert(s, flags))
        }
        _ => false,
    }
}

fn quiet(e: &Expr) -> bool {
    matches!(
        e,
        Expr::LocalGet(_) | Expr::Number(_) | Expr::Integer(_) | Expr::Bool(_)
    )
}

/// A comparison of a flag with a constant, or its negation.
fn reads_flag(e: &Expr, flags: &BTreeSet<LocalId>) -> bool {
    match e {
        Expr::Unary {
            op: UnaryOp::Not,
            operand,
            ..
        } => reads_flag(operand, flags),
        Expr::Compare { left, right, .. } => {
            matches!(left.as_ref(), Expr::LocalGet(id) if flags.contains(id)) && quiet(right)
        }
        _ => false,
    }
}

/// Does a handler with this `body` only throw what it caught, `error`?
fn rethrows(body: &[Stmt], error: LocalId) -> bool {
    match body {
        [Stmt::Throw(Expr::LocalGet(id))] => *id == error,
        [Stmt::If {
            condition: Expr::Compare { left, right, .. },
            then_branch,
            else_branch: Some(else_branch),
        }] => {
            quiet(left)
                && quiet(right)
                && rethrows(then_branch, error)
                && rethrows(else_branch, error)
        }
        _ => false,
    }
}

/// Every choice on `foreign` in `e` is its arm for the collection itself.
fn own_arm(e: &mut Expr, foreign: LocalId) {
    let is_foreign = |e: &Expr| matches!(e, Expr::LocalGet(id) if *id == foreign);
    let own = match e {
        Expr::Conditional {
            condition,
            else_expr,
            ..
        } if is_foreign(condition) => Some(else_expr.as_mut()),
        Expr::NativeMethodCall {
            module,
            method,
            args,
            ..
        } if module == RUNTIME && method == "arrayRecordForValue" => match &mut args[..] {
            [mode, _, own] if is_foreign(mode) => Some(own),
            _ => None,
        },
        _ => None,
    };
    if let Some(own) = own {
        *e = std::mem::replace(own, Expr::Undefined);
        return own_arm(e, foreign);
    }
    walk_expr_children_mut(e, &mut |c| own_arm(c, foreign));
}

fn locals(e: &mut Expr, used: &mut BTreeSet<LocalId>) {
    match e {
        Expr::LocalGet(id) | Expr::LocalSet(id, _) | Expr::Update { id, .. } => {
            used.insert(*id);
        }
        Expr::Closure { captures, .. } => used.extend(captures.iter().copied()),
        _ => {}
    }
    walk_expr_children_mut(e, &mut |c| locals(c, used));
}
