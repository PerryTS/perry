//! Helpers that walk a typed array: a search, a shift, a fill over a page.
//!
//! ```ts
//! function lower(a: Uint32Array, g: number, k: number): number {
//!   let lo = 0, hi = a[g + 1];
//!   while (lo < hi) { const m = (lo + hi) >>> 1; if (a[g + 4 + m] < k) lo = m + 1; else hi = m; }
//!   return lo;
//! }
//! ```
//!
//! The ordinary inliner refuses every loop. A helper of this kind pays more
//! for its boundary than the loop costs: the frame of its slow path, the
//! receiver and its header again, and every number twice through a double.
//! Placed in its caller it works on the caller's own locals, with what is
//! known about them.
//!
//! [`shape`] admits a body that calls nothing, reads and writes only its own
//! bindings and elements of its typed-array parameters, and leaves by its end
//! (a `return` is its last statement or absent). So the body goes into the
//! caller as it is, once per call site, and needs no wrapper for an exit.
//!
//! The copy keeps its frame in `err.stack`: a call it makes on its slow path
//! (a receiver that is no array, an operand with a `valueOf`) names the
//! helper (`perry_hir::CopiedFrame`), at no cost for a run without one.
//!
//! **Where a copy pays, and what it may cost.** A call is replaced where it
//! repeats: inside a loop, or in a function that a loop of the module calls,
//! also through others, and not on the way to a `throw` or in a `catch`. Or
//! where it is the only one and the helper's own code goes away with it,
//! which adds nothing. Never in a module's top level. A helper gets all of its copies or none.
//!
//! The added code is estimated in bytes ([`copy_bytes`]), a helper whose own
//! body goes away for one copy less. Each of [`MAX_NODES`] (one copy),
//! [`MAX_CALLER`] (all copies in one function), [`MAX_MODULE`] and
//! [`ProgramGrowth`] (what is added) refuses a helper that would pass it.
//! `PERRY_INLINE_LOOP_HELPER=0` turns the rule off.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};

use perry_hir::types::{FuncId, LocalId, Type};
use perry_hir::walker::{module_for_each_expr, stmt_any_expr, walk_expr_children};
use perry_hir::{Expr, Function, Module, Stmt};

use crate::local_occurrences::WriteCensus;

/// Expressions of one copy.
const MAX_NODES: usize = 140;
/// Expressions of all copies in one function.
const MAX_CALLER: usize = 280;
/// What the copies add to a module, in bytes ([`copy_bytes`]).
const MAX_MODULE: usize = 28_000;
/// What they add to a program of up to `SMALL_PROGRAM` expressions. A larger
/// one gets a thousandth of its code, and never more than `MAX_GROWTH`.
const SMALL_PROGRAM: usize = 4_000;
const SMALL_GROWTH: usize = 28_000;
const MAX_GROWTH: usize = 48_000;
/// Machine code of an expression of a program at large, in bytes. It was
/// measured without the runtime, and is below the smallest of six programs.
const OWN_BYTES: usize = 90;

/// Machine code a copy adds, in bytes: a loop over elements has an entry and
/// several versions of its body, whatever it holds.
fn copy_bytes(body: &Body) -> usize {
    5_500 * body.loops + 80 * body.nodes
}

thread_local! {
    static FRAMES_NAMED: Cell<bool> = const { Cell::new(true) };
    /// See [`set_program_growth`].
    static PROGRAM: Cell<ProgramGrowth> = const { Cell::new(ProgramGrowth::EMPTY) };
}

/// The program's modules up to this one. The driver carries
/// it from one module to the next, in the order of the module walk: that is
/// one thread, whatever the number of codegen threads, and it runs in full
/// when every object comes from the cache. So a program gets the same copies
/// each time.
///
/// The limit is that of the whole program. The walk transforms a module
/// before it has found the last one, so the first walk goes by the modules
/// so far. Where the whole program decides otherwise ([`Self::settled`]) the
/// driver walks again, and a second walk knows the size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProgramGrowth {
    /// Expressions as written, without copies.
    own: usize,
    /// What copies of loop helpers added, in bytes.
    added: usize,
    /// The smallest sum the limit refused.
    refused: usize,
    /// `own` of the whole program, from an earlier walk.
    total: Option<usize>,
}

