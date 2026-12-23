use super::*;

impl Model {
    /// Record what the callee did to a parameter marker.
    #[inline]
    pub(crate) fn mark_use(&mut self, t: Tok, bits: u8) {
        if self.param_marker.is_empty() {
            return;
        }
        // An argument marker's use is a use of each marker it stands for.
        if self.is_arg_marker(t) {
            let mut st = vec![(t, bits)];
            while let Some((x, b)) = st.pop() {
                // Each marker the walk visits is solve work (113-CWL3).
                self.charge_work(1);
                if self.past_work_bound() {
                    return;
                }
                if !self.is_arg_marker(x) {
                    self.mark_use(x, b);
                    continue;
                }
                // A use of what argument marker `p` reaches under one key is
                // recorded on that key's reach marker `x`, the token the use
                // names: a repeated use costs this step alone.
                if let Some(&(p, _)) = self.keyed_parent.get(&x) {
                    let u = self.marker_use.entry(x).or_default();
                    let new = b & !*u;
                    *u |= b;
                    if new != 0 {
                        self.keyed_use(p, new);
                    }
                    continue;
                }
                let u = self.marker_use.entry(x).or_default();
                let new = b & !*u;
                *u |= b;
                if new != 0 {
                    st.extend(self.arg_members[&x].iter().map(|&m| (m, new)));
                }
            }
            return;
        }
        let Some(&(f, i)) = self.param_marker.get(&t) else {
            return;
        };
        // DECISIONS 158: a step's use is a use of its keyed reach marker:
        // the contract publishes uses per key, and the reader applies them
        // to all its argument reaches under that key.
        if self
            .path_parent
            .get(&t)
            .is_some_and(|&(p, _)| self.path_parent.contains_key(&p))
        {
            let r = self.path_root(t);
            self.mark_use(r, bits);
        }
        let u = self.marker_use.entry(t).or_default();
        let new = bits & !*u;
        *u |= bits;
        // An escaped argument is sunk by the contract's consumer, which
        // then reads none of its other uses, results or reached values
        // (gen.rs `stand_in_fn_of`): the marker, and for the argument
        // itself its reach marker, read as ⊤ from now on (DECISIONS 42).
        // A closed function's described parameter keeps its uses: its
        // contract drops the escape (decision 17), and its callers' values
        // are beside the marker, not ⊤.
        let described = self
            .closed_described
            .get(&f)
            .and_then(|d| d.get(i as usize))
            .is_some_and(|&d| d);
        if new & MARK_ESCAPE != 0 {
            if let Some(d) = self.diagnostic.as_mut() {
                let w = d.esc_ctx.last().cloned().unwrap_or_else(|| "other".into());
                let n = d.cause_node;
                d.esc_why.entry(t).or_insert((w, n));
            }
            self.virt_escape(t);
            self.note_inst(t, false);
        }
        if new & MARK_ESCAPE != 0 && !described {
            self.set_marker_top(t, "a marker of another unit's value escapes (its use MARK_ESCAPE, no described contract): it reads as ⊤ from now on (DECISIONS 42)");
            if let Some(&r) = self.marker_reach.get(&t) {
                self.set_marker_top(
                    r,
                    "the reach marker of an escaped argument marker reads as ⊤ (DECISIONS 42)",
                );
            }
            // What it reaches under a key is what unknown code stored
            // there: no ⊤ beside the marker says so (DECISIONS 119). So is
            // each step below it (DECISIONS 158).
            let mut stack = vec![t];
            while let Some(k) = stack.pop() {
                let rs: Vec<Tok> = self
                    .keyed_reach
                    .get(&k)
                    .into_iter()
                    .flatten()
                    .map(|&(_, r)| r)
                    .chain(self.path_steps.get(&k).into_iter().flatten().copied())
                    .filter(|&r| !self.marker_is_top(r))
                    .collect();
                for r in rs {
                    self.set_marker_top(r, "a keyed reach / path step below an escaped marker reads as ⊤ (DECISIONS 119, 158)");
                    stack.push(r);
                }
            }
        }
    }

    /// Parameter marker `t`'s reach marker for named key `a` (design
    /// §18.4): the value of `p.a`, and everything read from it. Its uses
    /// are published per key, so the caller applies them to its argument's
    /// `a` alone, not to everything the argument reaches (its prototype,
    /// its class).
    pub(crate) fn keyed_reach_of(&mut self, t: Tok, a: Atom) -> Tok {
        // DECISIONS 158: a path marker's keyed reach is its step.
        if self.is_path_marker(t) {
            return self.path_step_of(t, Some(a));
        }
        if let Some(&(_, r)) = self
            .keyed_reach
            .get(&t)
            .and_then(|v| v.iter().find(|(k, _)| *k == a))
        {
            return r;
        }
        let TokKind::Obj(tm, _) = self.toks[t as usize] else {
            unreachable!("a marker is an object token")
        };
        let display = format!(
            "{}:reach.{}",
            self.tmpls[tm as usize].display, self.atoms[a as usize]
        );
        let rm = self.marker_template(display);
        let r = self.tok(TokKind::Obj(rm, NO_CTX));
        // What an argument marker reaches is of its family (its field
        // nodes are of the same run).
        let home = self.fam_home(t);
        if home != 0 {
            self.set_fam(r, t, home);
        }
        // A parameter's own keyed reach is a path marker (DECISIONS 158):
        // what is read from it is a step of its own. Any other keyed reach
        // reaches itself under every key.
        let path = self.param_marker.contains_key(&t) && !self.reach_marker.contains(&t);
        if path {
            self.path_parent.insert(r, (t, Some(a)));
        }
        self.reach_marker.insert(r);
        self.keyed_reach.entry(t).or_default().push((a, r));
        // An escaped marker's keyed reach reads as ⊤ too (DECISIONS 119).
        if self.marker_is_top(t) {
            self.set_marker_top(
                r,
                "a new keyed reach of a marker that reads as ⊤ reads as ⊤ (DECISIONS 119)",
            );
        }
        match self.param_marker.get(&t).copied() {
            Some(fi) => {
                self.param_marker.insert(r, fi);
            }
            // An argument marker's keyed reach: its uses are its members'
            // uses under the same key (DECISIONS 44), recorded on this token
            // and settled onto the parameter markers after the solve
            // (`settle_keyed_uses`), not as a token per member.
            None => {
                let w = (r >> 6) as usize;
                if self.arg_bits.len() <= w {
                    self.arg_bits.resize(w + 1, 0);
                }
                self.arg_bits[w] |= 1 << (r & 63);
                self.arg_members.insert(r, Vec::new());
                self.keyed_parent.insert(r, (t, a));
                if self.beside_markers.contains(&t) {
                    self.beside_markers.insert(r);
                }
            }
        }
        // A marker before its field node: that node is of the marker.
        if !path {
            let rany = self.field_any(r);
            self.add_tok(rany, r);
        }
        r
    }

