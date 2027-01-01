//! Instance binding: the run a call of a summarized function takes, keyed
//! by layout, value chain and text site, and the instance that run binds.
use super::*;

/// The nested-site runs a solve makes before a function is held to its share
/// (`Model::nested_runs_left`): this many, or `NESTED_PER_FN` per summary.
const NESTED_FREE: usize = 1024;
const NESTED_PER_FN: usize = 4;
/// The nested-site runs a function may have past that.
const NESTED_SHARE: u32 = 16;

impl Model {
    pub(crate) fn summarized(&self, f: FnIdx) -> bool {
        self.sum.of.contains_key(&f)
    }

    /// The instance for key, made on first use.
    pub(super) fn instance(&mut self, key: (u8, u32, Tok)) -> u32 {
        self.instance_v(key, RunVal::Any)
    }

    /// The run of `key` whose called parameter holds `val` alone
    /// (`RunVal::Any`: the run every other call shares).
    fn instance_v(&mut self, key: (u8, u32, Tok), val: RunVal) -> u32 {
        let vkey = (key.0, key.1, key.2, val);
        if let Some(&i) = self.sum.inst_key.get(&vkey) {
            return i;
        }
        let TokKind::Func(f, ctx) = self.toks[key.2 as usize] else {
            unreachable!("instance of a non-function token")
        };
        self.activate(f, "instance");
        let s = self.sum.of[&f].clone();
        let inst = self.sum.insts.len() as u32;
        // An instance is solve work: the work bound covers instances too.
        self.charge_work(s.nslots as u64 + 1);
        // Outer slots are the context's nodes (the enclosing instance's);
        // a token without a context observes through the shared nodes.
        let mut outer_at = vec![u32::MAX; s.nslots as usize];
        for (j, &sl) in s.outer.iter().enumerate() {
            outer_at[sl as usize] = j as u32;
        }
        let fresh = self.nodes.len() as NodeId;
        let base: Vec<NodeId> = (0..s.nslots)
            .map(|i| match outer_at[i as usize] {
                u32::MAX => {
                    let n = self.node_named("inst", || format!("inst{inst}.{i}"));
                    // A fresh slot holds one run's values.
                    self.nodes[n as usize].frame = inst + 1;
                    // R-GATE-RANGE: an instance of a gate relay is one.
                    let o = s.orig[i as usize];
                    if o != NO_NODE && self.nodes[o as usize].relay() {
                        self.nodes[n as usize].set_relay(true);
                    }
                    if let Some(d) = &mut self.diagnostic {
                        d.inst_orig.insert(n, s.orig[i as usize]);
                    }
                    if let Some(p) = &mut self.prov {
                        p.why_copy_sel(n, s.orig[i as usize]);
                    }
                    n
                }
                _ if ctx == NO_CTX => s.orig[i as usize],
                j => self.sum.ctx_nodes[ctx as usize][j as usize],
            })
            .collect();
        // R-DV-READONLY (`dv_watch`): an instance's copy of a watched
        // `.buffer` read node belongs to the same watch, so the copy's
        // construct registers its DataView births with it.
        if !self.dv_buf_reads.is_empty() {
            for (j, o) in s.orig.iter().enumerate() {
                if let Some(&id) = self.dv_buf_reads.get(o) {
                    self.dv_buf_reads.insert(base[j], id);
                }
            }
        }
        // A for-in body's run for one key (FVA 4.3b): its copy of the key
        // variable holds that key.
        if key.0 == 6 {
            for (j, o) in s.orig.iter().enumerate() {
                if self.for_in_key_vars.contains(o)
                    && self.nodes[base[j] as usize].frame == inst + 1
                {
                    self.key_nodes.insert(base[j], key.1);
                }
            }
        }
        let tr = |x: NodeId| {
            if is_slot(x) {
                base[(x & !SLOT) as usize]
            } else {
                x
            }
        };
        let this = tr(s.this);
        let ret = tr(s.ret);
        if ret != NO_NODE && self.nodes[ret as usize].frame == inst + 1 {
            self.nodes[ret as usize].set_result(true);
        }
        for &p in &s.params {
            if is_slot(p) {
                let n = &mut self.nodes[tr(p) as usize];
                n.set_param(true);
            }
        }
        let lay = match key.0 {
            0 | 7 => LAY_SITE | key.1,
            // The template site alone, never the handed-down function
            // value: a closure's token is its maker run's lexical context
            // (`closure_tok`), so the runs of one site make one token
            // whatever value keys them, and the value keys no new token.
            9 => LAY_SITE | self.sum.shared_ctx[key.1 as usize].0,
            5 => LAY_BIRTH | key.1,
            // R-PLAIN-RUN-CTX: the plain-call run `(1, LAY_NONE, ft)` of a
            // function with a `this` slot stands in the lexical context of
            // its function value, as an arrow's does (the arms below): the
            // environment of a call has F.[[Environment]] as its outer one
            // whatever F.[[ThisMode]] is (ECMA-262 10.2.1.1 step 7,
            // 9.1.2.4), so what two closures of one declaration create is
            // each closure's own. Not where that context is a method
            // instance of an object (`LAY_TOK`): that lay says `this` is
            // the object, which holds for an arrow (10.2.1.2: lexical
            // `this`) and not for this run, whose `this` is undefined; and
            // a receiver made under it stands for that object
            // (`maker_key`), so the callbacks a method makes would run the
            // methods of everything they create as one run. There the run
            // keeps LAY_NONE.
            //
            // R-GEN-STEP-CTX: the step closure of a generator is its own
            // receiver, a function value, which names no maker. Its body
            // stands in the call that made the generator (`gen_step_lay`).
            1 if this != NO_NODE
                && let Some(l) = self.gen_step_lay(f, ctx) =>
            {
                l
            }
            1 if this != NO_NODE
                && (key.1 != LAY_NONE
                    || (ctx != NO_CTX
                        && self.sum.ctx_lay[ctx as usize] & !LAY_MASK == LAY_TOK)) =>
            {
                key.1
            }
            8 if this != NO_NODE => self.sum.trap_ctx[key.1 as usize].0,
            2 if this != NO_NODE => self.layout_of(TOP),
            _ if ctx == NO_CTX => LAY_NONE,
            _ => self.sum.ctx_lay[ctx as usize],
        };
        // A run keyed by a string value (rules M1 and M3: `Summary::switch`)
        // is its own lexical context: the chain of the closure context it
        // runs in, plus its value. A run of a called parameter's function
        // value keeps the context it runs in.
        let pvc = match ctx {
            NO_CTX => NO_VC,
            c => self.sum.ctx_vc[c as usize],
        };
        // A loop body's run for one key (kind 6, FVA 4.3b) is keyed by that
        // key's String as such a run is: what it births and the closures it
        // makes (a wrapper capturing `p[k]`) are that key's.
        let vc = match val {
            v if v != RunVal::Any
                && (s.switch.is_some() || s.numkey.is_some())
                && s.called.is_none() =>
            {
                self.vc_of(pvc, f, v)
            }
            _ if key.0 == 6 => self.vc_of(pvc, f, RunVal::Atom(key.1)),
            _ => pvc,
        };
        self.sum.insts.push(Inst {
            f,
            tok: key.2,
            lay,
            params: s.params.iter().map(|&p| tr(p)).collect(),
            ret,
            own: s.own.iter().map(|&l| tr(l)).collect(),
            this,
            rest: tr(s.rest),
            fresh: if (self.nodes.len() as NodeId) > fresh {
                fresh
            } else {
                NO_NODE
            },
            vc,
            val,
            hands: match key.0 {
                1 if key.1 == LAY_NONE => Some(key.2),
                9 => self.sum.shared_ctx[key.1 as usize].1,
                _ => None,
            },
        });
        self.sum.inst_key.insert(vkey, inst);
        if key.0 == 0 && self.sum.site_fns.insert((key.1, f)) && key.1 as usize >= self.sum.n_prog {
            self.sum.nested_total += 1;
            *self.sum.nested_runs.entry(f).or_default() += 1;
        }
        if matches!(key.0, 0 | 7) && self.funcs[f as usize].gen_step() {
            self.sum.step_sites.insert(key.1);
        }
        if matches!(key.0, 0 | 5 | 6 | 7 | 8) || (key.0 == 1 && key.1 != LAY_NONE) {
            self.sum.site_run.insert(inst);
        }
        self.sum.pending.push((inst, base));
        inst
    }

