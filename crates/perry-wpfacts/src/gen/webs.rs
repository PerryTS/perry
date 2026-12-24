//! Rule WEB (WEB1, design nightly/CW/WEB1_DESIGN_2026-12-06.md): the def-use
//! webs of a body's private locals.
//!
//! For a local x private to a function body B, the defs of x are partitioned
//! into webs: the classes of "two defs reach one read of x" (reaching
//! definitions over B's control flow, closed transitively). The pass builds
//! SSA form for the tracked locals directly from the structured HIR (Braun et
//! al. 2013, "Simple and Efficient Construction of Static Single Assignment
//! Form": on-demand phis, sealed blocks) and unions every phi with its
//! operands; a web is a union-find class that holds a use. The SSA graph is
//! kept in the result (`Ssa`): a read's own reaching value is `uses[i].val`.
//!
//! Soundness: a read evaluates to a value some def stored into x's slot; the
//! slot has no writer outside B's own HIR defs (`ModuleElig`), and the control
//! flow below includes every transfer of the body (abrupt completions to
//! handlers and finally blocks included, ECMA-262 14.15.3), so that def
//! reaches the read and is in the read's web.
//!
//! Compiler-internal: computed for one body right before it is walked and
//! dropped with the walk.

use crate::pts::{FxHashMap, FxHashSet};
use perry_hir::{
    CatchClause, Class, Expr, Function, LogicalOp, Module, Param, Stmt, WithSetFallback,
};

type Local = u32;
type Blk = u32;
type ValId = u32;

/// Why a local is not split (`ModuleElig`).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub(crate) enum Excl {
    /// Occurs in two or more bodies (E1).
    MultiBody,
    /// In a closure's or function's capture list (E1, read-only too: D4).
    Captured,
    /// Read by a class capture form (`RegisterClassCaptures`,
    /// `RefreshClassExprCaptures`, `ClassExprFresh.captured_args`, the
    /// appended capture args of `New`).
    ClassCapture,
    /// Written by a path that is not an HIR def (`ClassExprFresh`'s
    /// `evaluation_owner`, generator controls, `Try.forof_completion`, the
    /// script completion local).
    Opaque,
    /// Lives in a box (E2).
    Boxed,
    /// A parameter mapped by a sloppy `arguments` object (E4, ECMA-262
    /// 10.4.4.7).
    MappedArgs,
    /// Resolved through a `with` object environment (E5, 14.11).
    With,
    /// A binding of the module's top-level body (E6).
    ModuleScope,
}

/// Which locals of a module may be split (design §2), computed once per
/// module.
#[derive(Default)]
pub(crate) struct ModuleElig {
    /// The body of a local's occurrences (ids of `ModuleElig`'s own walk).
    home: FxHashMap<Local, u32>,
    excluded: FxHashMap<Local, Excl>,
    /// The locals excluded for a reason other than MultiBody, Captured or
    /// Boxed (`var_init_dead` takes those three).
    hard: FxHashSet<Local>,
}

impl ModuleElig {
    pub(crate) fn compute(m: &Module) -> ModuleElig {
        let mut w = EligWalk {
            e: ModuleElig::default(),
            next_body: 0,
        };
        let init = w.body();
        w.stmts(init, &m.init);
        for f in &m.functions {
            w.function(f);
        }
        for c in &m.classes {
            w.class(c);
        }
        for g in &m.globals {
            if let Some(i) = &g.init {
                let b = w.body();
                w.expr(b, i);
            }
        }
        if let Some(id) = m.native_script_completion_local {
            w.exclude(id, Excl::Opaque);
        }
        // E6: every local whose occurrences are all in the init body.
        let module_scope: Vec<Local> =
            w.e.home
                .iter()
                .filter(|&(_, &b)| b == init)
                .map(|(&l, _)| l)
                .collect();
        for l in module_scope {
            w.exclude(l, Excl::ModuleScope);
        }
        w.e
    }

    /// Whether `id` may be split: all its occurrences are in one body, not
    /// the module's top level, and nothing else reaches its slot.
    pub(crate) fn eligible(&self, id: Local) -> bool {
        match self.excluded.get(&id) {
            None => self.home.contains_key(&id),
            // Sabotage (tests): drop exclusion E1 or E4.
            Some(Excl::Captured | Excl::MultiBody) if sabotage("e1") => true,
            Some(Excl::MappedArgs) if sabotage("e4") => true,
            Some(_) => false,
        }
    }

    #[allow(dead_code)] // the tests; P2 diagnostics
    pub(crate) fn exclusion(&self, id: Local) -> Option<Excl> {
        self.excluded.get(&id).copied()
    }

    /// Excluded locals by reason.
    pub(crate) fn excluded_counts(&self) -> FxHashMap<Excl, usize> {
        let mut c = FxHashMap::default();
        for e in self.excluded.values() {
            *c.entry(*e).or_insert(0) += 1;
        }
        c
    }
}

struct EligWalk {
    e: ModuleElig,
    next_body: u32,
}

impl EligWalk {
    fn body(&mut self) -> u32 {
        self.next_body += 1;
        self.next_body
    }

    fn exclude(&mut self, id: Local, why: Excl) {
        // The first reason found is kept (any reason excludes).
        self.e.excluded.entry(id).or_insert(why);
        if !matches!(why, Excl::MultiBody | Excl::Captured | Excl::Boxed) {
            self.e.hard.insert(id);
        }
    }

    fn occur(&mut self, b: u32, id: Local) {
        match self.e.home.get(&id) {
            None => {
                self.e.home.insert(id, b);
            }
            Some(&h) if h != b => self.exclude(id, Excl::MultiBody),
            Some(_) => {}
        }
    }

    fn params(&mut self, b: u32, params: &[Param]) {
        for p in params {
            self.occur(b, p.id);
            if let Some(d) = &p.default {
                self.expr(b, d);
            }
            if let Some(meta) = &p.arguments_object {
                for &(_, id) in &meta.mapped_parameter_ids {
                    self.exclude(id, Excl::MappedArgs);
                }
            }
            for d in &p.decorators {
                let db = self.body();
                for a in &d.args {
                    self.expr(db, a);
                }
            }
        }
    }

    fn function(&mut self, f: &Function) {
        let b = self.body();
        for &c in &f.captures {
            self.exclude(c, Excl::Captured);
        }
        self.params(b, &f.params);
        self.stmts(b, &f.body);
        for d in &f.decorators {
            let db = self.body();
            for a in &d.args {
                self.expr(db, a);
            }
        }
    }

    fn class(&mut self, c: &Class) {
        // Expressions evaluated at class definition or construction: each a
        // body of its own, so any outer local they name fails E1.
        let own = |w: &mut EligWalk, e: &Expr| {
            let b = w.body();
            w.expr(b, e);
        };
        if let Some(e) = &c.extends_expr {
            own(self, e);
        }
        for f in c.fields.iter().chain(&c.static_fields) {
            if let Some(e) = &f.key_expr {
                own(self, e);
            }
            if let Some(e) = &f.init {
                own(self, e);
            }
            for d in &f.decorators {
                for a in &d.args {
                    own(self, a);
                }
            }
        }
        for d in &c.decorators {
            for a in &d.args {
                own(self, a);
            }
        }
        if let Some(f) = &c.constructor {
            self.function(f);
        }
        for f in c
            .methods
            .iter()
            .chain(&c.static_methods)
            .chain(c.getters.iter().map(|(_, f)| f))
            .chain(c.setters.iter().map(|(_, f)| f))
        {
            self.function(f);
        }
        for m in &c.computed_members {
            own(self, &m.key_expr);
            self.function(&m.function);
        }
    }

    fn stmts(&mut self, b: u32, ss: &[Stmt]) {
        for s in ss {
            self.stmt(b, s);
        }
    }

    fn stmt(&mut self, b: u32, s: &Stmt) {
        match s {
            Stmt::Let { id, init, .. } => {
                self.occur(b, *id);
                if let Some(e) = init {
                    self.expr(b, e);
                }
            }
            Stmt::Expr(e) | Stmt::Throw(e) => self.expr(b, e),
            Stmt::Return(e, _) => {
                if let Some(e) = e {
                    self.expr(b, e);
                }
            }
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.expr(b, condition);
                self.stmts(b, then_branch);
                if let Some(e) = else_branch {
                    self.stmts(b, e);
                }
            }
            Stmt::While { condition, body } | Stmt::DoWhile { body, condition } => {
                self.expr(b, condition);
                self.stmts(b, body);
            }
            Stmt::For {
                init,
                condition,
                update,
                body,
            } => {
                if let Some(i) = init {
                    self.stmt(b, i);
                }
                if let Some(c) = condition {
                    self.expr(b, c);
                }
                if let Some(u) = update {
                    self.expr(b, u);
                }
                self.stmts(b, body);
            }
            Stmt::Labeled { body, .. } => self.stmt(b, body),
            Stmt::Try {
                body,
                catch,
                finally,
                forof_completion,
                ..
            } => {
                if let Some(id) = forof_completion {
                    self.occur(b, *id);
                    self.exclude(*id, Excl::Opaque);
                }
                self.stmts(b, body);
                if let Some(c) = catch {
                    if let Some((id, _)) = &c.param {
                        self.occur(b, *id);
                    }
                    self.stmts(b, &c.body);
                }
                if let Some(f) = finally {
                    self.stmts(b, f);
                }
            }
            Stmt::Switch {
                discriminant,
                cases,
                ..
            } => {
                self.expr(b, discriminant);
                for c in cases {
                    if let Some(t) = &c.test {
                        self.expr(b, t);
                    }
                    self.stmts(b, &c.body);
                }
            }
            Stmt::PreallocateBoxes(ids)
            | Stmt::PreallocateTdzBoxes(ids)
            | Stmt::ReleaseBoxes(ids) => {
                for &id in ids {
                    self.occur(b, id);
                    self.exclude(id, Excl::Boxed);
                }
            }
            Stmt::Break | Stmt::Continue | Stmt::LabeledBreak(_) | Stmt::LabeledContinue(_) => {}
        }
    }

    /// Every LocalId of an `Expr` subtree, matched by field name (the
    /// LocalId-bearing fields of ir/expr.rs), with `Closure` bodies as
    /// bodies of their own.
    fn expr(&mut self, b: u32, e: &Expr) {
        stacker::maybe_grow(RED_ZONE, SEGMENT, || self.expr_level(b, e))
    }

    fn expr_level(&mut self, b: u32, e: &Expr) {
        match e {
            Expr::LocalGet(id)
            | Expr::LocalSet(id, _)
            | Expr::Update { id, .. }
            | Expr::ScopedTemp { id, .. } => self.occur(b, *id),
            Expr::ArrayPush { array_id, .. }
            | Expr::ArrayPushSpread { array_id, .. }
            | Expr::ArrayUnshift { array_id, .. }
            | Expr::ArraySplice { array_id, .. }
            | Expr::ArrayCopyWithin { array_id, .. }
            | Expr::ArrayPop(array_id)
            | Expr::ArrayShift(array_id)
            | Expr::SetAdd {
                set_id: array_id, ..
            } => self.occur(b, *array_id),
            Expr::WithSet { fallback, .. } => {
                if let WithSetFallback::Local(id) | WithSetFallback::SloppyImplicit(id) = fallback {
                    self.occur(b, *id);
                    self.exclude(*id, Excl::With);
                }
            }
            Expr::WithGet { fallback, .. } => {
                let mut ids = Vec::new();
                local_gets(fallback, &mut ids);
                for id in ids {
                    self.exclude(id, Excl::With);
                }
            }
            Expr::LinkGeneratorPrototype {
                i32_controls,
                i1_controls,
                ..
            } => {
                for &id in i32_controls.iter().chain(i1_controls) {
                    self.occur(b, id);
                    self.exclude(id, Excl::Opaque);
                }
            }
            Expr::ClassExprFresh {
                evaluation_owner,
                captured_args,
                ..
            } => {
                if let Some(id) = evaluation_owner {
                    self.occur(b, *id);
                    self.exclude(*id, Excl::Opaque);
                }
                let mut ids = Vec::new();
                for a in captured_args {
                    local_gets(a, &mut ids);
                }
                for id in ids {
                    self.exclude(id, Excl::ClassCapture);
                }
            }
            Expr::RegisterClassCaptures { captures, .. }
            | Expr::RefreshClassExprCaptures { captures, .. } => {
                let mut ids = Vec::new();
                for a in captures {
                    local_gets(a, &mut ids);
                }
                for id in ids {
                    self.exclude(id, Excl::ClassCapture);
                }
            }
            Expr::New {
                args,
                cap_args_appended,
                ..
            } => {
                let n = (*cap_args_appended as usize).min(args.len());
                let mut ids = Vec::new();
                for a in &args[args.len() - n..] {
                    local_gets(a, &mut ids);
                }
                for id in ids {
                    self.exclude(id, Excl::ClassCapture);
                }
            }
            Expr::Closure {
                params,
                body,
                captures,
                mutable_captures,
                ..
            } => {
                for &c in captures.iter().chain(mutable_captures) {
                    self.exclude(c, Excl::Captured);
                }
                let cb = self.body();
                self.params(cb, params);
                self.stmts(cb, body);
                return;
            }
            _ => {}
        }
        perry_hir::walker::walk_expr_children(e, &mut |c| self.expr(b, c));
    }
}

