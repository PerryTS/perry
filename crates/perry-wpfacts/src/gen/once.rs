//! The closures of a module whose body runs at most once per evaluation of
//! the module, and only while it evaluates (RPG1b): the order its stores run
//! in is the order the walk meets them (`StoreSite::in_loop`, `derive`'s
//! ordered writers).
//!
//! A body is *once* when it is
//!
//! * the module's top level (`<init>`, the caller's part), or
//! * a closure called directly (`(function(){…})()`) from a position of a
//!   once body that is not inside a loop, or
//! * a closure bound by a declaration of a once body whose binding is never
//!   written and read exactly once, as the callee of a call at such a
//!   position (the CommonJS wrapper's `function __perry_cjs_factory(){…}
//!   return __perry_cjs_factory();`).
//!
//! Async and generator closures are never once (their body is re-entered by
//! a step function), nor a closure that names `callee` (sloppy
//! `arguments.callee` reaches the running function again), nor any closure
//! of a module with a `with` statement (its references are by name).
//!
//! One read is exempt: the factory a wrapper hands the runtime's path
//! registry (`registerPathModulePartial`). The runtime calls it to evaluate
//! the module again after its `require.cache` entry left the cache. Such a
//! body is once *with reload*: `derive` orders its stores within one run
//! only, on the objects born in that run (`run_own`, R-RUN-OWN).
//!
//! The same shape `perry_hir::lower::run_once` admits for class definitions,
//! computed here on the lowered HIR. Nothing of it reaches the binary.
//!
//! # At most once (rule ONCE)
//!
//! A weaker kind, [`Once::AtMost`]: the body runs at most once, but at any
//! time (not in the module's evaluation order), so it never enters
//! `Model::once_fns`. It is a one-shot guard: a point P runs at most once per
//! binding instance of a flag `g` when every path to P tests `g` and skips P
//! when `g` is switched off, a write switches `g` off before control enters
//! P, and every other write of `g` in the module switches it off too (its
//! initial value does not matter: a flag that starts off only means P never
//! runs). A call from inside P sees `g` off; a throw from P leaves it off.
//!
//! * **Call form** (bun `__commonJS = (cb, mod) => () => (mod || cb((mod =
//!   {exports: {}}).exports, mod), mod.exports)`, rolldown `__commonJSMin`
//!   (`, cb = null` after), bun/rolldown `__esm`/`__esmMin` `fn && (res =
//!   fn(fn = 0))`): a closure W bound by one never-written declaration
//!   whose parameter `cb` is read only as the callee of P = `g || cb(..)` /
//!   `g && cb(..)` somewhere inside W (and as that test when `g` is `cb`
//!   itself), `g` a parameter or top-level local of W, the switch-off the
//!   first effect of P's arguments (ECMA-262 13.3.6.1: the callee value is
//!   read first, then the arguments, then [[Call]]; nothing before the
//!   write may re-enter W's closure). Each W activation owns one `g` and one
//!   `cb`, so the closure literal C a call `W(.., C, ..)` passes as `cb`
//!   runs at most once through it, and nothing else reaches C. The call sits
//!   outside loops of a once or at-most-once body, so C exists once: C's
//!   body is at most once.
//! * **Region form** (rollup `var hasRequiredX; function requireX() { if
//!   (hasRequiredX) return x; hasRequiredX = 1; ... }`): a function whose
//!   body starts with that pair, `g` a local declared at the top level of a
//!   once or at-most-once body: the statements after the pair run at most
//!   once ([`Once::AtMostAfter`]).
//!
//! Recognition is by structure only. Out: a wrapper that switches the flag
//! back on (a catch that resets it fails "every write switches it off"),
//! a body once with reload (perry's CommonJS registry may run it again), a
//! module in global-script mode (its top-level names are global object
//! properties), keyed caches (webpack), esbuild's object form.

use perry_hir::walker::walk_expr_children;
use perry_hir::{Expr, LogicalOp, Module, Stmt};