    /// Rule REQLIT: the run key of the Number `i` (an array index): a
    /// solver spelling, so no String constant's run is the same run.
    pub(super) fn num_run_val(&mut self, i: u32) -> u32 {
        self.atom(&format!("\u{1}numrun\u{1}{i}"))
    }

    /// Rule REQLIT: the Number a run of `f` keyed `val` is the run of
    /// (`num_run_val`): only a run keyed by an atom is one.
    pub(crate) fn num_run_of(&self, val: RunVal) -> Option<u32> {
        let RunVal::Atom(x) = val else {
            return None;
        };
        self.atoms[x as usize]
            .strip_prefix("\u{1}numrun\u{1}")
            .and_then(|x| x.parse().ok())
    }

    /// The value chain `parent` extended by the run of `f` keyed `val`.
    fn vc_of(&mut self, parent: u32, f: FnIdx, val: RunVal) -> u32 {
        let k = (parent, f, val);
        if let Some(&v) = self.sum.vctx_of.get(&k) {
            return v;
        }
        let v = self.sum.vctx.len() as u32;
        self.sum.vctx.push(k);
        self.sum.vctx_of.insert(k, v);
        v
    }

    /// Rule PXGET: the kind-8 context of receiver context `lay` and key
    /// shape `sh`, made on first use.
    fn trap_ctx(&mut self, lay: u32, sh: u32) -> u32 {
        if let Some(&c) = self.sum.trap_ctx_of.get(&(lay, sh)) {
            return c;
        }
        let c = self.sum.trap_ctx.len() as u32;
        self.sum.trap_ctx.push((lay, sh));
        self.sum.trap_ctx_of.insert((lay, sh), c);
        c
    }