    /// DECISIONS 158: `t` is a parameter's keyed reach marker or a step
    /// below it.
    #[inline]
    pub(crate) fn is_path_marker(&self, t: Tok) -> bool {
        self.path_parent.contains_key(&t)
    }

    /// The keyed reach marker path marker `t` is a step below (itself).
    pub(crate) fn path_root(&self, t: Tok) -> Tok {
        let mut x = t;
        while let Some(&(p, _)) = self.path_parent.get(&x) {
            if !self.path_parent.contains_key(&p) {
                break;
            }
            x = p;
        }
        x
    }

    /// Path marker `t`'s markers and keys from its parameter on.
    pub(crate) fn path_keys(&self, t: Tok) -> Vec<(Tok, Option<Atom>)> {
        let mut v = Vec::new();
        let mut x = t;
        while let Some(&(p, k)) = self.path_parent.get(&x) {
            v.push((x, k));
            x = p;
        }
        v.reverse();
        v
    }

    /// DECISIONS 158: path marker `t`'s step under key `k` (`None`: a
    /// computed key): the values the callee read there, which the reader
    /// finds by walking the same keys on its argument. A key already on
    /// the path folds back to the marker of that earlier step, which then
    /// repeats the keys of the cycle (`x = x.next` in a loop): a path
    /// holds each key once, so a unit's markers are finite, with no depth
    /// cutoff.
    pub(crate) fn path_step_of(&mut self, t: Tok, k: Option<Atom>) -> Tok {
        if let Some(&s) = self.path_step.get(&(t, k)) {
            return s;
        }
        let path = self.path_keys(t);
        let s = match path.iter().position(|&(_, pk)| pk == k) {
            Some(j) => {
                let at = path[j].0;
                let l = self.path_loops.entry(at).or_default();
                for x in path[j + 1..].iter().map(|&(_, pk)| pk).chain([k]) {
                    if !l.contains(&x) {
                        l.push(x);
                    }
                }
                at
            }
            None => {
                let TokKind::Obj(tm, _) = self.toks[t as usize] else {
                    unreachable!("a marker is an object token")
                };
                let key = match k {
                    Some(a) => self.atoms[a as usize].clone(),
                    None => "[]".to_string(),
                };
                let display = format!("{}.{key}", self.tmpls[tm as usize].display);
                let rm = self.marker_template(display);
                let s = self.tok(TokKind::Obj(rm, NO_CTX));
                self.reach_marker.insert(s);
                if let Some(&fi) = self.param_marker.get(&t) {
                    self.param_marker.insert(s, fi);
                }
                self.path_parent.insert(s, (t, k));
                self.path_steps.entry(t).or_default().push(s);
                if self.marker_is_top(t) {
                    self.set_marker_top(
                        s,
                        "a new path step of a marker that reads as ⊤ reads as ⊤ (DECISIONS 158)",
                    );
                }
                s
            }
        };
        self.path_step.insert((t, k), s);
        s
    }

    /// A use `bits` of what argument marker `t` reaches through some named
    /// key (design §18.4). Each marker it stands for takes the bits: a
    /// reach marker as a use of itself (it reaches itself under every key),
    /// an argument marker passes them on, once per bit. A parameter marker
    /// takes nothing here: which keys it was used under is a fact for its
    /// contract alone, settled after the solve (`settle_keyed_uses`). So a
    /// key costs the use that names it, not a walk over every marker the
    /// argument marker stands for.
    pub(crate) fn keyed_use(&mut self, t: Tok, bits: u8) {
        let mut st = vec![(t, bits)];
        while let Some((x, b)) = st.pop() {
            // Each marker the walk visits is solve work (113-CWL3).
            self.charge_work(1);
            if self.past_work_bound() {
                return;
            }
            if self.reach_marker.contains(&x) {
                self.mark_use(x, b);
                continue;
            }
            if !self.is_arg_marker(x) {
                continue;
            }
            let u = self.keyed_any.entry(x).or_default();
            let new = b & !*u;
            *u |= b;
            if new != 0 {
                st.extend(self.arg_members[&x].iter().map(|&m| (m, new)));
            }
        }
    }