use super::run_own::RunOwnLocals;
use crate::pts::{FxHashMap, FxHashSet};

/// How often a body runs (`once_closures`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Once {
    /// Once, and in order while the module evaluates (RPG1b); `reload`: once
    /// with reload.
    Ordered { reload: bool },
    /// At most once, at any time (rule ONCE).
    AtMost,
    /// The body's statements from this index on run at most once (rule ONCE,
    /// region form); the statements before them hold no class or closure.
    AtMostAfter(u32),
}

impl Once {
    /// The body (from statement `n`, `Some(n)`) runs at most once:
    /// `FuncInfo::at_most_once`.
    pub(crate) fn at_most_once(self) -> Option<u32> {
        match self {
            Once::Ordered { reload: false } | Once::AtMost => Some(0),
            Once::AtMostAfter(n) => Some(n),
            Once::Ordered { reload: true } => None,
        }
    }
}

/// The kind of body the walk is in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Ordered { reload: bool },
    AtMost,
}

/// The once and at-most-once closures and functions of `module` by function
/// id. Empty for a module with top-level await (its evaluation interleaves
/// with other modules') or with a `with` statement.
///
/// Sabotage `runown-written`: `written` is false, and a local written again
/// counts as run-own.
pub(crate) fn once_closures(module: &Module, guard: bool, written: bool) -> OnceFacts {
    let mut out = FxHashMap::default();
    if module.has_top_level_await {
        return Default::default();
    }
    let mut refs = Refs {
        written,
        ..Refs::default()
    };
    let mut with = false;
    perry_hir::tdz_check::for_each_module_expr(module, &mut |e| match e {
        Expr::LocalGet(id) => *refs.reads.entry(*id).or_default() += 1,
        Expr::LocalSet(id, v) => {
            *refs.writes.entry(*id).or_default() += 1;
            if !(inert(v) && truthy(v)) {
                refs.not_on.insert(*id);
            }
            if !(inert(v) && falsy(v)) {
                refs.not_off.insert(*id);
            }
        }
        Expr::Update { id, .. } => {
            *refs.writes.entry(*id).or_default() += 1;
            refs.opaque.insert(*id);
        }
        // Array/Set operations on a local may write the local.
        Expr::ArrayPush { array_id: id, .. }
        | Expr::ArrayPushSpread { array_id: id, .. }
        | Expr::ArrayUnshift { array_id: id, .. }
        | Expr::ArraySplice { array_id: id, .. }
        | Expr::ArrayCopyWithin { array_id: id, .. }
        | Expr::ArrayPop(id)
        | Expr::ArrayShift(id)
        | Expr::SetAdd { set_id: id, .. } => {
            refs.opaque.insert(*id);
        }
        Expr::NativeMethodCall { method, args, .. } if method == "registerPathModulePartial" => {
            if let Some(Expr::LocalGet(id)) = args.get(2) {
                *refs.registry.entry(*id).or_default() += 1;
            }
        }
        Expr::WithGet { .. } | Expr::WithSet { .. } => with = true,
        _ => {}
    });
    if with {
        return Default::default();
    }
    perry_hir::tdz_check::for_each_module_stmt_list(module, &mut |list| {
        for s in list {
            // The declaration in a loop head stands in no statement list.
            let mut inner = s;
            while let Stmt::Labeled { body, .. } = inner {
                inner = body;
            }
            let head = match inner {
                Stmt::For { init: Some(i), .. } => Some(i.as_ref()),
                _ => None,
            };
            if let Stmt::Let { id, .. } = s {
                *refs.lets.entry(*id).or_default() += 1;
            }
            for s in std::iter::once(s).chain(head) {
                if let Stmt::Let { id, init, .. } = s {
                    if !matches!(init, None | Some(Expr::Undefined)) {
                        *refs.inits.entry(*id).or_default() += 1;
                    }
                }
            }
        }
    });
    // Global-script mode: top-level names are global object properties.
    let at_most = module.annexb_global_undefined_names.is_empty();
    let wrappers = if at_most {
        wrappers(module, &refs)
    } else {
        FxHashMap::default()
    };
    let mut w = Walk {
        refs: &refs,
        out: &mut out,
        lets: FxHashMap::default(),
        wrappers: &wrappers,
        single: FxHashSet::default(),
        module,
        run_own: RunOwnLocals::default(),
    };
    w.body(&module.init, &[], Kind::Ordered { reload: false }, true);
    if at_most {
        w.regions(module);
    }
    let run_own = w.run_own;
    let exports = super::exports_key::module_exports(module, &out, &refs, &wrappers, guard);
    OnceFacts {
        once: out,
        exports,
        run_own,
    }
}