    /// Rules SHARED-SITE-RUN and SHARED-SITE-FN: the kind-9 context of
    /// template site `site` and handed-down function value `by`, made on
    /// first use.
    pub(crate) fn shared_ctx(&mut self, site: CallId, by: Option<Tok>) -> u32 {
        if let Some(&c) = self.sum.shared_ctx_of.get(&(site, by)) {
            return c;
        }
        let c = self.sum.shared_ctx.len() as u32;
        self.sum.shared_ctx.push((site, by));
        self.sum.shared_ctx_of.insert((site, by), c);
        c
    }

    /// A call an instance made at a call its summary expanded `f` into:
    /// the instance already holds `f`'s effect.
    fn composed_away(&self, call: CallId, f: FnIdx) -> bool {
        self.sum.composed.contains(&(call, f))
    }

    /// Bind `call` (or no call: `NO_NODE`) to summarized `ft` for receiver
    /// `x` (or the receiver primitives `prim`): the instance of the
    /// receiver (`recv_lay`: the object's maker key, else its layout) gets the
    /// receiver, and the call's arguments and result once per (call,
    /// instance).
    pub(crate) fn bind_layout(&mut self, call: CallId, ft: Tok, x: Option<Tok>, prim: u16) {
        let pc = self.prov_call;
        if self.prov.is_some() {
            // `NO_NODE` (no call) wraps to 0, no call.
            self.prov_call = call.wrapping_add(1);
        }
        self.bind_layout_bound(call, ft, x, prim);
        self.prov_call = pc;
    }

    pub(crate) fn bind_layout_bound(&mut self, call: CallId, ft: Tok, x: Option<Tok>, prim: u16) {
        self.bind_layout_run(call, ft, x, prim, true);
    }