/// What one module adds to a [`ProgramGrowth`], whatever it is added to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct GrowthStep {
    own: usize,
    added: usize,
    /// The smallest sum of the module's copies the limit refused.
    refused: Option<usize>,
}

impl Default for ProgramGrowth {
    fn default() -> Self {
        Self::EMPTY
    }
}

impl ProgramGrowth {
    const EMPTY: Self = Self {
        own: 0,
        added: 0,
        refused: usize::MAX,
        total: None,
    };

    fn limit(self) -> usize {
        let own = self.total.unwrap_or(self.own);
        if own <= SMALL_PROGRAM {
            SMALL_GROWTH
        } else {
            (own * OWN_BYTES / 1000).min(MAX_GROWTH)
        }
    }

    /// This growth for one module, whose own refusals [`Self::step_to`] reads.
    pub fn without_refusals(self) -> Self {
        Self {
            refused: Self::EMPTY.refused,
            ..self
        }
    }

    /// What a module added that left `after`, from `self` without refusals.
    pub fn step_to(self, after: Self) -> GrowthStep {
        GrowthStep {
            own: after.own - self.own,
            added: after.added - self.added,
            refused: (after.refused != Self::EMPTY.refused).then(|| after.refused - self.added),
        }
    }

    pub fn then(self, step: GrowthStep) -> Self {
        let refused = step.refused.map(|sum| self.added + sum);
        Self {
            own: self.own + step.own,
            added: self.added + step.added,
            refused: refused.unwrap_or(self.refused).min(self.refused),
            total: self.total,
        }
    }

    /// Does the limit decide every call of the module that made `step` as it
    /// did then? The module is counted before its first call.
    pub fn repeats(self, step: GrowthStep) -> bool {
        let after = self.then(step);
        let limit = after.limit();
        (step.added == 0 || after.added <= limit)
            && step.refused.is_none_or(|sum| self.added + sum > limit)
    }

    fn admits(&mut self, added: usize) -> bool {
        let sum = self.added + added;
        let fits = sum <= self.limit();
        if !fits {
            self.refused = self.refused.min(sum);
        }
        fits
    }

    /// The start of another walk of the program this one has seen whole.
    pub fn again(self) -> Self {
        Self {
            total: Some(self.own),
            ..Self::EMPTY
        }
    }

    /// Whether [`Self::again`] would decide every call as this walk did.
    pub fn settled(self) -> bool {
        let limit = self.again().limit();
        self.added <= limit && limit < self.refused
    }
}

/// See [`ProgramGrowth`].
pub fn set_program_growth(growth: ProgramGrowth) {
    PROGRAM.set(growth);
}

pub fn program_growth() -> ProgramGrowth {
    PROGRAM.get()
}

/// Whether the target of the module this thread transforms next can name the
/// frame of a copied helper in `err.stack`. Where it cannot, a helper stays a
/// function.
pub fn set_frames_named(named: bool) {
    FRAMES_NAMED.set(named);
}

pub(super) fn enabled() -> bool {
    FRAMES_NAMED.get()
        && !matches!(
            std::env::var("PERRY_INLINE_LOOP_HELPER").as_deref(),
            Ok("0" | "off" | "false")
        )
}