/// What [`once_closures`] finds in one module.
#[derive(Default)]
pub(crate) struct OnceFacts {
    /// The once and at-most-once bodies by function id.
    pub(crate) once: FxHashMap<u32, Once>,
    pub(crate) exports: super::exports_key::ModuleExports,
    pub(crate) run_own: RunOwnLocals,
}

#[derive(Default)]
pub(super) struct Refs {
    pub(super) reads: FxHashMap<u32, u32>,
    pub(super) writes: FxHashMap<u32, u32>,
    /// Locals some `LocalSet` writes a value to that is not an inert truthy
    /// (`not_on`) / inert falsy (`not_off`) literal.
    not_on: FxHashSet<u32>,
    not_off: FxHashSet<u32>,
    /// Locals some other operation writes (`++`, array/set operations).
    pub(super) opaque: FxHashSet<u32>,
    /// `Stmt::Let` declarations per local.
    pub(super) lets: FxHashMap<u32, u32>,
    /// Reads as the registry's factory argument (also counted in `reads`).
    registry: FxHashMap<u32, u32>,
    /// Declarations with a value (a `var` has one more, of its hoisting).
    inits: FxHashMap<u32, u32>,
    written: bool,
}

/// The values that switch a flag off: always truthy for a test `g || P`
/// (`if (g) return`), always falsy for `g && P`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Off {
    Truthy,
    Falsy,
}

impl Off {
    fn accepts(self, v: &Expr) -> bool {
        inert(v)
            && match self {
                Off::Truthy => truthy(v),
                Off::Falsy => falsy(v),
            }
    }
}

impl Refs {
    /// `id` gets its value from one declaration and is never written again.
    pub(super) fn stays(&self, id: u32) -> bool {
        self.inits.get(&id).copied() == Some(1)
            && !self.opaque.contains(&id)
            && (!self.written || !self.writes.contains_key(&id))
    }

    /// Every write of `id` puts a value that `off` accepts, created without
    /// running code.
    fn writes_switch_off(&self, id: u32, off: Off) -> bool {
        !self.opaque.contains(&id)
            && !match off {
                Off::Truthy => &self.not_on,
                Off::Falsy => &self.not_off,
            }
            .contains(&id)
    }
}

struct Walk<'r, 'a> {
    refs: &'r Refs,
    out: &'r mut FxHashMap<u32, Once>,
    /// Closures bound by a declaration of the body being walked.
    lets: FxHashMap<u32, &'a Expr>,
    /// Rule ONCE call form: wrapper binding -> the position of its callback.
    wrappers: &'r FxHashMap<u32, usize>,
    /// Locals declared at the top level of a body that runs at most once:
    /// one binding instance (rule ONCE region form).
    single: FxHashSet<u32>,
    module: &'a Module,
    run_own: RunOwnLocals,
}

impl<'r, 'a> Walk<'r, 'a> {
    /// A once or at-most-once body. `straight`: its call stands in the
    /// statement list of a body for which that holds too.
    fn body(&mut self, stmts: &'a [Stmt], params: &[u32], kind: Kind, straight: bool) {
        if straight && kind == (Kind::Ordered { reload: true }) {
            self.run_own.body(self.module, stmts, params, self.refs);
        }
        if kind != (Kind::Ordered { reload: true }) {
            for s in stmts {
                if let Stmt::Let { id, .. } = s {
                    self.single.insert(*id);
                }
            }
        }
        let saved = std::mem::take(&mut self.lets);
        collect_lets(stmts, &mut self.lets);
        for s in stmts {
            self.at(s, false, kind, straight);
        }
        self.lets = saved;
    }