    /// `bind_layout_bound`; `by_val`: the call may run the run of its
    /// called parameter's one function value (`called_val`).
    pub(crate) fn bind_layout_run(
        &mut self,
        call: CallId,
        ft: Tok,
        x: Option<Tok>,
        prim: u16,
        by_val: bool,
    ) {
        let f = self.tok_fn(ft);
        if call != NO_NODE && self.composed_away(call, f) {
            return;
        }
        // The work bound is looked at where it decides: work charged since
        // the last check (inside a fill or a replay) counts here, and this
        // one answer governs the whole binding (key, by-value, M1).
        if self.past_work_bound() {
            return;
        }
        let lay = match x {
            Some(t) if self.has_this_term(f) => self.recv_lay(t),
            _ => LAY_NONE,
        };
        let key = match x {
            // Rule C: a closure maker's runs are per call site; so are those
            // of a function with a rest parameter no receiver lays out (E2).
            _ if call != NO_NODE && (self.closure_maker(f, x) || self.rest_per_site(f, lay)) => {
                (7, self.text_site(call), ft)
            }
            _ if let Some(site) = self.site_of_call(call) => (0, site, ft),
            _ if let Some((kind, site)) = self.nested_site(call, ft) => match kind {
                9 => (9, self.shared_ctx(site, None), ft),
                _ => (kind, site, ft),
            },
            Some(t) if self.constructs(f, t) => (5, t, ft),
            // Rule PXGET: a trap call passed the key of one access runs
            // the run of its key shape (10.5.8 step 8: the trap gets that
            // access's P, never another access's).
            _ if let Some(&sh) = self.sum.trap_shape.get(&call) => (8, self.trap_ctx(lay, sh), ft),
            _ if lay == LAY_NONE
                && let Some((site, by)) = self.shared_run_site(call) =>
            {
                (9, self.shared_ctx(site, by), ft)
            }
            _ => (1, lay, ft),
        };
        // A function that only calls a parameter runs once per function
        // value a call passes there alone; checked again once the
        // worklist is empty (`settle_val_runs`).
        let val = match by_val {
            true => self.called_val(call, f),
            false => RunVal::Any,
        };
        // Rule R-KEY-RUN: any other run keeps its key and, beside a constant,
        // the whole argument.
        let whole = by_val && self.key_param(f).is_some() && !self.takes_key_object(key);
        let val = match val {
            RunVal::Layout(_) | RunVal::Prim(_) if whole => RunVal::Any,
            v => v,
        };
        // Its argument holds nothing yet: the run is chosen once the
        // worklist is empty (`settle_val_runs`).
        if val == RunVal::Any && by_val && self.called_pending(call, f) {
            self.val_runs.push((call, ft, x, prim, RunVal::Any));
            return;
        }
        if val != RunVal::Any {
            self.val_runs.push((call, ft, x, prim, val));
        }
        // Rule M1: an argument that holds only string constants runs the
        // run of each one (the clauses a value it holds selects, none other).
        let vals = match val == RunVal::Any && by_val && !whole {
            true => self.switch_vals(call, f),
            false => Vec::new(),
        };
        if vals.is_empty() {
            self.bind_instance(call, key, val, x, prim);
        }
        for v in vals {
            self.val_runs.push((call, ft, x, prim, v));
            self.bind_instance(call, key, v, x, prim);
        }
    }

    /// The program-text site of `call` (rules C and E2: one run per call
    /// site): a program call is its own; an instance's copy of a body's
    /// call is that body's call (`tmpl_of`); a solver-made call (a native
    /// model's call: `apply`, `call`, a callback) is the site of the call
    /// its chain of solver-made calls started at (`made_root`). Never the
    /// id of a call the solve minted: that id is new per level of a
    /// recursion (a wrapper that calls the function it replaced through
    /// `f.apply(this, arguments)` reaches itself), so a key holding it
    /// names a new run per level, without end.
    fn text_site(&self, call: CallId) -> CallId {
        let root = self.made_root.get(&call).copied().unwrap_or(call);
        self.sum.tmpl_of.get(&root).copied().unwrap_or(root)
    }

    fn bind_instance(
        &mut self,
        call: CallId,
        key: (u8, u32, Tok),
        val: RunVal,
        x: Option<Tok>,
        prim: u16,
    ) {
        let inst = self.instance_v(key, val);
        let it = self.sum.insts[inst as usize].this;
        if it != NO_NODE {
            if let Some(t) = x {
                self.add_tok(it, t);
            }
            if prim != 0 {
                self.add_prim(it, prim);
            }
        }
        if call != NO_NODE && self.sum.bound.insert((call, inst)) {
            self.wire_args(call, inst);
        }
    }