/// Empties the helpers whose every call became a copy: their code would be
/// compiled for nothing. The function itself stays, for the name of a copied
/// frame, with a body that stops the program (`CopiedFrame::Emptied`).
///
/// A body is entered through a value of the function or a direct call, and
/// both are an `Expr::FuncRef` in the module as it is after the inliner: a
/// call whose trial copy was dropped, `new`, a tagged template, `f.name`, a
/// `toString`, a default export, a store into `globalThis`. What reaches a
/// function by its name instead keeps every body it may mean: an export
/// (also under another name), a script's global functions, a direct `eval`,
/// and the entry points a host looks up.
pub(super) fn drop_bodies(module: &mut Module, census: &WriteCensus) {
    if !census.has_helpers() {
        return;
    }
    let mut fresh = super::find_max_local_id_in_module(module) + 1;
    let reach = Reach::of(module);
    let gone: HashSet<FuncId> = module
        .functions
        .iter()
        .filter(|f| census.is_helper(f.id) && reach.refs(f.id) == 0 && !reach.by_name(f))
        .map(|f| f.id)
        .collect();
    for func in &mut module.functions {
        if gone.contains(&func.id) {
            if mode("diag") {
                eprintln!("# loop helper {} emptied", func.name);
            }
            func.body = vec![perry_hir::CopiedFrame::Emptied.stmt(fresh)];
            fresh += 1;
        }
    }
}

/// How the code of a module's functions is reached.
struct Reach {
    refs: HashMap<FuncId, usize>,
    kept: HashSet<FuncId>,
    names: HashSet<String>,
    /// A direct `eval` finds any function by its name.
    eval: bool,
}

impl Reach {
    fn of(module: &Module) -> Self {
        let mut refs: HashMap<FuncId, usize> = HashMap::new();
        let mut eval = false;
        module_for_each_expr(module, &mut |e| match e {
            Expr::FuncRef(id) => *refs.entry(*id).or_default() += 1,
            Expr::ExternFuncRef { name, .. } => eval |= name == "js_eval_in_scope",
            _ => {}
        });
        let mut names = HashSet::from(["activate".to_owned(), "deactivate".to_owned()]);
        for export in &module.exports {
            if let perry_hir::Export::Named { local, exported } = export {
                names.extend([local.clone(), exported.clone()]);
            }
        }
        let kept = module
            .exported_functions
            .iter()
            .chain(&module.script_global_functions)
            .map(|(_, id)| *id)
            .chain(module.native_function_sources.keys().copied())
            .collect();
        Self {
            refs,
            kept,
            names,
            eval,
        }
    }

    fn refs(&self, id: FuncId) -> usize {
        self.refs.get(&id).copied().unwrap_or(0)
    }

    fn by_name(&self, func: &Function) -> bool {
        self.eval
            || func.is_exported
            || self.kept.contains(&func.id)
            || self.names.contains(&func.name)
    }
}

/// `PERRY_INLINE_LOOP_HELPER=diag` names every copy that stayed on stderr
/// ([`drop_bodies`]: and every helper whose body went away).
pub(super) fn report(module: &Module) {
    if !mode("diag") {
        return;
    }
    let text = format!("{:?} {:?}", module.functions, module.classes);
    for func in &module.functions {
        let border = format!("{:?}", perry_hir::CopiedFrame::Start(func.id).stmt(0));
        let Some(name) = border.split('"').nth(1) else {
            continue;
        };
        for _ in text.matches(&format!("\"{name}\"")) {
            eprintln!("# loop helper {} copied", func.name);
        }
    }
}

#[derive(Default)]
struct Body {
    /// Bindings of the helper: its parameters and declarations.
    own: HashSet<LocalId>,
    arrays: HashSet<LocalId>,
    nodes: usize,
    loops: usize,
}

impl Body {
    fn array(&self, e: &Expr) -> bool {
        matches!(e, Expr::LocalGet(id) if self.arrays.contains(id))
    }

