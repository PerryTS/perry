//! Rule R-TRIP-BOUND: a counter reset to an integer literal and stepped only
//! inside a constant-trip `for` nest stays below the reset plus the steps
//! the nest can run.
//!
//! Let `x` be a local of the walked body that no code but the body writes
//! (`narrow::scope_locals`: not captured mutably, not boxed, not a mapped
//! `arguments` parameter; a direct `eval` makes the body's locals captured),
//! in a body that cannot be resumed (no generator or async body: their
//! transform splits loops into states). A **nest** `N` is a `for`
//! statement `R` preceded in its statement list by a **reset** (`x = c`,
//! `let/var x = c`, `c` an integer literal), with no write of `x` between
//! them, in which every write of `x` is an **increment** (`x++`, `++x`,
//! `x += k`, `k` an integer literal >= 1) reached through loops that are all
//! `for (v = s; v < e | v <= e; v++ | ++v)` with `s`, `e` integer literals
//! and `v` a counter of the same kind that nothing else in the loop writes
//! (a `var` counter's initialization is the statement before the loop).
//! No other loop lies between `R` and the increment, and no increment sits
//! in a loop's head. Writes of `x` elsewhere in the body do not matter:
//! none runs between the reset and an increment of `N`.
//!
//! JS enters a statement list only at its top and a loop only at its head
//! (ECMA-262 14.2.2, 14.7.4.2), so every run of `R` follows the reset.
//! A loop `for (v = s; v < e; v++)` whose body does not write `v` runs its
//! body at most `T = e - s` times per entry (`e - s + 1` for `<=`):
//! `continue` runs the update, `break`, `return` and `throw` cut the run
//! short, and a `try`/`finally` or a `catch` inside runs at most once per
//! iteration. An expression evaluates each operand at most once. So between
//! the reset and the next one, increment `s` runs at most `Π T` times (the
//! loops of `N` around it), and every value of `x` there is at most
//! `cap = c + Σ_s k_s · Π T`. An increment's written value is at most `cap`;
//! the value it reads (a postfix result) at most `cap - k_s`. A nest that
//! follows another one with no other write between (the HIR unrolls a
//! constant outer loop into sibling nests) starts from the first one's cap
//! in place of a reset.
//! `PERRY_FACTS_TRIP_BOUND=0` turns the rule off.

use crate::pts::{FxHashMap, FxHashSet};
use perry_hir::{BinaryOp, CompareOp, Expr, Stmt, UpdateOp};

/// 2^53: past it integers are no longer exact.
const LIMIT: i64 = 1 << 53;

/// The capped increments of a body: the `Expr::Update` or `Expr::LocalSet`
/// node (by address) -> `(cap, k)`, the cap of its nest and its step.
pub(crate) type TripCaps = FxHashMap<usize, (i64, i64)>;

fn int_lit(e: &Expr) -> Option<i64> {
    match e {
        Expr::Integer(i) if i.abs() <= LIMIT => Some(*i),
        Expr::Number(f)
            if f.fract() == 0.0
                && f.abs() <= LIMIT as f64
                && !(*f == 0.0 && f.is_sign_negative()) =>
        {
            Some(*f as i64)
        }
        _ => None,
    }
}

/// `x + k` with `k` an integer literal >= 1.
fn step_of(x: u32, v: &Expr) -> Option<i64> {
    match v {
        Expr::Binary {
            op: BinaryOp::Add,
            left,
            right,
            ..
        } if matches!(left.as_ref(), Expr::LocalGet(l) if *l == x) => {
            int_lit(right).filter(|k| *k >= 1)
        }
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq)]
enum W {
    Reset(i64),
    Inc(i64),
    Other,
}

/// The write expression `e` makes, if any: (local, kind).
fn expr_write(e: &Expr) -> Option<(u32, W)> {
    match e {
        Expr::Update { id, op, .. } => Some((
            *id,
            match op {
                UpdateOp::Increment => W::Inc(1),
                UpdateOp::Decrement => W::Other,
            },
        )),
        Expr::LocalSet(id, v) => Some((
            *id,
            match (int_lit(v), step_of(*id, v)) {
                (Some(c), _) => W::Reset(c),
                (_, Some(k)) => W::Inc(k),
                _ => W::Other,
            },
        )),
        Expr::ScopedTemp { id, .. } => Some((*id, W::Other)),
        _ => None,
    }
}