    /// Rule C: `f` has no `this` term (or no receiver) and returns a closure
    /// over its own frame: each run has its own environment (the cells the
    /// closure captures, and what the run births into them), so the runs of
    /// distinct call sites are distinct instances (key kind 7). The runs of
    /// one site share one (a loop making memos merges them); a site inside
    /// an instance is its template, so instances never multiply instances.
    /// The program site whose kind-0 run `call` is: a plain call at a
    /// program site outside every summary (`site_calls`), or a call the
    /// solver made for a call at such a site (a native method's callback, a
    /// bound target): the site's own call of that function would be one run
    /// per site, and so is this one.
    /// Rule NESTED-SITE-RUN: a plain call an instance made (a copy of a
    /// template, `tmpl_of`) inside a run that is its caller's own context
    /// (`site_run`) is a site of that run: its key is the copy itself, one
    /// per (template site, caller run), and the caller run's key is its own
    /// site, so a run is keyed by the chain of sites from a program site.
    /// A callee whose function is already on that chain (recursion, mutual
    /// recursion), through any closure of it, folds onto the site of its
    /// occurrence there: the callee's run at that site has a superset of
    /// executions. A closure run (a for-in body's run for one key, a
    /// callback) stands at its maker's site (`Inst::lay`), so the runs at a
    /// walked site (`site_fns`), the maker's among them, are on the chain
    /// too; walking the runs alone skipped the maker, and a recursion through
    /// a for-in body made a new site per level without end (vscode-textmate
    /// `cloneObj`). A run keyed by an object (a method's run for one
    /// receiver, a constructor's run for one birth: `Inst::lay` names the
    /// object) stands likewise at the site of the run that birthed that
    /// object (`lay_birth_site`): walking stopped there, and a recursion
    /// through a callback a timer calls with the Timer it births as `this`
    /// (undici `timers.js`: `onTick` -> `refreshTimeout` ->
    /// `setTimeout(onTick)`) made a new site, a new Timer and a new receiver
    /// run per level without end. A run keyed by any other receiver (a function
    /// value: the object of an async generator is its step closure) has no site
    /// of its own and stands at the site its closure was made at
    /// (`SumState::ctx_lay`): the walk stopped there too, and a step that
    /// resumes itself made a new site per run, the generator objects the step
    /// makes were new closures there, and each of those was a new run: without
    /// end for a generator that delegates to itself. The chain holds each function at most once, so the runs
    /// are at most the acyclic call paths, times the closures of the
    /// callee at a site; `nested_runs_left` bounds them. (Folding by token
    /// alone let a recursion that reaches every closure of one function run
    /// each permutation of them: three.js `WebGLShadowMap` `renderObject`,
    /// 16 closures.) A call in the shared run (no site, no object) is its
    /// template's site (`shared_run_site`).
    fn nested_site(&self, call: CallId, ft: Tok) -> Option<(u8, CallId)> {
        if call == NO_NODE || (call as usize) < self.sum.n_prog {
            return None;
        }
        let t = *self.sum.tmpl_of.get(&call)?;
        if !self.sum.site_tmpls.contains(&t) {
            return None;
        }
        let mut cur = *self.sum.call_inst.get(&call)?;
        if !self.sum.site_run.contains(&cur) {
            return None;
        }
        let f = self.tok_fn(ft);
        loop {
            let it = &self.sum.insts[cur as usize];
            let made = match self.toks[it.tok as usize] {
                TokKind::Func(_, c) if c != NO_CTX => self.sum.ctx_lay[c as usize],
                _ => LAY_NONE,
            };
            let Some(site) = self.lay_site(it.lay).or_else(|| self.lay_site(made)) else {
                break;
            };
            if it.f == f || self.sum.site_fns.contains(&(site, f)) {
                return Some((0, site));
            }
            if (site as usize) < self.sum.n_prog {
                break;
            }
            match self.sum.call_inst.get(&site) {
                Some(&p) => cur = p,
                None => break,
            }
        }
        // A call that has its own run keeps it: it may bind again.
        match self.sum.site_fns.contains(&(call, f)) || self.nested_runs_left(f) {
            true => Some((0, call)),
            false => Some((9, t)),
        }
    }