    fn stmts(&mut self, stmts: &'a [Stmt], in_loop: bool, kind: Kind) {
        for s in stmts {
            self.stmt(s, in_loop, kind);
        }
    }

    fn stmt(&mut self, s: &'a Stmt, in_loop: bool, kind: Kind) {
        self.at(s, in_loop, kind, false);
    }

    /// `straight`: `s` stands in the statement list of a straight body.
    fn at(&mut self, s: &'a Stmt, in_loop: bool, kind: Kind, straight: bool) {
        match s {
            Stmt::Let { init: Some(e), .. }
            | Stmt::Expr(e)
            | Stmt::Throw(e)
            | Stmt::Return(Some(e), _) => self.called(e, in_loop, kind, straight),
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.expr(condition, in_loop, kind);
                self.stmts(then_branch, in_loop, kind);
                if let Some(e) = else_branch {
                    self.stmts(e, in_loop, kind);
                }
            }
            Stmt::While { condition, body } | Stmt::DoWhile { body, condition } => {
                self.expr(condition, true, kind);
                self.stmts(body, true, kind);
            }
            Stmt::For {
                init,
                condition,
                update,
                body,
            } => {
                if let Some(i) = init {
                    self.stmt(i, in_loop, kind);
                }
                if let Some(c) = condition {
                    self.expr(c, true, kind);
                }
                if let Some(u) = update {
                    self.expr(u, true, kind);
                }
                self.stmts(body, true, kind);
            }
            Stmt::Labeled { body, .. } => self.stmt(body, in_loop, kind),
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                self.stmts(body, in_loop, kind);
                if let Some(c) = catch {
                    self.stmts(&c.body, in_loop, kind);
                }
                if let Some(f) = finally {
                    self.stmts(f, in_loop, kind);
                }
            }
            Stmt::Switch {
                discriminant,
                cases,
                ..
            } => {
                self.expr(discriminant, in_loop, kind);
                for c in cases {
                    if let Some(t) = &c.test {
                        self.expr(t, in_loop, kind);
                    }
                    self.stmts(&c.body, in_loop, kind);
                }
            }
            // No expression, or none this walk follows: its closures stay
            // not once.
            _ => {}
        }
    }

    fn expr(&mut self, e: &'a Expr, in_loop: bool, kind: Kind) {
        self.called(e, in_loop, kind, false);
    }

    fn called(&mut self, e: &'a Expr, in_loop: bool, kind: Kind, straight: bool) {
        if let (Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. }, false) =
            (e, in_loop)
        {
            match callee.as_ref() {
                Expr::Closure { .. } => self.once(callee, kind, straight),
                Expr::LocalGet(id) => {
                    if let Some(&c) = self.lets.get(id) {
                        let r = self.refs;
                        let reads = r.reads.get(id).copied().unwrap_or(0);
                        let registry = r.registry.get(id).copied().unwrap_or(0);
                        if r.writes.get(id).copied().unwrap_or(0) == 0 && reads == 1 + registry {
                            match kind {
                                Kind::Ordered { reload } => self.once(
                                    c,
                                    Kind::Ordered {
                                        reload: reload || registry > 0,
                                    },
                                    straight,
                                ),
                                // A registry factory may run again.
                                Kind::AtMost if registry == 0 => self.once(c, kind, false),
                                Kind::AtMost => {}
                            }
                        }
                    }
                    // Rule ONCE call form: the callback literal of a wrapper
                    // call that runs at most once.
                    if let (Some(&at), false) = (
                        self.wrappers.get(id),
                        kind == (Kind::Ordered { reload: true }),
                    ) {
                        if let Some(c @ Expr::Closure { .. }) = args.get(at) {
                            self.once(c, Kind::AtMost, false);
                        }
                    }
                }
                _ => {}
            }
        }
        // A closure's body is not this body's: walked only when once.
        walk_expr_children(e, &mut |c| self.called(c, in_loop, kind, straight));
    }

    fn once(&mut self, c: &'a Expr, kind: Kind, straight: bool) {
        let Expr::Closure {
            func_id,
            params,
            body,
            is_async,
            is_generator,
            ..
        } = c
        else {
            return;
        };
        if *is_async || *is_generator || names_callee(body) || self.out.contains_key(func_id) {
            return;
        }
        let once = match kind {
            Kind::Ordered { reload } => Once::Ordered { reload },
            Kind::AtMost => Once::AtMost,
        };
        self.out.insert(*func_id, once);
        if straight && kind == (Kind::Ordered { reload: true }) {
            self.run_own.bodies.insert(*func_id);
        }
        let params: Vec<u32> = params.iter().map(|p| p.id).collect();
        self.body(body, &params, kind, straight);
    }

    /// Rule ONCE region form, to a fixpoint (a region's top-level locals are
    /// single instances too).
    fn regions(&mut self, module: &'a Module) {
        let mut cands: Vec<(u32, &'a [Stmt])> = module
            .functions
            .iter()
            .filter(|f| !f.is_async && !f.is_generator)
            .map(|f| (f.id, &f.body[..]))
            .collect();
        let mut closure = |e: &'a Expr| {
            if let Expr::Closure {
                func_id,
                body,
                is_async: false,
                is_generator: false,
                ..
            } = e
            {
                cands.push((*func_id, &body[..]));
            }
        };
        perry_hir::tdz_check::for_each_stmts_expr(&module.init, &mut closure);
        for f in &module.functions {
            perry_hir::tdz_check::for_each_function_expr(f, &mut closure);
        }
        for c in &module.classes {
            perry_hir::tdz_check::for_each_class_expr(c, &mut closure);
        }
        let cands: Vec<(u32, &'a [Stmt], u32, usize)> = cands
            .into_iter()
            .filter_map(|(id, body)| region_head(body).map(|(g, n)| (id, body, g, n)))
            .collect();
        loop {
            let mut changed = false;
            for &(id, body, g, n) in &cands {
                if self.out.contains_key(&id)
                    || !self.single.contains(&g)
                    || self.refs.lets.get(&g).copied() != Some(1)
                    || !self.refs.writes_switch_off(g, Off::Truthy)
                {
                    continue;
                }
                self.out.insert(id, Once::AtMostAfter(n as u32));
                self.body(&body[n..], &[], Kind::AtMost, false);
                changed = true;
            }
            if !changed {
                break;
            }
        }
    }
}