/// The write statement `s` itself makes (not its children): a `let` with
/// an initializer, or a lexical `let` without one (it binds `undefined`).
/// A `var` without an initializer writes nothing where it stands.
fn stmt_write(s: &Stmt) -> Option<(u32, W)> {
    match s {
        Stmt::Let {
            id, init: Some(v), ..
        } => Some((*id, int_lit(v).map_or(W::Other, W::Reset))),
        Stmt::Let {
            id,
            init: None,
            lexical: true,
            ..
        } => Some((*id, W::Other)),
        _ => None,
    }
}

/// Every write in `ss`, closure bodies included.
fn all_writes(ss: &[Stmt], out: &mut Vec<(u32, W, usize)>) {
    perry_hir::tdz_check::for_each_stmt_deep(ss, &mut |s| {
        if let Some((id, w)) = stmt_write(s) {
            out.push((id, w, 0));
        }
        // `catch (x)` binds the thrown value.
        if let Stmt::Try { catch: Some(c), .. } = s {
            if let Some((id, _)) = &c.param {
                out.push((*id, W::Other, 0));
            }
        }
    });
    perry_hir::tdz_check::for_each_stmts_expr(ss, &mut |e| {
        if let Some((id, w)) = expr_write(e) {
            out.push((id, w, e as *const Expr as usize));
        }
    });
}

fn expr_writes(e: &Expr, x: u32) -> bool {
    let mut hit = false;
    perry_hir::tdz_check::for_each_expr_in(e, &mut |c| {
        hit |= expr_write(c).is_some_and(|(id, _)| id == x);
    });
    hit
}

fn stmts_write(ss: &[Stmt], x: u32) -> bool {
    let mut w = Vec::new();
    all_writes(ss, &mut w);
    w.iter().any(|(id, ..)| *id == x)
}

/// The increments of `x` in `e` (addresses and steps).
fn expr_incs(e: &Expr, x: u32, out: &mut Vec<(usize, i64)>) {
    perry_hir::tdz_check::for_each_expr_in(e, &mut |c| {
        if let Some((id, W::Inc(k))) = expr_write(c) {
            if id == x {
                out.push((c as *const Expr as usize, k));
            }
        }
    });
}

/// The trip count of a constant-trip `for` (see the module docs), or None.
fn const_trip(
    init: Option<&Stmt>,
    prev: Option<&Stmt>,
    cond: Option<&Expr>,
    update: Option<&Expr>,
    body: &[Stmt],
    ls: &FxHashSet<u32>,
    x: u32,
) -> Option<i64> {
    // Where the loop starts: its own init, or, for a loop without one, the
    // statement right before it (today the HIR leaves `for (var v = s; ..)`
    // as `var v = s;` there). Only these shapes are read, and only as a
    // write of an integer literal to `v`, which runs right before the loop
    // is entered (nothing enters a loop but its head); any other shape,
    // whatever a later HIR makes of `var`, gives no trip count.
    let init = match (init, prev) {
        (Some(i), _) => i,
        (None, Some(p @ (Stmt::Let { .. } | Stmt::Expr(Expr::LocalSet(..))))) => p,
        _ => return None,
    };
    let (v, s) = match init {
        Stmt::Let {
            id, init: Some(e), ..
        } => (*id, int_lit(e)?),
        Stmt::Expr(Expr::LocalSet(id, e)) => (*id, int_lit(e)?),
        _ => return None,
    };
    if v == x || !ls.contains(&v) {
        return None;
    }
    let (le, e) = match cond? {
        Expr::Compare {
            op, left, right, ..
        } if matches!(left.as_ref(), Expr::LocalGet(l) if *l == v) => match op {
            CompareOp::Lt => (false, int_lit(right)?),
            CompareOp::Le => (true, int_lit(right)?),
            _ => return None,
        },
        _ => return None,
    };
    match update? {
        Expr::Update {
            id,
            op: UpdateOp::Increment,
            ..
        } if *id == v => {}
        Expr::LocalSet(id, val) if *id == v && step_of(v, val) == Some(1) => {}
        _ => return None,
    }
    if expr_writes(cond?, v) || stmts_write(body, v) {
        return None;
    }
    // A loop that never runs its body is left alone (its increments never
    // run; no clip is needed, and none would be non-empty).
    let t = if le { e - s + 1 } else { e - s };
    (t > 0).then_some(t)
}

