//! Rule R-OWNER-CV: the values of a class evaluation's owner after its store.
//!
//! A class evaluated in a function body that reads its own name gets an
//! evaluation owner local (`ClassExprFresh::evaluation_owner`, perry-hir
//! `arm_class.rs` / `class_self_binding.rs`): declared `undefined` at the
//! body's entry and stored with the evaluated class object by the evaluation
//! (codegen `store_evaluation_owner`, before computed names, captures and
//! statics). Its node is the join of both, so every read of it, and every
//! class environment slot snapshotting it, held `undefined` beside the
//! class.
//!
//! * **Post-store reads.** An owner whose every write in the module is its
//!   entry `undefined` (or a bare declaration) or an evaluation of one
//!   template T (*clean*), stored by a top-level statement S of body B: a
//!   read of it in B outside closures, in a top-level statement after S or
//!   in the part of S that runs after the store (the rest of the sequence
//!   `(owner = <evaluation>, owner)` and of each sequence it leads), runs
//!   after the store of this activation
//!   and before any other write: it holds an evaluation of T, the class
//!   value of T and nothing else (`Gen::class_value`, which stands for every
//!   evaluation of T; rule C keeps a template evaluated more than once off
//!   `class_object_of`). Reads reachable from before the store (heritage,
//!   pre-store statements, closures, which may run at any time) keep the
//!   owner's node.
//! * **Dead pre-evaluation snapshots.** In a body that runs at most once as
//!   a whole (rule ONCE, `at_most_once == Some(0)`), a capture snapshot of
//!   class K (`RegisterClassCaptures`, `RefreshClassExprCaptures`) in a
//!   top-level statement before the statement evaluating K, where that
//!   evaluation's first-evaluation steps snapshot every capture of K again
//!   (`shared_first_evaluation` holds `RegisterClassCaptures` of K), writes
//!   K's environment and capture table before K exists. K's one evaluation
//!   overwrites each slot before any member of K can run, and only K's
//!   members (and constructs of K) read them: the write reaches no read and
//!   adds nothing to the environment. That needs K's one evaluation to be
//!   its template's shared first evaluation, the only path that runs those
//!   steps (codegen `class_first_evaluation::lower`). A declaration whose
//!   static parent is a binding of the same body (`evaluated_parent` with no
//!   runtime heritage, `class K extends P` after `P = ...`) takes the fresh
//!   path when that binding no longer holds the parent's first evaluation:
//!   no first-evaluation snapshot runs, and the template's capture table
//!   keeps what a pre-evaluation snapshot wrote. Such a K keeps its
//!   pre-evaluation snapshots.
//!
//! Structural: both are decided from the HIR once per module (`OwnerFacts`),
//! keyed by the address of the read or snapshot expression the walk meets.

use crate::model::NodeId;
use crate::pts::{FxHashMap, FxHashSet};
use crate::r#gen::{Fx, Gen};
use perry_hir::walker::{
    module_for_each_expr, stmt_any_expr, stmt_for_each_child, walk_expr_children,
};
use perry_hir::{Expr, Function, Module, Stmt};

/// The rule's facts for one module.
#[derive(Default)]
pub(crate) struct OwnerFacts {
    /// Read `LocalGet` address -> the template whose evaluation it holds.
    post_store: FxHashMap<usize, String>,
    /// Dead pre-evaluation snapshot addresses.
    dead: FxHashSet<usize>,
}

fn addr(e: &Expr) -> usize {
    e as *const Expr as usize
}

/// The evaluation a top-level statement runs as its first effect, the owner
/// it stores and the expressions of the statement that run after the store:
/// `ClassExprFresh` (its own `evaluation_owner`), `owner = ClassExprFresh`,
/// or a sequence whose first element is one of these (`(owner =
/// <evaluation>, owner)`, nested as a declaration's initializer nests it);
/// the rest of each such sequence runs after the store.
fn top_evaluation(s: &Stmt) -> Option<(&Expr, Option<u32>, Vec<&Expr>)> {
    let e = match s {
        Stmt::Let { init: Some(e), .. } | Stmt::Expr(e) => e,
        _ => return None,
    };
    fn store(e: &Expr) -> Option<(&Expr, Option<u32>, Vec<&Expr>)> {
        match e {
            Expr::ClassExprFresh {
                evaluation_owner, ..
            } => Some((e, *evaluation_owner, Vec::new())),
            Expr::LocalSet(o, v) if matches!(v.as_ref(), Expr::ClassExprFresh { .. }) => {
                Some((v.as_ref(), Some(*o), Vec::new()))
            }
            Expr::Sequence(v) => {
                let (first, rest) = v.split_first()?;
                let (f, o, mut after) = store(first)?;
                after.extend(rest);
                Some((f, o, after))
            }
            _ => None,
        }
    }
    store(e)
}

/// Every expression of `e` outside closures, `e` included.
fn each_expr<'e>(e: &'e Expr, f: &mut dyn FnMut(&'e Expr)) {
    f(e);
    if matches!(e, Expr::Closure { .. }) {
        return;
    }
    walk_expr_children(e, &mut |c| each_expr(c, f));
}

