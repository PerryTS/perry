//! In-bounds index stores: `a[k] = v` where `k` is at most the length of
//! the Array `a` holds, so the store overwrites an element or appends and
//! leaves no hole (`Cons::IndexKept`, `Model::index_kept`).
//!
//! An index store may write past the end of an Array and leave a hole, so
//! every one marks the Array's iteration as yielding `undefined`
//! (`Model::mark_hole`). The interval of the key cannot rule that out for
//! an Array whose length the program decides at run time (a `[]` grown by
//! `push`, a `slice` copy): the key is bounded by the length, not by a
//! constant. This module proves the relation at the store, from the text:
//!
//! - a **length guard** `i < a.length` that is true for the code being
//!   walked (`gen/narrow.rs`: a `for` test, an `if`, a `while`, `&&`, `?:`,
//!   an early exit), with `i` not written since it was tested
//!   (`Narrow::written`) and read in the web the test read (rule WEB: a
//!   def of another web marks no narrowing, `in_bounds_holds`), and
//! - a key that is at most `i`: `i` itself, `i - c` (`c >= 0`), or `j`,
//!   `j + c`, `j - c` for a local `j` **derived below** `i`: declared in the
//!   guarded code as `let j = i - c0` (`c0 >= 0`, or `let j = i`), whose
//!   every other write is a decrement (`j--`, `--j`, `j = j - c`), so
//!   `j <= i - c0` for as long as `i` is not written; `j + c` needs
//!   `c <= c0`.
//!
//! So `k <= i < length(a)` held when the guard ran, with the value `a` and
//! `i` still hold at the store. What is left is the Array's own length
//! between the guard and the store, which only the solve knows: the store
//! keeps an Array hole-free only while nothing may shrink it
//! (`Model::arr_grow_only`), whatever name or callee would do it.
//!
//! The locals must be the walked body's own:
//! - `a` is never written after its declaration (`stable`) and no closure
//!   writes it (`narrow::scope_locals`, or a `const`);
//! - `i` holds a Number or BigInt by construction (`numeric`: every write
//!   is an arithmetic expression or an update), never an object whose
//!   `valueOf` could answer the guard and the key differently;
//! - `j` is declared by `let` in the guarded code and is used after its
//!   declaration in the same block (the declaration runs again before each
//!   use in a loop body).
//!
//! A Number key that is no index (negative, a fraction, NaN) is a named
//! property: it moves neither the length nor the elements, so the proof
//! needs no lower bound and no integrality. The solve drops the proof for
//! a key that may be anything but a Number (`Cons::StoreIndexed`).
//!
//! `PERRY_FACTS_INBOUNDS_STORE=0` turns it off. Probe: one
//! `# inbounds_store` line per proven store site (`probe`).
//!
//! **In-bounds reads** (`in_bounds_read`): the same text proof at a read
//! `a[k]` says `k <= i < length(a)` held at the guard, so the read of an
//! Array that never shrinks is not past its end when `k` is an index (a
//! non-negative integer, which the key's interval says in the solve:
//! `Model::elem_index_key`). The solve then leaves the past-the-end
//! `undefined` out of the read (`Cons::IdxLoad` with `kept`,
//! `Model::kept_read`): it yields an element, or what a hole reads when
//! the Array may hold one. `PERRY_FACTS_INBOUNDS_READ=0` turns the reads
//! off. Probe: one `# inbounds_read` line per text-proven read site
//! (`read_probe`). Codegen reads the verdict per site
//! (`ModuleBindings::inbounds_reads`): no bound test, and no hole test
//! when no Array the receiver holds may have a hole.

use super::*;
use perry_hir::{BinaryOp, Expr, Stmt, UpdateOp};

/// `PERRY_FACTS_INBOUNDS_STORE=0` (`off`, `false`) turns the in-bounds
/// stores off: every index store may leave a hole again.
pub(crate) fn enabled() -> bool {
    !matches!(
        std::env::var("PERRY_FACTS_INBOUNDS_STORE").as_deref(),
        Ok("0") | Ok("off") | Ok("false")
    )
}