/// The locals an expression names (closure bodies included).
fn local_gets(e: &Expr, out: &mut Vec<Local>) {
    let mut seen = std::collections::HashSet::new();
    perry_hir::analysis::collect_local_refs_expr(e, out, &mut seen);
}

/// `PERRY_FACTS_WEBS_SABOTAGE=<kind>` (tests only: each soundness test
/// fails under its kind): drops the pass's edges of one transfer kind
/// (`catch`, `finally`, `label`, `fallthrough`, `cond`, `backedge`,
/// `mayregion`) or one exclusion (`e1`, `e4`).
pub(crate) fn sabotage(kind: &str) -> bool {
    static S: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    S.get_or_init(|| std::env::var("PERRY_FACTS_WEBS_SABOTAGE").unwrap_or_default()) == kind
}

/// Rule R-GUARD-BACKEDGE: `PERRY_FACTS_GUARD_BACKEDGE=0` turns it off.
fn guard_backedge_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_GUARD_BACKEDGE").as_deref() != Ok("0"))
}

/// Rule R-GUARD-BACKEDGE: the local `x` an `if (test) <leave>` in a loop
/// body narrows, and the read of `x` in the test (the pi def's site).
///
/// After `if (test) <leave>` with no `else`, where the `then` branch always
/// leaves (`narrow::always_exits`), the statements that follow, and the
/// loop's back edge from them, run only when `test` was false: `x` holds a
/// value the test let through (the narrowing `narrow_guard(test, false)`
/// pushes for the rest). In SSA terms that is a pi def of `x` on the
/// fall-through edge: the SSA walk (`Ssa`) puts a def of `x` there, so the
/// loop-head phi's back-edge operand is the pi, not the raw def before the
/// test, and the gen walk (`Gen::guard_pi`) feeds the pi's web the node a
/// read of `x` right after the `if` sees (the narrowed one). A way out of
/// the `then` branch that reaches the loop head (`continue`) carries the
/// value before the pi, as the SSA walk's jump does.
///
/// Only a test that writes nothing and reads one local, `x`: `typeof x OP
/// s` (`s` a String) or `x OP null|undefined` (`OP` one of `===`, `!==`,
/// `==`, `!=`), under any `!`. A guard that does not leave narrows nothing
/// after it (its `then` branch joins the fall-through with the value before
/// the test), so it gets no pi. A local a closure captures or a box holds
/// is not tracked (`ModuleElig`): no pi.
pub(crate) fn guard_pi(cond: &Expr) -> Option<(Local, &Expr)> {
    use perry_hir::{CompareOp, UnaryOp};
    if !guard_backedge_on() {
        return None;
    }
    match cond {
        Expr::Unary {
            op: UnaryOp::Not,
            operand,
        } => guard_pi(operand),
        Expr::Compare {
            op: CompareOp::Eq | CompareOp::Ne | CompareOp::LooseEq | CompareOp::LooseNe,
            left,
            right,
            ..
        } => {
            let pick = |a: &'_ Expr, b: &Expr| -> bool {
                match a {
                    Expr::TypeOf(o) => {
                        matches!(o.as_ref(), Expr::LocalGet(_)) && matches!(b, Expr::String(_))
                    }
                    Expr::LocalGet(_) => matches!(b, Expr::Null | Expr::Undefined),
                    _ => false,
                }
            };
            let side = if pick(left, right) {
                left.as_ref()
            } else if pick(right, left) {
                right.as_ref()
            } else {
                return None;
            };
            let g = match side {
                Expr::TypeOf(o) => o.as_ref(),
                g => g,
            };
            match g {
                Expr::LocalGet(x) => Some((*x, g)),
                _ => None,
            }
        }
        _ => None,
    }
}

const RED_ZONE: usize = 256 * 1024;
const SEGMENT: usize = 2 * 1024 * 1024;

/// A def or use position of the walked HIR: the address of the `Expr`
/// (`LocalGet`, `LocalSet`, `Update`, `ScopedTemp`, the `Array*`/`SetAdd`
/// write-back forms), the `Stmt::Let`, the `CatchClause` or the `Param`.
/// Addresses are valid while the walked slices live (one body walk).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub(crate) enum Site {
    Expr(usize),
    Stmt(usize),
    Catch(usize),
    Param(usize),
}