    /// The keyed uses of each parameter marker that some argument marker
    /// stands for (design §18.4, DECISIONS 44): the keys every argument
    /// marker standing for it, directly or through other argument markers,
    /// was used under. Read once the model is final, in one pass over the
    /// member graph: the markers of a cycle (a recursion passing its
    /// argument on) stand for each other and have one set of uses, so its
    /// strongly connected components are taken in topological order and
    /// each key set moves along each edge between them once.
    pub(crate) fn settle_keyed_uses(&mut self) {
        self.settle_marker_ops();
        self.keyed_uses.clear();
        // The argument markers a keyed use walks through (`keyed_use`).
        let inner = |s: &Self, x: Tok| s.is_arg_marker(x) && !s.reach_marker.contains(&x);
        let mut ids: Vec<Tok> = self
            .arg_members
            .keys()
            .copied()
            .filter(|&x| inner(self, x))
            .collect();
        ids.sort_unstable();
        let at: FxHashMap<Tok, usize> = ids.iter().enumerate().map(|(i, &t)| (t, i)).collect();
        let n = ids.len();
        let succ: Vec<Vec<usize>> = ids
            .iter()
            .map(|x| {
                self.arg_members[x]
                    .iter()
                    .filter_map(|m| at.get(m).copied())
                    .collect()
            })
            .collect();
        // Tarjan, iterative: a component gets its number after every
        // component it reaches, so descending numbers are topological.
        const NONE: usize = usize::MAX;
        let (mut index, mut low, mut comp) = (vec![NONE; n], vec![0; n], vec![NONE; n]);
        let mut on = vec![false; n];
        let (mut stack, mut next, mut ncomp) = (Vec::new(), 0usize, 0usize);
        for s0 in 0..n {
            if index[s0] != NONE {
                continue;
            }
            let mut frames = vec![(s0, 0usize)];
            index[s0] = next;
            low[s0] = next;
            next += 1;
            stack.push(s0);
            on[s0] = true;
            while let Some(&(v, e)) = frames.last() {
                if let Some(&w) = succ[v].get(e) {
                    frames.last_mut().unwrap().1 += 1;
                    if index[w] == NONE {
                        index[w] = next;
                        low[w] = next;
                        next += 1;
                        stack.push(w);
                        on[w] = true;
                        frames.push((w, 0));
                    } else if on[w] {
                        low[v] = low[v].min(index[w]);
                    }
                    continue;
                }
                frames.pop();
                if let Some(&(u, _)) = frames.last() {
                    low[u] = low[u].min(low[v]);
                }
                if low[v] == index[v] {
                    while let Some(w) = stack.pop() {
                        on[w] = false;
                        comp[w] = ncomp;
                        if w == v {
                            break;
                        }
                    }
                    ncomp += 1;
                }
            }
        }
        let mut members_of: Vec<Vec<usize>> = vec![Vec::new(); ncomp];
        for v in 0..n {
            members_of[comp[v]].push(v);
        }
        let mut acc: Vec<FxHashMap<Atom, u8>> = vec![FxHashMap::default(); ncomp];
        let mut out: FxHashMap<Tok, FxHashMap<Atom, u8>> = FxHashMap::default();
        let merge = |into: &mut FxHashMap<Atom, u8>, from: &FxHashMap<Atom, u8>| {
            for (&a, &b) in from {
                *into.entry(a).or_default() |= b;
            }
        };
        for c in (0..ncomp).rev() {
            let mut set = std::mem::take(&mut acc[c]);
            // Its own uses: what its keyed reach markers were used for.
            for &v in &members_of[c] {
                for &(a, r) in self.keyed_reach.get(&ids[v]).into_iter().flatten() {
                    let u = self.marker_use.get(&r).copied().unwrap_or(0);
                    if u != 0 {
                        *set.entry(a).or_default() |= u;
                    }
                }
            }
            if set.is_empty() {
                continue;
            }
            for &v in &members_of[c] {
                for &m in &self.arg_members[&ids[v]] {
                    match at.get(&m) {
                        Some(&w) if comp[w] != c => merge(&mut acc[comp[w]], &set),
                        Some(_) => {}
                        None if self.param_marker.contains_key(&m)
                            && !self.reach_marker.contains(&m) =>
                        {
                            merge(out.entry(m).or_default(), &set)
                        }
                        None => {}
                    }
                }
            }
        }
        for (p, set) in out {
            let mut v: Vec<(Atom, u8)> = set.into_iter().collect();
            v.sort_unstable();
            self.keyed_uses.insert(p, v);
        }
    }

    #[track_caller]
    pub(crate) fn set_marker_top(&mut self, t: Tok, why: &str) {
        let w = (t >> 6) as usize;
        if self.marker_top.len() <= w {
            self.marker_top.resize(w + 1, 0);
        }
        let fresh = self.marker_top[w] & (1 << (t & 63)) == 0;
        self.marker_top[w] |= 1 << (t & 63);
        if fresh && self.stop_top.is_some() {
            self.top_marker_created(t, why, std::panic::Location::caller());
        }
    }

    /// A marker that reads as ⊤ (DECISIONS 42).
    #[inline]
    pub(crate) fn marker_is_top(&self, t: Tok) -> bool {
        marker_top_bit(&self.marker_top, t)
    }

    /// An escaped value beside ⊤ is that ⊤ (DECISIONS 42's reason, for a
    /// value): unknown code holds it, so its fields are ⊤ and sink what they
    /// get, every function reachable from it runs with ⊤, and its layout is
    /// escaped; a rule on it at a node that holds ⊤ does nothing the rule on
    /// ⊤ does not. Left out there, it never rides ⊤ through the unit. A
    /// marker is decided by `marker_is_top` (its escape may be no sink,
    /// decision 17).
    #[inline]
    pub(crate) fn top_beside(&self, t: Tok) -> bool {
        self.is_escaped(t) && !self.is_marker(t)
    }

    /// A marker that stands for no value of its own (DECISIONS 74): one of
    /// a closed function's described parameter (decision 17), what it
    /// reaches, or an argument marker all of whose members are such
    /// markers (DECISIONS 75), and what that reaches. The callers' values
    /// are the contract's, beside it in every node it reaches (they arrive
    /// together), so it adds no kinds.
    /// DECISIONS 165: a method no unit runs (`Gen::published_args`), once
    /// the solve knows it is a method of a published class
    /// (`published_this`): its parameter markers stand for no value.
    /// DECISIONS 224: so for a function published to a known closed callee
    /// (`callable_pub`), whose runners publish what they pass as a method's
    /// do: a run one's described parameters hold that join beside them.
    pub(crate) fn method_described(&self, f: FnIdx) -> Option<&Vec<bool>> {
        (self.published_this.contains_key(&f) || self.callable_pub.contains(&f))
            .then(|| self.method_described.get(&f))
            .flatten()
    }

    /// DECISIONS 165: a parameter marker of a published method no unit
    /// runs (`method_described`), not of a closed function: nothing is
    /// beside it because nothing calls it, so the calls through it are
    /// still recorded for a unit that will run it (DECISIONS 140): the
    /// assumption narrows what its sites read, never its contract.
    pub(crate) fn unrun_param(&self, t: Tok) -> bool {
        self.param_marker.get(&t).is_some_and(|&(f, i)| {
            i != u32::MAX
                && !self.closed_described.contains_key(&f)
                && !self.method_params.contains_key(&f)
                && self.method_described(f).is_some()
        })
    }

    pub(crate) fn beside_values(&self, t: Tok) -> bool {
        match self.param_marker.get(&t) {
            // A published method's receiver marker whose receivers the
            // running units published (DECISIONS 107): they are beside it.
            Some(&(f, u32::MAX)) if self.this_args.contains_key(&f) => true,
            // A closed function's or a published method's described
            // parameter (decision 13, DECISIONS 165): what the callers
            // pass is beside it.
            Some(&(f, i)) => self
                .closed_described
                .get(&f)
                .or_else(|| self.method_described(f))
                .and_then(|d| d.get(i as usize))
                .is_some_and(|&d| d),
            None => self.beside_markers.contains(&t),
        }
    }

    /// A marker with no values beside it (DECISIONS 119): it stands for
    /// another unit's argument whole, and every emitter reads it as ⊤ with
    /// every primitive kind.
    pub(crate) fn bare_marker(&self, t: Tok) -> bool {
        self.is_marker(t) && !self.beside_values(t)
    }