/// Every expression of statement `s` and its nested statements, outside
/// closures.
fn stmt_exprs<'e>(s: &'e Stmt, f: &mut dyn FnMut(&'e Expr)) {
    stmt_any_expr(s, &mut |e| {
        each_expr(e, f);
        false
    });
    stmt_for_each_child(s, &mut |c| stmt_exprs(c, f));
}

/// Every statement of `ss`, nested ones included (closures excluded).
fn each_stmt<'e>(ss: &'e [Stmt], f: &mut dyn FnMut(&'e Stmt)) {
    fn one<'e>(s: &'e Stmt, f: &mut dyn FnMut(&'e Stmt)) {
        f(s);
        stmt_for_each_child(s, &mut |c| one(c, f));
    }
    for s in ss {
        one(s, f);
    }
}

/// The clean owners of `m` (module docs): owner -> its one template.
fn clean_owners(m: &Module, bodies: &[&[Stmt]]) -> FxHashMap<u32, String> {
    let mut tmpl: FxHashMap<u32, Option<String>> = FxHashMap::default();
    let mut dirty: FxHashSet<u32> = FxHashSet::default();
    let note = |tmpl: &mut FxHashMap<u32, Option<String>>, o: u32, t: &str| {
        let e = tmpl.entry(o).or_insert_with(|| Some(t.to_string()));
        if e.as_deref() != Some(t) {
            *e = None;
        }
    };
    module_for_each_expr(m, &mut |e| match e {
        Expr::ClassExprFresh {
            template,
            evaluation_owner: Some(o),
            ..
        } => note(&mut tmpl, *o, template),
        Expr::LocalSet(o, v) => match v.as_ref() {
            Expr::ClassExprFresh { template, .. } => note(&mut tmpl, *o, template),
            _ => {
                dirty.insert(*o);
            }
        },
        Expr::Update { id, .. } | Expr::ScopedTemp { id, .. } => {
            dirty.insert(*id);
        }
        Expr::Closure {
            mutable_captures, ..
        } => dirty.extend(mutable_captures.iter().copied()),
        _ => {}
    });
    for body in bodies {
        each_stmt(body, &mut |s| match s {
            Stmt::Let { id, init, .. } => {
                let ok = match init {
                    None | Some(Expr::Undefined) | Some(Expr::ClassExprFresh { .. }) => true,
                    Some(Expr::Sequence(v)) => matches!(
                        v.as_slice(),
                        [Expr::LocalSet(o, f), Expr::LocalGet(g)]
                            if o == id && g == id
                                && matches!(f.as_ref(), Expr::ClassExprFresh { .. })
                    ),
                    Some(_) => false,
                };
                if !ok {
                    dirty.insert(*id);
                }
            }
            Stmt::Try {
                catch,
                forof_completion,
                ..
            } => {
                if let Some(Some((p, _))) = catch.as_ref().map(|c| c.param.as_ref()) {
                    dirty.insert(*p);
                }
                if let Some(c) = forof_completion {
                    dirty.insert(*c);
                }
            }
            Stmt::PreallocateBoxes(ids) | Stmt::PreallocateTdzBoxes(ids) => {
                dirty.extend(ids.iter().copied())
            }
            _ => {}
        });
    }
    tmpl.into_iter()
        .filter(|(o, _)| !dirty.contains(o))
        .filter_map(|(o, t)| Some((o, t?)))
        .collect()
}

/// Whether evaluation `e` is its template's shared first evaluation whenever
/// it runs first and its first-evaluation steps snapshot every capture of
/// its template (`RegisterClassCaptures` of it).
fn first_evaluation_snapshots<'e>(m: &Module, e: &'e Expr) -> Option<(&'e str, usize)> {
    let Expr::ClassExprFresh {
        template,
        shared_first_evaluation: Some(s),
        evaluated_parent,
        ..
    } = e
    else {
        return None;
    };
    // A static parent read from a binding of the body (no runtime heritage)
    // shares the first evaluation only while that binding holds the parent's
    // first evaluation; a rebound parent takes the fresh path, which runs no
    // first-evaluation snapshot (codegen `class_first_evaluation::lower`).
    if evaluated_parent.is_some()
        && !m
            .classes
            .iter()
            .any(|c| c.name == *template && c.extends_expr.is_some())
    {
        return None;
    }
    let steps: &[Expr] = match s.as_ref() {
        Expr::Sequence(v) => v,
        other => std::slice::from_ref(other),
    };
    steps.iter().find_map(|x| match x {
        Expr::RegisterClassCaptures {
            class_name,
            captures,
        } if class_name == template => Some((template.as_str(), captures.len())),
        _ => None,
    })
}

