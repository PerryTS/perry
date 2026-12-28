//! A for-of over a source annotated `Map` or `Set` asks the value at its
//! entry whether its entries may be read by index (`lower::collection_walk`).
//! For the loops the facts prove (`perry_wpfacts` `collection_walks`) the
//! answer is known: `take_index_walks` leaves the question, the iterator's arm
//! and the completion state out, and the loop is the plain index loop. In a
//! loop that keeps the question, `read_pairs_by_slot` leaves out the pair of
//! an entry read by slot. `untrust_items` takes the annotation's types off its
//! bindings: its iterator may bring any value.
use crate::analysis::collect_local_refs_stmt;
use crate::ir::{Expr, Function, Module, Stmt, UnaryOp};
use crate::iterator_record::walk_stmt;
use crate::types::{LocalId, Type};
use crate::walker::{module_for_each_code_root_mut, walk_expr_children_mut};
use std::collections::{BTreeMap, BTreeSet};

mod item_types;
pub use item_types::untrust_items;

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
    let pick = Pick { proven, check };
    let mut taken = 0;
    each_list(module, &mut |list| {
        let mut at = 0;
        while at < list.len() {
            if let Some((len, walk)) = pick.index_walk(&list[at..]) {
                list.splice(at..at + len, walk);
                taken += 1;
            }
            at += 1;
        }
    });
    taken
}

/// Hand `f` every statement list of `module`, an outer list before those in
/// it.
pub(crate) fn each_list(module: &mut Module, f: &mut dyn FnMut(&mut Vec<Stmt>)) {
    let mut pick = Lists(f);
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
}

struct Pick<'a> {
    proven: &'a BTreeSet<u32>,
    check: bool,
}

struct Lists<'a>(&'a mut dyn FnMut(&mut Vec<Stmt>));

impl Lists<'_> {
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
        (self.0)(list);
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
}