impl Site {
    pub(crate) fn expr(e: &Expr) -> Site {
        Site::Expr(e as *const Expr as usize)
    }
    pub(crate) fn stmt(s: &Stmt) -> Site {
        Site::Stmt(s as *const Stmt as usize)
    }
    pub(crate) fn catch(c: &CatchClause) -> Site {
        Site::Catch(c as *const CatchClause as usize)
    }
    pub(crate) fn param(p: &Param) -> Site {
        Site::Param(p as *const Param as usize)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Role {
    Use,
    Def,
}

/// An SSA value of one tracked local.
#[derive(Clone, Debug)]
#[allow(dead_code)]
pub(crate) enum Val {
    /// The slot before any store of this activation (not a parameter).
    Entry,
    /// What a read in unreachable code sees (no def reaches it).
    Dead,
    /// The value stored at a def site.
    Def(Site),
    /// A join at a block (or the merge of a weak `Let`); operands in
    /// `Ssa::phi_ops`.
    Phi(Blk),
}

/// The SSA graph of the tracked locals (the P5 refinement reads it as is).
#[derive(Default)]
#[allow(dead_code)] // `vals`, `val_local`, `phi_ops`: P5
pub(crate) struct Ssa {
    pub(crate) vals: Vec<Val>,
    pub(crate) val_local: Vec<Local>,
    pub(crate) phi_ops: FxHashMap<ValId, Vec<ValId>>,
    /// In evaluation order: (site, local, the value the read sees).
    pub(crate) uses: Vec<(Site, Local, ValId)>,
    /// In evaluation order: (site, local, the value stored).
    pub(crate) defs: Vec<(Site, Local, ValId)>,
    /// Rule R-GUARD-BACKEDGE: the pi defs (`guard_pi`), by the test's read.
    pub(crate) pis: Vec<(Site, Local)>,
}

/// One def-use web of a local.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Web {
    pub(crate) defs: Vec<Site>,
    pub(crate) uses: Vec<Site>,
    /// The local's entry value (an unwritten non-parameter slot) reaches
    /// a read of this web.
    pub(crate) entry: bool,
    /// Only reads in dead code (no def, no entry value): no value.
    pub(crate) unreachable: bool,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct LocalWebs {
    pub(crate) local: Local,
    /// Webs with a read, ordered by first def (an entry web first).
    pub(crate) webs: Vec<Web>,
    /// Defs no read sees.
    pub(crate) dead_defs: Vec<Site>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct WebStats {
    pub(crate) blocks: u32,
    pub(crate) phis: u32,
    pub(crate) may_regions: u32,
    pub(crate) weak_lets: u32,
    /// Reads whose web holds the entry value.
    pub(crate) entry_reads: u32,
    /// An unresolved jump label: nothing of the body is split.
    pub(crate) unsupported: bool,
}

#[derive(Default)]
pub(crate) struct BodyWebs {
    /// The eligible locals occurring in the body.
    pub(crate) tracked: FxHashSet<Local>,
    /// The tracked locals, in order of first occurrence.
    pub(crate) locals: Vec<LocalWebs>,
    /// Each tracked site's (local, web index into `locals[..].webs`); a def
    /// no read sees maps to `None`.
    pub(crate) site_web: FxHashMap<(Site, Role), (Local, Option<u32>)>,
    pub(crate) ssa: Ssa,
    pub(crate) stats: WebStats,
}

/// The webs of the eligible locals of one body: `params` then `body`,
/// exactly the slices the walk visits.
pub(crate) fn body_webs(elig: &ModuleElig, params: &[Param], body: &[Stmt]) -> BodyWebs {
    // The tracked locals, in order of first occurrence.
    let mut order = Vec::new();
    {
        let mut seen = FxHashSet::default();
        let mut note = |id: Local| {
            if elig.eligible(id) && seen.insert(id) {
                order.push(id);
            }
        };
        for p in params {
            note(p.id);
            if let Some(d) = &p.default {
                occurrences(d, &mut note);
            }
        }
        for s in body {
            stmt_occurrences(s, &mut note);
        }
    }
    let tracked: FxHashSet<Local> = order.iter().copied().collect();
    let mut b = Builder::new(tracked.clone());
    if !b.tracked.is_empty() {
        for p in params {
            b.mark_defs(p.default.as_ref());
        }
        for s in body {
            b.mark_stmt_defs(s);
        }
        b.params(params);
        b.stmts(body);
    }
    let mut out = b.finish(order);
    out.tracked = tracked;
    out
}

/// `PERRY_FACTS_VAR_INIT=0` turns rule R-VAR-INIT off (A/B comparison).
fn var_init_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_VAR_INIT").map_or(true, |v| v != "0"))
}

/// Rule R-VAR-INIT (design nightly/OPT/gap5/VARINIT1_DESIGN_2026-12-17.md):
/// the `var` defs of body D (`params` then `body`) that store the
/// binding's `undefined` before its first assignment (the hoisted
/// placeholder `Let { lexical: false, init: Some(Undefined) }`, or
/// `init: None`, with only the entry value before it) and that no read can
/// observe. Such a def adds no value to the binding's facts.
///
/// Proof: D's own SSA (the `Builder`), where a reference to a closure that
/// can read the var is a use of it ("pseudo-use"): a read of a local bound
/// directly to such a closure (a holder; calling or passing the closure
/// reads it first), and the creation of such a closure into any other
/// value (an argument, a literal, a returned value, an IIFE). A closure can
/// read x when x is in its capture list (perry's lists are transitive) or
/// it captures a holder of x. At D's entry the only references to D's fresh
/// closures are D's own slots, so every reference that can lead to a read
/// of x inside a closure is taken at a pseudo-use. The def is dead when
/// neither it nor x's entry value is live from any use, real or pseudo:
/// then every read, in D or in a closure, runs after another def of x of
/// this activation, and the placeholder runs once, at entry (its prior is
/// the entry value; a def in a loop has the header phi).
///
/// Excluded (the def stays): locals excluded from WEB for a reason other
/// than MultiBody, Captured or Boxed (`with`, mapped `arguments`, class
/// captures, opaque writers, module scope), parameters, lexical bindings,
/// a body whose subtree holds a `with`, a body the caller marks
/// (generators and async bodies, `webs_enter`), and a body with an
/// unresolved jump label.
pub(crate) fn var_init_dead(elig: &ModuleElig, params: &[Param], body: &[Stmt]) -> FxHashSet<Site> {
    let mut out = FxHashSet::default();
    if !var_init_enabled() {
        return out;
    }
    // Candidates: D's own non-lexical `Let`s (not in nested closures).
    fn own_lets(s: &Stmt, out: &mut FxHashMap<Local, bool>) {
        if let Stmt::Let { id, lexical, .. } = s {
            *out.entry(*id).or_insert(true) &= !*lexical;
        }
        for_child_stmts(s, &mut |c| own_lets(c, out));
    }
    let mut lets = FxHashMap::default();
    for s in body {
        own_lets(s, &mut lets);
    }
    let cands: FxHashSet<Local> = lets
        .into_iter()
        .filter(|&(id, var)| var && !elig.hard.contains(&id) && params.iter().all(|p| p.id != id))
        .map(|(id, _)| id)
        .collect();
    if cands.is_empty() {
        return out;
    }
    // The closures of D's subtree, their capture lists and the locals bound
    // directly to them.
    let mut sc = VarInitScan::default();
    for p in params {
        if let Some(d) = &p.default {
            sc.expr(d);
        }
    }
    for s in body {
        sc.stmt(s);
    }
    if sc.with {
        return out;
    }
    // A holder another path can reach (a mapped `arguments` slot, a `with`
    // name, ...) does not bind: its closure counts as created unbound.
    let bound: Vec<(Local, usize)> = sc
        .bound
        .into_iter()
        .filter(|(h, _)| !elig.hard.contains(h))
        .collect();
    let bound_addr: FxHashSet<usize> = bound.iter().map(|&(_, a)| a).collect();
    let index: FxHashMap<usize, usize> = sc
        .closures
        .iter()
        .enumerate()
        .map(|(i, (a, _))| (*a, i))
        .collect();
    // Reach, to a fixpoint: x in caps(C), or caps(C) holds a holder of x.
    let mut reach: Vec<FxHashSet<Local>> = sc
        .closures
        .iter()
        .map(|(_, caps)| caps.iter().copied().filter(|c| cands.contains(c)).collect())
        .collect();
    let mut holder: FxHashMap<Local, FxHashSet<Local>> = FxHashMap::default();
    loop {
        for &(h, a) in &bound {
            let r = &reach[index[&a]];
            if !r.is_empty() {
                holder.entry(h).or_default().extend(r.iter().copied());
            }
        }
        let mut changed = false;
        for (i, (_, caps)) in sc.closures.iter().enumerate() {
            for c in caps {
                if let Some(xs) = holder.get(c) {
                    for &x in xs {
                        changed |= reach[i].insert(x);
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }
    let sorted = |xs: &FxHashSet<Local>| {
        let mut v: Vec<Local> = xs.iter().copied().collect();
        v.sort_unstable();
        v
    };
    let refs = VarInitRefs {
        holder: holder.iter().map(|(&h, xs)| (h, sorted(xs))).collect(),
        unbound: sc
            .closures
            .iter()
            .enumerate()
            .filter(|(i, (a, _))| !bound_addr.contains(a) && !reach[*i].is_empty())
            .map(|(i, (a, _))| (*a, sorted(&reach[i])))
            .collect(),
    };
    let mut b = Builder::new(cands);
    b.pseudo = Some(refs);
    for p in params {
        b.mark_defs(p.default.as_ref());
    }
    for s in body {
        b.mark_stmt_defs(s);
    }
    b.params(params);
    b.stmts(body);
    if b.stats.unsupported || b.entry_undef.is_empty() {
        return out;
    }
    // The values some use (real or pseudo) can see.
    let mut live: FxHashSet<ValId> = FxHashSet::default();
    let mut work: Vec<ValId> = b.ssa.uses.iter().map(|&(_, _, v)| v).collect();
    while let Some(v) = work.pop() {
        if live.insert(v) {
            if let Some(ops) = b.ssa.phi_ops.get(&v) {
                work.extend(ops.iter().copied());
            }
        }
    }
    for &(site, l, v) in &b.entry_undef {
        let entry_live = b.entry_vals.get(&l).is_some_and(|e| live.contains(e));
        if !live.contains(&v) && !entry_live {
            out.insert(site);
        }
    }
    out
}

/// R-VAR-INIT: the closures of a body's subtree (nested bodies included).
#[derive(Default)]
struct VarInitScan {
    /// (address, captures and mutable captures) of every `Expr::Closure`.
    closures: Vec<(usize, Vec<Local>)>,
    /// (local, closure address): `Let { h, init: Some(C) }` and the
    /// statement-level `h = C`.
    bound: Vec<(Local, usize)>,
    /// The subtree resolves a name through a `with` object.
    with: bool,
}

impl VarInitScan {
    fn stmt(&mut self, s: &Stmt) {
        let bind = match s {
            Stmt::Let {
                id, init: Some(c), ..
            } => Some((*id, c)),
            Stmt::Expr(Expr::LocalSet(id, c)) => Some((*id, c.as_ref())),
            _ => None,
        };
        if let Some((id, c @ Expr::Closure { .. })) = bind {
            self.bound.push((id, c as *const Expr as usize));
        }
        for_child_stmts(s, &mut |c| self.stmt(c));
        own_exprs(s, &mut |e| self.expr(e));
    }

    fn expr(&mut self, e: &Expr) {
        stacker::maybe_grow(RED_ZONE, SEGMENT, || match e {
            Expr::Closure {
                params,
                body,
                captures,
                mutable_captures,
                ..
            } => {
                let caps = captures.iter().chain(mutable_captures).copied().collect();
                self.closures.push((e as *const Expr as usize, caps));
                for p in params {
                    if let Some(d) = &p.default {
                        self.expr(d);
                    }
                }
                for s in body {
                    self.stmt(s);
                }
            }
            Expr::WithGet { .. } | Expr::WithSet { .. } => {
                self.with = true;
                perry_hir::walker::walk_expr_children(e, &mut |c| self.expr(c));
            }
            _ => perry_hir::walker::walk_expr_children(e, &mut |c| self.expr(c)),
        })
    }
}

fn stmt_occurrences(s: &Stmt, note: &mut impl FnMut(Local)) {
    match s {
        Stmt::Let { id, .. } => note(*id),
        Stmt::Try {
            catch:
                Some(CatchClause {
                    param: Some((id, _)),
                    ..
                }),
            ..
        } => note(*id),
        _ => {}
    }
    for_child_stmts(s, &mut |c| stmt_occurrences(c, note));
    own_exprs(s, &mut |e| occurrences(e, note));
}

/// The expressions of `s` itself, not of its child statements.
pub(crate) fn own_exprs<'a>(s: &'a Stmt, f: &mut impl FnMut(&'a Expr)) {
    match s {
        Stmt::Let { init: Some(e), .. }
        | Stmt::Return(Some(e), _)
        | Stmt::Expr(e)
        | Stmt::Throw(e) => f(e),
        Stmt::If { condition, .. }
        | Stmt::While { condition, .. }
        | Stmt::DoWhile { condition, .. } => f(condition),
        Stmt::For {
            condition, update, ..
        } => {
            if let Some(c) = condition {
                f(c);
            }
            if let Some(u) = update {
                f(u);
            }
        }
        Stmt::Switch {
            discriminant,
            cases,
            ..
        } => {
            f(discriminant);
            for c in cases {
                if let Some(t) = &c.test {
                    f(t);
                }
            }
        }
        Stmt::Let { init: None, .. }
        | Stmt::Return(None, _)
        | Stmt::Labeled { .. }
        | Stmt::Try { .. }
        | Stmt::Break
        | Stmt::Continue
        | Stmt::LabeledBreak(_)
        | Stmt::LabeledContinue(_)
        | Stmt::PreallocateBoxes(_)
        | Stmt::PreallocateTdzBoxes(_)
        | Stmt::ReleaseBoxes(_) => {}
    }
}

/// The direct child statements of `s` (bodies of compound statements).
pub(crate) fn for_child_stmts<'a>(s: &'a Stmt, f: &mut impl FnMut(&'a Stmt)) {
    match s {
        Stmt::If {
            then_branch,
            else_branch,
            ..
        } => {
            then_branch.iter().for_each(&mut *f);
            if let Some(e) = else_branch {
                e.iter().for_each(&mut *f);
            }
        }
        Stmt::While { body, .. } | Stmt::DoWhile { body, .. } => body.iter().for_each(f),
        Stmt::For { init, body, .. } => {
            if let Some(i) = init {
                f(i);
            }
            body.iter().for_each(f);
        }
        Stmt::Labeled { body, .. } => f(body),
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            body.iter().for_each(&mut *f);
            if let Some(c) = catch {
                c.body.iter().for_each(&mut *f);
            }
            if let Some(fin) = finally {
                fin.iter().for_each(&mut *f);
            }
        }
        Stmt::Switch { cases, .. } => {
            for c in cases {
                c.body.iter().for_each(&mut *f);
            }
        }
        _ => {}
    }
}

/// The local occurrences of an expression outside nested closure bodies
/// (`own_exprs` hands only the statement's own expressions).
fn occurrences(e: &Expr, note: &mut impl FnMut(Local)) {
    stacker::maybe_grow(RED_ZONE, SEGMENT, || {
        match e {
            Expr::LocalGet(id)
            | Expr::LocalSet(id, _)
            | Expr::Update { id, .. }
            | Expr::ScopedTemp { id, .. } => note(*id),
            Expr::Closure { .. } => return,
            _ => {
                if let Some(id) = array_use(e) {
                    note(id);
                }
            }
        }
        perry_hir::walker::walk_expr_children(e, &mut |c| occurrences(c, note));
    })
}

/// The local an identity-preserving write-back form reads.
fn array_use(e: &Expr) -> Option<Local> {
    match e {
        Expr::ArrayPush { array_id, .. }
        | Expr::ArrayPushSpread { array_id, .. }
        | Expr::ArrayUnshift { array_id, .. }
        | Expr::ArraySplice { array_id, .. }
        | Expr::ArrayCopyWithin { array_id, .. }
        | Expr::ArrayPop(array_id)
        | Expr::ArrayShift(array_id)
        | Expr::SetAdd {
            set_id: array_id, ..
        } => Some(*array_id),
        _ => None,
    }
}

struct Block {
    preds: Vec<Blk>,
    sealed: bool,
    /// No path from the body entry reaches it (code after a jump, a loop
    /// nothing leaves): never a pred, so no value flows out of it.
    dead: bool,
    incomplete: Vec<(Local, ValId)>,
}

struct Target {
    labels: Vec<String>,
    brk: Blk,
    cont: Option<Blk>,
    /// An unlabeled `break` may target it (a loop or a switch).
    breakable: bool,
    /// `regions.len()` when the target was pushed.
    depth: usize,
}

/// One try-part or catch-part on the region stack.
struct Region {
    catch: Option<Blk>,
    finally: Option<usize>,
    /// A block of the region reached the handler / the finally entry
    /// (the `catch` / `finally` sabotage only).
    fed_catch: bool,
    fed_finally: bool,
}

struct Finally {
    entry: Blk,
    /// Jump targets reached through this finally.
    targets: Vec<Blk>,
}

struct Builder {
    tracked: FxHashSet<Local>,
    /// Exprs whose subtree defs a tracked local.
    has_def: FxHashSet<usize>,
    blocks: Vec<Block>,
    cur_defs: FxHashMap<(Blk, Local), ValId>,
    entry_vals: FxHashMap<Local, ValId>,
    dead_vals: FxHashMap<Local, ValId>,
    uf: Vec<ValId>,
    ssa: Ssa,
    cur: Blk,
    targets: Vec<Target>,
    pending_labels: Vec<String>,
    regions: Vec<Region>,
    finallys: Vec<Finally>,
    stats: WebStats,
    /// R-VAR-INIT (`var_init_dead`): the closure references that are
    /// pseudo-uses; `None` in WEB's own builder.
    pseudo: Option<VarInitRefs>,
    /// R-VAR-INIT: the entry-undefined defs (site, local, value).
    entry_undef: Vec<(Site, Local, ValId)>,
}

/// R-VAR-INIT: where a reference to a closure that can read a tracked
/// `var` is taken.
struct VarInitRefs {
    /// A local bound directly to such closures -> the vars they reach.
    holder: FxHashMap<Local, Vec<Local>>,
    /// A closure created into a value that is not directly bound (by
    /// address) -> the vars it reaches.
    unbound: FxHashMap<usize, Vec<Local>>,
}

const ENTRY: Blk = 0;

impl Builder {
    fn new(tracked: FxHashSet<Local>) -> Builder {
        Builder {
            tracked,
            has_def: FxHashSet::default(),
            blocks: vec![Block {
                preds: Vec::new(),
                sealed: true,
                dead: false,
                incomplete: Vec::new(),
            }],
            cur_defs: FxHashMap::default(),
            entry_vals: FxHashMap::default(),
            dead_vals: FxHashMap::default(),
            uf: Vec::new(),
            ssa: Ssa::default(),
            cur: ENTRY,
            targets: Vec::new(),
            pending_labels: Vec::new(),
            regions: Vec::new(),
            finallys: Vec::new(),
            stats: WebStats::default(),
            pseudo: None,
            entry_undef: Vec::new(),
        }
    }

    // ── def marking ────────────────────────────────────────────────────

    fn mark_stmt_defs(&mut self, s: &Stmt) {
        for_child_stmts(s, &mut |c| self.mark_stmt_defs(c));
        own_exprs(s, &mut |e| {
            self.mark_defs(Some(e));
        });
    }

    /// Records every Expr whose subtree defs a tracked local; returns
    /// whether `e` does.
    fn mark_defs(&mut self, e: Option<&Expr>) -> bool {
        let Some(e) = e else { return false };
        stacker::maybe_grow(RED_ZONE, SEGMENT, || {
            let mut any = match e {
                Expr::LocalSet(id, _) | Expr::Update { id, .. } | Expr::ScopedTemp { id, .. } => {
                    self.tracked.contains(id)
                }
                Expr::Closure { .. } => return false,
                _ => false,
            };
            perry_hir::walker::walk_expr_children(e, &mut |c| any |= self.mark_defs(Some(c)));
            if any {
                self.has_def.insert(e as *const Expr as usize);
            }
            any
        })
    }

    fn defs_in(&self, e: &Expr) -> bool {
        self.has_def.contains(&(e as *const Expr as usize))
    }

    // ── blocks and SSA values ──────────────────────────────────────────

    /// A new block with `preds`; inside a protected region it is also a
    /// pred of the innermost catch handler and of every finally entry on
    /// the region stack.
    fn block(&mut self, preds: &[Blk], sealed: bool) -> Blk {
        let b = self.blocks.len() as Blk;
        let live: Vec<Blk> = preds
            .iter()
            .copied()
            .filter(|&p| !self.blocks[p as usize].dead)
            .collect();
        // A sealed block without a live pred is dead; an unsealed one may
        // still gain preds. One made after dead code only (the header of a
        // loop behind a jump) gains none but its own back edge: it is dead
        // at once, or the loop would be a live cycle without an entry.
        let dead = live.is_empty() && (sealed || !preds.is_empty());
        self.blocks.push(Block {
            preds: live,
            sealed: false,
            dead,
            incomplete: Vec::new(),
        });
        self.stats.blocks += 1;
        if sealed {
            self.seal(b);
        }
        if dead {
            return b;
        }
        // Sabotage `catch` / `finally` (tests): only a region's first
        // block reaches its handler (a throw at the region's start).
        if let Some(ri) = self.regions.iter().rposition(|r| r.catch.is_some()) {
            if !(sabotage("catch") && self.regions[ri].fed_catch) {
                let h = self.regions[ri].catch.unwrap();
                self.add_pred(h, b);
                self.regions[ri].fed_catch = true;
            }
        }
        for ri in 0..self.regions.len() {
            let Some(f) = self.regions[ri].finally else {
                continue;
            };
            if sabotage("finally") && self.regions[ri].fed_finally {
                continue;
            }
            let e = self.finallys[f].entry;
            self.add_pred(e, b);
            self.regions[ri].fed_finally = true;
        }
        b
    }

    /// Continue in a new sealed block after `preds`.
    fn goto(&mut self, preds: &[Blk]) {
        self.cur = self.block(preds, true);
    }

    /// Code after a jump: a block no edge reaches.
    fn dead(&mut self) {
        self.cur = self.block(&[], true);
    }

    fn add_pred(&mut self, b: Blk, p: Blk) {
        debug_assert!(
            !self.blocks[b as usize].sealed,
            "pred added to a sealed block"
        );
        if !self.blocks[p as usize].dead {
            self.blocks[b as usize].preds.push(p);
        }
    }

    fn seal(&mut self, b: Blk) {
        let inc = std::mem::take(&mut self.blocks[b as usize].incomplete);
        let dead = b != ENTRY && self.live_preds(b).is_empty();
        let blk = &mut self.blocks[b as usize];
        blk.sealed = true;
        blk.dead |= dead;
        for (l, phi) in inc {
            self.phi_operands(l, phi, b);
        }
    }

    fn val(&mut self, l: Local, v: Val) -> ValId {
        let id = self.ssa.vals.len() as ValId;
        self.ssa.vals.push(v);
        self.ssa.val_local.push(l);
        self.uf.push(id);
        id
    }

    fn find(&mut self, mut v: ValId) -> ValId {
        while self.uf[v as usize] != v {
            let p = self.uf[v as usize];
            self.uf[v as usize] = self.uf[p as usize];
            v = p;
        }
        v
    }

    fn union(&mut self, a: ValId, b: ValId) {
        let (ra, rb) = (self.find(a), self.find(b));
        if ra != rb {
            let (lo, hi) = if ra < rb { (ra, rb) } else { (rb, ra) };
            self.uf[hi as usize] = lo;
        }
    }

    fn phi(&mut self, l: Local, b: Blk) -> ValId {
        self.stats.phis += 1;
        let p = self.val(l, Val::Phi(b));
        self.ssa.phi_ops.insert(p, Vec::new());
        p
    }

    /// The preds of a sealed block that some path reaches (a block made
    /// before it was known to be dead may have become a pred).
    fn live_preds(&self, b: Blk) -> Vec<Blk> {
        self.blocks[b as usize]
            .preds
            .iter()
            .copied()
            .filter(|&p| !self.blocks[p as usize].dead)
            .collect()
    }

    fn phi_operands(&mut self, l: Local, phi: ValId, b: Blk) {
        let preds = self.live_preds(b);
        for p in preds {
            let v = self.read(l, p);
            self.ssa.phi_ops.get_mut(&phi).expect("phi").push(v);
            self.union(phi, v);
        }
    }

    /// The value of `l` at the end of block `b` (Braun's readVariable).
    fn read(&mut self, l: Local, b: Blk) -> ValId {
        stacker::maybe_grow(RED_ZONE, SEGMENT, || {
            // Single-pred chains iteratively (a region splits a block after
            // every def, so chains can be long).
            let mut chain = Vec::new();
            let mut at = b;
            let v = loop {
                if let Some(&v) = self.cur_defs.get(&(at, l)) {
                    break v;
                }
                // A dead block's preds stay none, sealed or not.
                let sealed = self.blocks[at as usize].sealed || self.blocks[at as usize].dead;
                let live = if sealed {
                    self.live_preds(at)
                } else {
                    Vec::new()
                };
                if sealed && live.len() == 1 {
                    chain.push(at);
                    at = live[0];
                    continue;
                }
                let v = if !sealed {
                    let p = self.phi(l, at);
                    self.blocks[at as usize].incomplete.push((l, p));
                    p
                } else if live.is_empty() {
                    if at == ENTRY {
                        match self.entry_vals.get(&l) {
                            Some(&v) => v,
                            None => {
                                let v = self.val(l, Val::Entry);
                                self.entry_vals.insert(l, v);
                                v
                            }
                        }
                    } else {
                        match self.dead_vals.get(&l) {
                            Some(&v) => v,
                            None => {
                                let v = self.val(l, Val::Dead);
                                self.dead_vals.insert(l, v);
                                v
                            }
                        }
                    }
                } else {
                    let p = self.phi(l, at);
                    // Written before the operands: breaks cycles.
                    self.cur_defs.insert((at, l), p);
                    self.phi_operands(l, p, at);
                    p
                };
                self.cur_defs.insert((at, l), v);
                break v;
            };
            for c in chain {
                self.cur_defs.insert((c, l), v);
            }
            v
        })
    }

    fn use_(&mut self, l: Local, site: Site) {
        if !self.tracked.contains(&l) {
            return;
        }
        let v = self.read(l, self.cur);
        self.ssa.uses.push((site, l, v));
    }

    /// R-VAR-INIT: a read of `h` takes a reference to the closures bound to
    /// it, so it is a use of every var they reach.
    fn pseudo_use(&mut self, h: Local, site: Site) {
        let Some(xs) = self.pseudo.as_ref().and_then(|p| p.holder.get(&h)) else {
            return;
        };
        for x in xs.clone() {
            self.use_(x, site);
        }
    }

    /// R-VAR-INIT: whether a `var` def of `l` here is its first store of
    /// this activation (only the entry value reaches it).
    fn entry_prior(&mut self, l: Local, lexical: bool) -> bool {
        if lexical || self.pseudo.is_none() || !self.tracked.contains(&l) {
            return false;
        }
        let prior = self.read(l, self.cur);
        matches!(self.ssa.vals[prior as usize], Val::Entry)
    }

    /// R-VAR-INIT: `var x;` after a def of x of this activation stores
    /// nothing (ECMA-262 14.3.2.1: a VariableDeclaration without an
    /// Initializer has no runtime effect), so it is no def here. When the
    /// value before it is an entry-undefined def, it is entry-undefined
    /// with that def's value (the HIR's `var x;` is the hoisted placeholder
    /// and this second `Let`).
    fn var_redecl(&mut self, l: Local, lexical: bool, site: Site) -> bool {
        if lexical || self.pseudo.is_none() || !self.tracked.contains(&l) {
            return false;
        }
        let prior = self.read(l, self.cur);
        if matches!(self.ssa.vals[prior as usize], Val::Entry) {
            return false;
        }
        if self.entry_undef.iter().any(|&(_, _, v)| v == prior) {
            self.entry_undef.push((site, l, prior));
        }
        true
    }

    /// R-VAR-INIT: the def just made at `site` is entry-undefined.
    fn note_entry_undef(&mut self, l: Local, site: Site) {
        if let Some(&(s, dl, v)) = self.ssa.defs.last() {
            if s == site && dl == l {
                self.entry_undef.push((site, l, v));
            }
        }
    }

    fn def(&mut self, l: Local, site: Site) {
        if !self.tracked.contains(&l) {
            return;
        }
        let v = self.val(l, Val::Def(site));
        self.ssa.defs.push((site, l, v));
        self.cur_defs.insert((self.cur, l), v);
        self.after_def();
    }

    /// Inside a protected region the state after a def is a new block, so
    /// a throw before and after the def reach the handler with their own
    /// values.
    fn after_def(&mut self) {
        if !self.regions.is_empty() {
            let c = self.cur;
            self.goto(&[c]);
        }
    }

    /// `Let { init: None }`: the binding's first initialization when only
    /// the entry value reaches it; else (a `var x;` redeclaration keeps the
    /// prior value, a `let x;` in a loop) a weak def merged with the prior
    /// value.
    fn let_none(&mut self, l: Local, site: Site) {
        if !self.tracked.contains(&l) {
            return;
        }
        let prior = self.read(l, self.cur);
        if matches!(self.ssa.vals[prior as usize], Val::Entry) {
            self.def(l, site);
            return;
        }
        self.stats.weak_lets += 1;
        let d = self.val(l, Val::Def(site));
        self.ssa.defs.push((site, l, d));
        let m = self.phi(l, self.cur);
        self.ssa.phi_ops.insert(m, vec![prior, d]);
        self.union(m, prior);
        self.union(m, d);
        self.cur_defs.insert((self.cur, l), m);
        self.after_def();
    }

    // ── statements ─────────────────────────────────────────────────────

    fn params(&mut self, params: &[Param]) {
        for p in params {
            if let Some(d) = &p.default {
                // Evaluated only for an `undefined` argument, before the
                // binding is initialized.
                self.cond_expr(d);
            }
            self.def(p.id, Site::param(p));
        }
    }

    fn stmts(&mut self, ss: &[Stmt]) {
        for s in ss {
            self.stmt(s);
            // Rule R-GUARD-BACKEDGE (`guard_pi`): in a loop, the value the
            // fall-through of `if (test of x) <leave>` carries is a def of
            // its own. Only in a statement list, as the gen walk's
            // (`Gen::guard_pi`, `walk/stmt.rs`).
            if let Stmt::If {
                condition,
                then_branch,
                else_branch: None,
            } = s
                && super::narrow::always_exits(then_branch)
                && self.targets.iter().any(|t| t.cont.is_some())
                && let Some((x, g)) = guard_pi(condition)
                && self.tracked.contains(&x)
            {
                self.def(x, Site::expr(g));
                self.ssa.pis.push((Site::expr(g), x));
            }
        }
    }

    fn stmt(&mut self, s: &Stmt) {
        match s {
            Stmt::Let {
                id, init, lexical, ..
            } => match init {
                Some(e) => {
                    self.expr(e);
                    let undef = matches!(e, Expr::Undefined) && self.entry_prior(*id, *lexical);
                    self.def(*id, Site::stmt(s));
                    if undef {
                        self.note_entry_undef(*id, Site::stmt(s));
                    }
                }
                None if self.var_redecl(*id, *lexical, Site::stmt(s)) => {}
                None => {
                    let undef = self.entry_prior(*id, *lexical);
                    self.let_none(*id, Site::stmt(s));
                    if undef {
                        self.note_entry_undef(*id, Site::stmt(s));
                    }
                }
            },
            Stmt::Expr(e) => self.expr(e),
            Stmt::Return(e, _) => {
                if let Some(e) = e {
                    self.expr(e);
                }
                self.dead();
            }
            Stmt::Throw(e) => {
                self.expr(e);
                self.dead();
            }
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.expr(condition);
                let c = self.cur;
                self.goto(&[c]);
                self.stmts(then_branch);
                let t = self.cur;
                let e = match else_branch {
                    Some(eb) => {
                        self.goto(&[c]);
                        self.stmts(eb);
                        self.cur
                    }
                    None => c,
                };
                self.goto(&[t, e]);
            }
            Stmt::While { condition, body } => {
                let labels = std::mem::take(&mut self.pending_labels);
                let c = self.cur;
                let h = self.block(&[c], false);
                self.cur = h;
                self.expr(condition);
                let ce = self.cur;
                let x = self.block(&[ce], false);
                self.push_target(labels, x, Some(h), true);
                self.goto(&[ce]);
                self.stmts(body);
                let end = self.cur;
                if !sabotage("backedge") {
                    self.add_pred(h, end);
                }
                self.targets.pop();
                self.seal(h);
                self.seal(x);
                self.cur = x;
            }
            Stmt::DoWhile { body, condition } => {
                let labels = std::mem::take(&mut self.pending_labels);
                let c = self.cur;
                let h = self.block(&[c], false);
                let cont = self.block(&[], false);
                let x = self.block(&[], false);
                self.push_target(labels, x, Some(cont), true);
                self.cur = h;
                self.stmts(body);
                let end = self.cur;
                self.add_pred(cont, end);
                self.targets.pop();
                self.seal(cont);
                self.cur = cont;
                self.expr(condition);
                let ce = self.cur;
                if !sabotage("backedge") {
                    self.add_pred(h, ce);
                }
                self.add_pred(x, ce);
                self.seal(h);
                self.seal(x);
                self.cur = x;
            }
            Stmt::For {
                init,
                condition,
                update,
                body,
            } => {
                let labels = std::mem::take(&mut self.pending_labels);
                if let Some(i) = init {
                    self.stmt(i);
                }
                let c = self.cur;
                let h = self.block(&[c], false);
                self.cur = h;
                if let Some(cond) = condition {
                    self.expr(cond);
                }
                let ce = self.cur;
                let x = if condition.is_some() {
                    self.block(&[ce], false)
                } else {
                    self.block(&[], false)
                };
                let u = self.block(&[], false);
                self.push_target(labels, x, Some(u), true);
                self.goto(&[ce]);
                self.stmts(body);
                let end = self.cur;
                self.add_pred(u, end);
                self.targets.pop();
                self.seal(u);
                self.cur = u;
                if let Some(up) = update {
                    self.expr(up);
                }
                let ue = self.cur;
                if !sabotage("backedge") {
                    self.add_pred(h, ue);
                }
                self.seal(h);
                self.seal(x);
                self.cur = x;
            }
            Stmt::Labeled { label, body } => {
                self.pending_labels.push(label.clone());
                if matches!(
                    **body,
                    Stmt::While { .. }
                        | Stmt::DoWhile { .. }
                        | Stmt::For { .. }
                        | Stmt::Labeled { .. }
                ) {
                    self.stmt(body);
                } else {
                    let labels = std::mem::take(&mut self.pending_labels);
                    let x = self.block(&[], false);
                    self.push_target(labels, x, None, false);
                    self.stmt(body);
                    let end = self.cur;
                    self.add_pred(x, end);
                    self.targets.pop();
                    self.seal(x);
                    self.cur = x;
                }
            }
            Stmt::Break => {
                let t = self.targets.iter().rposition(|t| t.breakable);
                self.jump(t, false);
            }
            Stmt::Continue => {
                let t = self.targets.iter().rposition(|t| t.cont.is_some());
                self.jump(t, true);
            }
            Stmt::LabeledBreak(_) | Stmt::LabeledContinue(_) if sabotage("label") => self.dead(),
            Stmt::LabeledBreak(l) => {
                let t = self.targets.iter().rposition(|t| t.labels.contains(l));
                self.jump(t, false);
            }
            Stmt::LabeledContinue(l) => {
                let t = self
                    .targets
                    .iter()
                    .rposition(|t| t.cont.is_some() && t.labels.contains(l));
                self.jump(t, true);
            }
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => self.try_stmt(body, catch.as_ref(), finally.as_deref()),
            Stmt::Switch {
                discriminant,
                cases,
                ..
            } => {
                let labels = std::mem::take(&mut self.pending_labels);
                self.expr(discriminant);
                // The tests in source order, each after the previous one
                // failed (ECMA-262 14.12.4 CaseBlockEvaluation).
                let mut chain = self.cur;
                let mut test_end = Vec::with_capacity(cases.len());
                for c in cases {
                    match &c.test {
                        Some(t) => {
                            self.goto(&[chain]);
                            self.expr(t);
                            chain = self.cur;
                            test_end.push(Some(chain));
                        }
                        None => test_end.push(None),
                    }
                }
                let no_match = chain;
                let x = self.block(&[], false);
                self.push_target(labels, x, None, true);
                let mut prev: Option<Blk> = None;
                let mut has_default = false;
                for (c, te) in cases.iter().zip(test_end) {
                    let mut preds: Vec<Blk> = prev
                        .into_iter()
                        .filter(|_| !sabotage("fallthrough"))
                        .collect();
                    match te {
                        Some(t) => preds.push(t),
                        None => {
                            has_default = true;
                            preds.push(no_match);
                        }
                    }
                    self.goto(&preds);
                    self.stmts(&c.body);
                    prev = Some(self.cur);
                }
                if let Some(p) = prev {
                    self.add_pred(x, p);
                }
                if !has_default {
                    self.add_pred(x, no_match);
                }
                self.targets.pop();
                self.seal(x);
                self.cur = x;
            }
            Stmt::PreallocateBoxes(_) | Stmt::PreallocateTdzBoxes(_) | Stmt::ReleaseBoxes(_) => {}
        }
    }

    fn push_target(&mut self, labels: Vec<String>, brk: Blk, cont: Option<Blk>, breakable: bool) {
        let depth = self.regions.len();
        self.targets.push(Target {
            labels,
            brk,
            cont,
            breakable,
            depth,
        });
    }

    /// `break`/`continue` to target `t`. Through a finally the jump goes to
    /// the finally entry (the source block is its pred already) and the
    /// finally's end goes on to the target.
    fn jump(&mut self, t: Option<usize>, cont: bool) {
        let Some(t) = t else {
            self.stats.unsupported = true;
            self.dead();
            return;
        };
        let tgt = &self.targets[t];
        let to = if cont {
            tgt.cont.expect("loop")
        } else {
            tgt.brk
        };
        let crossed: Vec<usize> = self.regions[tgt.depth..]
            .iter()
            .filter_map(|r| r.finally)
            .collect();
        if crossed.is_empty() {
            let c = self.cur;
            self.add_pred(to, c);
        } else {
            for f in crossed {
                if !self.finallys[f].targets.contains(&to) {
                    self.finallys[f].targets.push(to);
                }
            }
        }
        self.dead();
    }

    fn try_stmt(&mut self, body: &[Stmt], catch: Option<&CatchClause>, finally: Option<&[Stmt]>) {
        // Handlers are made before this try's regions are pushed: they are
        // blocks of the enclosing regions.
        let fin = finally.map(|_| {
            let entry = self.block(&[], false);
            self.finallys.push(Finally {
                entry,
                targets: Vec::new(),
            });
            self.finallys.len() - 1
        });
        let hc = catch.map(|_| self.block(&[], false));
        self.regions.push(Region {
            catch: hc,
            finally: fin,
            fed_catch: false,
            fed_finally: false,
        });
        // The region's entry state (a throw before its first def): an
        // empty block of the region, then the try body's first block.
        let c = self.cur;
        self.goto(&[c]);
        let e = self.cur;
        self.goto(&[e]);
        self.stmts(body);
        let mut ends = vec![self.cur];
        self.regions.pop();
        if let (Some(c), Some(hc)) = (catch, hc) {
            self.seal(hc);
            self.regions.push(Region {
                catch: None,
                finally: fin,
                fed_catch: false,
                fed_finally: false,
            });
            if let Some(f) = fin {
                let e = self.finallys[f].entry;
                self.add_pred(e, hc);
            }
            self.cur = hc;
            if let Some((id, _)) = &c.param {
                self.def(*id, Site::catch(c));
            }
            self.stmts(&c.body);
            ends.push(self.cur);
            self.regions.pop();
        }
        match (fin, finally) {
            (Some(f), Some(fbody)) => {
                let e = self.finallys[f].entry;
                for end in ends {
                    self.add_pred(e, end);
                }
                self.seal(e);
                self.cur = e;
                self.stmts(fbody);
                let fend = self.cur;
                let targets = std::mem::take(&mut self.finallys[f].targets);
                for t in targets {
                    self.add_pred(t, fend);
                }
                self.goto(&[fend]);
            }
            _ => self.goto(&ends),
        }
    }

    // ── expressions ────────────────────────────────────────────────────

    /// `e` evaluated or not (a parameter default, a short-circuit operand).
    fn cond_expr(&mut self, e: &Expr) {
        if !self.defs_in(e) {
            return self.expr(e);
        }
        let c = self.cur;
        self.goto(&[c]);
        self.expr(e);
        let end = self.cur;
        if sabotage("cond") {
            return self.goto(&[end]);
        }
        self.goto(&[c, end]);
    }

    fn expr(&mut self, e: &Expr) {
        stacker::maybe_grow(RED_ZONE, SEGMENT, || self.expr_level(e))
    }

    fn expr_level(&mut self, e: &Expr) {
        let site = Site::expr(e);
        match e {
            Expr::LocalGet(id) => {
                self.pseudo_use(*id, site);
                return self.use_(*id, site);
            }
            Expr::LocalSet(id, v) => {
                self.expr(v);
                return self.def(*id, site);
            }
            Expr::Update { id, .. } => {
                self.pseudo_use(*id, site);
                self.use_(*id, site);
                return self.def(*id, site);
            }
            Expr::ScopedTemp { id, value, body } => {
                self.expr(value);
                self.def(*id, site);
                return self.expr(body);
            }
            Expr::Closure { .. } => {
                // R-VAR-INIT: a closure created into an escaping value.
                let xs = self
                    .pseudo
                    .as_ref()
                    .and_then(|p| p.unbound.get(&(e as *const Expr as usize)))
                    .cloned();
                for x in xs.into_iter().flatten() {
                    self.use_(x, site);
                }
                return;
            }
            _ => {}
        }
        if !self.defs_in(e) {
            // No def below: every read sees one state.
            if let Some(id) = array_use(e) {
                self.pseudo_use(id, site);
                self.use_(id, site);
            }
            perry_hir::walker::walk_expr_children(e, &mut |c| self.expr(c));
            return;
        }
        match e {
            Expr::Logical {
                left, right, op, ..
            } => {
                let _: &LogicalOp = op;
                self.expr(left);
                self.cond_expr(right);
            }
            Expr::Conditional {
                condition,
                then_expr,
                else_expr,
                ..
            } => {
                self.expr(condition);
                let c = self.cur;
                self.goto(&[c]);
                self.expr(then_expr);
                let t = self.cur;
                self.goto(&[c]);
                self.expr(else_expr);
                let f = self.cur;
                self.goto(&[t, f]);
            }
            // Ordered allow-list: children in ECMA-262 evaluation order.
            Expr::Binary { left, right, .. } | Expr::Compare { left, right, .. } => {
                self.expr(left);
                self.expr(right);
            }
            Expr::Unary { operand: v, .. }
            | Expr::TypeOf(v)
            | Expr::Void(v)
            | Expr::Await(v, _)
            | Expr::PropertyGet { object: v, .. }
            | Expr::GlobalSet(_, v) => self.expr(v),
            Expr::PropertySet { object, value, .. } => {
                self.expr(object);
                self.expr(value);
            }
            Expr::IndexGet { object, index, .. } => {
                self.expr(object);
                self.expr(index);
            }
            Expr::IndexSet {
                object,
                index,
                value,
                ..
            } => {
                self.expr(object);
                self.expr(index);
                self.expr(value);
            }
            Expr::Call { callee, args, .. } => {
                self.expr(callee);
                for a in args {
                    self.expr(a);
                }
            }
            Expr::CallSpread { callee, args, .. } => {
                self.expr(callee);
                for a in args {
                    match a {
                        perry_hir::CallArg::Expr(x) | perry_hir::CallArg::Spread(x) => self.expr(x),
                    }
                }
            }
            Expr::New { args, .. } | Expr::Array(args, _) | Expr::Sequence(args) => {
                for a in args {
                    self.expr(a);
                }
            }
            Expr::ArraySpread(elements) => {
                for el in elements {
                    match el {
                        perry_hir::ArrayElement::Expr(x) | perry_hir::ArrayElement::Spread(x) => {
                            self.expr(x)
                        }
                        perry_hir::ArrayElement::Hole => {}
                    }
                }
            }
            Expr::Object(fields) => {
                for (_, v) in fields {
                    self.expr(v);
                }
            }
            _ => self.may_region(e, site),
        }
    }

    /// A variant whose evaluation order, conditionality or repetition the
    /// pass does not model: every child starts from block M and flows back
    /// to it, and the continuation reads M, so any order, subset or
    /// repetition of the children is covered.
    fn may_region(&mut self, e: &Expr, site: Site) {
        self.stats.may_regions += 1;
        let c = self.cur;
        let m = self.block(&[c], false);
        self.cur = m;
        if let Some(id) = array_use(e) {
            self.pseudo_use(id, site);
            self.use_(id, site);
        }
        let mut kids = Vec::new();
        perry_hir::walker::walk_expr_children(e, &mut |k| kids.push(k));
        for k in kids {
            self.goto(&[m]);
            self.expr(k);
            let end = self.cur;
            if !sabotage("mayregion") {
                self.add_pred(m, end);
            }
        }
        self.seal(m);
        self.goto(&[m]);
    }

    // ── result ─────────────────────────────────────────────────────────

    fn finish(mut self, order: Vec<Local>) -> BodyWebs {
        let mut out = BodyWebs::default();
        if self.stats.unsupported {
            out.stats = self.stats;
            out.locals = order
                .into_iter()
                .map(|local| LocalWebs {
                    local,
                    ..LocalWebs::default()
                })
                .collect();
            return out;
        }
        debug_assert!(
            self.blocks.iter().all(|b| b.sealed),
            "unsealed block at body end"
        );
        // Group by (local, class root).
        #[derive(Default)]
        struct Class {
            defs: Vec<Site>,
            uses: Vec<Site>,
            first_def: usize,
            entry: bool,
        }
        let mut classes: FxHashMap<(Local, ValId), Class> = FxHashMap::default();
        let defs = std::mem::take(&mut self.ssa.defs);
        let uses = std::mem::take(&mut self.ssa.uses);
        for (i, &(site, l, v)) in defs.iter().enumerate() {
            let r = self.find(v);
            let c = classes.entry((l, r)).or_insert_with(|| Class {
                first_def: i + 1,
                ..Class::default()
            });
            c.defs.push(site);
        }
        let entries: Vec<(Local, ValId)> = self.entry_vals.iter().map(|(&l, &v)| (l, v)).collect();
        for (l, v) in entries {
            let r = self.find(v);
            let c = classes.entry((l, r)).or_default();
            c.entry = true;
            c.first_def = 0;
        }
        for &(site, l, v) in &uses {
            let r = self.find(v);
            let c = classes.entry((l, r)).or_insert_with(|| Class {
                first_def: usize::MAX,
                ..Class::default()
            });
            c.uses.push(site);
        }
        let mut per_local: FxHashMap<Local, Vec<Class>> = FxHashMap::default();
        for ((l, _), c) in classes {
            per_local.entry(l).or_default().push(c);
        }
        for local in order {
            let mut lw = LocalWebs {
                local,
                ..LocalWebs::default()
            };
            let mut cs = per_local.remove(&local).unwrap_or_default();
            cs.sort_by_key(|c| c.first_def);
            for c in cs {
                if c.uses.is_empty() {
                    lw.dead_defs.extend(c.defs);
                    continue;
                }
                if c.entry {
                    self.stats.entry_reads += c.uses.len() as u32;
                }
                let k = lw.webs.len() as u32;
                for &s in &c.defs {
                    out.site_web.insert((s, Role::Def), (local, Some(k)));
                }
                for &s in &c.uses {
                    out.site_web.insert((s, Role::Use), (local, Some(k)));
                }
                let unreachable = c.defs.is_empty() && !c.entry;
                lw.webs.push(Web {
                    defs: c.defs,
                    uses: c.uses,
                    entry: c.entry,
                    unreachable,
                });
            }
            for &s in &lw.dead_defs {
                out.site_web.insert((s, Role::Def), (local, None));
            }
            out.locals.push(lw);
        }
        self.ssa.defs = defs;
        self.ssa.uses = uses;
        out.ssa = self.ssa;
        out.stats = self.stats;
        out
    }
}

// ── the walk's side: PERRY_FACTS_WEBS (unset = split, 0 = off, count) ──

/// Totals of one module's walked bodies.
#[derive(Default, Clone)]
struct Tot {
    bodies: u64,
    tracked: u64,
    split_locals: u64,
    split_read_webs: u64,
    read_webs: u64,
    max_per_local: u64,
    dead_defs: u64,
    entry_reads: u64,
    may_regions: u64,
    weak_lets: u64,
    blocks: u64,
    phis: u64,
    unsupported: u64,
    hit: u64,
    def_miss: u64,
    use_miss: u64,
    /// Webs with their own node (split mode).
    nodes: u64,
    /// Webs whose reads see the local's join: the entry value of a binding
    /// HIR does not know lexical reaches them / a parameter web without an
    /// argument node of its own / reads in dead code only.
    join_entry: u64,
    join_param: u64,
    join_dead: u64,
    /// Webs the entry value of a lexical binding reaches (TDZ: that read
    /// throws, the entry adds no value).
    tdz_entry: u64,
    /// R-VAR-INIT: `var` placeholder defs left out of the facts.
    var_dead: u64,
}

impl Tot {
    fn add(&mut self, o: &Tot) {
        self.bodies += o.bodies;
        self.tracked += o.tracked;
        self.split_locals += o.split_locals;
        self.split_read_webs += o.split_read_webs;
        self.read_webs += o.read_webs;
        self.max_per_local = self.max_per_local.max(o.max_per_local);
        self.dead_defs += o.dead_defs;
        self.entry_reads += o.entry_reads;
        self.may_regions += o.may_regions;
        self.weak_lets += o.weak_lets;
        self.blocks += o.blocks;
        self.phis += o.phis;
        self.unsupported += o.unsupported;
        self.hit += o.hit;
        self.def_miss += o.def_miss;
        self.use_miss += o.use_miss;
        self.nodes += o.nodes;
        self.join_entry += o.join_entry;
        self.join_param += o.join_param;
        self.join_dead += o.join_dead;
        self.tdz_entry += o.tdz_entry;
        self.var_dead += o.var_dead;
    }

    fn line(&self) -> String {
        format!(
            "bodies={} eligible_locals={} split_locals={} read_webs_in_split={} read_webs={} max_per_local={} \
             dead_defs={} entry_reads={} may_regions={} weak_lets={} blocks={} phis={} unsupported={} \
             site_hits={} def_miss={} use_miss={} nodes={} join_entry={} join_param={} join_dead={} tdz_entry={} var_dead={}",
            self.bodies,
            self.tracked,
            self.split_locals,
            self.split_read_webs,
            self.read_webs,
            self.max_per_local,
            self.dead_defs,
            self.entry_reads,
            self.may_regions,
            self.weak_lets,
            self.blocks,
            self.phis,
            self.unsupported,
            self.hit,
            self.def_miss,
            self.use_miss,
            self.nodes,
            self.join_entry,
            self.join_param,
            self.join_dead,
            self.tdz_entry,
            self.var_dead
        )
    }
}

/// One walked body's table.
struct Frame {
    mi: u32,
    bw: BodyWebs,
    /// Rule R-GUARD-BACKEDGE: the pi defs `Gen::guard_pi` fed.
    fed: FxHashSet<Site>,
    /// The split locals (two or more read webs, one with a node of its
    /// own): per web, whether its reads see its own node (else the local's
    /// join node).
    split: FxHashMap<Local, Vec<bool>>,
    /// R-VAR-INIT (`var_init_dead`): the body's `var` defs no read observes.
    var_dead: FxHashSet<Site>,
}

/// The pass beside the walk (`PERRY_FACTS_WEBS`): unset, each read of a
/// split local sees its web's node (`split`); `count` runs the pass and
/// only counts; `0` never runs it (`from_env` gives `None`).
#[derive(Default)]
pub(crate) struct WebsCount {
    split: bool,
    elig: FxHashMap<u32, ModuleElig>,
    /// The tables of the bodies being walked (a closure body walked
    /// meanwhile pushes its own).
    stack: Vec<Frame>,
    /// Web nodes: (module, local, web index) -> node. A body walked again
    /// finds its webs' nodes (the partition of one body is the same).
    nodes: FxHashMap<(u32, Local, u32), crate::model::NodeId>,
    /// Bodies already counted (a body walked again adds no totals).
    seen: FxHashSet<(usize, usize, usize)>,
    per_module: FxHashMap<u32, Tot>,
    elig_time: std::time::Duration,
    pass_time: std::time::Duration,
    /// `PERRY_FACTS_WEBS_MISS=1`: each missed site is printed.
    print_miss: bool,
}

impl WebsCount {
    pub(crate) fn from_env() -> Option<Box<WebsCount>> {
        let v = std::env::var("PERRY_FACTS_WEBS");
        let split = match v.as_deref() {
            Ok("0") => return None,
            Ok("count") => false,
            _ => true,
        };
        Some(Box::new(WebsCount {
            split,
            print_miss: std::env::var("PERRY_FACTS_WEBS_MISS").is_ok_and(|v| v == "1"),
            ..WebsCount::default()
        }))
    }
}

/// Where a def's value goes.
pub(crate) enum DefTo {
    /// Not split here: the local's node (`Gen::local_write`).
    Local,
    /// The web's own node.
    Web(u32),
    /// A split local's def outside its web's node: the join node.
    Join,
    /// A def site not in the table (an expression the walk builds): every
    /// web node and the join (design D3).
    Every(Vec<u32>),
}

/// The locals a body declares lexically: every `Let` of it is a `let` /
/// `const` (or a lowering temp) binding (`Stmt::Let::lexical`).
fn lexical_locals(body: &[Stmt]) -> FxHashSet<Local> {
    fn walk(s: &Stmt, out: &mut FxHashMap<Local, bool>) {
        if let Stmt::Let { id, lexical, .. } = s {
            let e = out.entry(*id).or_insert(true);
            *e &= *lexical;
        }
        for_child_stmts(s, &mut |c| walk(c, out));
    }
    let mut m = FxHashMap::default();
    for s in body {
        walk(s, &mut m);
    }
    m.into_iter()
        .filter(|&(_, l)| l)
        .map(|(id, _)| id)
        .collect()
}

impl<'a> super::Gen<'a> {
    /// Entering a walked body (`params` then `body`, the walked slices),
    /// before its parameters are walked. `resumable`: a generator or async
    /// body, a generator wrapper or an async step (R-VAR-INIT skips it).
    pub(crate) fn webs_enter(&mut self, mi: u32, params: &[Param], body: &[Stmt], resumable: bool) {
        let Some(c) = self.webs.as_mut() else { return };
        if !c.elig.contains_key(&mi) {
            let t = std::time::Instant::now();
            let e = ModuleElig::compute(self.modules[mi as usize].1);
            c.elig_time += t.elapsed();
            c.elig.insert(mi, e);
        }
        let t = std::time::Instant::now();
        let bw = body_webs(&c.elig[&mi], params, body);
        let var_dead = if resumable {
            FxHashSet::default()
        } else {
            var_init_dead(&c.elig[&mi], params, body)
        };
        c.pass_time += t.elapsed();
        // Which webs get a node of their own.
        let lexical = lexical_locals(body);
        let mut split: FxHashMap<Local, Vec<bool>> = FxHashMap::default();
        let (mut nodes, mut join_entry, mut join_param, mut join_dead, mut tdz_entry) =
            (0u64, 0u64, 0u64, 0u64, 0u64);
        for lw in &bw.locals {
            if lw.webs.len() < 2 {
                continue;
            }
            let lex = lexical.contains(&lw.local);
            let has_arg = self.entry_args.contains_key(&(mi, lw.local));
            let own: Vec<bool> = lw
                .webs
                .iter()
                .map(|w| {
                    let param = w.defs.iter().any(|d| matches!(d, Site::Param(_)));
                    if w.unreachable {
                        join_dead += 1;
                        false
                    } else if w.entry && !lex {
                        join_entry += 1;
                        false
                    } else if param && !has_arg {
                        join_param += 1;
                        false
                    } else {
                        if w.entry {
                            tdz_entry += 1;
                        }
                        nodes += 1;
                        true
                    }
                })
                .collect();
            if own.iter().any(|&b| b) {
                split.insert(lw.local, own);
            }
        }
        let key = (params.as_ptr() as usize, body.as_ptr() as usize, body.len());
        if c.seen.insert(key) {
            let tot = c.per_module.entry(mi).or_default();
            tot.bodies += 1;
            tot.tracked += bw.locals.len() as u64;
            for l in &bw.locals {
                let n = l.webs.len() as u64;
                tot.read_webs += n;
                tot.max_per_local = tot.max_per_local.max(n);
                tot.dead_defs += l.dead_defs.len() as u64;
                if n >= 2 {
                    tot.split_locals += 1;
                    tot.split_read_webs += n;
                }
            }
            tot.entry_reads += bw.stats.entry_reads as u64;
            tot.may_regions += bw.stats.may_regions as u64;
            tot.weak_lets += bw.stats.weak_lets as u64;
            tot.blocks += bw.stats.blocks as u64;
            tot.phis += bw.stats.phis as u64;
            tot.unsupported += bw.stats.unsupported as u64;
            tot.nodes += nodes;
            tot.join_entry += join_entry;
            tot.join_param += join_param;
            tot.join_dead += join_dead;
            tot.tdz_entry += tdz_entry;
            tot.var_dead += var_dead.len() as u64;
        }
        if !c.split {
            split.clear();
        }
        c.stack.push(Frame {
            mi,
            bw,
            fed: FxHashSet::default(),
            split,
            var_dead,
        });
    }

    /// R-VAR-INIT: the `var` def at `site` of the body being walked stores
    /// an `undefined` no read observes (`var_init_dead`).
    pub(crate) fn var_init_dead(&self, mi: u32, site: Site) -> bool {
        self.webs
            .as_ref()
            .and_then(|c| c.stack.last())
            .is_some_and(|f| f.mi == mi && f.var_dead.contains(&site))
    }

    pub(crate) fn webs_exit(&mut self) {
        // R-GUARD-BACKEDGE: a pi def the gen walk did not feed (its `if`
        // was walked by no statement list of `Gen::stmts`) takes the
        // local's join node, which holds every def of the local.
        let unfed: Vec<(u32, Site, Local)> = self
            .webs
            .as_ref()
            .and_then(|c| c.stack.last())
            .map(|f| {
                f.bw.ssa
                    .pis
                    .iter()
                    .filter(|(s, _)| !f.fed.contains(s))
                    .map(|&(s, x)| (f.mi, s, x))
                    .collect()
            })
            .unwrap_or_default();
        // Every live statement list goes through `Gen::stmts`, which feeds
        // each pi its `if` holds: an unfed pi means a walk that bypassed it.
        debug_assert!(
            unfed.is_empty(),
            "R-GUARD-BACKEDGE: pi defs no statement list of Gen::stmts fed: {unfed:?}"
        );
        for (mi, site, x) in unfed {
            let src = self.local(mi, x);
            for d in self.local_def(mi, site, x) {
                self.m.edge(src, d);
            }
            let web = self.def_web(mi, site, x);
            self.narrowed_write_web(mi, x, src, web);
        }
        if let Some(c) = self.webs.as_mut() {
            c.stack.pop();
        }
    }

    /// A local read or write the walk visits: is it in the table of the
    /// body being walked? (Counts only.)
    pub(crate) fn webs_note(&mut self, mi: u32, site: Site, role: Role, local: u32) {
        let Some(c) = self.webs.as_mut() else { return };
        let Some(f) = c.stack.last() else {
            return;
        };
        if f.mi != mi || !f.bw.tracked.contains(&local) {
            return;
        }
        let found = f.bw.site_web.contains_key(&(site, role));
        let tot = c.per_module.entry(mi).or_default();
        match (found, role) {
            (true, _) => tot.hit += 1,
            (false, Role::Def) => tot.def_miss += 1,
            (false, Role::Use) => tot.use_miss += 1,
        }
        if !found && c.print_miss {
            let fname = self
                .m
                .funcs
                .get(self.m.cur_fn as usize)
                .map(|f| f.name.clone());
            let bt = std::backtrace::Backtrace::force_capture().to_string();
            let frames: Vec<&str> = bt
                .lines()
                .filter(|l| l.contains("perry_wpfacts::") && !l.contains("webs_note"))
                .map(|l| l.trim())
                .take(8)
                .collect();
            eprintln!(
                "perry: wpfacts webs miss {role:?} module={} local={local} fn={fname:?} at={}",
                self.modules[mi as usize].0,
                frames.join(" <- ")
            );
        }
    }

    /// The local sites of an expression the walk evaluates.
    pub(crate) fn webs_note_expr(&mut self, mi: u32, e: &Expr) {
        if self.webs.is_none() {
            return;
        }
        let site = Site::expr(e);
        match e {
            Expr::LocalGet(id) => self.webs_note(mi, site, Role::Use, *id),
            Expr::LocalSet(id, _) | Expr::ScopedTemp { id, .. } => {
                self.webs_note(mi, site, Role::Def, *id)
            }
            Expr::Update { id, .. } => {
                self.webs_note(mi, site, Role::Use, *id);
                self.webs_note(mi, site, Role::Def, *id);
            }
            _ => {}
        }
    }

    /// The split webs of local `id` in the body being walked, unless
    /// another rule decides what its reads see (a for-in key parameter, a
    /// unit's foreign local: they win before webs, as before).
    fn webs_split(&mut self, mi: u32, id: u32) -> Option<Vec<bool>> {
        let c = self.webs.as_ref()?;
        let f = c.stack.last()?;
        if f.mi != mi {
            return None;
        }
        let ws = f.split.get(&id)?.clone();
        if self
            .view
            .is_some_and(|v| v.foreign_locals.contains_key(&id))
            || self.for_in_key_param(mi, id).is_some()
        {
            return None;
        }
        Some(ws)
    }

    /// The web of a read of a split local at `site` that has its own node.
    pub(crate) fn web_of_use(&mut self, mi: u32, site: Site, id: u32) -> Option<u32> {
        let ws = self.webs_split(mi, id)?;
        let f = self.webs.as_ref()?.stack.last()?;
        match f.bw.site_web.get(&(site, Role::Use)) {
            Some(&(_, Some(k))) if ws[k as usize] => Some(k),
            _ => None,
        }
    }

    /// Node `k` of local `id`'s webs: it belongs to the local's body as the
    /// local's node does, and edges into it (the local's node stays the
    /// join of all its webs).
    pub(crate) fn web_node(&mut self, mi: u32, id: u32, k: u32) -> crate::model::NodeId {
        let j = self.local(mi, id);
        let key = (mi, id, k);
        let n = match self.webs.as_ref().and_then(|c| c.nodes.get(&key)).copied() {
            Some(n) => n,
            None => {
                let n = self
                    .m
                    .node_named("local", || format!("local({mi},{id})#w{k}"));
                if self.m.stop_top.is_some() {
                    let pos = self.m.stop_top.as_ref().unwrap().node_pos[j as usize];
                    self.m.stop_top.as_mut().unwrap().node_pos[n as usize] = pos;
                }
                let owner = self.m.node_fn[j as usize];
                self.m.set_owner(n, owner);
                self.m.edge(n, j);
                self.m.name_of.insert(n, j);
                if let Some(c) = self.webs.as_mut() {
                    c.nodes.insert(key, n);
                }
                n
            }
        };
        #[cfg(test)]
        self.m.packet_cell(n, id);
        if self.m.node_fn[n as usize] != self.m.cur_fn && self.m.cur_fn != crate::model::NO_FN {
            let f = self.m.cur_fn;
            self.m.captures.insert((n, f));
            self.m.rest_front_watch(n, crate::model::NO_FN);
        }
        n
    }

    /// The value of `id`, read here as the read of web `web` the text makes
    /// elsewhere (a loop head's `Object.keys(o)`): `Expr::LocalGet` walked
    /// at a site of its own that is a use of that web. The negative control
    /// `PERRY_FACTS_SABOTAGE=boundweb` makes it a use of none.
    pub(crate) fn expr_in_web(
        &mut self,
        fx: &super::Fx,
        id: u32,
        web: Option<u32>,
    ) -> crate::model::NodeId {
        let read = Expr::LocalGet(id);
        let site = Site::expr(&read);
        let web = web.filter(|_| !self.bound_web_sabotage);
        if let (Some(k), Some(f)) = (web, self.webs.as_mut().and_then(|c| c.stack.last_mut())) {
            f.bw.site_web.insert((site, Role::Use), (id, Some(k)));
        }
        let n = self.expr(fx, &read);
        self.webs_drop_use(site);
        n
    }

    /// The node a read of local `id` at `site` sees: a narrowing of its
    /// web (`Gen::narrowed_read`), else its web's node, else the local's
    /// node. The local's node is asked for only when the read sees it:
    /// asking for it from a closure records a capture (`Gen::local`),
    /// which a narrowed read does not make.
    pub(crate) fn local_read(&mut self, mi: u32, site: Site, id: u32) -> crate::model::NodeId {
        let web = self.web_of_use(mi, site, id);
        match self.narrowed_read(mi, id, web) {
            Some(n) => n,
            None => match web {
                Some(k) => self.web_node(mi, id, k),
                None => self.local(mi, id),
            },
        }
    }

    /// Rule R-GUARD-BACKEDGE (`guard_pi`): after `if (cond) <leave>` in a
    /// loop body, the pi def of the local `cond` tests takes what a read of
    /// it right after the `if` sees: the narrowing `narrow_guard` pushed for
    /// the rest (`local_read` at the test's read finds it), or, with no
    /// narrowing, the value the test read. The negative control
    /// `PERRY_FACTS_WEBS_SABOTAGE=guardpi` feeds it nothing: the loop head
    /// then holds the entry value alone, a false fact check mode must catch.
    pub(crate) fn guard_pi(&mut self, fx: &super::Fx, cond: &Expr) {
        let Some((x, g)) = guard_pi(cond) else {
            return;
        };
        let mi = fx.module;
        let site = Site::expr(g);
        let Some(f) = self.webs.as_mut().and_then(|c| c.stack.last_mut()) else {
            return;
        };
        if !f.bw.ssa.pis.contains(&(site, x)) {
            return;
        }
        f.fed.insert(site);
        if sabotage("guardpi") {
            return;
        }
        let src = self.local_read(mi, site, x);
        for d in self.local_def(mi, site, x) {
            self.m.edge(src, d);
        }
        // The pi is a write of its web: it reaches that web's versions
        // (an assignment's, `narrow_assigned`) as any def does.
        let web = self.def_web(mi, site, x);
        self.narrowed_write_web(mi, x, src, web);
    }

    /// Where the value of a def of local `id` at `site` goes.
    pub(crate) fn local_def_to(&mut self, mi: u32, site: Site, id: u32) -> DefTo {
        let Some(ws) = self.webs_split(mi, id) else {
            return DefTo::Local;
        };
        let f = self.webs.as_ref().and_then(|c| c.stack.last()).unwrap();
        match f.bw.site_web.get(&(site, Role::Def)) {
            Some(&(_, Some(k))) if ws[k as usize] => DefTo::Web(k),
            Some(_) => DefTo::Join,
            None => DefTo::Every(
                ws.iter()
                    .enumerate()
                    .filter(|&(_, &b)| b)
                    .map(|(k, _)| k as u32)
                    .collect(),
            ),
        }
    }

    /// The nodes a declaration of local `id` at `site` writes (a `let`
    /// with or without an initializer, a catch parameter, a scoped
    /// temporary): as `local_def`, but a local no web splits gets its own
    /// node, not a unit's written-binding node (`Gen::local_write`, which
    /// assignments take): the declaration initializes the binding itself.
    pub(crate) fn local_decl_def(
        &mut self,
        mi: u32,
        site: Site,
        id: u32,
    ) -> Vec<crate::model::NodeId> {
        match self.local_def_to(mi, site, id) {
            DefTo::Local => vec![self.local(mi, id)],
            _ => self.local_def(mi, site, id),
        }
    }

    /// The nodes a def of local `id` at `site` writes.
    pub(crate) fn local_def(&mut self, mi: u32, site: Site, id: u32) -> Vec<crate::model::NodeId> {
        match self.local_def_to(mi, site, id) {
            DefTo::Local => vec![self.local_write(mi, id)],
            DefTo::Web(k) => vec![self.web_node(mi, id, k)],
            DefTo::Join => vec![self.local(mi, id)],
            DefTo::Every(ks) => {
                let mut v = vec![self.local(mi, id)];
                for k in ks {
                    v.push(self.web_node(mi, id, k));
                }
                v
            }
        }
    }

    /// The web (with a node of its own) of a def of local `id` at `site`.
    pub(crate) fn def_web(&mut self, mi: u32, site: Site, id: u32) -> Option<u32> {
        match self.local_def_to(mi, site, id) {
            DefTo::Web(k) => Some(k),
            _ => None,
        }
    }

    /// The node of parameter `p`'s own web, when it has one (rule
    /// PARAM-ENTRY gave the parameter an argument node, `Gen::entry_args`).
    pub(crate) fn web_param(&mut self, mi: u32, p: &Param) -> Option<crate::model::NodeId> {
        match self.local_def_to(mi, Site::param(p), p.id) {
            DefTo::Web(k) => Some(self.web_node(mi, p.id, k)),
            _ => None,
        }
    }

    /// Rule IF-ASSIGN's test read: after `if ((x = v))` the walk tests a
    /// read of `x` that the HIR does not hold (`Stmt::If` in
    /// `walk/stmt.rs`). It reads what the assignment stored (ECMA-262
    /// 13.15.2: the assignment yields the value it stored in `x`), so it
    /// is a use of the web of that def at `def_site`, as the branch reads
    /// it reaches are. Until `webs_drop_use`.
    pub(crate) fn webs_use_of_def(&mut self, mi: u32, use_site: Site, def_site: Site, id: u32) {
        let Some(k) = self.def_web(mi, def_site, id) else {
            return;
        };
        if let Some(f) = self.webs.as_mut().and_then(|c| c.stack.last_mut()) {
            f.bw.site_web.insert((use_site, Role::Use), (id, Some(k)));
        }
    }

    /// Drops the use `webs_use_of_def` added (its site is a value the walk
    /// made, whose address a later one may reuse).
    pub(crate) fn webs_drop_use(&mut self, use_site: Site) {
        if let Some(f) = self.webs.as_mut().and_then(|c| c.stack.last_mut()) {
            f.bw.site_web.remove(&(use_site, Role::Use));
        }
    }

    /// The webs (with a node) of the split locals read in `e`: a local
    /// whose reads there are all of one web maps to it, else to `None`.
    pub(crate) fn webs_read_in(&mut self, mi: u32, e: &Expr) -> FxHashMap<u32, Option<u32>> {
        let mut out: FxHashMap<u32, Option<u32>> = FxHashMap::default();
        let Some(f) = self.webs.as_ref().and_then(|c| c.stack.last()) else {
            return out;
        };
        if f.mi != mi || f.split.is_empty() {
            return out;
        }
        let mut reads: Vec<(u32, Site)> = Vec::new();
        fn walk(e: &Expr, out: &mut Vec<(u32, Site)>) {
            match e {
                Expr::LocalGet(id) | Expr::Update { id, .. } => out.push((*id, Site::expr(e))),
                Expr::Closure { .. } => return,
                _ => {}
            }
            perry_hir::walker::walk_expr_children(e, &mut |c| walk(c, out));
        }
        walk(e, &mut reads);
        for (id, site) in reads {
            let w = self.web_of_use(mi, site, id);
            match out.get(&id) {
                None => {
                    out.insert(id, w);
                }
                Some(&prev) if prev != w => {
                    out.insert(id, None);
                }
                _ => {}
            }
        }
        out
    }

    /// Prints the totals (end of compute): always in count mode, else with
    /// `PERRY_FACTS_REPORT=1` or `PERRY_FACTS_WEBS_REPORT=1`.
    pub(crate) fn webs_report(&self) {
        let Some(c) = self.webs.as_ref() else { return };
        let on = |v: Result<String, std::env::VarError>| v.is_ok_and(|v| v == "1");
        if c.split
            && !on(std::env::var("PERRY_FACTS_REPORT"))
            && !on(std::env::var("PERRY_FACTS_WEBS_REPORT"))
        {
            return;
        }
        let mut all = Tot::default();
        let mut mods: Vec<&u32> = c.per_module.keys().collect();
        mods.sort();
        for mi in mods {
            let t = &c.per_module[mi];
            all.add(t);
            if t.tracked > 0 {
                eprintln!(
                    "perry: wpfacts webs module {} {}",
                    self.modules[*mi as usize].0,
                    t.line()
                );
            }
        }
        let mut excl: FxHashMap<Excl, usize> = FxHashMap::default();
        let mut homed = 0usize;
        for e in c.elig.values() {
            homed += e.home.len();
            for (k, n) in e.excluded_counts() {
                *excl.entry(k).or_insert(0) += n;
            }
        }
        let mut ex: Vec<_> = excl.into_iter().collect();
        ex.sort();
        eprintln!(
            "perry: wpfacts webs total mode={} {} web_nodes={} modules={} module_locals={} excluded={:?} elig_ms={} pass_ms={}",
            if c.split { "split" } else { "count" },
            all.line(),
            c.nodes.len(),
            c.elig.len(),
            homed,
            ex,
            c.elig_time.as_millis(),
            c.pass_time.as_millis()
        );
    }
}