/// `PERRY_FACTS_INBOUNDS_READ=0` (`off`, `false`) turns the in-bounds
/// reads off: every computed read may be past the end again.
pub(crate) fn read_enabled() -> bool {
    !matches!(
        std::env::var("PERRY_FACTS_INBOUNDS_READ").as_deref(),
        Ok("0") | Ok("off") | Ok("false")
    )
}

/// The in-bounds reads' switch and negative control (`inread`).
pub(crate) fn configure_read(m: &mut Model, sabotage: Option<&str>) {
    m.inbounds_read = read_enabled();
    m.inbounds_read_sabotage = sabotage == Some("inread");
}

/// What the walked body's text says of its locals (`scan`).
pub(crate) struct BodyLocals {
    f: FnIdx,
    /// Declared here (a parameter or a `let`) and never written again.
    stable: crate::pts::FxHashSet<u32>,
    /// Declared by `let` with an arithmetic initializer, and every write
    /// is arithmetic or an update: a Number or BigInt at every read.
    numeric: crate::pts::FxHashSet<u32>,
    /// Declared by `let`, and every later write is a decrement.
    falling: crate::pts::FxHashSet<u32>,
    /// Rule CU (`code_unit_read`): declared by `let` with a non-negative
    /// integer literal, and every write is `x++`, `++x`, a non-negative
    /// integer literal or `x = x + c` with such a `c`: a non-negative
    /// integer Number at every read.
    rising: crate::pts::FxHashSet<u32>,
    /// Rule CU: `let b = a.length` with `b` and `a` stable: `b` is the
    /// length of the value `a` holds at every read.
    length_of: crate::pts::FxHashMap<u32, u32>,
}

/// `j <= i - c0` while narrowing `narrow` of `i` is not written.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Derived {
    mi: u32,
    j: u32,
    i: u32,
    c0: i64,
    /// Index of the narrowing of `i` in `Gen::narrow` that was live and
    /// unwritten at the declaration.
    narrow: usize,
    f: FnIdx,
}

#[derive(Default)]
pub(crate) struct InBounds {
    pub(crate) body: Option<BodyLocals>,
    pub(crate) derived: Vec<Derived>,
    /// Proven store sites: (module, byte offset of the store, receiver
    /// node), for the probe.
    pub(crate) proven: Vec<(u32, u32, NodeId)>,
    /// Text-proven reads: (receiver node, key node) of each
    /// (`in_bounds_read`), for the export and the probe.
    pub(crate) reads: crate::pts::FxHashSet<(NodeId, NodeId)>,
}

/// A non-negative integer literal.
fn nonneg_lit(e: &Expr) -> Option<i64> {
    match e {
        Expr::Integer(v) if *v >= 0 => Some(*v),
        Expr::Number(v) if *v >= 0.0 && v.fract() == 0.0 && *v < 9.0e15 => Some(*v as i64),
        _ => None,
    }
}

/// An expression whose value is a Number or a BigInt whatever its operands
/// hold (or it throws): a literal, an arithmetic or bitwise operator other
/// than `+`, a `+` of two such expressions, an update.
fn arithmetic(e: &Expr) -> bool {
    match e {
        Expr::Integer(_) | Expr::Number(_) | Expr::Update { .. } => true,
        Expr::Binary {
            op: BinaryOp::Add,
            left,
            right,
            ..
        } => arithmetic(left) && arithmetic(right),
        Expr::Binary { .. } => true,
        _ => false,
    }
}

/// A write that keeps `id` a non-negative integer (rule CU): a
/// non-negative integer literal, or `id + c` / `c + id` with such a `c`.
fn rising_write(id: u32, v: &Expr) -> bool {
    let own = |e: &Expr| matches!(e, Expr::LocalGet(l) if *l == id);
    nonneg_lit(v).is_some()
        || matches!(v, Expr::Binary { op: BinaryOp::Add, left, right, .. }
            if (own(left) && nonneg_lit(right).is_some())
                || (own(right) && nonneg_lit(left).is_some()))
}