impl Pick<'_> {
    /// The statements of a proven walk that starts `list` (its length there,
    /// and what replaces it), if they are the ones `CollectionWalk` makes:
    /// the question, `foreign`, then declarations up to the guarded loop.
    fn index_walk(&self, list: &[Stmt]) -> Option<(usize, Vec<Stmt>)> {
        let [
            Stmt::Let {
                id: iterator,
                init: Some(question),
                ..
            },
            Stmt::Let {
                id: foreign,
                init: Some(Expr::Compare { left, .. }),
                ..
            },
            ..,
        ] = list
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
        [
            Stmt::If {
                condition: Expr::Compare { left, right, .. },
                then_branch,
                else_branch: Some(else_branch),
            },
        ] => {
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

/// A loop over a Map that keeps its question and reads its entry `e` only as
/// `e[0]` and `e[1]` makes no pair in the collection's arm: key and value are
/// read where the pair would be made (the body may change the entry), and
/// `e[i]` is that slot, or the same read of the iterator's item. A proven
/// loop's pair is an array literal, which codegen takes apart itself.
/// Key and value are read under one test of the answer (`join_entry_reads`),
/// here and in a `[k, v]` head. `next_local` gives the module's first free
/// local. Returns the number of pairs left out.
pub fn read_pairs_by_slot(
    module: &mut Module,
    next_local: impl FnOnce(&Module) -> LocalId,
) -> usize {
    each_list(module, &mut |list| {
        for at in 1..list.len() {
            let item = match &list[at] {
                Stmt::Let {
                    init: Some(Expr::Conditional { then_expr, .. }),
                    ..
                } => match then_expr.as_ref() {
                    Expr::IndexGet { object, .. } => match object.as_ref() {
                        Expr::LocalGet(item) => *item,
                        _ => continue,
                    },
                    _ => continue,
                },
                _ => continue,
            };
            join_entry_reads(&mut list[at - 1..=at], item);
        }
    });
    // Per entry: its reads by slot, and the closures that hold it.
    let mut entries: BTreeMap<LocalId, [usize; 3]> = BTreeMap::new();
    each_list(module, &mut |list| {
        for at in 0..list.len() {
            let Some(entry) = pair_entry(&list[at]) else {
                continue;
            };
            let reads = entries.entry(entry).or_default();
            for s in &mut list[at + 1..] {
                walk_stmt(s, &mut |e| {
                    pair_reads(e, entry, &mut |_, slot| reads[slot] += 1)
                });
            }
        }
    });
    if entries.is_empty() {
        return 0;
    }
    let mut refs = Vec::new();
    module_for_each_code_root_mut(module, &mut |root| {
        let mut visited = Default::default();
        for s in root.stmts.iter() {
            collect_local_refs_stmt(s, &mut refs, &mut visited);
        }
    });
    let mut uses: BTreeMap<LocalId, usize> = BTreeMap::new();
    for id in refs {
        *uses.entry(id).or_default() += 1;
    }
    entries.retain(|id, [key, value, held]| {
        *held == 0 && *key + *value > 0 && uses.get(id) == Some(&(*key + *value))
    });
    if entries.is_empty() {
        return 0;
    }
    let mut next = next_local(module);
    let mut split = 0;
    each_list(module, &mut |list| {
        let mut at = 0;
        while at < list.len() {
            let entry = pair_entry(&list[at]).filter(|id| entries.contains_key(id));
            if let Some(entry) = entry {
                let lets = split_pair(&mut list[at..], entry, &entries[&entry], &mut next);
                list.splice(at..=at, lets);
                split += 1;
            }
            at += 1;
        }
    });
    split
}

/// The local bound to `arrayRecordForValue(foreign, item, [key, value])`.
fn pair_entry(s: &Stmt) -> Option<LocalId> {
    let Stmt::Let {
        id,
        mutable: false,
        init:
            Some(Expr::NativeMethodCall {
                module,
                method,
                args,
                ..
            }),
        ..
    } = s
    else {
        return None;
    };
    let [Expr::LocalGet(_), Expr::LocalGet(_), Expr::Array(pair, _)] = &args[..] else {
        return None;
    };
    (module == RUNTIME
        && method == "arrayRecordForValue"
        && matches!(
            &pair[..],
            [Expr::MapEntryKeyAt { .. }, Expr::MapEntryValueAt { .. }]
        ))
    .then_some(*id)
}

/// `list` starts with the binding of `entry`; its reads become reads of the
/// slots the returned declarations hold.
fn split_pair(
    list: &mut [Stmt],
    entry: LocalId,
    reads: &[usize; 3],
    next: &mut LocalId,
) -> Vec<Stmt> {
    let Stmt::Let {
        ty,
        byte_offset,
        init: Some(Expr::NativeMethodCall { args, .. }),
        ..
    } = &mut list[0]
    else {
        unreachable!("`pair_entry` matched it");
    };
    let (ty, at, args) = (ty.clone(), *byte_offset, std::mem::take(args));
    let Ok([foreign, item, Expr::Array(pair, _)]) = <[Expr; 3]>::try_from(args) else {
        unreachable!("`pair_entry` matched it");
    };
    let select = |then_expr: Expr, own: Expr| Expr::Conditional {
        byte_offset: at,
        condition: Box::new(foreign.clone()),
        then_expr: Box::new(then_expr),
        else_expr: Box::new(own),
    };
    let item_id = match &item {
        Expr::LocalGet(id) => *id,
        _ => unreachable!("`pair_entry` matched it"),
    };
    let first = *next;
    *next += 2;
    for s in &mut list[1..] {
        walk_stmt(s, &mut |e| {
            pair_reads(e, entry, &mut |read, slot| {
                if let Expr::IndexGet { object, .. } = read {
                    **object = item.clone();
                }
                let of_item = std::mem::replace(read, Expr::Undefined);
                *read = select(of_item, Expr::LocalGet(first + slot as LocalId));
            })
        });
    }
    let slots = pair.into_iter().enumerate();
    let slots = slots.filter(|(slot, _)| reads[*slot] > 0);
    let bind = |(slot, own): (usize, Expr)| Stmt::Let {
        lexical: false,
        byte_offset: at,
        id: first + slot as LocalId,
        name: format!("__walk_slot_{}", first + slot as LocalId),
        ty: match &ty {
            Type::Tuple(tys) => tys.get(slot).cloned().unwrap_or(Type::Any),
            _ => Type::Any,
        },
        mutable: false,
        init: Some(select(Expr::Undefined, own)),
    };
    let mut lets: Vec<Stmt> = slots.map(bind).collect();
    join_entry_reads(&mut lets, item_id);
    lets
}

/// `let k = foreign ? a : key; let v = foreign ? b : value` of one Map entry
/// become `foreign ? a : (item = value, key)` and `foreign ? b : item`: a
/// test between the two reads would make the second one check the Map's
/// header again. The collection's arm has no other use of `item`.
fn join_entry_reads(lets: &mut [Stmt], item: LocalId) {
    let [
        Stmt::Let {
            init:
                Some(Expr::Conditional {
                    condition: first,
                    else_expr: key,
                    ..
                }),
            ..
        },
        Stmt::Let {
            init:
                Some(Expr::Conditional {
                    condition: second,
                    else_expr: value,
                    ..
                }),
            ..
        },
    ] = lets
    else {
        return;
    };
    let one_answer = matches!((first.as_ref(), second.as_ref()),
        (Expr::LocalGet(a), Expr::LocalGet(b)) if a == b);
    let local = |e: &Expr| match e {
        Expr::LocalGet(id) => Some(*id),
        _ => None,
    };
    let one_entry = match (key.as_ref(), value.as_ref()) {
        (Expr::MapEntryKeyAt { map, idx }, Expr::MapEntryValueAt { map: m, idx: i }) => {
            local(map).is_some()
                && local(idx).is_some()
                && (local(map), local(idx)) == (local(m), local(i))
        }
        _ => false,
    };
    if !one_answer || !one_entry {
        return;
    }
    let value = std::mem::replace(value.as_mut(), Expr::LocalGet(item));
    let read_key = std::mem::replace(key.as_mut(), Expr::Undefined);
    **key = Expr::Sequence(vec![Expr::LocalSet(item, Box::new(value)), read_key]);
}

/// Hand `f` each read `entry[0]` and `entry[1]` in `e`, with its index, and
/// each closure that holds `entry`, with 2. A read that is more than a value
/// is left out: a callee (its receiver is `entry`), the operand of `delete`.
fn pair_reads(e: &mut Expr, entry: LocalId, f: &mut impl FnMut(&mut Expr, usize)) {
    let slot_of = |e: &Expr| {
        let Expr::IndexGet { object, index, .. } = e else {
            return None;
        };
        match (object.as_ref(), index.as_ref()) {
            (Expr::LocalGet(id), Expr::Integer(slot @ (0 | 1))) if *id == entry => {
                Some(*slot as usize)
            }
            _ => None,
        }
    };
    let more = match &*e {
        Expr::Closure { captures, .. } => {
            if captures.contains(&entry) {
                f(e, 2);
            }
            return;
        }
        Expr::Call { callee, .. }
        | Expr::CallSpread { callee, .. }
        | Expr::RegionCall { callee, .. }
        | Expr::JsCallValue { callee, .. }
        | Expr::Delete(callee) => slot_of(callee).is_some(),
        _ => false,
    };
    if more {
        return;
    }
    if let Some(slot) = slot_of(e) {
        return f(e, slot);
    }
    walk_expr_children_mut(e, &mut |c| pair_reads(c, entry, f));
}