    /// Rule R-GEN-STEP-CTX: the lexical context of a run of `f`, the step
    /// closure of a generator, made in closure context `ctx`. A generator
    /// object runs its body in the execution context of the call that made it
    /// (ECMA-262 27.5.3.2 GeneratorStart, 27.6.3.2 AsyncGeneratorStart:
    /// `next` resumes that context), so what the body creates belongs to that
    /// call, as what an arrow creates does. The step's run is kind 1 on the
    /// layout of its function, which is no maker: without the rule the calls
    /// of one generator function birth the same objects.
    ///
    /// Where a method call on an object made the generator (`LAY_TOK`), the
    /// step births as that object's construction does (`LAY_BIRTH`): per
    /// (birth site, object), but each result stays its own receiver
    /// (`maker_key`), so the methods of two objects the body creates are not
    /// one run.
    ///
    /// Recursion: a generator that a generator's body asked for or whose
    /// receiver one created (`yield* walk(child)`, `in_step`) keeps its
    /// function's layout, as without the rule: a context for it would be one
    /// per site and level of a delegation, each holding what every other one
    /// yields. So does a generator whose body holds a `yield*`
    /// (`FuncInfo::gen_reyields`): it hands on what its delegates yield, so
    /// over a tree of objects each object's context would hold everything
    /// below it. So the contexts are at most the call sites and objects
    /// outside every generator body. The runs are not keyed by this context
    /// (the key keeps the function's layout), so there are as many as
    /// without the rule, and `nested_site` walks the same chain: a context
    /// this gives is the one the step's closure was made in.
    fn gen_step_lay(&mut self, f: FnIdx, ctx: CallId) -> Option<u32> {
        if self.gen_step_off || ctx == NO_CTX || !self.funcs[f as usize].gen_step() {
            return None;
        }
        let made = self.sum.ctx_lay[ctx as usize];
        if made & !LAY_MASK != LAY_SITE && self.lay_object(made).is_none() {
            // It names no call and no object: the function's own.
            return None;
        }
        if !self.gen_step_deep && (self.funcs[f as usize].gen_reyields || self.in_step(made)) {
            return None;
        }
        Some(match made & !LAY_MASK == LAY_TOK {
            true => LAY_BIRTH | (made & LAY_MASK),
            false => made,
        })
    }

    /// Does the call or object `lay` names come from the body of a
    /// generator: its site is in the text of one, or so is that of a run or
    /// an object that led to it? A site that runs a step (`next()`) names the
    /// step's own run: a call summarized into the body has no site of its
    /// own there (`SumState::step_sites`).
    fn in_step(&mut self, mut lay: u32) -> bool {
        loop {
            // The walk is solve work.
            self.charge_work(1);
            let (owner, up) = if lay & !LAY_MASK == LAY_SITE {
                let site = lay & LAY_MASK;
                if self.sum.step_sites.contains(&site) {
                    return true;
                }
                let up = self.sum.call_inst.get(&site);
                (
                    self.call_place.get(&self.text_site(site)).map(|p| p.0),
                    up.map(|&run| self.sum.insts[run as usize].lay),
                )
            } else {
                let Some((o, _)) = self.lay_object(lay) else {
                    return false;
                };
                let TokKind::Obj(tm, c) = self.toks[o as usize] else {
                    return false;
                };
                let c = self.run_ctx(c);
                let (site, up) = match self.made_entry(c) {
                    Some((s, Maker::Site(r))) => (s, Some(LAY_SITE | r)),
                    Some((s, Maker::Obj(m, _))) => (s, Some(LAY_BIRTH | m)),
                    Some((s, _)) => (s, None),
                    None => (c, None),
                };
                let owner = self.tmpl_fn.get(&tm).copied();
                (
                    owner.or_else(|| self.call_place.get(&self.text_site(site)).map(|p| p.0)),
                    up,
                )
            };
            if owner.is_some_and(|f| self.funcs[f as usize].gen_step()) {
                return true;
            }
            match up {
                Some(l) => lay = l,
                None => return false,
            }
        }
    }