/// Rule ONCE region head: `if (g) return <inert>; g = <truthy literal>;` at
/// the start of a body (after box preallocations): the flag and the index
/// of the first statement after the pair.
fn region_head(body: &[Stmt]) -> Option<(u32, usize)> {
    let start = body
        .iter()
        .position(|s| !matches!(s, Stmt::PreallocateBoxes(_) | Stmt::PreallocateTdzBoxes(_)))?;
    let (
        Some(Stmt::If {
            condition: Expr::LocalGet(g),
            then_branch,
            else_branch: None,
        }),
        Some(Stmt::Expr(Expr::LocalSet(g2, v))),
    ) = (body.get(start), body.get(start + 1))
    else {
        return None;
    };
    let returns = match then_branch.as_slice() {
        [Stmt::Return(None, _)] => true,
        [Stmt::Return(Some(r), _)] => inert(r),
        _ => false,
    };
    (returns && g == g2 && Off::Truthy.accepts(v)).then_some((*g, start + 2))
}

/// Rule ONCE call form: the wrappers of `module` (bindings never written,
/// declared once, of a closure that guards one call of a parameter), each
/// with the position of that parameter.
fn wrappers(module: &Module, refs: &Refs) -> FxHashMap<u32, usize> {
    let mut out = FxHashMap::default();
    perry_hir::tdz_check::for_each_module_stmt_list(module, &mut |list| {
        for s in list {
            let Stmt::Let {
                id,
                init: Some(w @ Expr::Closure { .. }),
                ..
            } = s
            else {
                continue;
            };
            if refs.writes.get(id).copied().unwrap_or(0) != 0
                || refs.lets.get(id).copied() != Some(1)
                || refs.opaque.contains(id)
            {
                continue;
            }
            if let Some(at) = guarded_callback(w, refs) {
                out.insert(*id, at);
            }
        }
    });
    out
}