/// `j = j - c` with `c >= 0`.
fn decrement(id: u32, v: &Expr) -> bool {
    matches!(v, Expr::Binary { op: BinaryOp::Sub, left, right, .. }
        if matches!(left.as_ref(), Expr::LocalGet(l) if *l == id) && nonneg_lit(right).is_some())
}

#[derive(Default)]
struct Scan {
    declared: crate::pts::FxHashSet<u32>,
    lets: crate::pts::FxHashSet<u32>,
    written: crate::pts::FxHashSet<u32>,
    not_numeric: crate::pts::FxHashSet<u32>,
    not_falling: crate::pts::FxHashSet<u32>,
    not_rising: crate::pts::FxHashSet<u32>,
    length_init: crate::pts::FxHashMap<u32, u32>,
}

impl Scan {
    fn expr(&mut self, e: &Expr) {
        match e {
            Expr::LocalSet(id, v) => {
                self.written.insert(*id);
                if !arithmetic(v) {
                    self.not_numeric.insert(*id);
                }
                if !decrement(*id, v) {
                    self.not_falling.insert(*id);
                }
                if !rising_write(*id, v) {
                    self.not_rising.insert(*id);
                }
            }
            Expr::Update { id, op, .. } => {
                self.written.insert(*id);
                if !matches!(op, UpdateOp::Decrement) {
                    self.not_falling.insert(*id);
                } else {
                    self.not_rising.insert(*id);
                }
            }
            _ => {}
        }
        perry_hir::walker::walk_expr_children(e, &mut |c| self.expr(c));
    }

    fn stmts(&mut self, ss: &[Stmt]) {
        for s in ss {
            self.stmt(s);
        }
    }

    fn stmt(&mut self, s: &Stmt) {
        match s {
            Stmt::Let { id, init, .. } => {
                self.declared.insert(*id);
                self.lets.insert(*id);
                if !init.as_ref().is_some_and(arithmetic) {
                    self.not_numeric.insert(*id);
                }
                if !init.as_ref().is_some_and(|e| nonneg_lit(e).is_some()) {
                    self.not_rising.insert(*id);
                }
                if let Some(Expr::PropertyGet {
                    object, property, ..
                }) = init
                {
                    if let (Expr::LocalGet(a), "length") = (object.as_ref(), property.as_str()) {
                        self.length_init.insert(*id, *a);
                    }
                }
                if let Some(e) = init {
                    self.expr(e);
                }
            }
            Stmt::Expr(e) | Stmt::Throw(e) => self.expr(e),
            Stmt::Return(e, _) => {
                if let Some(e) = e {
                    self.expr(e);
                }
            }
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.expr(condition);
                self.stmts(then_branch);
                if let Some(e) = else_branch {
                    self.stmts(e);
                }
            }
            Stmt::While { condition, body } | Stmt::DoWhile { condition, body } => {
                self.expr(condition);
                self.stmts(body);
            }
            Stmt::For {
                init,
                condition,
                update,
                body,
            } => {
                if let Some(i) = init {
                    self.stmt(i);
                }
                if let Some(c) = condition {
                    self.expr(c);
                }
                if let Some(u) = update {
                    self.expr(u);
                }
                self.stmts(body);
            }
            Stmt::Labeled { body, .. } => self.stmt(body),
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                self.stmts(body);
                if let Some(c) = catch {
                    // The catch binding is written by the throw.
                    if let Some((id, _)) = &c.param {
                        self.written.insert(*id);
                        self.not_numeric.insert(*id);
                        self.not_falling.insert(*id);
                        self.not_rising.insert(*id);
                    }
                    self.stmts(&c.body);
                }
                if let Some(f) = finally {
                    self.stmts(f);
                }
            }
            Stmt::Switch {
                discriminant,
                cases,
                ..
            } => {
                self.expr(discriminant);
                for c in cases {
                    if let Some(t) = &c.test {
                        self.expr(t);
                    }
                    self.stmts(&c.body);
                }
            }
            // Any other statement holds no expression of its own
            // (`walker::stmt_any_expr` visits each one this match names).
            other => {
                let _ = perry_hir::walker::stmt_any_expr(other, &mut |e| {
                    self.expr(e);
                    false
                });
            }
        }
    }
}