    /// A marker standing only for parameters whose callers' values are
    /// beside it: a closed function's (decision 13), a published method's
    /// receiver with published receivers (DECISIONS 107) or a described
    /// parameter of a run method (DECISIONS 148). The marker only records
    /// the uses for its contract.
    pub(crate) fn closed_marker(&self, t: Tok) -> bool {
        self.is_marker(t) && self.marker_members(t).iter().all(|&x| self.closed_param(x))
    }

    /// A parameter marker (or its reach) standing for a parameter whose
    /// callers' values are beside it (`closed_marker` for one member). It
    /// asks only `t`'s own parameter, so it settles no member sets, and it
    /// can only turn on during a solve (`published_this` grows): unlike an
    /// argument marker's, whose later members may not be closed.
    pub(crate) fn closed_param(&self, t: Tok) -> bool {
        self.param_marker.get(&t).is_some_and(|&(f, i)| {
            self.closed_params.contains_key(&f)
                || (i == u32::MAX && self.this_args.contains_key(&f))
                || (i != u32::MAX
                    && self
                        .method_described(f)
                        .and_then(|d| d.get(i as usize))
                        .is_some_and(|&d| d))
        })
    }

    /// Node `n` holds no value at all: no token, no primitive kind, and no
    /// marker left out of it (`dropped`, which keeps its marker or ⊤). The
    /// code that reads it never runs in the solved program: a copy of a
    /// site with such a receiver (a summary instance never called, the
    /// original body of a function the transform inlined at every call)
    /// constrains nothing about the site's other copies. A site is a dead
    /// site only when every copy holds nothing (`dead_copies_dropped`).
    #[inline]
    pub(crate) fn holds_nothing(&self, n: NodeId) -> bool {
        let node = &self.nodes[n as usize];
        node.pts.is_empty() && node.prim == 0 && !node.dropped()
    }

    /// The receiver copies of one site (every HIR copy sharing its source
    /// offset, every summary instance's copy) that may run: those holding
    /// something. When none does, the site is dead and every copy is kept,
    /// so the per-copy test still refuses it (`receiver:empty`).
    pub(crate) fn dead_copies_dropped(&self, copies: Vec<NodeId>) -> Vec<NodeId> {
        if copies.iter().all(|&n| self.holds_nothing(n)) {
            return copies;
        }
        copies
            .into_iter()
            .filter(|&n| !self.holds_nothing(n))
            .collect()
    }

    /// A parameter marker or an argument marker (DECISIONS 44).
    #[inline]
    pub(crate) fn is_marker(&self, t: Tok) -> bool {
        self.param_marker.contains_key(&t) || self.is_arg_marker(t)
    }

    #[inline]
    pub(crate) fn is_arg_marker(&self, t: Tok) -> bool {
        marker_top_bit(&self.arg_bits, t)
    }

    /// The parameter markers token `t` stands for: itself, unless it is an
    /// argument marker (DECISIONS 44). What an argument marker reaches under
    /// a key (its keyed reach marker, whose uses are settled per key and
    /// which has no members of its own) is part of what it reaches: it
    /// stands for its reach marker's members.
    ///
    /// Settled once per marker over the member graph's strongly connected
    /// components (a recursion's markers stand for each other and have one
    /// set), each component's set the union of its members' leaves and its
    /// successors' sets, shared by its members: the readers after a solve
    /// ask for the same markers at every site, result and contract.
    /// DECISIONS 242 (contract half): the miss sites met on marker tokens,
    /// per parameter marker each stands for (`marker_members`, read once
    /// the model is final). A reach marker's (`p.x[k]`) are not the
    /// parameter's own.
    pub(crate) fn settle_marker_ops(&mut self) {
        self.param_reads.clear();
        let reads: Vec<(Tok, Vec<Key>)> = self
            .marker_reads
            .iter()
            .map(|(&t, ks)| (t, ks.clone()))
            .collect();
        for (t, ks) in reads {
            for m in self.marker_members(t) {
                if !self.param_marker.contains_key(&m) || self.reach_marker.contains(&m) {
                    continue;
                }
                let v = self.param_reads.entry(m).or_default();
                for &k in &ks {
                    if !v.contains(&k) {
                        v.push(k);
                    }
                }
            }
        }
        self.param_defines.clear();
        let defs: Vec<(Tok, Vec<(Option<Atom>, bool)>)> = self
            .marker_defines
            .iter()
            .map(|(&t, ds)| (t, ds.clone()))
            .collect();
        for (t, ds) in defs {
            for m in self.marker_members(t) {
                if !self.param_marker.contains_key(&m) || self.reach_marker.contains(&m) {
                    continue;
                }
                let v = self.param_defines.entry(m).or_default();
                for &d in &ds {
                    if !v.contains(&d) {
                        v.push(d);
                    }
                }
            }
        }
    }

    pub(crate) fn marker_members(&self, t: Tok) -> Vec<Tok> {
        if !self.is_arg_marker(t) {
            return vec![t];
        }
        if let Some(s) = self.members_settled.borrow().get(&t) {
            return s.to_vec();
        }
        self.settle_members_from(t);
        self.members_settled.borrow()[&t].to_vec()
    }

    /// The successors of argument marker `x` in the member graph: its
    /// members, or for a keyed reach marker its argument marker's reach.
    pub(in super::super) fn member_succ(&self, x: Tok) -> Vec<Tok> {
        if let Some(&(p, _)) = self.keyed_parent.get(&x) {
            return vec![self.marker_reach[&p]];
        }
        self.arg_members.get(&x).cloned().unwrap_or_default()
    }