/// The increments of `x` in the nest rooted at `s` (a `for`, maybe
/// labeled), each with how often it can run per entry of the root: `mult`
/// times the trips of its loops. None when an increment is reached through
/// another kind of loop, a loop head, or a reset inside the nest.
fn nest(
    s: &Stmt,
    prev: Option<&Stmt>,
    x: u32,
    ls: &FxHashSet<u32>,
    mult: i64,
    out: &mut Vec<(usize, i64, i64)>,
) -> Option<()> {
    match s {
        Stmt::Labeled { body, .. } => nest(body, prev, x, ls, mult, out),
        Stmt::For {
            init,
            condition,
            update,
            body,
        } => {
            let head_writes = init
                .as_deref()
                .is_some_and(|i| stmts_write(std::slice::from_ref(i), x))
                || condition.as_ref().is_some_and(|c| expr_writes(c, x))
                || update.as_ref().is_some_and(|u| expr_writes(u, x));
            if head_writes {
                return None;
            }
            let t = const_trip(
                init.as_deref(),
                prev,
                condition.as_ref(),
                update.as_ref(),
                body,
                ls,
                x,
            )?;
            let m = mult.checked_mul(t).filter(|m| *m <= LIMIT)?;
            nest_list(body, x, ls, m, out)
        }
        _ => None,
    }
}

/// The increments of `x` in list `ss`, run at most `mult` times each.
fn nest_list(
    ss: &[Stmt],
    x: u32,
    ls: &FxHashSet<u32>,
    mult: i64,
    out: &mut Vec<(usize, i64, i64)>,
) -> Option<()> {
    for (i, s) in ss.iter().enumerate() {
        if !stmts_write(std::slice::from_ref(s), x) {
            continue;
        }
        if stmt_write(s).is_some_and(|(id, _)| id == x) {
            return None;
        }
        match s {
            Stmt::For { .. } | Stmt::Labeled { .. } => {
                nest(s, i.checked_sub(1).map(|p| &ss[p]), x, ls, mult, out)?
            }
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                expr_sites(condition, x, mult, out)?;
                nest_list(then_branch, x, ls, mult, out)?;
                if let Some(e) = else_branch {
                    nest_list(e, x, ls, mult, out)?;
                }
            }
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                nest_list(body, x, ls, mult, out)?;
                if let Some(c) = catch {
                    nest_list(&c.body, x, ls, mult, out)?;
                }
                if let Some(f) = finally {
                    nest_list(f, x, ls, mult, out)?;
                }
            }
            Stmt::Expr(e) | Stmt::Throw(e) | Stmt::Return(Some(e), _) => {
                expr_sites(e, x, mult, out)?
            }
            Stmt::Let { init: Some(e), .. } => expr_sites(e, x, mult, out)?,
            // `while`, `do`, `switch` (its cases share one list a jump
            // can enter in the middle) and anything else: refused.
            _ => return None,
        }
    }
    Some(())
}

/// The increments of `x` in expression `e` (each evaluated at most once
/// per evaluation of `e`). A reset inside it refuses.
fn expr_sites(e: &Expr, x: u32, mult: i64, out: &mut Vec<(usize, i64, i64)>) -> Option<()> {
    let mut bad = false;
    perry_hir::tdz_check::for_each_expr_in(e, &mut |c| {
        if let Some((id, w)) = expr_write(c) {
            if id == x && !matches!(w, W::Inc(_)) {
                bad = true;
            }
        }
    });
    if bad {
        return None;
    }
    let mut incs = Vec::new();
    expr_incs(e, x, &mut incs);
    out.extend(incs.into_iter().map(|(a, k)| (a, k, mult)));
    Some(())
}