/// The body's own locals by how its text writes them.
fn scan(f: FnIdx, params: &[perry_hir::Param], body: &[Stmt]) -> BodyLocals {
    let mut s = Scan::default();
    for p in params {
        s.declared.insert(p.id);
    }
    s.stmts(body);
    let Scan {
        declared,
        lets,
        written,
        not_numeric,
        not_falling,
        not_rising,
        length_init,
    } = s;
    let stable: crate::pts::FxHashSet<u32> = declared
        .iter()
        .filter(|id| !written.contains(id))
        .copied()
        .collect();
    let length_of = length_init
        .into_iter()
        .filter(|(b, a)| stable.contains(b) && stable.contains(a))
        .collect();
    BodyLocals {
        f,
        stable,
        numeric: lets
            .iter()
            .filter(|id| !not_numeric.contains(id))
            .copied()
            .collect(),
        falling: lets
            .iter()
            .filter(|id| !not_falling.contains(id))
            .copied()
            .collect(),
        rising: lets
            .iter()
            .filter(|id| !not_rising.contains(id))
            .copied()
            .collect(),
        length_of,
    }
}

impl<'a> Gen<'a> {
    /// Entering a function body (`narrow_enter_body`): what its text says
    /// of its locals; the enclosing body's, to restore on exit.
    pub(crate) fn in_bounds_enter_body(
        &mut self,
        f: FnIdx,
        params: &[perry_hir::Param],
        body: &[Stmt],
    ) -> (Option<BodyLocals>, Vec<Derived>) {
        let own = (self.m.inbounds_store || self.m.inbounds_read).then(|| scan(f, params, body));
        (
            std::mem::replace(&mut self.in_bounds.body, own),
            std::mem::take(&mut self.in_bounds.derived),
        )
    }

    pub(crate) fn in_bounds_exit_body(&mut self, saved: (Option<BodyLocals>, Vec<Derived>)) {
        self.in_bounds.body = saved.0;
        self.in_bounds.derived = saved.1;
    }

    /// Local `id` of the walked body that no other code can write.
    fn in_bounds_own(&self, mi: u32, id: u32) -> bool {
        self.narrow_scope
            .as_ref()
            .is_some_and(|(_, ls)| ls.contains(&id))
            || self.narrow_consts.contains(&(mi, id))
    }

    /// Rule WEB: the web of the read of a local that key `e` makes: `x`,
    /// `x++`, `x + c`.
    fn in_bounds_web(&mut self, mi: u32, e: &Expr) -> Option<u32> {
        let e = match e {
            Expr::Binary { left, .. } => left.as_ref(),
            _ => e,
        };
        match e {
            Expr::LocalGet(x) | Expr::Update { id: x, .. } => {
                self.web_of_use(mi, super::webs::Site::expr(e), *x)
            }
            _ => None,
        }
    }

    /// Whether narrowing `n` of `i` holds of `i` as a read of web `web`
    /// yields it: it is of that web, and no def of the web came since. A
    /// def of another web leaves it unwritten (`Gen::narrowed_write_web`)
    /// and a read of that def's value is no read of the tested one. The
    /// negative control `boundweb` takes any web.
    fn in_bounds_holds(&self, n: &super::narrow::Narrow, web: Option<u32>) -> bool {
        n.unwritten() && (self.bound_web_sabotage || n.web_of() == web)
    }

    /// The index in `Gen::narrow` of a live narrowing of `i` (of this
    /// function) as read in web `web`, that is not written, and whose test
    /// (when `array` is given) is `i < array.length`.
    fn in_bounds_guard(
        &self,
        mi: u32,
        (i, web): (u32, Option<u32>),
        array: Option<u32>,
    ) -> Option<usize> {
        let f = self.m.cur_fn;
        self.narrow.iter().enumerate().rev().find_map(|(k, n)| {
            let (nmi, nid, nf) = n.key();
            (nmi == mi
                && nid == i
                && nf == f
                && self.in_bounds_holds(n, web)
                && array.is_none_or(|a| n.below_length_of() == Some(a)))
            .then_some(k)
        })
    }