    /// Tarjan from `root` over the argument markers not settled yet; a
    /// settled marker and a parameter marker are leaves of the walk.
    pub(in super::super) fn settle_members_from(&self, root: Tok) {
        use crate::pts::{FxHashMap, FxHashSet};
        let mut index: FxHashMap<Tok, (u32, u32)> = FxHashMap::default();
        let mut on: FxHashSet<Tok> = FxHashSet::default();
        let mut stack: Vec<Tok> = Vec::new();
        let mut next = 0u32;
        // (marker, its successors, the next successor to visit)
        let mut frames: Vec<(Tok, Vec<Tok>, usize)> = Vec::new();
        let succ = self.member_succ(root);
        index.insert(root, (0, 0));
        next += 1;
        stack.push(root);
        on.insert(root);
        frames.push((root, succ, 0));
        while let Some(frame) = frames.last_mut() {
            let (v, ref ss, ref mut i) = *frame;
            if *i < ss.len() {
                let w = ss[*i];
                *i += 1;
                if !self.is_arg_marker(w) || self.members_settled.borrow().contains_key(&w) {
                    continue;
                }
                match index.get(&w) {
                    None => {
                        index.insert(w, (next, next));
                        next += 1;
                        stack.push(w);
                        on.insert(w);
                        let ws = self.member_succ(w);
                        frames.push((w, ws, 0));
                    }
                    Some(&(wi, _)) if on.contains(&w) => {
                        let e = index.get_mut(&v).unwrap();
                        e.1 = e.1.min(wi);
                    }
                    Some(_) => {}
                }
                continue;
            }
            let (vi, vlow) = index[&v];
            frames.pop();
            if let Some(&(u, _, _)) = frames.last() {
                let e = index.get_mut(&u).unwrap();
                e.1 = e.1.min(vlow);
            }
            if vlow != vi {
                continue;
            }
            // The component is complete: its leaves and its successors'
            // settled sets, one set for every member.
            let mut comp: Vec<Tok> = Vec::new();
            while let Some(w) = stack.pop() {
                on.remove(&w);
                comp.push(w);
                if w == v {
                    break;
                }
            }
            let mut set: Vec<Tok> = Vec::new();
            {
                let settled = self.members_settled.borrow();
                for &w in &comp {
                    for s in self.member_succ(w) {
                        if !self.is_arg_marker(s) {
                            set.push(s);
                        } else if let Some(ss) = settled.get(&s) {
                            set.extend(ss.iter().copied());
                        }
                        // else: a member of this component.
                    }
                }
            }
            set.sort_unstable();
            set.dedup();
            let rc: std::rc::Rc<[Tok]> = set.into();
            let mut settled = self.members_settled.borrow_mut();
            for w in comp {
                settled.insert(w, rc.clone());
            }
        }
    }

    /// Parameter node `n`'s argument marker, with its own reach marker.
    pub(crate) fn arg_marker(&mut self, n: NodeId) -> Tok {
        if let Some(&t) = self.arg_marker_of.get(&n) {
            return t;
        }
        let tm = self.marker_template(format!("args{n}"));
        let t = self.tok(TokKind::Obj(tm, NO_CTX));
        let rm = self.marker_template(format!("args{n}:reach"));
        let r = self.tok(TokKind::Obj(rm, NO_CTX));
        for x in [t, r] {
            let w = (x >> 6) as usize;
            if self.arg_bits.len() <= w {
                self.arg_bits.resize(w + 1, 0);
            }
            self.arg_bits[w] |= 1 << (x & 63);
            self.arg_members.insert(x, Vec::new());
        }
        self.marker_reach.insert(t, r);
        self.arg_reach_base.insert(r, t);
        self.reach_marker.insert(r);
        self.arg_marker_of.insert(n, t);
        self.arg_marker_node.insert(t, n);
        // A relative parameter's marker is the caller's argument at each
        // call's result while it stays in its run (DECISIONS 44 (b)).
        if self.nodes[n as usize].rel() {
            let home = self.nodes[n as usize].frame;
            self.set_fam(t, t, home);
            self.set_fam(r, t, home);
        }
        // It stands for its members alone (DECISIONS 75): beside while it
        // has none, and while each one that links in is beside
        // (`link_marker`). The caller links the arriving markers before
        // the marker reaches any node.
        self.beside_markers.insert(t);
        self.beside_markers.insert(r);
        let any = self.field_any(t);
        self.add_tok(any, r);
        let rany = self.field_any(r);
        self.add_tok(rany, r);
        t
    }

    /// DECISIONS 200: drops the settled member sets of `r` and of every
    /// argument marker whose set includes it (`member_succ` reversed: the
    /// markers `r` is a member of, a keyed reach's holders, an argument
    /// reach's keyed reaches). A settled set is built from its successors'
    /// settled sets, so the settled markers are closed downward: the walk
    /// ends at a marker with no settled set. Clearing every set at each
    /// link made a solve that asks between links (`own_param_members`,
    /// `closed_marker`) settle the whole member graph again each time
    /// (fastify_inject per unit never finished; main 4.6 s).
    pub(in super::super) fn unsettle_up(&mut self, r: Tok) {
        let mut st = vec![r];
        while let Some(y) = st.pop() {
            if self.members_settled.get_mut().remove(&y).is_none() {
                continue;
            }
            st.extend(self.arg_parents.get(&y).into_iter().flatten().copied());
            if let Some(&(p, a)) = self.keyed_parent.get(&y) {
                st.extend(
                    self.arg_keyed_parents
                        .get(&p)
                        .into_iter()
                        .flatten()
                        .filter(|&&(k, _)| k == a)
                        .map(|&(_, q)| q),
                );
            }
            if let Some(&p) = self.arg_reach_base.get(&y) {
                st.extend(
                    self.keyed_reach
                        .get(&p)
                        .into_iter()
                        .flatten()
                        .map(|&(_, kr)| kr),
                );
            }
        }
    }

    /// DECISIONS 231(b): an argument marker standing only for receiver
    /// markers (DECISIONS 59: instances of their classes) is a receiver of
    /// those classes itself: `this.m()` and `this.k` in a body that runs on
    /// it resolve through the classes' chains (`virt_load`). Member `m`
    /// joins `r`: a receiver adds its classes, any other value opens `r`
    /// (every key may be an own key, `virt_own`), so the loads and calls
    /// already made on `r` take its own fields too. The first member decides
    /// whether `r` is a receiver at all; a receiver marker registered after
    /// it joined adds its classes (`register_virt`).
    pub(crate) fn virt_member(&mut self, m: Tok, r: Tok) {
        if self.reach_marker.contains(&r) || self.keyed_parent.contains_key(&r) {
            return;
        }
        self.virt_member_of.entry(m).or_default().push(r);
        let first = self.arg_members.get(&r).is_some_and(|v| v.len() == 1);
        match self.virt_protos.get(&m).cloned() {
            Some(cs) if !self.virt_tok_open.contains(&m) => {
                if first || self.virt_protos.contains_key(&r) {
                    self.register_virt(r, &cs);
                }
            }
            _ => self.open_virt_tok(r),
        }
    }

    /// `r` stands for a value that is not a receiver of its classes
    /// (`virt_member`): so do the argument markers above it.
    pub(crate) fn open_virt_tok(&mut self, r: Tok) {
        let mut st = vec![r];
        while let Some(x) = st.pop() {
            if !self.virt_protos.contains_key(&x) || !self.virt_tok_open.insert(x) {
                continue;
            }
            self.flush_shadowed(Some(x));
            for a in self.virt_tok_keys.get(&x).cloned().unwrap_or_default() {
                if let Some(&n) = self.virt_nodes.get(&(x, a)) {
                    let f = self.field(x, a);
                    self.edge(f, n);
                }
            }
            st.extend(self.virt_member_of.get(&x).cloned().unwrap_or_default());
        }
    }