    /// The site lexical context `lay` stands at (NESTED-SITE-RUN): its own, or
    /// that of the run which birthed the object it names.
    fn lay_site(&self, lay: u32) -> Option<CallId> {
        match lay & !LAY_MASK {
            LAY_SITE => Some(lay & LAY_MASK),
            _ => self.lay_birth_site(lay),
        }
    }

    /// May a nested site run `f` in a run of its own (NESTED-SITE-RUN)? The
    /// acyclic call paths are exponential in the call graph's depth (lodash:
    /// 100,000 runs of 176 functions, and growing), so once the runs pass a
    /// bound linear in the program, a function that has its share runs once
    /// per site of the text instead, as below a shared run (SHARED-SITE-RUN).
    /// Sound: that run gets every such caller's arguments.
    fn nested_runs_left(&self, f: FnIdx) -> bool {
        self.sum.nested_total < NESTED_FREE.max(NESTED_PER_FN * self.sum.of.len())
            || self.sum.nested_runs.get(&f).copied().unwrap_or(0) < NESTED_SHARE
    }

    /// Rule SHARED-SITE-RUN: a plain call an instance made (a copy of a
    /// template, `tmpl_of`) inside a run that is no context of its own (no
    /// site, no object: a function's shared run, as a callback a builtin
    /// calls from inside an instance runs, and the runs below it) runs the
    /// callee's run for the call's template (kind 9), one per site of the
    /// program text. The shared run is the function's one body for every
    /// call no site keys, as the body of a function without a summary is,
    /// and that body's calls run per site; before this rule the shared
    /// run's calls all ran the callee's shared run, so a literal one site
    /// stores into an escaped object was the literal every other such site
    /// reads (perry-web css/layout.ts `b.margin = edges(..)` and the edge
    /// reads of `layoutInline`). A kind-9 run is no site run: its own plain
    /// calls are kind-9 runs of their templates again, so no chain grows
    /// below it.
    ///
    /// Rule SHARED-SITE-FN: the run is also keyed by the function value
    /// that keys the caller's run (`Inst::hands`). The shared run of a
    /// closure is one run per function value (kind 1, `LAY_NONE`, token):
    /// two closures of one function text, each with its own environment,
    /// are two runs, and both make the call at one template. Keyed by the
    /// template alone the callee ran once for both, so a callee that
    /// returns its argument (three.js `assignNode` -> `nodeObject`, nested
    /// in the maker of every node proxy) returned to each closure what
    /// every closure passed. A call runs the body with that call's
    /// arguments and returns that run's value (ECMA-262 10.2.1.1,
    /// 10.2.1.4); every execution of the callee from the site happens
    /// inside an execution of one caller run, so the runs per (site,
    /// caller value) partition them and each still gets every argument its
    /// pair passes. A kind-9 caller hands the value its own key holds on,
    /// never its own token, so a chain of helpers stays split and the key
    /// holds one value however deep the chain is: the runs are at most
    /// templates x function tokens x function tokens. No token is made
    /// by the value: a kind-9 run's lexical context is its template site
    /// (`instance_v`), so the closures the runs of one site make are one
    /// token, as before this rule, and a function that returns a closure
    /// of itself through a helper folds as it did.
    fn shared_run_site(&self, call: CallId) -> Option<(CallId, Option<Tok>)> {
        if call == NO_NODE || (call as usize) < self.sum.n_prog {
            return None;
        }
        let t = *self.sum.tmpl_of.get(&call)?;
        if !self.sum.site_tmpls.contains(&t) {
            return None;
        }
        let cur = *self.sum.call_inst.get(&call)?;
        (!self.sum.site_run.contains(&cur)).then(|| (t, self.sum.insts[cur as usize].hands))
    }

    fn site_of_call(&self, call: CallId) -> Option<CallId> {
        if self.sum.site_calls.contains(&call) {
            return Some(call);
        }
        let o = *self.sum.origin.get(&call)?;
        ((o as usize) < self.sum.n_prog && !self.sum.templates.contains(&o)).then_some(o)
    }
}
