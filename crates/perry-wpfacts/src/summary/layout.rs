//! Object lexical contexts and layouts: the layout key a receiver or
//! birth names, the object it stands for, and the copies an instance makes.
use super::*;

impl Model {
    /// The object lexical context `lay` names (a constructor run or a
    /// method instance of one object), and whether it is a method's.
    fn lay_object(&self, lay: u32) -> Option<(Tok, bool)> {
        let t = (lay & LAY_MASK) as Tok;
        let by_method = match lay & !LAY_MASK {
            LAY_BIRTH => false,
            LAY_TOK => true,
            _ => return None,
        };
        matches!(self.toks.get(t as usize), Some(TokKind::Obj(..))).then_some((t, by_method))
    }

    /// NESTED-SITE-RUN: the site of the per-site run that birthed the
    /// object `lay` names (`lay_object`), through the objects that made it
    /// (`Maker::Obj`); none when a value-keyed or no-context run, or no run,
    /// birthed it.
    pub(super) fn lay_birth_site(&self, lay: u32) -> Option<CallId> {
        let (mut x, _) = self.lay_object(lay)?;
        while let TokKind::Obj(_, c) = self.toks[x as usize] {
            match self.made_entry(self.run_ctx(c))?.1 {
                Maker::Obj(m, _) => x = m,
                Maker::Site(s) => return Some(s),
                Maker::Val | Maker::Run(_) => return None,
            }
        }
        None
    }

    /// The birth context of what `site` births inside lexical context
    /// `lay`: the site alone, or the site as made by the object `lay` names.
    /// If that object, or an object on its maker chain, was itself born at
    /// `site`, the birth is that object's context again (a recursive maker
    /// folds onto its ancestor).
    /// A per-site run (`LAY_SITE`) births per (birth site, site): sites are
    /// the program's call sites, so there are at most births x sites.
    /// A run keyed by a value (`vc`) births per (birth site, maker, chain):
    /// its own context, also where no object makes it (`Maker::Val`).
    pub(crate) fn made_ctx(&mut self, site: CallId, lay: u32, vc: u32) -> CallId {
        if lay & !LAY_MASK == LAY_SITE {
            let run = lay & LAY_MASK;
            let maker = match self.site_object(run).map(|o| (o, self.recursive_maker(o))) {
                Some((o, whole)) if o != whole => Maker::Obj(whole, true),
                _ => Maker::Site(run),
            };
            return self.made_at(site, maker, vc);
        }
        let Some((o, by_method)) = self.lay_object(lay) else {
            if vc != NO_VC {
                return self.made_at(site, Maker::Val, vc);
            }
            return site;
        };
        let mut x = o;
        while let TokKind::Obj(_, c) = self.toks[x as usize] {
            // The walk is solve work: the bound covers a chain that grows.
            self.charge_work(1);
            let c = self.proxy_nt_born(x, c);
            let c = self.run_ctx(c);
            match self.made_entry(c) {
                Some((s, _)) if s == site => return c,
                Some((_, Maker::Obj(m, _))) => x = m,
                // A per-site, value-keyed or no-context run made `x`: no
                // maker object behind it.
                Some((_, Maker::Site(_) | Maker::Val | Maker::Run(_))) => break,
                None if c == site => return c,
                None => break,
            }
        }
        let k = self.recursive_maker(self.maker_key(o, by_method));
        self.made_at(site, Maker::Obj(k, by_method), vc)
    }

    /// The maker context of (birth site, maker, value chain), made on
    /// first use.
    pub(super) fn made_at(&mut self, site: CallId, maker: Maker, vc: u32) -> CallId {
        let key = (site, maker, vc);
        if let Some(&c) = self.sum.made_of.get(&key) {
            return c;
        }
        // WIDEN10: past the work bound (widened) no new maker context: the
        // birth is the site's own context, the allocation-site token
        // `Obj(tm, site)` every context-free birth at `site` already is.
        // It stands for every object a new context would have named (a
        // join: a token is a summary object, never strongly updated), so
        // the births past the switch are at most templates x sites.
        if self.widened {
            return site;
        }
        let c = BORN - 1 - self.sum.made.len() as CallId;
        self.sum.made.push((site, maker));
        self.sum.made_of.insert(key, c);
        c
    }

