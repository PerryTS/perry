use super::*;

pub(super) struct Block {
    pub(super) preds: Vec<Blk>,
    pub(super) sealed: bool,
    /// No path from the body entry reaches it (code after a jump, a loop
    /// nothing leaves): never a pred, so no value flows out of it.
    pub(super) dead: bool,
    pub(super) incomplete: Vec<(Local, ValId)>,
}

pub(super) struct Target {
    pub(super) labels: Vec<String>,
    pub(super) brk: Blk,
    pub(super) cont: Option<Blk>,
    /// An unlabeled `break` may target it (a loop or a switch).
    pub(super) breakable: bool,
    /// `regions.len()` when the target was pushed.
    pub(super) depth: usize,
}

/// One try-part or catch-part on the region stack.
pub(super) struct Region {
    pub(super) catch: Option<Blk>,
    pub(super) finally: Option<usize>,
    /// A block of the region reached the handler / the finally entry
    /// (the `catch` / `finally` sabotage only).
    pub(super) fed_catch: bool,
    pub(super) fed_finally: bool,
}

pub(super) struct Finally {
    pub(super) entry: Blk,
    /// Jump targets reached through this finally.
    pub(super) targets: Vec<Blk>,
}

pub(super) struct Builder {
    pub(super) tracked: FxHashSet<Local>,
    /// Exprs whose subtree defs a tracked local.
    pub(super) has_def: FxHashSet<usize>,
    pub(super) blocks: Vec<Block>,
    pub(super) cur_defs: FxHashMap<(Blk, Local), ValId>,
    pub(super) entry_vals: FxHashMap<Local, ValId>,
    pub(super) dead_vals: FxHashMap<Local, ValId>,
    pub(super) uf: Vec<ValId>,
    pub(super) ssa: Ssa,
    pub(super) cur: Blk,
    pub(super) targets: Vec<Target>,
    pub(super) pending_labels: Vec<String>,
    pub(super) regions: Vec<Region>,
    pub(super) finallys: Vec<Finally>,
    pub(super) stats: WebStats,
    /// R-VAR-INIT (`var_init_dead`): the closure references that are
    /// pseudo-uses; `None` in WEB's own builder.
    pub(super) pseudo: Option<VarInitRefs>,
    /// R-VAR-INIT: the entry-undefined defs (site, local, value).
    pub(super) entry_undef: Vec<(Site, Local, ValId)>,
    pub(super) typeofs: super::typeof_copy::TypeofCopies,
}

/// R-VAR-INIT: where a reference to a closure that can read a tracked
/// `var` is taken.
pub(super) struct VarInitRefs {
    /// A local bound directly to such closures -> the vars they reach.
    pub(super) holder: FxHashMap<Local, Vec<Local>>,
    /// A closure created into a value that is not directly bound (by
    /// address) -> the vars it reaches.
    pub(super) unbound: FxHashMap<usize, Vec<Local>>,
}

const ENTRY: Blk = 0;