/// The rule's facts of one body.
fn body_facts(m: &Module, body: &[Stmt], clean: &FxHashMap<u32, String>, out: &mut OwnerFacts) {
    // Owner -> (template, index of the storing top-level statement).
    let mut stored: FxHashMap<u32, (&str, usize)> = FxHashMap::default();
    // Template -> (index of the evaluating statement, snapshot length).
    let mut evaluated: FxHashMap<&str, (usize, usize)> = FxHashMap::default();
    for (i, s) in body.iter().enumerate() {
        let Some((ev, owner, after)) = top_evaluation(s) else {
            continue;
        };
        let Expr::ClassExprFresh { template, .. } = ev else {
            continue;
        };
        if let Some(o) = owner {
            if clean.get(&o).map(String::as_str) == Some(template.as_str())
                && !stored.contains_key(&o)
            {
                stored.insert(o, (template.as_str(), i));
                for a in after {
                    each_expr(a, &mut |g| {
                        if matches!(g, Expr::LocalGet(id) if *id == o) {
                            out.post_store.insert(addr(g), template.clone());
                        }
                    });
                }
            }
        }
        if let Some((t, n)) = first_evaluation_snapshots(m, ev) {
            evaluated.entry(t).or_insert((i, n));
        }
    }
    if stored.is_empty() && evaluated.is_empty() {
        return;
    }
    for (i, s) in body.iter().enumerate() {
        stmt_exprs(s, &mut |e| match e {
            Expr::LocalGet(id) => {
                if let Some(&(t, at)) = stored.get(id) {
                    if i > at {
                        out.post_store.insert(addr(e), t.to_string());
                    }
                }
            }
            Expr::RegisterClassCaptures {
                class_name,
                captures,
            } => {
                if let Some(&(at, n)) = evaluated.get(class_name.as_str()) {
                    if i < at && captures.len() == n {
                        out.dead.insert(addr(e));
                    }
                }
            }
            Expr::RefreshClassExprCaptures {
                template, captures, ..
            } => {
                if let Some(&(at, n)) = evaluated.get(template.as_str()) {
                    if i < at && captures.len() == n {
                        out.dead.insert(addr(e));
                    }
                }
            }
            _ => {}
        });
    }
}

/// The function bodies of `m` an owner can live in (not the module's top
/// level: module-level ids are not class captures).
fn bodies_of(m: &Module) -> Vec<&[Stmt]> {
    fn func<'m>(f: &'m Function, out: &mut Vec<&'m [Stmt]>) {
        if !f.is_async && !f.is_generator {
            out.push(&f.body);
        }
    }
    let mut out: Vec<&[Stmt]> = Vec::new();
    for f in &m.functions {
        func(f, &mut out);
    }
    for c in &m.classes {
        for f in c
            .constructor
            .iter()
            .chain(&c.methods)
            .chain(&c.static_methods)
            .chain(c.getters.iter().chain(&c.setters).map(|(_, g)| g))
        {
            func(f, &mut out);
        }
        for cm in &c.computed_members {
            func(&cm.function, &mut out);
        }
    }
    module_for_each_expr(m, &mut |e| {
        if let Expr::Closure {
            body,
            is_async: false,
            is_generator: false,
            ..
        } = e
        {
            out.push(body);
        }
    });
    out
}

impl<'a> Gen<'a> {
    fn owner_facts(&mut self, mi: u32) -> &OwnerFacts {
        if !self.owner_facts.contains_key(&mi) {
            let m = self.modules[mi as usize].1;
            let bodies = bodies_of(m);
            // Statement-level writes count in every body, async ones too.
            let mut all: Vec<&[Stmt]> = vec![&m.init];
            all.extend(m.functions.iter().map(|f| &f.body[..]));
            module_for_each_expr(m, &mut |e| {
                if let Expr::Closure { body, .. } = e {
                    all.push(body);
                }
            });
            for c in &m.classes {
                for f in c
                    .constructor
                    .iter()
                    .chain(&c.methods)
                    .chain(&c.static_methods)
                    .chain(c.getters.iter().chain(&c.setters).map(|(_, g)| g))
                {
                    all.push(&f.body);
                }
                for cm in &c.computed_members {
                    all.push(&cm.function.body);
                }
            }
            let clean = clean_owners(m, &all);
            let mut facts = OwnerFacts::default();
            for b in bodies {
                body_facts(m, b, &clean, &mut facts);
            }
            self.owner_facts.insert(mi, facts);
        }
        &self.owner_facts[&mi]
    }

    /// Rule R-OWNER-CV: a read of a clean owner after its store holds the
    /// class value of its template (module docs).
    pub(crate) fn owner_post_store_read(&mut self, fx: &Fx, e: &Expr) -> Option<NodeId> {
        if !matches!(e, Expr::LocalGet(_)) {
            return None;
        }
        let mi = fx.module;
        let t = self.owner_facts(mi).post_store.get(&addr(e))?.clone();
        Some(self.class_value(mi, &t))
    }

    /// Rule R-OWNER-CV: a capture snapshot no read sees (module docs), in a
    /// body that runs at most once as a whole.
    pub(crate) fn owner_dead_snapshot(&mut self, fx: &Fx, e: &Expr) -> bool {
        let f = self.m.cur_fn;
        if f == crate::model::NO_FN || self.m.funcs[f as usize].at_most_once != Some(0) {
            return false;
        }
        self.owner_facts(fx.module).dead.contains(&addr(e))
    }
}