    /// After `let j = init` is walked: `j` is derived below a guarded
    /// counter `i` when `init` is `i` or `i - c0` (module docs).
    pub(crate) fn in_bounds_let(&mut self, fx: &Fx, j: u32, init: Option<&Expr>) {
        let web = init.and_then(|e| self.in_bounds_web(fx.module, e));
        let Some(body) = &self.in_bounds.body else {
            return;
        };
        if body.f != fx.f || self.m.cur_fn != fx.f || !body.falling.contains(&j) {
            return;
        }
        let (i, c0) = match init {
            Some(Expr::LocalGet(i)) => (*i, 0),
            Some(Expr::Binary {
                op: BinaryOp::Sub,
                left,
                right,
                ..
            }) => match (left.as_ref(), nonneg_lit(right)) {
                (Expr::LocalGet(i), Some(c)) => (*i, c),
                _ => return,
            },
            _ => return,
        };
        if !body.numeric.contains(&i) {
            return;
        }
        let mi = fx.module;
        if !self.in_bounds_own(mi, j) || !self.in_bounds_own(mi, i) {
            return;
        }
        let Some(narrow) = self.in_bounds_guard(mi, (i, web), None) else {
            return;
        };
        self.in_bounds.derived.push(Derived {
            mi,
            j,
            i,
            c0,
            narrow,
            f: fx.f,
        });
    }

    /// The counter `i` with `key <= i` now, by the text (module docs), and
    /// the web `i` is read in; `web` is that of the key's own read.
    fn in_bounds_key(&self, mi: u32, key: &Expr, web: Option<u32>) -> Option<(u32, Option<u32>)> {
        let f = self.m.cur_fn;
        // `x + c`: the local and the constant added to it.
        let (x, c) = match key {
            Expr::LocalGet(x) => (*x, 0),
            Expr::Binary {
                op, left, right, ..
            } => match (op, left.as_ref(), nonneg_lit(right)) {
                (BinaryOp::Add, Expr::LocalGet(x), Some(c)) => (*x, c),
                (BinaryOp::Sub, Expr::LocalGet(x), Some(c)) => (*x, -c),
                _ => return None,
            },
            _ => return None,
        };
        // `x` is derived below `i`: `x + c <= i - c0 + c`.
        let derived = self.in_bounds.derived.iter().rev().find(|d| {
            d.mi == mi
                && d.j == x
                && d.f == f
                && self
                    .narrow
                    .get(d.narrow)
                    .is_some_and(|n| n.key() == (mi, d.i, f) && n.unwritten())
        });
        match derived {
            // `j` was derived from `i` as its narrowing's web holds it.
            Some(d) => (c <= d.c0).then(|| (d.i, self.narrow[d.narrow].web_of())),
            None => (c <= 0).then_some((x, web)),
        }
    }

    /// After the store `e` (`object[index] = v` into `recv` under `key`) is
    /// generated at `site` (a PutValue has two, its target's and its
    /// receiver's): the site is in bounds when the text proves it
    /// (`in_bounds_store`). The solve reads the verdict
    /// (`Model::inbounds_sites`).
    pub(crate) fn in_bounds_site(
        &mut self,
        fx: &Fx,
        e: &Expr,
        recv: NodeId,
        key: Key,
        site: SiteId,
    ) {
        // `a[k] = v` is a PutValue whose receiver is its target.
        let (object, index, element_offset) = match e {
            Expr::IndexSet {
                object,
                index,
                element_offset,
                ..
            } => (object, index, element_offset),
            Expr::PutValueSet {
                target,
                key,
                receiver,
                element_offset,
                ..
            } if matches!((target.as_ref(), receiver.as_ref()),
                (Expr::LocalGet(a), Expr::LocalGet(b)) if a == b) =>
            {
                (target, key, element_offset)
            }
            _ => return,
        };
        if self.m.inbounds_store
            && matches!(key, Key::Any(_))
            && self.in_bounds_store(fx, object, index)
        {
            self.m.inbounds_sites.insert(site);
            self.in_bounds
                .proven
                .push((fx.module, *element_offset, recv));
        }
    }