/// The position of W's parameter that W calls at most once per activation
/// (rule ONCE call form), if any.
fn guarded_callback(w: &Expr, refs: &Refs) -> Option<usize> {
    let Expr::Closure {
        params,
        body,
        is_async: false,
        is_generator: false,
        ..
    } = w
    else {
        return None;
    };
    // Plain parameters: no default, rest or `arguments` object (a mapped
    // `arguments` aliases them).
    if params
        .iter()
        .any(|p| p.default.is_some() || p.is_rest || p.arguments_object.is_some())
    {
        return None;
    }
    // No async or generator closure inside W: a step function re-enters
    // its body.
    let mut stepped = false;
    perry_hir::tdz_check::for_each_stmts_expr(body, &mut |e| {
        stepped |= matches!(
            e,
            Expr::Closure { is_async: true, .. }
                | Expr::Closure {
                    is_generator: true,
                    ..
                }
        );
    });
    if stepped {
        return None;
    }
    // The flag: a parameter or a local declared at W's top level (one per
    // activation).
    let own: FxHashSet<u32> = params
        .iter()
        .map(|p| p.id)
        .filter(|id| !refs.lets.contains_key(id))
        .chain(body.iter().filter_map(|s| match s {
            Stmt::Let { id, .. } if refs.lets.get(id).copied() == Some(1) => Some(*id),
            _ => None,
        }))
        .collect();
    let mut found = None;
    let mut ambiguous = false;
    perry_hir::tdz_check::for_each_stmts_expr(body, &mut |e| {
        let Expr::Logical {
            op, left, right, ..
        } = e
        else {
            return;
        };
        let (Expr::LocalGet(g), Some((Expr::LocalGet(cb), args))) =
            (left.as_ref(), head_call(right))
        else {
            return;
        };
        let Some(at) = params.iter().position(|p| p.id == *cb) else {
            return;
        };
        let off = match op {
            LogicalOp::Or => Off::Truthy,
            LogicalOp::And => Off::Falsy,
            LogicalOp::Coalesce => return,
        };
        let reads = 1 + u32::from(g == cb);
        let ok = own.contains(g)
            && refs.reads.get(cb).copied() == Some(reads)
            && refs.writes_switch_off(*g, off)
            // `cb = null` after the call (rolldown); for `g == cb` the
            // switch-off itself.
            && refs.writes_switch_off(*cb, Off::Falsy)
            && first_effect_switches_off(args, *g, off);
        if ok {
            ambiguous |= found.is_some_and(|f| f != at);
            found = Some(at);
        }
    });
    if ambiguous { None } else { found }
}

/// The call `e` evaluates before anything else of it: `cb(..)`,
/// `res = cb(..)`, `(cb(..), ..)`.
fn head_call(e: &Expr) -> Option<(&Expr, &[Expr])> {
    match e {
        Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. } => {
            Some((callee, args))
        }
        Expr::LocalSet(_, v) => head_call(v),
        Expr::Sequence(es) => es.first().and_then(head_call),
        _ => None,
    }
}

