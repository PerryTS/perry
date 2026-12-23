//! Solver calls and birth contexts: the call ids native runs take, their
//! roots, and the context an object born at a call is keyed by.
use super::*;

/// The shared root of the native runs of protocol touches of tokens a
/// native model bore (`Model::touch_of_solver_born`): no call id.
const TOUCH_ROOT: CallId = CallId::MAX;

impl Model {
    /// Is `call` a call of the program text: one the generator made
    /// (`Gen::new_call`: its own site, placed in its function), not a copy
    /// an instance or the solver made. The generator makes them before the
    /// summaries (`n_prog`) and, in the activation pass, also after: a body
    /// is walked once it is reached (`Gen::walk_activated`), so its calls
    /// count past `n_prog` and are program sites all the same.
    pub(crate) fn prog_call(&self, call: CallId) -> bool {
        (call as usize) < self.sum.n_prog
            || (self
                .calls
                .get(call as usize)
                .is_some_and(|c| c.site == call)
                && self.call_place.contains_key(&call))
    }

    /// The program site behind `call`: itself for a call of the program,
    /// the template a call an instance made renames, or the site a call the
    /// solver made was made for.
    pub(crate) fn origin_of(&self, call: CallId) -> Option<CallId> {
        if self.prog_call(call) {
            return Some(call);
        }
        self.sum
            .tmpl_of
            .get(&call)
            .or_else(|| self.sum.origin.get(&call))
            .copied()
    }

    /// The namespace member `(N, m)` whose pair's generic call `call` is
    /// (`Gen::namespace_pair`): the program call itself, or a copy the
    /// solver made of it later (a summary instance's renaming, a call made
    /// for the site), found through its program site (`origin_of`). During
    /// generation `origin_of` knows no program calls yet, so the call is
    /// looked up first.
    pub(crate) fn ns_pair_of(&self, call: CallId) -> Option<(BuiltinNs, Atom)> {
        self.ns_pair_calls
            .get(&call)
            .or_else(|| {
                self.origin_of(call)
                    .and_then(|o| self.ns_pair_calls.get(&o))
            })
            .copied()
    }

    /// A call the solver makes for `by` (a builtin calling a callback, a
    /// bound target, a step of a protocol): what it allocates is born at
    /// `by`'s program site.
    #[track_caller]
    pub(crate) fn solver_call(&mut self, by: CallId, cs: CallSite) -> CallId {
        self.solver_call_raw(by, cs)
    }

    /// Trace a synthesized call back to text. Generation records its own
    /// calls in call_place. An implicit call with no textual origin shares
    /// the intrinsic birth role.
    pub(crate) fn fallback_origin(&self, mut call: CallId) -> CallId {
        loop {
            if self.call_place.contains_key(&call) {
                return call;
            }
            let parent = self
                .sum
                .tmpl_of
                .get(&call)
                .or_else(|| self.made_root.get(&call))
                .copied()
                .or_else(|| self.calls.get(call as usize).map(|c| c.site));
            match parent {
                Some(earlier) if earlier < call => call = earlier,
                _ => return BORN,
            }
        }
    }