    fn expr(&mut self, e: &Expr) -> bool {
        self.nodes += 1;
        match e {
            Expr::Integer(_) | Expr::Number(_) | Expr::Bool(_) => true,
            // An array parameter is only an element's receiver.
            Expr::LocalGet(id) => self.own.contains(id) && !self.arrays.contains(id),
            Expr::Binary { left, right, .. }
            | Expr::Compare { left, right, .. }
            | Expr::Logical { left, right, .. } => self.expr(left) && self.expr(right),
            Expr::Unary { operand, .. } => self.expr(operand),
            Expr::Conditional {
                condition,
                then_expr,
                else_expr,
                ..
            } => self.expr(condition) && self.expr(then_expr) && self.expr(else_expr),
            Expr::LocalSet(id, value) => {
                self.own.contains(id) && !self.arrays.contains(id) && self.expr(value)
            }
            Expr::Update { id, .. } => self.own.contains(id) && !self.arrays.contains(id),
            Expr::IndexGet {
                object: array,
                index,
                ..
            }
            | Expr::Uint8ArrayGet { array, index, .. } => self.array(array) && self.expr(index),
            Expr::IndexSet {
                object,
                index,
                value,
                ..
            }
            | Expr::Uint8ArraySet {
                array: object,
                index,
                value,
                ..
            } => self.array(object) && self.expr(index) && self.expr(value),
            Expr::PutValueSet {
                target,
                key,
                value,
                receiver,
                ..
            } => {
                let same = matches!((target.as_ref(), receiver.as_ref()),
                    (Expr::LocalGet(a), Expr::LocalGet(b)) if a == b);
                same && self.array(target) && self.expr(key) && self.expr(value)
            }
            _ => false,
        }
    }

    /// `last`: the end of this list is the end of the helper.
    fn stmts(&mut self, stmts: &[Stmt], last: bool) -> bool {
        stmts.iter().enumerate().all(|(i, s)| match s {
            // Without an initializer a declaration in the caller's loop would
            // keep the value of the last round.
            Stmt::Let {
                id, init: Some(e), ..
            } => self.expr(e) && self.own.insert(*id),
            Stmt::Expr(e) => self.expr(e),
            Stmt::Return(Some(e), _) => last && i + 1 == stmts.len() && self.expr(e),
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.expr(condition)
                    && self.stmts(then_branch, false)
                    && else_branch.as_ref().is_none_or(|b| self.stmts(b, false))
            }
            Stmt::While { condition, body } => {
                self.loops += 1;
                self.expr(condition) && self.stmts(body, false)
            }
            Stmt::For {
                init,
                condition,
                update,
                body,
            } => {
                self.loops += 1;
                init.as_deref()
                    .is_none_or(|s| self.stmts(std::slice::from_ref(s), false))
                    && condition.as_ref().is_none_or(|e| self.expr(e))
                    && update.as_ref().is_none_or(|e| self.expr(e))
                    && self.stmts(body, false)
            }
            _ => false,
        })
    }
}

fn typed_array(ty: &Type) -> bool {
    matches!(ty, Type::Named(name) if perry_hir::typed_array_kind_for_name(name).is_some())
}

fn walk(func: &Function) -> Option<Body> {
    let plain = !func.is_async
        && !func.is_generator
        && func.captures.is_empty()
        && func.decorators.is_empty()
        && func
            .params
            .iter()
            .all(|p| !p.is_rest && p.default.is_none())
        && func.params.iter().any(|p| typed_array(&p.ty));
    if !plain {
        return None;
    }
    let mut body = Body {
        own: func.params.iter().map(|p| p.id).collect(),
        arrays: func
            .params
            .iter()
            .filter(|p| typed_array(&p.ty))
            .map(|p| p.id)
            .collect(),
        ..Default::default()
    };
    (body.stmts(&func.body, true) && body.loops > 0 && body.nodes <= MAX_NODES).then_some(body)
}

/// One written call of a helper.
struct Site {
    helper: FuncId,
    caller: FuncId,
    byte_offset: u32,
    in_loop: bool,
}

/// The calls of the helpers in the bodies the inliner goes into, without
/// those on the way to a `throw`, in a `catch`, or in a body that keeps its
/// calls ([`without_helpers`]).
struct Sites<'a> {
    helpers: &'a HashMap<FuncId, (usize, usize)>,
    caller: FuncId,
    found: Vec<Site>,
    /// Every other direct call: caller, callee, in a loop.
    calls: Vec<(FuncId, FuncId, bool)>,
}