    /// The maker as a context key: the object itself, except that a
    /// method's receiver which a method made stands for the object that
    /// chain of method calls started from (what a method makes from a
    /// method's result is that origin's, never per the chain of calls).
    fn maker_key(&self, mut o: Tok, by_method: bool) -> Tok {
        if by_method {
            while let TokKind::Obj(_, c) = self.toks[o as usize] {
                match self.made_entry(self.run_ctx(c)) {
                    Some((_, Maker::Obj(m, true))) => o = m,
                    _ => break,
                }
            }
        }
        o
    }

    /// Rule RECURSIVE-BIRTH: a maker that has an object of its own template
    /// on its maker chain stands for the outermost one. A class whose
    /// constructor makes objects of the class (a tree node, decimal.js's
    /// `Decimal`), or whose methods make them through plain functions
    /// (`site_object`), births per (site, outermost whole), one context per
    /// site. Folding only a site already on the chain leaves a context per
    /// ordering of the sites: about e * k! for `k` sites.
    fn recursive_maker(&self, o: Tok) -> Tok {
        let TokKind::Obj(tm, mut c) = self.toks[o as usize] else {
            return o;
        };
        let mut whole = o;
        while let Some((_, maker)) = self.made_entry(self.run_ctx(c)) {
            let up = match maker {
                Maker::Obj(m, _) => Some(m),
                Maker::Site(s) => self.site_object(s),
                Maker::Val | Maker::Run(_) => None,
            };
            let Some(m) = up else { break };
            let TokKind::Obj(t, next) = self.toks[m as usize] else {
                break;
            };
            if t == tm {
                whole = m;
            }
            c = next;
        }
        whole
    }

    /// The object whose method or birth run the per-site run at `site` was
    /// called from, through the plain functions between them; none when the
    /// chain of sites starts at the program.
    fn site_object(&self, mut site: CallId) -> Option<Tok> {
        loop {
            let run = *self.sum.call_inst.get(&site)?;
            let lay = self.sum.insts[run as usize].lay;
            if lay & !LAY_MASK != LAY_SITE {
                return self.lay_object(lay).map(|(o, _)| o);
            }
            site = lay & LAY_MASK;
        }
    }

    /// Rule R-ARGS-FN: the context a run's rest array or `arguments` object
    /// is born in is (the run's birth context, its function value)
    /// (`Maker::Run`, `fill_instance`). As a maker (the receiver of a
    /// method, the object on a maker chain) it stands where every other
    /// birth of that run stands: in the run's birth context, which this
    /// gives. The no-context run's (`BORN`) is its own, as before.
    pub(super) fn run_ctx(&self, c: CallId) -> CallId {
        match self.made_entry(c) {
            Some((s, Maker::Run(_))) if s != BORN => s,
            _ => c,
        }
    }

    /// The (birth site, maker) of maker context `c`, if it is one.
    pub(super) fn made_entry(&self, c: CallId) -> Option<(CallId, Maker)> {
        if c >= BORN {
            return None;
        }
        self.sum.made.get((BORN - 1 - c) as usize).copied()
    }

    /// The lexical context of a method instance for receiver `t`: an
    /// object is its maker key's context (what the method births is that
    /// object's), every other value its layout. A receiver a method made
    /// runs its methods as the object its chain of method calls started
    /// from, as it births as that object's (`maker_key`): every object of
    /// a persistent structure births the same (site, origin) objects, so
    /// one instance per origin holds them all. What a method reads from
    /// its receiver stays per receiver (argument markers, DECISIONS 44).
    /// An argument marker is no object of this unit and births nothing
    /// here: its runs share the context of a call with no receiver
    /// (DECISIONS 201). There is one per node, and a run's closure context
    /// is storage that takes its own marker, so a context per marker made
    /// a new run per run.
    pub(crate) fn recv_lay(&self, t: Tok) -> u32 {
        if marker_top_bit(&self.arg_bits, t) {
            return LAY_NONE;
        }
        match self.toks[t as usize] {
            TokKind::Obj(..) if t <= LAY_MASK => LAY_TOK | self.maker_key(t, true),
            _ => self.layout_of(t),
        }
    }