    /// Argument marker `r` stands for marker `m` too: `m` takes every use
    /// of `r`, and what `m` reaches takes every use of what `r` reaches.
    pub(crate) fn link_marker(&mut self, m: Tok, r: Tok) {
        if m == r || !self.arg_linked.insert((r, m)) {
            return;
        }
        self.arg_members.get_mut(&r).unwrap().push(m);
        self.virt_member(m, r);
        // A new link changes the sets settled for `r` and the markers above
        // it (`marker_members`), no others (DECISIONS 200).
        if !self.members_settled.get_mut().is_empty() {
            self.unsettle_up(r);
        }
        // DECISIONS 193: `r` takes `m`'s readers, and from now on what `m`
        // gains (`replay_marker_links`).
        if self.is_arg_marker(m) {
            match self.keyed_parent.get(&m).copied() {
                Some((p, a)) => self.arg_keyed_parents.entry(p).or_default().push((a, r)),
                None => self.arg_parents.entry(m).or_default().push(r),
            }
        }
        self.marker_links.push((m, r));
        if self.beside_markers.contains(&r) {
            match self.beside_values(m) {
                true if !self.param_marker.contains_key(&m) => {
                    self.beside_up.entry(m).or_default().push(r)
                }
                true => {}
                false => self.leave_beside(r),
            }
        }
        let u = self.marker_use.get(&r).copied().unwrap_or(0);
        if u != 0 {
            self.mark_use(m, u);
        }
        let reach = |s: &Self, x: Tok| s.marker_reach.get(&x).copied().unwrap_or(x);
        let (mr, rr) = (reach(self, m), reach(self, r));
        if (mr, rr) != (m, r) {
            self.link_marker(mr, rr);
        }
        // And per key (§18.4): what `m` reaches through a key takes the
        // uses of what `r` reaches through it so far, as bits (later ones:
        // `keyed_use`; the keys: `settle_keyed_uses`).
        let k = self.keyed_any.get(&r).copied().unwrap_or(0);
        if k != 0 {
            self.keyed_use(m, k);
        }
    }

    /// Argument marker `t` stands for a value of its own now (DECISIONS
    /// 75): so do what it reaches and the argument markers it is a member
    /// of, and each arithmetic result that skipped it takes the object
    /// kinds it would have taken. Beside only ever turns off: monotone.
    pub(crate) fn leave_beside(&mut self, t: Tok) {
        let mut st = vec![t];
        while let Some(x) = st.pop() {
            if !self.beside_markers.remove(&x) {
                continue;
            }
            for (dst, out) in self.beside_arith.remove(&x).unwrap_or_default() {
                self.add_prim(dst, out);
            }
            for wake in self.beside_guard.remove(&x).unwrap_or_default() {
                match wake {
                    GuardWake::Edge(from, dst) => self.edge(from, dst),
                    GuardWake::Rule(n, rule) => self.apply(n, &rule, &[x], 0),
                }
            }
            st.extend(self.beside_up.remove(&x).unwrap_or_default());
            st.extend(self.marker_reach.get(&x).copied());
            if let Some(ks) = self.keyed_reach.get(&x) {
                st.extend(ks.iter().map(|&(_, r)| r));
            }
        }
    }

    pub(in super::super) fn set_fam(&mut self, t: Tok, base: Tok, home: u32) {
        let i = t as usize;
        if self.fam.len() <= i {
            self.fam.resize(i + 1, (0, 0));
        }
        self.fam[i] = (base, home);
    }

    /// The home of token `t`'s argument marker family (+ 1), 0 for any
    /// other token (DECISIONS 44 (b)).
    #[inline]
    pub(crate) fn fam_home(&self, t: Tok) -> u32 {
        self.fam.get(t as usize).map_or(0, |&(_, h)| h)
    }

    /// Marker `t` arriving at node `n` crosses into it as a member of
    /// `n`'s own marker (MRK; DECISIONS 44 for parameters): a marker is a
    /// token only inside its run. A parameter takes every marker; a node
    /// of no run of `t`'s family (another run's node, storage) takes its
    /// family tokens; a result or storage takes the markers of no run
    /// (another node's marker, a contract parameter's). Storage is every
    /// node of no run but an observation node, a sink and a marker's own
    /// field nodes. Inside its run a family token stays itself, so a
    /// result can return it relative to each call (44 (b)).
    #[inline]
    pub(crate) fn crosses(&self, n: NodeId, t: Tok) -> bool {
        let node = &self.nodes[n as usize];
        if node.param() {
            return self.is_marker(t);
        }
        if node.obs || node.sink || node.of_marker() || !self.is_marker(t) {
            return false;
        }
        match self.fam_home(t) {
            0 => node.result() || node.frame == 0,
            h => h != node.frame,
        }
    }

    /// What a load from marker `m` gives (solve.rs `field`): under a named
    /// key its keyed reach marker, under a computed key its reach marker;
    /// a reach marker reaches itself under every key.
    pub(crate) fn marker_load(&mut self, m: Tok, key: Option<Atom>) -> Tok {
        if self.reach_marker.contains(&m) {
            return m;
        }
        match key {
            Some(a) => self.keyed_reach_of(m, a),
            None => self.marker_reach[&m],
        }
    }

    /// What marker `m` reaches under a computed key: its reach marker, or
    /// itself for a reach marker.
    pub(crate) fn reach_of(&self, m: Tok) -> Tok {
        if self.reach_marker.contains(&m) {
            return m;
        }
        self.marker_reach.get(&m).copied().unwrap_or(m)
    }

    /// Token `t` of argument marker `b`'s family, with marker `m` in place
    /// of `b`: `m` itself, what `m` reaches, or what it reaches through the
    /// same key (DECISIONS 44 (b)).
    pub(crate) fn lift(&mut self, m: Tok, b: Tok, t: Tok) -> Tok {
        if t == b {
            return m;
        }
        let key = self.keyed_parent.get(&t).map(|&(_, a)| a);
        self.marker_load(m, key)
    }