impl Sites<'_> {
    fn stmts(&mut self, stmts: &[Stmt], in_loop: bool) {
        if stmts.iter().any(|s| matches!(s, Stmt::Throw(_))) {
            return;
        }
        for s in stmts {
            self.stmt(s, in_loop);
        }
    }

    fn stmt(&mut self, s: &Stmt, in_loop: bool) {
        match s {
            Stmt::Let { init: Some(e), .. } | Stmt::Expr(e) | Stmt::Return(Some(e), _) => {
                self.expr(e, in_loop)
            }
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.expr(condition, in_loop);
                self.stmts(then_branch, in_loop);
                self.stmts(else_branch.as_deref().unwrap_or_default(), in_loop);
            }
            Stmt::While { condition, body } | Stmt::DoWhile { condition, body } => {
                self.expr(condition, true);
                self.stmts(body, true);
            }
            Stmt::For {
                init,
                condition,
                update,
                body,
            } => {
                if let Some(init) = init {
                    self.stmt(init, in_loop);
                }
                for e in condition.iter().chain(update) {
                    self.expr(e, true);
                }
                self.stmts(body, true);
            }
            Stmt::Labeled { body, .. } => self.stmt(body, in_loop),
            Stmt::Try { body, finally, .. } => {
                self.stmts(body, in_loop);
                self.stmts(finally.as_deref().unwrap_or_default(), in_loop);
            }
            Stmt::Switch {
                discriminant,
                cases,
                ..
            } => {
                self.expr(discriminant, in_loop);
                for case in cases {
                    self.stmts(&case.body, in_loop);
                }
            }
            _ => {}
        }
    }

    fn expr(&mut self, e: &Expr, in_loop: bool) {
        match e {
            Expr::Call {
                callee,
                byte_offset,
                ..
            } => {
                if let Expr::FuncRef(id) = callee.as_ref() {
                    if self.helpers.contains_key(id) && *byte_offset != 0 {
                        self.found.push(Site {
                            helper: *id,
                            caller: self.caller,
                            byte_offset: *byte_offset,
                            in_loop,
                        });
                    }
                    self.calls.push((self.caller, *id, in_loop));
                }
            }
            // How often a closure runs, its place does not say.
            Expr::Closure {
                body,
                is_async,
                is_generator,
                ..
            } => {
                if !*is_async && !*is_generator {
                    self.stmts(body, false);
                }
                return;
            }
            _ => {}
        }
        walk_expr_children(e, &mut |c| self.expr(c, in_loop));
    }
}

/// Test modes of `PERRY_INLINE_LOOP_HELPER`: `diag` prints the plan and the
/// copies that stayed; `unlimited` ignores every limit but the one of a copy
/// (the control of the size test).
fn mode(name: &str) -> bool {
    std::env::var("PERRY_INLINE_LOOP_HELPER").is_ok_and(|v| v.split(',').any(|m| m == name))
}

/// The copies [`candidates`] admitted: how many of each call are left.
#[derive(Default)]
pub(crate) struct Copies(RefCell<HashMap<(FuncId, u32), usize>>);

impl Copies {
    /// Takes one copy of the call at `byte_offset`, if one is left.
    pub(crate) fn take(&self, helper: FuncId, byte_offset: u32) -> bool {
        match self.0.borrow_mut().get_mut(&(helper, byte_offset)) {
            Some(n) if *n > 0 => {
                *n -= 1;
                true
            }
            _ => false,
        }
    }

    pub(super) fn helpers(&self) -> HashSet<FuncId> {
        self.0.borrow().keys().map(|(id, _)| *id).collect()
    }
}

/// The functions some loop calls, also through others.
fn repeated(calls: &[(FuncId, FuncId, bool)]) -> HashSet<FuncId> {
    let mut out = HashSet::new();
    loop {
        let before = out.len();
        for (caller, callee, in_loop) in calls {
            if *in_loop || out.contains(caller) {
                out.insert(*callee);
            }
        }
        if out.len() == before {
            return out;
        }
    }
}