    /// `f` is part of the birth of object `t`: the constructor or field
    /// initializer of its template or of an ancestor, or the function a
    /// constructor-function template is made from. Such a run binds per
    /// object token (one per birth site), like the birth itself.
    pub(super) fn constructs(&self, f: FnIdx, t: Tok) -> bool {
        let TokKind::Obj(tm, _) = self.toks[t as usize] else {
            return false;
        };
        if self.fn_inst.get(&f) == Some(&tm) {
            return true;
        }
        let mut work = vec![tm];
        let mut seen: Vec<TmplId> = Vec::new();
        while let Some(x) = work.pop() {
            if seen.contains(&x) {
                continue;
            }
            seen.push(x);
            let tx = &self.tmpls[x as usize];
            if tx.ctor == Some(f) || tx.field_init == Some(f) {
                return true;
            }
            work.extend(tx.parent);
            work.extend(tx.parent_links.iter().copied());
        }
        false
    }

    /// The layout of receiver token `t`: its template for an object (every
    /// birth site shares it), the class object or prototype of a template,
    /// the function for a function value (every closure context shares it:
    /// a context is keyed by a layout, so a layout never names a context),
    /// the token itself for every other value (each is one value).
    pub(crate) fn layout_of(&self, t: Tok) -> u32 {
        match self.toks[t as usize] {
            TokKind::Obj(tm, _) => (1 << 28) | tm,
            TokKind::ClassObj(tm) => (2 << 28) | tm,
            TokKind::Proto(tm) => (3 << 28) | tm,
            TokKind::Func(f, _) => (7 << 28) | f,
            _ => (4 << 28) | t,
        }
    }

    /// Every (shared node, this instance's copy of it) pair of instance
    /// `inst`'s fresh slots (`Inst::fresh`).
    pub(crate) fn inst_copies(&self, inst: u32, mut f: impl FnMut(NodeId, NodeId)) {
        let it = &self.sum.insts[inst as usize];
        if it.fresh == NO_NODE {
            return;
        }
        let origs = self.sum.of[&it.f].fresh_slots();
        for (orig, copy) in origs.zip(it.fresh..) {
            f(orig, copy);
        }
    }

    /// The element nodes of the array literal `a` that `call` takes
    /// (`Model::arr_lit_elems`), in the frame of `call`: a copy a summary
    /// instance made reads its literal's elements in that instance. `None`:
    /// `a` is no literal, or an element is an outer slot (read through the
    /// context).
    pub(crate) fn lit_elems_at(&self, call: CallId, a: NodeId) -> Option<Vec<NodeId>> {
        if let Some(v) = self.arr_lit_elems.get(&a) {
            return Some(v.clone());
        }
        let fr = self.nodes[a as usize].frame;
        if fr == 0 {
            return None;
        }
        let t = *self.sum.tmpl_of.get(&call)?;
        let ta = *self.calls[t as usize].args.first()?;
        let els = self.arr_lit_elems.get(&ta)?.clone();
        let inst = fr - 1;
        let f = self.sum.insts.get(inst as usize)?.f;
        let s = self.sum.of.get(&f)?;
        let mut copy = std::collections::HashMap::new();
        self.inst_copies(inst, |o, c| {
            copy.insert(o, c);
        });
        if copy.get(&ta) != Some(&a) {
            return None;
        }
        els.iter()
            .map(|e| match copy.get(e) {
                Some(&c) => Some(c),
                None if s.orig.contains(e) => None,
                None => Some(*e),
            })
            .collect()
    }
}