    /// The read `object[index]` being walked, of receiver node `recv` under
    /// key node `idx`: whether the text proves the key below the length
    /// (`in_bounds_store`'s proof: `key <= i < a.length`). Recorded for the
    /// export (`InBounds::reads`). Under the negative control every read
    /// counts.
    pub(crate) fn in_bounds_read(
        &mut self,
        fx: &Fx,
        object: &Expr,
        index: &Expr,
        recv: NodeId,
        idx: NodeId,
    ) -> bool {
        let kept = self.m.inbounds_read
            && (self.m.inbounds_read_sabotage || self.in_bounds_store(fx, object, index));
        if kept {
            self.in_bounds.reads.insert((recv, idx));
        }
        kept
    }

    /// Rule CU: whether `object.charCodeAt(key)`, about to be walked, reads
    /// a code unit of a String receiver: `object` is a stable local `a` of
    /// the walked body, `key` is at most a rising counter `i` (its value
    /// now: `i`, `i++` before its write, or a local derived below `i`),
    /// and a live narrowing of `i`, not written since its test, implies
    /// `i < a.length` or `i < b` for `b` the stable `let b = a.length`. A
    /// String's length never changes, so `b` is the length of the String
    /// `a` holds at the call; `i` is a non-negative integer below it, an
    /// index of a code unit (ECMA-262 22.1.3.3: no NaN). The alias `b` is
    /// admitted for Strings only: an Array's length may move after `b`.
    pub(crate) fn code_unit_read(&mut self, fx: &Fx, object: &Expr, key: &Expr) -> bool {
        let web = self.in_bounds_web(fx.module, key);
        let Some(body) = &self.in_bounds.body else {
            return false;
        };
        if body.f != fx.f || self.m.cur_fn != fx.f {
            return false;
        }
        let Expr::LocalGet(a) = object else {
            return false;
        };
        let mi = fx.module;
        let i = match key {
            Expr::Update {
                id,
                op: UpdateOp::Increment,
                prefix: false,
                ..
            } => Some((*id, web)),
            _ => self.in_bounds_key(mi, key, web),
        };
        let Some((i, web)) = i else {
            return false;
        };
        if !body.stable.contains(a)
            || !body.rising.contains(&i)
            || !self.in_bounds_own(mi, *a)
            || !self.in_bounds_own(mi, i)
        {
            return false;
        }
        let f = self.m.cur_fn;
        self.narrow.iter().rev().any(|n| {
            n.key() == (mi, i, f)
                && self.in_bounds_holds(n, web)
                && (n.below_length_of() == Some(*a)
                    || n.below_local_of()
                        .is_some_and(|b| body.length_of.get(&b) == Some(a)))
        })
    }

    /// Whether the store `a[key] = v` being walked is in bounds by the
    /// text: `key <= i < a.length` held at a guard of the walked code, and
    /// `a` and `i` hold the values it tested (module docs).
    fn in_bounds_store(&mut self, fx: &Fx, object: &Expr, key: &Expr) -> bool {
        let web = self.in_bounds_web(fx.module, key);
        let Some(body) = &self.in_bounds.body else {
            return false;
        };
        if body.f != fx.f || self.m.cur_fn != fx.f {
            return false;
        }
        let Expr::LocalGet(a) = object else {
            return false;
        };
        let mi = fx.module;
        let Some((i, web)) = self.in_bounds_key(mi, key, web) else {
            return false;
        };
        body.stable.contains(a)
            && body.numeric.contains(&i)
            && self.in_bounds_own(mi, *a)
            && self.in_bounds_own(mi, i)
            && self.in_bounds_guard(mi, (i, web), Some(*a)).is_some()
    }
}