    /// The run of `call` (`Node::frame`): the run its result node belongs
    /// to (a call an instance made has its own result slot). A temporary
    /// the solver makes for one call is of that run.
    pub(crate) fn call_run(&self, call: CallId) -> u32 {
        let Some(c) = self.calls.get(call as usize) else {
            return 0;
        };
        // Its operands are nodes of the run that made it.
        let this = match c.this {
            ThisArg::Node(n) => Some(n),
            _ => None,
        };
        std::iter::once(c.ret)
            .chain(this)
            .chain(c.args.iter().copied())
            .filter(|&n| n != NO_NODE)
            .map(|n| self.nodes[n as usize].frame)
            .find(|&f| f != 0)
            .unwrap_or(0)
    }

    /// The tokens of argument marker `b`'s family.
    pub(crate) fn family(&self, b: Tok) -> Vec<Tok> {
        let mut v = vec![b];
        v.extend(self.marker_reach.get(&b).copied());
        v.extend(
            self.keyed_reach
                .get(&b)
                .into_iter()
                .flatten()
                .map(|&(_, r)| r),
        );
        v
    }

    /// Per key of `process` the realm declares as a host array of strings
    /// (`value = dynamic, elements = string`) or as a host object whose own
    /// values are strings (`kind = exotic, values = string`: `env`): the
    /// property's node, holding the one object the runtime makes, its
    /// elements / own values strings.
    pub(crate) fn process_string_arrays(&mut self) -> Vec<(Atom, NodeId, Tok)> {
        let declared: Vec<(&'static str, &'static str, bool)> = self
            .declarations
            .namespace(BuiltinNs::Process, self)
            .map(|s| {
                self.declarations
                    .shape(s)
                    .properties
                    .iter()
                    .filter_map(|p| match (p.strings, p.record) {
                        (Some(d), _) => Some((p.key, d, false)),
                        (None, Some(d)) => Some((p.key, d, true)),
                        (None, None) => None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        declared
            .into_iter()
            .map(|(key, display, record)| {
                let t = match record {
                    true => self.host_string_record(display),
                    false => self.host_string_array(display),
                };
                let n = self.node_l(display);
                self.add_tok(n, t);
                (self.atom(key), n, t)
            })
            .collect()
    }

    /// The property node of the host array of strings namespace `ns`
    /// declares under `key` (a `strings` row: `node:tls` `rootCertificates`
    /// = ref("node:tls.rootCertificates"), `elements = string`): it holds
    /// the one array the runtime makes, its elements strings. One per
    /// declaration, shared by every namespace object referencing it
    /// (`node:tls`, its `default`). `None`: no such row.
    pub(crate) fn namespace_string_array(&mut self, ns: BuiltinNs, key: &str) -> Option<NodeId> {
        let display = self.declarations.namespace(ns, self).and_then(|s| {
            self.declarations
                .shape(s)
                .properties
                .iter()
                .find(|p| p.key == key)
                .and_then(|p| p.strings)
        })?;
        Some(self.declared_string_array(display))
    }

    pub(crate) fn holds_string_array(&self, t: Tok, display: &str) -> bool {
        self.native_shape(t)
            .is_some_and(|shape| shape.properties.iter().any(|p| p.strings == Some(display)))
    }

    pub(crate) fn declared_string_array(&mut self, display: &'static str) -> NodeId {
        if let Some(&(_, n, _)) = self.ns_string_arrays.iter().find(|a| a.0 == display) {
            return n;
        }
        let t = self.host_string_array(display);
        let n = self.node_l(display);
        self.add_tok(n, t);
        self.ns_string_arrays.push((display, n, t));
        // A different alias may already have handed this array to unknown code.
        if let Some(reason) = self
            .escaped
            .iter()
            .find_map(|(&owner, &reason)| self.holds_string_array(owner, display).then_some(reason))
        {
            self.escape(t, reason);
        }
        n
    }

    pub(super) fn host_string_array(&mut self, display: &str) -> Tok {
        self.host_strings(display, "arraybox")
    }

    /// The one host object of a `values = string` declaration
    /// (`process.env`: perry-runtime process/env_misc.rs
    /// `js_process_env_impl`, one per agent): an ordinary object
    /// (`js_object_alloc`: [[Prototype]] %Object.prototype%) whose own
    /// values are strings; a [[Set]] on it stores ToString(v)
    /// (`Model::store_into`, `process_env_set_field` -> `js_setenv`).
    pub(super) fn host_string_record(&mut self, display: &str) -> Tok {
        self.host_strings(display, "stringrecord")
    }

    pub(super) fn host_strings(&mut self, display: &str, what: &'static str) -> Tok {
        let tm = self.tmpls.len() as TmplId;
        self.tmpls.push(Template {
            kind: TmplKind::BObj {
                module: u32::MAX,
                site: u32::MAX - 1,
                what,
            },
            display: display.into(),
            birth_keys: Vec::new(),
            definite: Vec::new(),
            declared: Vec::new(),
            reserved: Vec::new(),
            inert_definite: Vec::new(),
            inert_reads: Vec::new(),
            parent: None,
            ctor: None,
            native_parent: None,
            accessor_keys: Vec::new(),
            has_computed_members: false,
            named_writes: false,
            field_init: None,
            proto_members: Vec::new(),
            parent_value: None,
            parent_links: Vec::new(),
            null_proto: false,
            birth_cut: false,
            chain_miss: false,
            chain_miss_open: false,
            species: None,
            per_evaluation: false,
            static_methods: Vec::new(),
        });
        let t = self.tok(TokKind::Obj(tm, NO_CTX));
        let fa = self.field_any(t);
        self.add_prim(fa, prim::STR);
        t
    }

    /// The object a failed runtime operation throws (`exception::throw_core`:
    /// TypeError, RangeError, SyntaxError, ReferenceError, URIError, the fs
    /// errors): a fresh realm `Error` (family Error, as `new Error()`), one
    /// for every kind. Its own `message`, `stack` and `name` are strings;
    /// an own key the runtime writes on it (`code`, `errno`, `syscall`,
    /// `path`, ...: `set_error_user_prop`) holds a primitive, but one a
    /// producer declares (`feed_core_error_own`): its own properties are
    /// those, so a copy of them reads its fields (`own_props_modelled`).
    ///
    /// One object stands for every such error of the program: their births
    /// are the same runtime code with the same own keys, so the one token
    /// is their join. A token per request made one per solve step that asks
    /// (a captured stack on an unknown target throws one, and a caught one
    /// can be that target again): no finite key, and the solve never ended.
    pub(crate) fn runtime_error(&mut self) -> Tok {
        if let Some(t) = self.runtime_err {
            return t;
        }
        let tm = self.tmpls.len() as TmplId;
        self.tmpls.push(Template {
            kind: TmplKind::BObj {
                module: u32::MAX,
                site: u32::MAX - 2,
                what: "Error",
            },
            display: "runtime:Error".into(),
            birth_keys: Vec::new(),
            definite: Vec::new(),
            declared: Vec::new(),
            reserved: Vec::new(),
            inert_definite: Vec::new(),
            inert_reads: Vec::new(),
            parent: None,
            ctor: None,
            native_parent: None,
            accessor_keys: Vec::new(),
            has_computed_members: false,
            named_writes: false,
            field_init: None,
            proto_members: Vec::new(),
            parent_value: None,
            parent_links: Vec::new(),
            null_proto: false,
            birth_cut: false,
            chain_miss: false,
            chain_miss_open: false,
            species: None,
            per_evaluation: false,
            static_methods: Vec::new(),
        });
        let t = self.tok(TokKind::Obj(tm, NO_CTX));
        for k in ["message", "stack", "name"] {
            let a = self.atom(k);
            let f = self.error_birth_field(t, a);
            self.add_prim(f, prim::STR);
        }
        let fa = self.field_any(t);
        self.add_prim(fa, prim::ALL);
        self.runtime_err = Some(t);
        t
    }

    /// Field `a` of Error `t` as its birth makes it: under rule ENUM-ERROR
    /// (`builtins::enum_error`) a non-enumerable own property (`message`,
    /// `cause`, `errors`: CreateNonEnumerableDataPropertyOrThrow, ECMA-262
    /// 20.5.1.1, 20.5.8.1, 20.5.7.1.1; Node's `stack`), not an enumerable
    /// key a for-in visits (`Node::enum_key`).
    pub(crate) fn error_birth_field(&mut self, t: Tok, a: Atom) -> NodeId {
        match crate::builtins::enum_error() {
            true => self.field_r(t, a),
            false => self.field(t, a),
        }
    }

    /// R-CEOWN: the own properties a runtime producer gives a core error
    /// before it is thrown, beside the primitives of `runtime_error`: each
    /// row of the realm table `CORE_ERROR_OWN`, read from perry-runtime's
    /// source (error.rs `CoreError::with_own_string_array`: module_require.rs
    /// gives a failed `require` of a `createRequire` an enumerable own
    /// `requireStack`, a fresh Array of strings, as Node does). One token per
    /// key stands for that value of every such error, as `runtime_error`
    /// stands for the errors: one Array whose elements are strings (and
    /// what the program stores in it). Sabotage `ceown`: no row is fed.
    pub(crate) fn feed_core_error_own(&mut self, sabotage: bool) {
        let t = self.runtime_error();
        if sabotage {
            return;
        }
        let mut keys: Vec<&'static str> = Vec::new();
        for row in perry_realm_table::CORE_ERROR_OWN {
            if keys.contains(&row.key) {
                continue;
            }
            keys.push(row.key);
            let v = match row.value {
                perry_realm_table::CoreErrorOwnValue::StringArray => {
                    self.host_string_array(&format!("runtime:Error.{}", row.key))
                }
            };
            let a = self.atom(row.key);
            let f = self.field(t, a);
            self.add_tok(f, v);
        }
    }

    pub(in super::super) fn marker_template(&mut self, display: String) -> TmplId {
        let tm = self.tmpls.len() as TmplId;
        self.tmpls.push(Template {
            kind: TmplKind::BObj {
                module: 0,
                site: 0,
                what: "parameter marker",
            },
            display,
            birth_keys: Vec::new(),
            definite: Vec::new(),
            declared: Vec::new(),
            reserved: Vec::new(),
            inert_definite: Vec::new(),
            inert_reads: Vec::new(),
            parent: None,
            ctor: None,
            native_parent: None,
            accessor_keys: Vec::new(),
            has_computed_members: false,
            named_writes: false,
            field_init: None,
            proto_members: Vec::new(),
            parent_value: None,
            parent_links: Vec::new(),
            null_proto: false,
            birth_cut: false,
            chain_miss: false,
            chain_miss_open: false,
            species: None,
            per_evaluation: false,
            static_methods: Vec::new(),
        });
        tm
    }

    /// The marker of parameter `i` of contract function `f`.
    pub(crate) fn param_marker_tok(&mut self, f: FnIdx, i: u32) -> Tok {
        if let Some(&t) = self.marker_of.get(&(f, i)) {
            return t;
        }
        let tm = self.tmpls.len() as TmplId;
        // `u32::MAX`: the receiver of a published method (DECISIONS 57).
        let display = match i {
            u32::MAX => format!("{}:this", self.funcs[f as usize].name),
            _ => format!("{}:param{i}", self.funcs[f as usize].name),
        };
        self.tmpls.push(Template {
            kind: TmplKind::BObj {
                module: 0,
                site: 0,
                what: "parameter marker",
            },
            display,
            birth_keys: Vec::new(),
            definite: Vec::new(),
            declared: Vec::new(),
            reserved: Vec::new(),
            inert_definite: Vec::new(),
            inert_reads: Vec::new(),
            parent: None,
            ctor: None,
            native_parent: None,
            accessor_keys: Vec::new(),
            has_computed_members: false,
            named_writes: false,
            field_init: None,
            proto_members: Vec::new(),
            parent_value: None,
            parent_links: Vec::new(),
            null_proto: false,
            birth_cut: false,
            chain_miss: false,
            chain_miss_open: false,
            species: None,
            per_evaluation: false,
            static_methods: Vec::new(),
        });
        let t = self.tok(TokKind::Obj(tm, NO_CTX));
        // What the argument reaches has its own marker (fields of fields
        // reach it again), so a result can tell the argument itself from
        // values reachable from it (§11.2 "the return").
        let rm = self.tmpls.len() as TmplId;
        let mut reach = self.tmpls[tm as usize].clone();
        reach.display = format!("{}:reach", self.tmpls[tm as usize].display);
        reach.named_writes = false;
        self.tmpls.push(reach);
        let r = self.tok(TokKind::Obj(rm, NO_CTX));
        self.param_marker.insert(t, (f, i));
        self.param_marker.insert(r, (f, i));
        self.reach_marker.insert(r);
        self.marker_reach.insert(t, r);
        self.marker_of.insert((f, i), t);
        // Markers before their field nodes: those nodes are of the marker.
        let any = self.field_any(t);
        self.add_tok(any, r);
        let rany = self.field_any(r);
        self.add_tok(rany, r);
        t
    }
}