/// The calls of `module` that become copies.
pub(super) fn candidates(module: &Module) -> Copies {
    if !enabled() {
        return Copies::default();
    }
    let mut program = PROGRAM.get();
    module_for_each_expr(module, &mut |_| program.own += 1);
    PROGRAM.set(program);
    if mode("diag") {
        eprintln!("# loop helper limit {}, {program:?}", program.limit());
    }
    let sizes: HashMap<FuncId, (usize, usize)> = module
        .functions
        .iter()
        .filter_map(|f| walk(f).map(|b| (f.id, (b.nodes, copy_bytes(&b)))))
        .collect();
    if sizes.is_empty() {
        return Copies::default();
    }
    let mut sites = Sites {
        helpers: &sizes,
        caller: 0,
        found: Vec::new(),
        calls: Vec::new(),
    };
    let mut small = HashSet::new();
    let methods = module.classes.iter().flat_map(|c| &c.methods);
    // A method's id is its own: only sums per caller look at it.
    for (func, method) in
        (module.functions.iter().map(|f| (f, false))).chain(methods.map(|f| (f, true)))
    {
        if func.is_async || func.is_generator {
            continue;
        }
        sites.caller = func.id;
        sites.stmts(&func.body, false);
        // Its body goes into its own callers, with the call.
        if !method && super::is_inlinable(func) {
            small.insert(func.id);
        }
    }
    // The top level gets no copies, but its loops call functions too.
    let found = std::mem::take(&mut sites.found);
    sites.caller = FuncId::MAX;
    sites.stmts(&module.init, false);
    sites.found = found;
    let mut of: HashMap<FuncId, Vec<Site>> = HashMap::new();
    for site in std::mem::take(&mut sites.found) {
        of.entry(site.helper).or_default().push(site);
    }
    let reach = Reach::of(module);
    let (diag, unlimited) = (mode("diag"), mode("unlimited"));
    let repeated = repeated(&sites.calls);
    let mut in_caller: HashMap<FuncId, usize> = HashMap::new();
    let mut in_module = 0;
    let mut copies = HashMap::new();
    for func in &module.functions {
        let Some(mut calls) = of.remove(&func.id) else {
            continue;
        };
        let (size, bytes) = sizes[&func.id];
        let removable = |calls: &[Site]| {
            calls.len() == reach.refs(func.id)
                && !reach.by_name(func)
                && !calls.iter().any(|c| small.contains(&c.caller))
        };
        if calls.len() != 1 || !removable(&calls) {
            calls.retain(|c| c.in_loop || repeated.contains(&c.caller));
        }
        if calls.is_empty() {
            continue;
        }
        let added = bytes * (calls.len() - usize::from(removable(&calls)));
        let mut callers = in_caller.clone();
        for c in &calls {
            *callers.entry(c.caller).or_default() += size;
        }
        let refused = if unlimited {
            None
        } else if callers.values().any(|n| *n > MAX_CALLER) {
            Some("the limit of a function")
        } else if in_module + added > MAX_MODULE {
            Some("the limit of a module")
        } else if !program.admits(added) {
            Some("the limit of the program")
        } else {
            None
        };
        if diag {
            let n = calls.len();
            let what = refused.unwrap_or("admitted");
            eprintln!(
                "# loop helper plan {} size {size} copies {n} adds {added}: {what}",
                func.name
            );
        }
        if refused.is_some() {
            continue;
        }
        in_caller = callers;
        in_module += added;
        program.added += added;
        for c in calls {
            *copies.entry((c.helper, c.byte_offset)).or_default() += 1;
        }
    }
    PROGRAM.set(program);
    Copies(RefCell::new(copies))
}

/// `candidates` for the body of an async function or a generator. Its states
/// are cut out of the body later, and the borders of a copied frame
/// ([`perry_hir::CopiedFrame`]) would not stay around their statements.
pub(super) fn without_helpers<'a>(
    candidates: &'a HashMap<FuncId, Function>,
    census: &WriteCensus,
) -> Cow<'a, HashMap<FuncId, Function>> {
    if !census.has_helpers() {
        return Cow::Borrowed(candidates);
    }
    let rest = candidates.iter().filter(|(id, _)| !census.is_helper(**id));
    Cow::Owned(rest.map(|(id, f)| (*id, f.clone())).collect())
}