/// Per proven store site `(module, offset)`: how many Arrays its receiver
/// may hold (at every copy of a summarized body), and how many of them are
/// not grow-only (`Model::arr_grow_only`): the store keeps the others
/// hole-free.
fn verdicts(g: &Gen<'_>) -> std::collections::BTreeMap<(u32, u32), (u32, u32)> {
    let mut buf = Vec::new();
    let mut out: std::collections::BTreeMap<(u32, u32), (u32, u32)> = Default::default();
    for &(mi, offset, recv) in &g.in_bounds.proven {
        let e = out.entry((mi, offset)).or_default();
        let nodes = std::iter::once(recv).chain(g.copies.of(recv).iter().copied());
        for n in nodes {
            buf.clear();
            g.m.nodes[n as usize].pts.sorted_into(&mut buf);
            for &t in &buf {
                if t == crate::model::TOP || !g.m.is_arr(t) {
                    continue;
                }
                e.0 += 1;
                if !g.m.arr_grow_only(t) {
                    e.1 += 1;
                }
            }
        }
    }
    out
}

/// Fill `ModuleBindings::inbounds_stores`: the store sites where the facts
/// lean on the bound, for check mode: the text proves the key and every
/// Array the receiver may hold is grow-only (a store into an Array that
/// may shrink marks its hole as before: nothing is claimed there). Under
/// the negative control (`Model::inbounds_sabotage`) that is every index
/// store.
pub(crate) fn collect(g: &Gen<'_>, bindings: &mut [crate::ModuleBindings]) {
    if g.m.aborted || !g.m.inbounds_store {
        return;
    }
    let mut push = |mi: u32, offset: u32| {
        if offset != 0 {
            if let Some(mb) = bindings.get_mut(mi as usize) {
                mb.inbounds_stores.push(offset);
            }
        }
    };
    if g.m.inbounds_sabotage {
        for site in &g.element_sites {
            if matches!(site.op, crate::derive::ElementOp::Write) {
                push(site.module, site.byte_offset);
            }
        }
    } else {
        for ((mi, offset), (_, shrunk)) in verdicts(g) {
            if shrunk == 0 {
                push(mi, offset);
            }
        }
    }
    for mb in bindings.iter_mut() {
        mb.inbounds_stores.sort_unstable();
        mb.inbounds_stores.dedup();
    }
}

/// The probe (`PERRY_FACTS_DUMP`): one `# inbounds_store` line per store
/// site gen proved in bounds, with the solve's verdict over the Arrays its
/// receiver holds: `kept=1` when each is hole-free as far as this store
/// goes (an Array of this unit that never shrinks), `kept=0` when one is
/// not (`shrunk`: how many of them may shrink or are not this unit's).
pub(crate) fn probe(g: &Gen<'_>) -> Vec<String> {
    if !g.m.inbounds_store {
        return Vec::new();
    }
    verdicts(g)
        .into_iter()
        .map(|((mi, offset), (arrays, shrunk))| {
            format!(
                "# inbounds_store module={mi} site={offset} arrays={arrays} kept={} shrunk={shrunk}",
                (shrunk == 0) as u8
            )
        })
        .collect()
}

/// The verdict of one copy of a text-proven read (receiver `recv`, key
/// `idx`): `None` when the solve did not keep it for some Array the
/// receiver may hold (one that may shrink or is not this unit's, a key
/// that may be no index, a receiver that may be no Array), else whether no
/// Array it may hold has a hole (`present`).
fn read_copy(g: &Gen<'_>, recv: NodeId, idx: NodeId) -> Option<bool> {
    let m = &g.m;
    let node = &m.nodes[recv as usize];
    if node.prim != 0 || node.pts.is_empty() || node.pts.contains_tok(crate::model::TOP) {
        return None;
    }
    if m.elem_index_key(idx) != Some(true) {
        return None;
    }
    let mut present = true;
    for t in node.pts.to_sorted() {
        if !m.kept_read(t) || m.is_marker(t) {
            return None;
        }
        present &= m
            .holes
            .get(&t)
            .is_some_and(|&h| m.nodes[h as usize].prim & crate::model::prim::UNDEF == 0);
    }
    Some(present)
}