impl Builder {
    pub(super) fn new(tracked: FxHashSet<Local>) -> Builder {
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
            typeofs: Default::default(),
        }
    }

    // ── def marking ────────────────────────────────────────────────────

    pub(super) fn mark_stmt_defs(&mut self, s: &Stmt) {
        for_child_stmts(s, &mut |c| self.mark_stmt_defs(c));
        own_exprs(s, &mut |e| {
            self.mark_defs(Some(e));
        });
    }

    /// Records every Expr whose subtree defs a tracked local; returns
    /// whether `e` does.
    pub(super) fn mark_defs(&mut self, e: Option<&Expr>) -> bool {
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

    pub(super) fn defs_in(&self, e: &Expr) -> bool {
        self.has_def.contains(&(e as *const Expr as usize))
    }

    // ── blocks and SSA values ──────────────────────────────────────────

    /// A new block with `preds`; inside a protected region it is also a
    /// pred of the innermost catch handler and of every finally entry on
    /// the region stack.
    pub(super) fn block(&mut self, preds: &[Blk], sealed: bool) -> Blk {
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
    pub(super) fn goto(&mut self, preds: &[Blk]) {
        self.cur = self.block(preds, true);
    }

    /// Code after a jump: a block no edge reaches.
    pub(super) fn dead(&mut self) {
        self.cur = self.block(&[], true);
    }

    pub(super) fn add_pred(&mut self, b: Blk, p: Blk) {
        debug_assert!(
            !self.blocks[b as usize].sealed,
            "pred added to a sealed block"
        );
        if !self.blocks[p as usize].dead {
            self.blocks[b as usize].preds.push(p);
        }
    }

    pub(super) fn seal(&mut self, b: Blk) {
        let inc = std::mem::take(&mut self.blocks[b as usize].incomplete);
        let dead = b != ENTRY && self.live_preds(b).is_empty();
        let blk = &mut self.blocks[b as usize];
        blk.sealed = true;
        blk.dead |= dead;
        for (l, phi) in inc {
            self.phi_operands(l, phi, b);
        }
    }

    pub(super) fn val(&mut self, l: Local, v: Val) -> ValId {
        let id = self.ssa.vals.len() as ValId;
        self.ssa.vals.push(v);
        self.ssa.val_local.push(l);
        self.uf.push(id);
        id
    }

    pub(super) fn find(&mut self, mut v: ValId) -> ValId {
        while self.uf[v as usize] != v {
            let p = self.uf[v as usize];
            self.uf[v as usize] = self.uf[p as usize];
            v = p;
        }
        v
    }

    pub(super) fn union(&mut self, a: ValId, b: ValId) {
        let (ra, rb) = (self.find(a), self.find(b));
        if ra != rb {
            let (lo, hi) = if ra < rb { (ra, rb) } else { (rb, ra) };
            self.uf[hi as usize] = lo;
        }
    }

    pub(super) fn phi(&mut self, l: Local, b: Blk) -> ValId {
        self.stats.phis += 1;
        let p = self.val(l, Val::Phi(b));
        self.ssa.phi_ops.insert(p, Vec::new());
        p
    }

    /// The preds of a sealed block that some path reaches (a block made
    /// before it was known to be dead may have become a pred).
    pub(super) fn live_preds(&self, b: Blk) -> Vec<Blk> {
        self.blocks[b as usize]
            .preds
            .iter()
            .copied()
            .filter(|&p| !self.blocks[p as usize].dead)
            .collect()
    }

    pub(super) fn phi_operands(&mut self, l: Local, phi: ValId, b: Blk) {
        let preds = self.live_preds(b);
        for p in preds {
            let v = self.read(l, p);
            self.ssa.phi_ops.get_mut(&phi).expect("phi").push(v);
            self.union(phi, v);
        }
    }

    /// The value of `l` at the end of block `b` (Braun's readVariable).
    pub(super) fn read(&mut self, l: Local, b: Blk) -> ValId {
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

    pub(super) fn use_(&mut self, l: Local, site: Site) {
        if !self.tracked.contains(&l) {
            return;
        }
        let v = self.read(l, self.cur);
        self.ssa.uses.push((site, l, v));
        self.typeof_copy_use(l, site, v);
    }

    /// R-VAR-INIT: a read of `h` takes a reference to the closures bound to
    /// it, so it is a use of every var they reach.
    pub(super) fn pseudo_use(&mut self, h: Local, site: Site) {
        let Some(xs) = self.pseudo.as_ref().and_then(|p| p.holder.get(&h)) else {
            return;
        };
        for x in xs.clone() {
            self.use_(x, site);
        }
    }

    /// R-VAR-INIT: whether a `var` def of `l` here is its first store of
    /// this activation (only the entry value reaches it).
    pub(super) fn entry_prior(&mut self, l: Local, lexical: bool) -> bool {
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
    pub(super) fn var_redecl(&mut self, l: Local, lexical: bool, site: Site) -> bool {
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
    pub(super) fn note_entry_undef(&mut self, l: Local, site: Site) {
        if let Some(&(s, dl, v)) = self.ssa.defs.last() {
            if s == site && dl == l {
                self.entry_undef.push((site, l, v));
            }
        }
    }

    pub(super) fn def(&mut self, l: Local, site: Site) {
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
    pub(super) fn after_def(&mut self) {
        if !self.regions.is_empty() {
            let c = self.cur;
            self.goto(&[c]);
        }
    }

    /// `Let { init: None }`: the binding's first initialization when only
    /// the entry value reaches it; else (a `var x;` redeclaration keeps the
    /// prior value, a `let x;` in a loop) a weak def merged with the prior
    /// value.
    pub(super) fn let_none(&mut self, l: Local, site: Site) {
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

    pub(super) fn params(&mut self, params: &[Param]) {
        for p in params {
            if let Some(d) = &p.default {
                // Evaluated only for an `undefined` argument, before the
                // binding is initialized.
                self.cond_expr(d);
            }
            self.def(p.id, Site::param(p));
        }
    }

    pub(super) fn stmts(&mut self, ss: &[Stmt]) {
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
                && super::super::narrow::always_exits(then_branch)
                && self.targets.iter().any(|t| t.cont.is_some())
                && let Some((x, g)) = guard_pi(condition)
                && self.tracked.contains(&x)
            {
                self.def(x, Site::expr(g));
                self.ssa.pis.push((Site::expr(g), x));
            }
        }
    }

    pub(super) fn stmt(&mut self, s: &Stmt) {
        match s {
            Stmt::Let {
                id, init, lexical, ..
            } => match init {
                Some(e) => {
                    self.expr(e);
                    let undef = matches!(e, Expr::Undefined) && self.entry_prior(*id, *lexical);
                    self.def(*id, Site::stmt(s));
                    self.typeof_copy_def(*id, e);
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

    pub(super) fn push_target(
        &mut self,
        labels: Vec<String>,
        brk: Blk,
        cont: Option<Blk>,
        breakable: bool,
    ) {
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
    pub(super) fn jump(&mut self, t: Option<usize>, cont: bool) {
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

    pub(super) fn try_stmt(
        &mut self,
        body: &[Stmt],
        catch: Option<&CatchClause>,
        finally: Option<&[Stmt]>,
    ) {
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
    pub(super) fn cond_expr(&mut self, e: &Expr) {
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

    pub(super) fn expr(&mut self, e: &Expr) {
        stacker::maybe_grow(RED_ZONE, SEGMENT, || self.expr_level(e))
    }

    pub(super) fn expr_level(&mut self, e: &Expr) {
        let site = Site::expr(e);
        match e {
            Expr::LocalGet(id) => {
                self.pseudo_use(*id, site);
                return self.use_(*id, site);
            }
            Expr::LocalSet(id, v) => {
                self.expr(v);
                self.def(*id, site);
                return self.typeof_copy_def(*id, v);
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
    pub(super) fn may_region(&mut self, e: &Expr, site: Site) {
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

    pub(super) fn finish(mut self, order: Vec<Local>) -> BodyWebs {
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
        out.typeof_copies = self.typeof_copies();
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