/// The first effect of evaluating `args` in order is the write of a value
/// `off` accepts to `g`: nothing evaluated before it runs code.
fn first_effect_switches_off(args: &[Expr], g: u32, off: Off) -> bool {
    #[derive(PartialEq)]
    enum Pre {
        Off,
        Inert,
        Other,
    }
    fn pre(e: &Expr, g: u32, off: Off) -> Pre {
        match e {
            Expr::LocalSet(id, v) if *id == g => {
                if off.accepts(v) {
                    Pre::Off
                } else {
                    Pre::Other
                }
            }
            Expr::PropertyGet { object, .. } => match pre(object, g, off) {
                Pre::Off => Pre::Off,
                _ => Pre::Other,
            },
            Expr::Sequence(es) => seq(es, g, off),
            _ if inert(e) => Pre::Inert,
            _ => Pre::Other,
        }
    }
    fn seq(es: &[Expr], g: u32, off: Off) -> Pre {
        for e in es {
            match pre(e, g, off) {
                Pre::Inert => {}
                p => return p,
            }
        }
        Pre::Inert
    }
    seq(args, g, off) == Pre::Off
}

/// Evaluating `e` runs no code: a literal, a local read, an object or array
/// literal of such values.
fn inert(e: &Expr) -> bool {
    match e {
        Expr::Undefined
        | Expr::Null
        | Expr::Bool(_)
        | Expr::Number(_)
        | Expr::Integer(_)
        | Expr::String(_)
        | Expr::LocalGet(_) => true,
        // An object literal (`ctor_phase::plain_shapes`).
        Expr::New {
            class_name, args, ..
        } => class_name.starts_with("__AnonShape_") && args.iter().all(inert),
        Expr::Array(es, _) => es.iter().all(inert),
        _ => false,
    }
}

/// A value that is always truthy (a nonzero number, `true`, a nonempty
/// string, an object or array literal).
fn truthy(e: &Expr) -> bool {
    match e {
        Expr::Number(n) => *n != 0.0 && !n.is_nan(),
        Expr::Integer(n) => *n != 0,
        Expr::Bool(b) => *b,
        Expr::String(s) => !s.is_empty(),
        Expr::New { class_name, .. } => class_name.starts_with("__AnonShape_"),
        Expr::Array(..) => true,
        _ => false,
    }
}

/// A value that is always falsy.
fn falsy(e: &Expr) -> bool {
    match e {
        Expr::Undefined | Expr::Null => true,
        Expr::Number(n) => *n == 0.0 || n.is_nan(),
        Expr::Integer(n) => *n == 0,
        Expr::Bool(b) => !*b,
        Expr::String(s) => s.is_empty(),
        _ => false,
    }
}

/// The closures `let`/`const`/function declarations of `stmts` bind, in
/// nested blocks too (not in nested closures).
fn collect_lets<'a>(stmts: &'a [Stmt], out: &mut FxHashMap<u32, &'a Expr>) {
    for s in stmts {
        collect_let(s, out);
    }
}

fn collect_let<'a>(s: &'a Stmt, out: &mut FxHashMap<u32, &'a Expr>) {
    match s {
        Stmt::Let {
            id,
            init: Some(c @ Expr::Closure { .. }),
            ..
        } => {
            out.insert(*id, c);
        }
        Stmt::If {
            then_branch,
            else_branch,
            ..
        } => {
            collect_lets(then_branch, out);
            if let Some(e) = else_branch {
                collect_lets(e, out);
            }
        }
        Stmt::While { body, .. } | Stmt::DoWhile { body, .. } => collect_lets(body, out),
        Stmt::For { init, body, .. } => {
            if let Some(i) = init {
                collect_let(i, out);
            }
            collect_lets(body, out);
        }
        Stmt::Labeled { body, .. } => collect_let(body, out),
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            collect_lets(body, out);
            if let Some(c) = catch {
                collect_lets(&c.body, out);
            }
            if let Some(f) = finally {
                collect_lets(f, out);
            }
        }
        Stmt::Switch { cases, .. } => {
            for c in cases {
                collect_lets(&c.body, out);
            }
        }
        _ => {}
    }
}

/// Does the body read a property named `callee` (`arguments.callee`)?
fn names_callee(body: &[Stmt]) -> bool {
    let mut found = false;
    perry_hir::tdz_check::for_each_stmts_expr(body, &mut |e| {
        if let Expr::PropertyGet { property, .. } = e {
            found |= property == "callee";
        }
    });
    found
}