/// Rule R-TRIP-BOUND over the body `body` whose own locals are `ls`
/// (module docs). Empty for a resumable body.
pub(crate) fn trip_caps(body: &[Stmt], ls: &FxHashSet<u32>, resumable: bool) -> TripCaps {
    let mut caps = TripCaps::default();
    if resumable {
        return caps;
    }
    let mut writes = Vec::new();
    all_writes(body, &mut writes);
    // The candidates: locals of `ls` with an increment. Each nest is proven
    // on its own: only the reset before it and its own increments run
    // between its entry and any of its increments, so other writes of the
    // local elsewhere do not matter.
    let xs: FxHashSet<u32> = writes
        .iter()
        .filter(|(id, w, _)| ls.contains(id) && matches!(w, W::Inc(_)))
        .map(|(id, ..)| *id)
        .collect();
    for &x in &xs {
        for_each_list(body, &mut |ss| {
            // The most `x` can hold here, past a reset and the nests after
            // it (the HIR unrolls a constant outer loop into sibling nests).
            let mut base: Option<i64> = None;
            for (i, s) in ss.iter().enumerate() {
                if let Some((id, W::Reset(c))) = stmt_write(s).or_else(|| match s {
                    Stmt::Expr(e @ Expr::LocalSet(..)) => expr_write(e),
                    _ => None,
                }) {
                    if id == x {
                        base = Some(c);
                        continue;
                    }
                }
                if !stmts_write(std::slice::from_ref(s), x) {
                    continue;
                }
                let root = matches!(s, Stmt::For { .. } | Stmt::Labeled { .. });
                if let (true, Some(c)) = (root, base) {
                    let mut sites = Vec::new();
                    let prev = i.checked_sub(1).map(|p| &ss[p]);
                    if nest(s, prev, x, ls, 1, &mut sites).is_some() {
                        let total = sites.iter().try_fold(0i64, |t, (_, k, m)| {
                            k.checked_mul(*m).and_then(|v| t.checked_add(v))
                        });
                        if let Some(cap) =
                            total.and_then(|t| t.checked_add(c)).filter(|v| *v <= LIMIT)
                        {
                            for (a, k, _) in sites {
                                caps.insert(a, (cap, k));
                            }
                            base = Some(cap);
                            continue;
                        }
                    }
                }
                base = None;
            }
        });
    }
    caps
}

/// Every statement list of `ss` and of its nested statements (closure
/// bodies not entered: they are other bodies).
fn for_each_list(ss: &[Stmt], f: &mut dyn FnMut(&[Stmt])) {
    f(ss);
    for s in ss {
        for_each_child_list(s, f);
    }
}

fn for_each_child_list(s: &Stmt, f: &mut dyn FnMut(&[Stmt])) {
    match s {
        Stmt::If {
            then_branch,
            else_branch,
            ..
        } => {
            for_each_list(then_branch, f);
            if let Some(e) = else_branch {
                for_each_list(e, f);
            }
        }
        Stmt::While { body, .. } | Stmt::DoWhile { body, .. } | Stmt::For { body, .. } => {
            for_each_list(body, f)
        }
        Stmt::Labeled { body, .. } => for_each_child_list(body, f),
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            for_each_list(body, f);
            if let Some(c) = catch {
                for_each_list(&c.body, f);
            }
            if let Some(b) = finally {
                for_each_list(b, f);
            }
        }
        Stmt::Switch { cases, .. } => {
            for c in cases {
                for_each_list(&c.body, f);
            }
        }
        _ => {}
    }
}

impl<'a> crate::r#gen::Gen<'a> {
    /// R-TRIP-BOUND: `(cap, k)` of increment `e` of the walked body.
    pub(crate) fn trip_cap(&self, e: &Expr) -> Option<(i64, i64)> {
        self.trip_caps.get(&(e as *const Expr as usize)).copied()
    }

    /// `n`'s values, with its interval clipped to at most `hi` (the pair
    /// `narrow_for` builds for a `<=` test).
    pub(crate) fn clip_at_most(
        &mut self,
        n: crate::model::NodeId,
        hi: i64,
    ) -> crate::model::NodeId {
        let b = self.num_literal(hi as f64);
        let dst = self.tmp("trip-cap");
        self.zs_carrier(dst);
        self.m.edge(n, dst);
        self.range_rule(
            crate::model::RangeOp::Clip(crate::model::range::CLIP_LE),
            n,
            Some(b),
            dst,
        );
        dst
    }
}