/// Setup that nothing outside it can observe, except that it may not end:
/// it reads elements and writes only locals made by the inliner (from
/// `fresh` on).
pub(super) fn unobserved(stmts: &[Stmt], fresh: LocalId) -> bool {
    fn expr(e: &Expr, fresh: LocalId) -> bool {
        let known = match e {
            Expr::Integer(_)
            | Expr::Number(_)
            | Expr::Bool(_)
            | Expr::LocalGet(_)
            | Expr::Binary { .. }
            | Expr::Compare { .. }
            | Expr::Logical { .. }
            | Expr::Unary { .. }
            | Expr::Conditional { .. } => true,
            Expr::IndexGet { object, .. } | Expr::Uint8ArrayGet { array: object, .. } => {
                matches!(object.as_ref(), Expr::LocalGet(_))
            }
            Expr::LocalSet(id, _) | Expr::Update { id, .. } => *id >= fresh,
            _ => false,
        };
        let mut all = known;
        walk_expr_children(e, &mut |c| all = all && expr(c, fresh));
        all
    }
    fn plain(s: &Stmt) -> bool {
        match s {
            Stmt::Let { .. } | Stmt::Expr(_) => true,
            Stmt::If {
                then_branch,
                else_branch,
                ..
            } => then_branch
                .iter()
                .chain(else_branch.iter().flatten())
                .all(plain),
            Stmt::While { body, .. } | Stmt::For { body, .. } => body.iter().all(plain),
            _ => false,
        }
    }
    stmts
        .iter()
        .all(|s| plain(s) && !stmt_any_expr(s, &mut |e| !expr(e, fresh)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Asks for `calls`, each with the code of the module it is in.
    fn walk(mut program: ProgramGrowth, calls: &[(usize, usize)]) -> (ProgramGrowth, Vec<bool>) {
        let mut made = Vec::new();
        for (own, added) in calls {
            program.own += own;
            let fits = program.admits(*added);
            program.added += if fits { *added } else { 0 };
            made.push(fits);
        }
        (program, made)
    }

    #[test]
    fn a_step_repeats_where_the_limit_decides_the_same() {
        let part = SMALL_GROWTH / 3;
        let step_from = |before: ProgramGrowth, calls: &[usize]| {
            let mut after = before.without_refusals();
            after.own += 10;
            for added in calls {
                after.added += if after.admits(*added) { *added } else { 0 };
            }
            before.step_to(after)
        };
        let at = |added: usize| ProgramGrowth {
            own: 50,
            added,
            ..ProgramGrowth::EMPTY
        };
        let calls = [part, 2 * part + 10, part];
        for (from, to) in [
            (0, 0),
            (0, part),
            (part, 0),
            (part, part),
            (part, 5),
            (0, 9),
        ] {
            let step = step_from(at(from), &calls);
            let same = step == step_from(at(to), &calls);
            assert!(!at(to).repeats(step) || same, "{from} {to}");
            assert!(at(from).repeats(step));
        }
        let none = step_from(at(0), &[]);
        assert!(at(SMALL_GROWTH + 1).repeats(none));
        let then = at(part).then(step_from(at(0), &[part, 5 * part]));
        assert_eq!(
            (then.own, then.added, then.refused),
            (60, 2 * part, 7 * part)
        );
    }

    #[test]
    fn a_settled_walk_decides_as_one_that_knows_the_size() {
        let part = SMALL_GROWTH / 3;
        let small = [(100, part), (100, part), (100, part), (100, part)];
        let mut grows = small.to_vec();
        grows.push((SMALL_PROGRAM, 1));
        let mut early = vec![(SMALL_PROGRAM + 1, SMALL_GROWTH)];
        early.extend([(4_000_000, part), (0, 2 * part)]);
        for (calls, settled) in [(&small[..], true), (&grows, false), (&early, false)] {
            let (first, made) = walk(ProgramGrowth::EMPTY, calls);
            let (second, again) = walk(first.again(), calls);
            assert_eq!(first.settled(), settled, "{first:?}");
            assert_eq!(made == again, settled, "{made:?} {again:?}");
            assert!(second.settled() && second.added <= second.limit());
        }
    }
}