/// Per read site `(module, offset)` with a text-proven read: `Some(present)`
/// when every read at the offset is text-proven and kept at every copy
/// (`read_copy`; reads that are no copies of one another may share an
/// offset: in `a[i][0]` both start at `a`), else `None`.
fn read_verdicts(g: &Gen<'_>) -> std::collections::BTreeMap<(u32, u32), Option<bool>> {
    let mut proven: crate::pts::FxHashSet<(u32, u32)> = Default::default();
    for site in &g.element_sites {
        if site.op == crate::derive::ElementOp::Read
            && site.byte_offset != 0
            && g.in_bounds.reads.contains(&(site.recv, site.idx))
        {
            proven.insert((site.module, site.byte_offset));
        }
    }
    let kept = |site: &&ElementSite| {
        site.op == crate::derive::ElementOp::Read
            && proven.contains(&(site.module, site.byte_offset))
    };
    // The copies each summary instance made of the nodes these reads name,
    // in instance order: (instance, copy) per node. Within one instance a
    // later copy of a node replaces an earlier one.
    let mut want: crate::pts::FxHashSet<NodeId> = Default::default();
    for site in g.element_sites.iter().filter(kept) {
        want.insert(site.recv);
        want.insert(site.idx);
    }
    let mut copies: crate::pts::FxHashMap<NodeId, Vec<(u32, NodeId)>> = Default::default();
    for inst in 0..g.m.sum.insts.len() as u32 {
        g.m.inst_copies(inst, |orig, copy| {
            if want.contains(&orig) {
                let v = copies.entry(orig).or_default();
                match v.last_mut() {
                    Some(last) if last.0 == inst => last.1 = copy,
                    _ => v.push((inst, copy)),
                }
            }
        });
    }
    let none: Vec<(u32, NodeId)> = Vec::new();
    let mut out: std::collections::BTreeMap<(u32, u32), Option<bool>> = Default::default();
    for site in g.element_sites.iter().filter(kept) {
        let mut v = match g.in_bounds.reads.contains(&(site.recv, site.idx)) {
            true => read_copy(g, site.recv, site.idx),
            false => None,
        };
        // Each instance that copied the receiver or the index reads its
        // copies (the original where it copied only the other).
        let rs = copies.get(&site.recv).unwrap_or(&none);
        let is = copies.get(&site.idx).unwrap_or(&none);
        let (mut i, mut j) = (0, 0);
        while i < rs.len() || j < is.len() {
            let ri = rs.get(i).map_or(u32::MAX, |x| x.0);
            let ii = is.get(j).map_or(u32::MAX, |x| x.0);
            let inst = ri.min(ii);
            let recv = if ri == inst {
                i += 1;
                rs[i - 1].1
            } else {
                site.recv
            };
            let idx = if ii == inst {
                j += 1;
                is[j - 1].1
            } else {
                site.idx
            };
            v = match (v, read_copy(g, recv, idx)) {
                (Some(a), Some(b)) => Some(a && b),
                _ => None,
            };
        }
        let e = out
            .entry((site.module, site.byte_offset))
            .or_insert(Some(true));
        *e = match (*e, v) {
            (Some(a), Some(b)) => Some(a && b),
            _ => None,
        };
    }
    out
}

/// Fill `ModuleBindings::inbounds_reads`: the read sites the solve kept
/// (`read_verdicts`), each with whether its slot is present.
pub(crate) fn collect_reads(g: &Gen<'_>, bindings: &mut [crate::ModuleBindings]) {
    if g.m.aborted || !g.m.inbounds_read {
        return;
    }
    for ((mi, offset), v) in read_verdicts(g) {
        if let (Some(present), Some(mb)) = (v, bindings.get_mut(mi as usize)) {
            mb.inbounds_reads.push((offset, present));
        }
    }
}

/// The probe (`PERRY_FACTS_DUMP`): one `# inbounds_read` line per read
/// site with a text-proven read: `kept=1` when the solve kept it at every
/// copy (the read is not past the end), and then `present=1` when no Array
/// it reads may hold a hole.
pub(crate) fn read_probe(g: &Gen<'_>) -> Vec<String> {
    if !g.m.inbounds_read {
        return Vec::new();
    }
    read_verdicts(g)
        .into_iter()
        .map(|((mi, offset), v)| {
            format!(
                "# inbounds_read module={mi} site={offset} kept={} present={}",
                v.is_some() as u8,
                (v == Some(true)) as u8
            )
        })
        .collect()
}