    /// The one call a native model makes at its code position while it
    /// runs for `by`, with `solver_call_keyed`'s contract: its callee is
    /// resolved once. Key: (the chain's root program call, `made_root[by]`
    /// or `by` itself when a program site made it; the native's code
    /// position, `track_caller`; a finite discriminator `disc`, a member
    /// key, a holder index or 0; the argument and spread counts; whether
    /// `this` is undefined), never the id of a call or token a native
    /// minted (such a key is new per level of a recursion: `toLocaleString`
    /// of the `Object(n)` a callback call boxes, 7.1.18).
    ///
    /// FIRST for a key: the shared call with its own `this`, argument,
    /// spread, result and TARGET nodes (of the root's run); `callee` adds
    /// the callee constraint on the shared target, here and only here, so
    /// no caller can add it again. JOIN (key exists): only edges: the
    /// caller's `target` into the shared target, its `this`, arguments
    /// and spreads into the shared call's, the shared result into its
    /// `ret`. The key is made before `callee` runs, so a run the callee
    /// starts synchronously (`Model::cons` applies at once) that reaches
    /// this key again joins it.
    ///
    /// ROOTKEY: a run for a program call (`by` under no root) makes its
    /// own call, with the run's own nodes, as a program call site makes
    /// one call per callee it reaches; it is the root of the calls made
    /// below it. Key: (`by`, code position, disc, counts, `this`
    /// undefined, the TARGET node): a later run of the same program call
    /// at that position on the same target node (the next receiver token
    /// of a native that runs per (call, function, receiver), or a re-run)
    /// joins it with edges only, instead of making one call and one root
    /// per run. A run's calls on distinct target nodes (one per item of
    /// `Promise.all`'s list) stay distinct calls.
    ///
    /// TERMINATES (no cap, no depth limit) once the roots are finite: keys
    /// are (root, code position, finite discriminator, counts) (a root is a
    /// program call, a touch, `TOUCH_ROOT`, the first native call of one,
    /// or the maker-chain root of a made call: MADEROOT; touches and other
    /// solver-pushed calls are as many as the tokens in the precise solve,
    /// which its bounds end, and are their program-text origin in the
    /// finite fallback: `solver_call_raw`); a join
    /// adds only edges between existing nodes: finitely many; no callee
    /// constraint is ever added twice. EXACT: the runs joined under one
    /// root only merge their value sets in the shared call (sound,
    /// monotone); what the call births (`site_tmpl` keys templates by the
    /// call) is finite with it.
    ///
    /// UNREAD-OPERAND: a maker states what it has of its own. `cs.ret` is
    /// `NO_NODE` when it reads no result, or reads it on the call it gets
    /// back; an entry of `cs.args` is `NO_NODE` when it writes that argument
    /// on the call it gets back. A JOIN then makes neither node nor edge for
    /// it: the copy would have no reader, or no writer. The first call of a
    /// ROOTKEY key makes the nodes left out (`own_call_nodes`), so every
    /// call holds nodes at every place.
    #[track_caller]
    pub(crate) fn chain_call(
        &mut self,
        by: CallId,
        disc: u32,
        target: NodeId,
        cs: CallSite,
        callee: impl FnOnce(&mut Self, NodeId, CallId),
    ) -> CallId {
        let loc = std::panic::Location::caller();
        let root = match self.chain_root.get(&by) {
            _ if self.finite_fallback => self.fallback_origin(by),
            Some(&root) => root,
            // A protocol touch of a token a native model bore: one shared
            // root per code position (`touch_of_solver_born`).
            None if self.touch_of_solver_born(by) => TOUCH_ROOT,
            // MADEROOT: a call a maker made (`made_root`: a callback call,
            // a protocol step, a bound target) outside any run's own call
            // is no program call site: nothing bounds how often a native
            // runs for it (each join of its key feeds it again), so a run's
            // own call per run would be a new root per run, without end
            // (a thenable's `then` reached by an iterator's `next` keeps
            // making timer and adoption roots). Its natives run under the
            // root of its maker chain: the program call (or the runtime's
            // touch) its first maker ran for, as its births are sited
            // there (FRESHSITE R1, `made_site_root`).
            None if self.made_root.contains_key(&by) => self.made_root[&by],
            None => {
                // A program call's native run (ROOTKEY): its call is the
                // run's own (its own this, arguments, result and callee),
                // keyed by the program call and the target node. A native
                // runs once per (call, function, receiver token)
                // (`bind_done`): the runs on one target node join one call.
                let undef = matches!(cs.this, crate::model::ThisArg::Undef);
                let k = (
                    by,
                    loc,
                    disc,
                    cs.args.len() as u32,
                    cs.spread.len() as u32,
                    cs.arg_list,
                    self.chain_root.contains_key(&by),
                    undef,
                    target,
                );
                if let Some(&(c, tg)) = self.chain_calls.get(&k) {
                    self.chain_join(c, tg, target, &cs);
                    return c;
                }
                let cs = self.own_call_nodes(by, cs);
                let cs = self.own_call_operands(cs);
                let id = self.solver_call_raw(by, cs);
                self.chain_calls.insert(k, (id, target));
                self.chain_root.insert(id, id);
                callee(self, target, id);
                return id;
            }
        };
        let undef = matches!(cs.this, crate::model::ThisArg::Undef);
        let k = (
            root,
            loc,
            disc,
            cs.args.len() as u32,
            cs.spread.len() as u32,
            cs.arg_list,
            self.chain_root.contains_key(&by),
            undef,
            crate::model::NO_NODE,
        );
        let (c, tg, made) = match self.chain_calls.get(&k) {
            Some(&(c, tg)) => (c, tg, false),
            None => {
                let frame = self.call_run(if root == TOUCH_ROOT { by } else { root });
                let fresh = |m: &mut Self, l: &'static str| {
                    let n = m.node_l(l);
                    m.nodes[n as usize].frame = frame;
                    n
                };
                let this = if undef {
                    crate::model::ThisArg::Undef
                } else {
                    crate::model::ThisArg::Node(fresh(self, "native-call-this"))
                };
                let args = (0..cs.args.len())
                    .map(|_| fresh(self, "native-call-arg"))
                    .collect::<Vec<_>>();
                let spread = (0..cs.spread.len())
                    .map(|_| fresh(self, "native-call-spread"))
                    .collect::<Vec<_>>();
                let ret = fresh(self, "native-call-ret");
                let raise = fresh(self, "native-call-raise");
                let tg = fresh(self, "native-call-target");
                let id = self.calls.len() as CallId;
                let site = if cs.site == id { id } else { cs.site };
                self.solver_call_raw(
                    by,
                    CallSite {
                        arg_list: cs.arg_list,
                        ordered_spreads: Vec::new(),
                        first_arg_fixed: cs.first_arg_fixed,
                        spread_pos: None,
                        this,
                        args,
                        spread,
                        ret,
                        site,
                        region: raise,
                        fwd_of: None,
                    },
                );
                self.chain_calls.insert(k, (id, tg));
                if root == TOUCH_ROOT {
                    // The shared call is the root of the calls below it.
                    self.chain_root.insert(id, id);
                }
                (id, tg, true)
            }
        };
        self.chain_join(c, tg, target, &cs);
        if made {
            callee(self, tg, c);
        }
        c
    }

    /// The result and argument nodes a maker left out (`NO_NODE`), made for
    /// the call `cs` it makes for `by`: nodes of `by`'s run.
    fn own_call_nodes(&mut self, by: CallId, mut cs: CallSite) -> CallSite {
        let run = self.call_run(by);
        let operands = cs.args.iter_mut().map(|a| (a, "native-call-arg"));
        for (n, label) in operands.chain([(&mut cs.ret, "native-call-ret")]) {
            if *n == crate::model::NO_NODE {
                *n = self.node_l(label);
                self.set_native_frame(*n, run);
            }
        }
        cs
    }

    /// `chain_call`'s JOIN: the caller's `this`, arguments, spreads and
    /// `target` into the shared call `c`'s (target `tg`), the shared result
    /// and throw node into the caller's. Nothing where the caller has no node
    /// of its own (UNREAD-OPERAND).
    fn chain_join(&mut self, c: CallId, tg: NodeId, target: NodeId, cs: &CallSite) {
        let sc = self.calls[c as usize].clone();
        debug_assert_eq!(sc.arg_list, cs.arg_list);
        if let crate::model::ThisArg::Node(th) = sc.this {
            match cs.this {
                crate::model::ThisArg::Node(n) => self.edge(n, th),
                crate::model::ThisArg::Tok(t) => self.add_tok(th, t),
                crate::model::ThisArg::Undef => {}
            }
        }
        for (&a, &p) in cs.args.iter().zip(sc.args.iter()) {
            if a != crate::model::NO_NODE {
                self.edge(a, p);
            }
        }
        for (&a, &p) in cs.spread.iter().zip(sc.spread.iter()) {
            self.edge(a, p);
        }
        if cs.ret != crate::model::NO_NODE && sc.ret != cs.ret {
            self.edge(sc.ret, cs.ret);
        }
        // The shared call's own throw node reaches every joining maker's
        // region, as its result reaches every joining maker's result.
        if sc.region != cs.region {
            self.edge(sc.region, cs.region);
        }
        if target != tg {
            self.edge(target, tg);
        }
    }

    /// Is `by` a protocol touch (`Model::implicit`), or a call made for one
    /// (`made_root`), of a token a native model bore: a site template born
    /// at no program site (site 0, the touch's own, or a solver-made call's
    /// own site, `>= n_prog`)? Such a touch's native runs share ONE root per
    /// (code position, disc, counts) (`TOUCH_ROOT` in `chain_call`).
    ///
    /// Identity naming, not semantics: a touch is one call per touched
    /// token, and a root of its own names what the run bears after the
    /// root's own fresh call (`recv_call`'s site): an element's
    /// `toLocaleString` reaching `Object.prototype.valueOf` through a written
    /// key boxes its receiver (7.1.18 ToObject) as a NEW token per root,
    /// touched again, without end. Shared, the runs of such touches join
    /// one call per key (their value sets merge: sound, monotone), the
    /// calls below it are keyed under it, and their births are one
    /// template per (site, kind).
    ///
    /// TERMINATES: roots are (program-born touched tokens: finite, each its
    /// own root as before) plus (`TOUCH_ROOT`, code position, disc, counts):
    /// finite; the calls below a root are finite (`chain_call`); births per
    /// call site and kind are finite; so the touched tokens, the touches and
    /// the roots are finite. A program-born token's touch keeps its own
    /// root: no precision changes there.
    fn touch_of_solver_born(&self, by: CallId) -> bool {
        // Before the summaries no call is solver-made (`n_prog` unknown).
        if !self.sum.ready {
            return false;
        }
        let touch = if self.protocol_touch(by) {
            by
        } else {
            match self.made_root.get(&by) {
                Some(&r) if self.protocol_touch(r) => r,
                _ => return false,
            }
        };
        let crate::model::ThisArg::Tok(t) = self.calls[touch as usize].this else {
            return false;
        };
        let Some(tm) = self.tmpl_of(t) else {
            return false;
        };
        match self.tmpls[tm as usize].kind {
            crate::model::TmplKind::BObj {
                module: u32::MAX,
                site,
                ..
            }
            | crate::model::TmplKind::Arr {
                module: u32::MAX,
                site,
                ..
            } => site as usize == 0 || !self.prog_call(site),
            _ => false,
        }
    }

    /// `solver_call` without the chain key (`solver_call_keyed` keys it).
    ///
    /// FRESHSITE R1: a solver-made call is never its own birth site. A
    /// maker that passes the call's own id (`site: m.calls.len()`) gets the
    /// made site of (the program call at the root of its maker chain,
    /// `made_site_root`; the native model's code position, `track_caller`):
    /// the first call made under
    /// that key is its site, and every later one shares it, so what the
    /// natives allocate there (`site_template`, `site_obj_create`, the
    /// array lengths keyed by site) is one template per (root, code
    /// position, kind). ECMA-262 makes a fresh object on every evaluation of
    /// a native step; the abstraction maps the objects one code position
    /// allocates under one root to one abstract object, as a program site's
    /// births are one token per (site, birth context). Sound: it only
    /// merges value sets of objects allocated at the same position.
    /// Sites per (root, code position): a new made call per run no longer
    /// means a new template, a new token, a new run. A call made before the
    /// summaries counts as a program call and keeps its own id.
    /// TERMINATES only with finitely many roots: a root is also a call the
    /// solver pushes itself (a protocol touch, one per (token, protocol);
    /// an accessor group's calls, two per (holder, key, receiver layout); a Proxy
    /// forward; `bound_merged`), so in the precise solve the roots grow
    /// with the tokens and nothing here bounds them: the precise solve ends
    /// at its work and size bounds (`FactsConfig::max_work`, `max_pts`,
    /// set in every configuration). In the finite fallback every root is
    /// its program-text origin (`fallback_origin`, DESIGN WIDEN24 section 2
    /// key 4), a finite set.
    #[track_caller]
    pub(crate) fn solver_call_raw(&mut self, by: CallId, mut cs: CallSite) -> CallId {
        // SHARED-RET: later makers join a made call (`chain_join`,
        // `solver_call_keyed_id`), and its result reaches each joiner's
        // result over an edge out of its own. A maker's result node that is
        // a sink (a protocol call's: the values go back to the runtime only)
        // has no edge out, so it is not the shared call's result: the call
        // gets a result node of its own, which reaches the maker's.
        if self.nodes[cs.ret as usize].sink {
            let ret = self.node_l("made-ret");
            self.nodes[ret as usize].frame = self.nodes[cs.ret as usize].frame;
            self.edge(ret, cs.ret);
            cs.ret = ret;
        }
        let id = self.calls.len() as CallId;
        let root = self.made_root.get(&by).copied().unwrap_or(by);
        if self.sum.ready && cs.site == id {
            let loc = std::panic::Location::caller();
            let prog = self.made_site_root(root);
            cs.site = *self.made_sites.entry((prog, loc)).or_insert(id);
        }
        self.calls.push(cs);
        self.solver_made += 1;
        self.made_root.insert(id, root);
        if let Some(&r) = self.chain_root.get(&by) {
            self.chain_root.insert(id, r);
        }
        if !self.sum.ready && self.diagnostic.is_some() {
            // Dump only: a call made before the summaries counts as a
            // program call (`origin_of` never reads it); the dump still
            // names the source call it was made for.
            self.sum.origin.insert(id, by);
        }
        if self.sum.ready {
            if let Some(o) = self.origin_of(by) {
                self.sum.origin.insert(id, o);
            }
            if let Some(&l) = self.sum.call_lay.get(&by) {
                self.sum.call_lay.insert(id, l);
            }
        }
        id
    }

    /// The program call a maker chain rooted at `r` (`made_root`) runs for:
    /// `r` itself when it is a program call, else the program call `r` was
    /// made at: a call no maker made (a member call of a receiver, a copy,
    /// a protocol touch) is one per token, its site the call it is made
    /// for, so a key on `r` itself would be new per token (FRESHSITE R1:
    /// a new token, a new root, a new site, a new template, a new token).
    /// `CallId::MAX` when the chain reaches no program call. Sites and roots
    /// name earlier calls, so the walk strictly descends and ends.
    fn made_site_root(&self, mut r: CallId) -> CallId {
        loop {
            if self.prog_call(r) {
                return r;
            }
            let Some(c) = self.calls.get(r as usize) else {
                return CallId::MAX;
            };
            if c.site >= r {
                return CallId::MAX;
            }
            r = self.made_root.get(&c.site).copied().unwrap_or(c.site);
        }
    }

    /// Rule R-FRESH-ROOT (DESIGN BIRTH1 section 4, owner 2026-12-07): the
    /// site of call `id` (about to be pushed) that the solver makes for
    /// token `t` with no maker call behind it: a member call of a receiver
    /// (`collections::member_call`, one per (token, key)), a global symbol
    /// accessor's call (one per (token, access)). The call descends from
    /// the program call that birthed `t` (`tok_birth_call`): its site is
    /// the made site of (that call's program root, `made_site_root`; the
    /// solver's code position, `track_caller`), FRESHSITE R1's key. What a
    /// native births at the call (`site_tmpl`) is then one template per
    /// (program root, code position, kind), finite by the program text,
    /// not one per receiver token (workbench: the 32 Event objects an
    /// `on*` setter passes its handler, born at each of 209,018 setter
    /// calls of element tokens). A token no call birthed keys
    /// `CallId::MAX`. Sound as FRESHSITE R1: it only merges the objects one
    /// code position allocates under one root. Before the summaries the
    /// call keeps its own id, as in `solver_call_raw`.
    #[track_caller]
    pub(crate) fn tok_call_site(&mut self, id: CallId, t: Tok) -> CallId {
        if self.freshroot_off || !self.sum.ready {
            return id;
        }
        let loc = std::panic::Location::caller();
        let prog = match self.tok_birth_call(t) {
            Some(b) => {
                let r = self.made_root.get(&b).copied().unwrap_or(b);
                self.made_site_root(r)
            }
            None => CallId::MAX,
        };
        *self.made_sites.entry((prog, loc)).or_insert(id)
    }

    /// The call that birthed token `t`: a builtin object's birth site, else
    /// the call its birth context names (the call itself, or a maker
    /// context's birth site). `None` for a token no call birthed.
    fn tok_birth_call(&self, t: Tok) -> Option<CallId> {
        let TokKind::Obj(tm, c) = self.toks[t as usize] else {
            return None;
        };
        let n = self.calls.len();
        let call = |x: CallId| ((x as usize) < n).then_some(x);
        if let TmplKind::BObj { site, .. } = self.tmpls[tm as usize].kind {
            return call(site);
        }
        call(c).or_else(|| self.made_entry(c).and_then(|(s, _)| call(s)))
    }

    /// The call maker `key` (`MK_*`, with its finite aux: a bound value,
    /// a token, a step) makes for `by`, one per (root of `by`, key, arity):
    /// every solver-made call descends from a program call through
    /// finitely many makers, and a maker reached again under the same root
    /// (a nested bound value, a protocol step of a protocol step, a
    /// builtin re-run per receiver) joins that root's one call instead of
    /// minting a new one: its `this`, arguments and spreads flow into the
    /// existing call's, `target` (the node its callee constraint sits on)
    /// into the existing target, and the existing result into `cs.ret`.
    /// `None`: joined; the caller adds no constraint. So the solver-made
    /// calls are at most roots x keys, a finite set.
    #[track_caller]
    pub(crate) fn solver_call_keyed(
        &mut self,
        by: CallId,
        key: (u8, u32, u32),
        target: Option<NodeId>,
        cs: CallSite,
    ) -> Option<CallId> {
        self.solver_call_keyed_id(by, key, target, cs).ok()
    }

    /// `solver_call_keyed` that also names the root's call a maker joined
    /// (`Err`): a maker whose callee constraint carries a node of its own
    /// besides the callee (`Reflect.construct`'s new target) adds that
    /// constraint, on its own nodes, for the joined call too.
    #[track_caller]
    pub(crate) fn solver_call_keyed_id(
        &mut self,
        by: CallId,
        key: (u8, u32, u32),
        target: Option<NodeId>,
        cs: CallSite,
    ) -> Result<CallId, CallId> {
        let cs = if self.finite_fallback {
            self.finite_call_list(by, cs)
        } else {
            cs
        };
        let root = self.made_root.get(&by).copied().unwrap_or(by);
        // Finite fallback: one made call per (source call, maker, aux,
        // capped arity): a root a direct push minted (a Proxy forward, a
        // protocol touch) is keyed by the program call it descends from.
        let root = if self.finite_fallback {
            self.fallback_origin(root)
        } else {
            root
        };
        let k = (
            root,
            key.0,
            key.1,
            key.2,
            cs.args.len() as u32,
            cs.spread.len() as u32,
            cs.arg_list,
            // A made root can reach the same maker with and without a
            // chain. The latter does not get R-UNSTATED at bind time.
            self.chain_root.contains_key(&by),
        );
        if let Some(&(m, tgt)) = self.solver_keyed.get(&k) {
            let mc = self.calls[m as usize].clone();
            for (&a, &b) in cs.args.iter().zip(mc.args.iter()) {
                self.edge(a, b);
            }
            for (&a, &b) in cs.spread.iter().zip(mc.spread.iter()) {
                self.edge(a, b);
            }
            if let (crate::model::ThisArg::Node(a), crate::model::ThisArg::Node(b)) =
                (&cs.this, &mc.this)
            {
                self.edge(*a, *b);
            }
            if mc.ret != cs.ret {
                self.edge(mc.ret, cs.ret);
            }
            if mc.region != cs.region {
                self.edge(mc.region, cs.region);
            }
            if let (Some(a), Some(b)) = (target, tgt) {
                if a != b {
                    self.edge(a, b);
                }
            }
            return Err(m);
        }
        // The one call is joined by every maker under the root: its own
        // throw node reaches each maker's region (one edge per maker).
        let region = cs.region;
        let raise = self.node_l("solver-call-raise");
        self.edge(raise, region);
        let cs = self.own_call_operands(cs);
        let id = self.solver_call_raw(
            by,
            CallSite {
                region: raise,
                ..cs
            },
        );
        self.solver_keyed.insert(k, (id, target));
        Ok(id)
    }

    /// Finite fallback: a made call keeps at most `A` explicit positions
    /// (`A`: the longest explicit argument list of a program call) and at
    /// most one spread. Its later operands and all of its spreads join one
    /// spread node; the operands are the elements of one list born at the
    /// source site (`site_tmpl_born`, keyed by `fallback_origin`). The call
    /// carries no ordering metadata, so every reader admits each shift
    /// (`CallSite::has_shifted_args`): a value a position or a rest/arguments
    /// suffix can receive in ECMA-262 13.3.8.1 order is still received.
    /// The made-call key (`solver_call_keyed`) then ranges over
    /// `args <= A`, `spread <= 1`, so a bound value rebound by its own
    /// calls (`y = y(f, f)` with `y` bound to `bind`) names no new arity.
    pub(crate) fn finite_call_list(&mut self, by: CallId, mut cs: CallSite) -> CallSite {
        let cap = match self.finite_arity {
            Some(a) => a,
            None => {
                let n = self.sum.n_prog.min(self.calls.len());
                let a = self.calls[..n]
                    .iter()
                    .map(|c| c.args.len())
                    .max()
                    .unwrap_or(0);
                self.finite_arity = Some(a);
                a
            }
        };
        if cs.args.len() <= cap && cs.spread.len() <= 1 {
            return cs;
        }
        let over = cs.args.split_off(cap.min(cs.args.len()));
        let joined = self.node_l("finite-call-list");
        for s in std::mem::take(&mut cs.spread) {
            self.edge(s, joined);
        }
        if !over.is_empty() {
            let list =
                crate::builtins::site_tmpl_born(self, by, "finite argument list", true, false);
            let elements = self.field_any(list);
            for a in over {
                self.edge(a, elements);
            }
            self.add_tok(joined, list);
        }
        cs.arg_list = crate::model::ArgList::Projected;
        cs.spread = vec![joined];
        cs.ordered_spreads.clear();
        cs.spread_pos = None;
        cs.first_arg_fixed = false;
        cs
    }

    /// Is `call` a protocol touch of a token (`Model::implicit`: the
    /// runtime calling a protocol method on a value), not a program site?
    pub(crate) fn protocol_touch(&self, call: CallId) -> bool {
        self.protocol_calls.contains(&call)
            && matches!(
                self.calls[call as usize].this,
                crate::model::ThisArg::Tok(_)
            )
    }

    /// The birth context of an object `call` makes: its program site (one
    /// token per birth site), as made by the object whose method or
    /// constructor instance made the call (`made_ctx`: the store a
    /// container's method makes is that container's), or `BORN` when no
    /// program site is behind it (a protocol touch).
    pub(crate) fn birth_ctx(&mut self, call: CallId) -> CallId {
        if self.finite_fallback {
            return self.fallback_origin(call);
        }
        // A protocol touch the solver runs on a token (`Model::implicit`)
        // has no program site, before the summaries as after: one call per
        // touched token, so a birth per call would make the touch of what
        // it births a new touch, without end (`[a, b].slice()` touched
        // again on each copy).
        if self.protocol_touch(call) {
            return BORN;
        }
        if (call as usize) < self.sum.n_prog || !self.sum.ready {
            return call;
        }
        let Some(site) = self.origin_of(call) else {
            return BORN;
        };
        match self.sum.call_lay.get(&call).copied() {
            Some((l, vc)) => self.made_ctx(site, l, vc),
            None => site,
        }
    }

    /// Rule SINKBIRTH: the birth context of the object `call` returns,
    /// whose contents come from the call operands `need` (bit 0 the
    /// receiver, bit 1 + i argument i; `u32::MAX`: from anything else). An
    /// instance's copy of a call whose result reaches only nodes every run
    /// shares, and whose `need` operands are nodes every run shares
    /// (`SumState::sink_calls`), births it as the template run does (its
    /// program site's context). Every run's copy is then the same
    /// constraints over the same nodes, apart from the birth's token: the
    /// per-run objects are images of one another under exchanging them, so
    /// one token stands for them with the same value sets (DECLS.md).
    /// Every other birth is `birth_ctx`'s.
    pub(crate) fn birth_ctx_result(&mut self, call: CallId, need: u32) -> CallId {
        if self
            .sum
            .sink_calls
            .get(&call)
            .is_some_and(|&ok| need & !ok == 0)
        {
            if let Some(site) = self.origin_of(call).filter(|&s| self.prog_call(s)) {
                return self.birth_ctx(site);
            }
        }
        self.birth_ctx_image(call, need)
    }

    /// The `sink_calls` of the summary of `f` (`s`), read once per summary.
    /// With `free_births` (rule R-RUN-IMAGE).
    pub(super) fn sink_calls_of(
        &mut self,
        f: FnIdx,
        s: &Rc<Summary>,
    ) -> (Rc<Vec<SinkCall>>, Rc<Vec<u8>>) {
        if let Some((k, v, b)) = self.sum.sink_of.get(&f) {
            if Rc::ptr_eq(k, s) {
                return (v.clone(), b.clone());
            }
        }
        let v = Rc::new(sink_calls(s));
        let b = Rc::new(free_births(s));
        self.sum
            .sink_of
            .insert(f, (s.clone(), v.clone(), b.clone()));
        (v, b)
    }

    /// Rule R-RUN-IMAGE: `call` is an instance copy in a per-site run
    /// (`LAY_SITE`) whose operands `need` (bit 0 the receiver, bit 1 + i
    /// argument i; `u32::MAX`: anything else) are the template call's own
    /// nodes: absolute nodes, or outer slots of a run with no closure
    /// context (`fill_instance` maps those to the template's node; a slot
    /// of the run's frame is the run's own node). What the call births from
    /// those operands alone is run-free: every run's object is an image of
    /// the others, born in the run's site-free context (`birth_ctx_image`).
    /// Decided from the summary's operands, so it never changes later.
    pub(crate) fn run_image(&self, call: CallId, need: u32) -> bool {
        if self.runimage_off || need == u32::MAX || !self.sum.ready || self.finite_fallback {
            return false;
        }
        let Some(&(l, _)) = self.sum.call_lay.get(&call) else {
            return false;
        };
        if l & !LAY_MASK != LAY_SITE || self.protocol_touch(call) {
            return false;
        }
        let Some(&t) = self.sum.tmpl_of.get(&call) else {
            return false;
        };
        let (c, o) = (&self.calls[call as usize], &self.calls[t as usize]);
        let same_this = match (&c.this, &o.this) {
            (ThisArg::Node(a), ThisArg::Node(b)) => a == b,
            (ThisArg::Tok(a), ThisArg::Tok(b)) => a == b,
            (ThisArg::Undef, ThisArg::Undef) => true,
            _ => false,
        };
        if need & 1 != 0 && !same_this {
            return false;
        }
        let args = need >> 1;
        if args != 0 && !(c.spread.is_empty() && o.spread.is_empty()) {
            return false;
        }
        (0..31usize)
            .filter(|i| args >> i & 1 != 0)
            .all(|i| c.args.get(i) == o.args.get(i))
    }

    /// The birth context of an object `call` makes from its operands `need`
    /// alone: `birth_ctx`'s, except that a run-free birth of a per-site run
    /// (`run_image`) is born in that run's site-free context: its program
    /// site's, with the run's value chain, one object per birth site.
    pub(crate) fn birth_ctx_image(&mut self, call: CallId, need: u32) -> CallId {
        if self.run_image(call, need) {
            if let Some(site) = self.origin_of(call) {
                let vc = self.sum.call_lay[&call].1;
                return self.made_ctx(site, LAY_NONE, vc);
            }
        }
        self.birth_ctx(call)
    }
}
