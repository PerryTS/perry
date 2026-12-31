use super::*;

impl Model {
    /// Rule R-KEY-OBJECT: the [[Get]] of "valueOf" ToPropertyKey makes on
    /// `t` once its `toString` may be no function, once per object.
    pub(crate) fn objkey_probe_value_of(&mut self, t: Tok) {
        if !self.objkey_value_of.insert(t) {
            return;
        }
        let recv = self.node_l("objtag-recv");
        let key = Key::Named(self.atom("valueOf"));
        let dst = self.node_l("objtag-read");
        self.cons(
            dst,
            Cons::ObjTagProbe {
                t,
                key: 2 | crate::model::OBJKEY_PROBE,
            },
        );
        self.cons(
            recv,
            Cons::Load {
                key,
                dst,
                region: self.read_region(),
            },
        );
        self.add_tok(recv, t);
    }

    /// Is `f` %Object.prototype.<name>%?
    pub(crate) fn object_proto_native(&self, f: Tok, name: &str) -> bool {
        self.proto_native(f, "Object", name)
    }

    /// Is `f` %<ctor>.prototype.<name>%?
    pub(crate) fn proto_native(&self, f: Tok, ctor: &str, name: &str) -> bool {
        let want = format!("{ctor}.prototype.{name}");
        match self.toks[f as usize] {
            TokKind::BuiltinFn(Native::Member { identity, .. }) => identity == want,
            TokKind::Builtin(ns) => crate::builtins::ns_by_name(&want) == Some(ns),
            _ => false,
        }
    }

    /// Rule R-KEY-OBJECT, ECMA-262 7.1.19 ToPropertyKey -> 7.1.1
    /// ToPrimitive( key, string ) -> 7.1.1.1 OrdinaryToPrimitive ->
    /// 20.1.3.6 Object.prototype.toString: a key value that is an ordinary
    /// object (`object_tag_chain_of`: program class instance, literal,
    /// `new f()`, `Object.create(p)`, chain of program prototypes ending at
    /// %Object.prototype%) with no `@@toPrimitive` on its chain, whose
    /// [[Get]] of "toString" gives %Object.prototype.toString% and nothing
    /// else, and with no `@@toStringTag`, is the one property name
    /// "[object Object]". With hint string `toString` is called first and
    /// the intrinsic returns a String, so `valueOf` is never read.
    ///
    /// The tokens of `toks` that are such objects leave the key the rule
    /// `c` of key node `n` sees; `c` runs on the key node's side node as
    /// well, which holds that String constant. The returned tokens are the
    /// rest (⊤, arrays, functions, builtin and host objects,
    /// Proxies, escaped or relinked objects, objects with one of the three
    /// members): the key they were before. When an object stops being
    /// such an object (a probe sees another member, it or a link of its
    /// chain escapes), the side node gets the object itself, where `c`
    /// treats it as that general key (monotone: the name stays, the
    /// general key is added). A (key node, object) pair the side node
    /// answers for stays there. `PERRY_FACTS_SABOTAGE=keyobject`: off.
    pub(crate) fn key_objects(
        &mut self,
        n: NodeId,
        c: &Cons,
        toks: crate::solve::Tokens<'_>,
    ) -> Vec<Tok> {
        let mut rest = Vec::new();
        // Every rule of `n` is applied to each object of `n`, so a rule of
        // a key node that has a side node is the side node's as well.
        let mut routed = self.objkey_routed(n);
        let whole = toks.len() == self.nodes[n as usize].pts.len();
        let (mut general, mut open) = (None, Vec::new());
        for &t in toks {
            if self.objkey_done.contains(&(n, t)) {
                routed = true;
                continue;
            }
            if self.objkey_never(t) {
                general = Some(t);
                rest.push(t);
                continue;
            }
            match self.object_tag_chain_of(t, true) {
                Some(chain) => {
                    let k = match self.objkey_node.get(&n) {
                        Some(&k) => k,
                        None => {
                            let k = self.node_l("objkey");
                            self.nodes[k as usize].frame = self.nodes[n as usize].frame;
                            self.objkey_node.insert(n, k);
                            k
                        }
                    };
                    self.objkey_done.insert((n, t));
                    self.objtag_probe_of(t, true);
                    // `(n, t)` is done once, `k` is `n`'s alone and a chain
                    // names an object once: no list holds the pair yet.
                    // One registration per link, counted as work (R-WORK).
                    self.charge_step(chain.len() as u64);
                    for c in chain {
                        self.objkey_watch.entry(c).or_default().push((k, t));
                    }
                    let name = self.atom("[object Object]");
                    let strs = self.str_set(&[name]);
                    self.add_s(k, &[], prim::STR, strs);
                    // A probe that ran at once may have opened `t`.
                    if self.objkey_open.contains(&t) {
                        self.add_tok(k, t);
                    }
                    routed = true;
                }
                None => {
                    open.push(t);
                    rest.push(t);
                }
            }
        }
        if whole {
            let set = self.nodes[n as usize].pts.set_id();
            self.objkey_memo.insert(
                n,
                crate::model::ObjKeyMemo {
                    len: toks.len() as u32,
                    set,
                    general,
                    open,
                },
            );
        }
        if routed {
            let k = self.objkey_node[&n];
            self.cons(k, *c);
        }
        rest
    }

    /// Key node `n` has a side node (rule R-KEY-OBJECT).
    pub(crate) fn objkey_routed(&self, n: NodeId) -> bool {
        !matches!(self.key_replay_sabotage, 1 | 3) && self.objkey_node.contains_key(&n)
    }

    /// `t` is never the side node's key object (`object_tag_chain_of` with
    /// `key` is `None` for it from now on): ⊤, no ordinary
    /// program object, or itself escaped, hardened, relinked or opened.
    /// Each of these only ever becomes true.
    pub(crate) fn objkey_never(&self, t: Tok) -> bool {
        if t == TOP {
            return true;
        }
        let ordinary = match self.toks[t as usize] {
            TokKind::Obj(tm, _) => matches!(
                self.tmpls[tm as usize].kind,
                TmplKind::Class { .. }
                    | TmplKind::Lit { .. }
                    | TmplKind::FnInst { .. }
                    | TmplKind::ObjCreate { .. }
            ),
            _ => false,
        };
        !ordinary
            || self.is_escaped(t)
            || self.hard.contains_key(&t)
            || self.super_relink.contains(&t)
            || self.objkey_open.contains(&t)
    }
    /// Rule KEY-REPLAY (ECMA-262 7.1.19 ToPropertyKey): the replay of a
    /// computed read's key rule (`Cons::IdxKey`) on key node `n`. The rule
    /// reads of its key objects only whether there is one that may be any
    /// key (`apply_idx_key`: every use of the tokens is "none or some"),
    /// and R-KEY-OBJECT (`key_objects`) takes the others to the side node,
    /// a pair (key node, object) once and for good. So a replay on a set
    /// that was looked at whole needs one object that is surely any key
    /// (`objkey_never`), the objects whose chain decided so far (looked at
    /// again, as before), and the side node; the objects of the side node
    /// are not walked again. A key node whose set changed since is replayed
    /// in full. `PERRY_FACTS_SABOTAGE=keyreplay`: every replay in full.
    pub(crate) fn key_replay_memo(&mut self, n: NodeId, c: &Cons, toks: &mut Vec<Tok>) -> bool {
        if self.key_replay_sabotage == 1
            || !matches!(c, Cons::IdxKey { .. })
            || !c.converts_key_at(n)
            || self.key_object_sabotage
            || self.to_prim_ret_nodes.contains(&n)
        {
            return false;
        }
        let pts = &self.nodes[n as usize].pts;
        let Some(m) = self.objkey_memo.get(&n) else {
            return false;
        };
        let same = m.len as usize == pts.len() && m.set == pts.set_id();
        if !same && self.key_replay_sabotage != 5 {
            return false;
        }
        if self.key_replay_sabotage != 2 {
            toks.extend(m.general);
        }
        if self.key_replay_sabotage != 4 {
            toks.extend_from_slice(&m.open);
        }
        toks.sort_unstable();
        self.key_replays += 1;
        true
    }

    /// Rule R-KEY-OBJECT: ToPropertyKey of object `t` may be any key: every
    /// side node that took "[object Object]" for a key object whose chain
    /// holds `t` gets that key object, the general key.
    pub(crate) fn objkey_widen(&mut self, t: Tok) {
        if self.define_key_sabotage == 5 {
            return;
        }
        if !self.objkey_open.insert(t) {
            return;
        }
        for (k, o) in self.objkey_watch.remove(&t).unwrap_or_default() {
            self.add_tok(k, o);
        }
    }

    /// ToString of object `t` may be any string: every String node that
    /// took its "[object Object]" is any string.
    pub(crate) fn objtag_widen(&mut self, t: Tok) {
        if !self.objtag_open.insert(t) {
            return;
        }
        for d in self.objtag_watch.remove(&t).unwrap_or_default() {
            self.add_s(d, &[], prim::STR, STRS_ALL);
        }
    }

    pub(super) fn excl_parts(&mut self, n: NodeId) -> Option<(Arc<[Part]>, bool)> {
        let (p, toks, strs, rg) = {
            let x = &self.nodes[n as usize];
            (x.prim, x.pts.to_sorted(), x.strs, x.range())
        };
        let mut out = Vec::new();
        // Rule NUM-TEXT, ECMA-262 6.1.6.1.20 Number::toString(x, 10): the
        // text is "NaN", "Infinity", "-Infinity" or digits with `-`, `.`,
        // `e` and `+`; for an integer of magnitude below 10^21 digits and
        // `-` alone. The interval (`range::Iv`, every Number an integer,
        // never NaN or an infinity) within ±2^53 says the latter.
        // 6.1.6.2.14 BigInt::toString: digits and `-`.
        if p & prim::NUM != 0 {
            let int = !rg.is_empty() && rg.lo >= -(1i64 << 53) && rg.hi <= 1i64 << 53;
            let chars = if int {
                INT_TEXT_CHARS
            } else if !self.nodes[n as usize].frac() {
                INT_NAN_TEXT_CHARS
            } else {
                NUM_TEXT_CHARS
            };
            out.push(Err((!ascii_mask(chars), Txt::Lit(""))));
        }
        if p & prim::BIGINT != 0 {
            out.push(Err((!ascii_mask(INT_TEXT_CHARS), Txt::Lit(""))));
        }
        let mut gated = false;
        // A large set's own parts are read only when the memo has no result
        // for it: it has one only for a set with parts (`None` below).
        let large = p & prim::STR != 0
            && strs >= STRS_SET0
            && self.strs_class(strs) & SET_SPAN == 0
            && self.str_atoms(strs).len() > PLUS_PREFIXES_K;
        let known = large && self.sum_memo.parts.contains_key(&strs);
        let before = out.len();
        if p & prim::STR != 0 && !known {
            if strs < STRS_SET0 {
                return None;
            }
            self.set_parts(strs, &mut out)?;
        }
        let after = out.len();
        for (bit, text) in [
            (prim::UNDEF, "undefined"),
            (prim::NULL, "null"),
            (prim::TRUE, "true"),
            (prim::FALSE, "false"),
        ] {
            if p & bit != 0 {
                out.push(Ok(Txt::Lit(text)));
            }
        }
        // Rule OBJECT-TO-STRING: an ordinary object whose ToPrimitive
        // reaches only %Object.prototype.toString% is "[object Object]"
        // (`object_tag_chain`); a builtin function its NativeFunction text.
        let (mut native, mut plain) = (false, false);
        for t in toks {
            if let Some(chain) = self
                .objtag_sink
                .and_then(|d| self.object_tag_chain(t).map(|c| (d, c)))
            {
                let (d, chain) = chain;
                self.objtag_probe(t);
                for c in chain {
                    let w = self.objtag_watch.entry(c).or_default();
                    if !w.contains(&d) {
                        w.push(d);
                    }
                }
                plain = true;
            } else if self.native_fn_text(t, false) {
                native = true;
            } else {
                return None;
            }
        }
        if native {
            out.push(Err((0, Txt::Lit(NATIVE_CODE_TAIL))));
            gated = true;
        }
        if plain {
            out.push(Ok(Txt::Lit("[object Object]")));
        }
        // A part whose strings another part all holds adds no string: `c`
        // is in `X·s` when `c` ends with `s` and its head holds no character
        // of E, `X1·s1` in `X2·s2` when `s1` is `h s2`, E1 holds E2 and `h`
        // holds no character of E2. Dropping it keeps the
        // same set of strings (equal parts: the first stays), so rule M8
        // sees one part where the strings are one entry's.
        let key = large.then(|| (out[..before].to_vec(), out[after..].to_vec()));
        if let Some((head, tail)) = &key {
            if let Some((_, _, ps)) = self
                .sum_memo
                .parts
                .get(&strs)
                .and_then(|v| v.iter().find(|x| x.0 == *head && x.1 == *tail))
            {
                return Some((ps.clone(), gated));
            }
            if known {
                out.truncate(before);
                self.set_parts(strs, &mut out)?;
                out.extend_from_slice(tail);
            }
        }
        let keep = canonical_keep(
            &out.iter()
                .map(|&p| match p {
                    Ok(t) => Ok(self.txt(t)),
                    Err((e, t)) => Err((e, self.txt(t))),
                })
                .collect::<Vec<_>>(),
        );
        let out: Arc<[Part]> = out
            .into_iter()
            .zip(keep)
            .filter_map(|(part, keep)| keep.then_some(part))
            .collect();
        // Kept only where it is much smaller than the set it is made of.
        if let Some((head, tail)) = key
            && out.len() * 8 <= self.str_atoms(strs).len()
        {
            let of = self.sum_memo.parts.entry(strs).or_default();
            of.push((head, tail, out.clone()));
        }
        Some((out, gated))
    }

    /// Appends the parts of the values of `strs` (`excl_parts`; `None`: one
    /// may be any string).
    pub(super) fn set_parts(&mut self, strs: StrSet, out: &mut Vec<Part>) -> Option<()> {
        for a in self.flat_atoms(strs) {
            match self
                .atom_excl(a)
                .or_else(|| self.atom_suffix(a).map(|s| (0, s)))
            {
                Some((e, s)) => out.push(Err((e, self.txt_in(a, s)))),
                None if self.atom_is_mark(a) => return None,
                None => out.push(Ok(self.txt_of(a))),
            }
        }
        Some(())
    }

    /// `excl_parts` with its texts spelled out.
    #[cfg(test)]
    pub(super) fn excl_parts_text(&mut self, n: NodeId) -> Option<(Vec<StringPart>, bool)> {
        let (parts, gated) = self.excl_parts(n)?;
        let parts = parts
            .iter()
            .map(|&p| match p {
                Ok(t) => Ok(self.txt(t).to_string()),
                Err((e, t)) => Err((e, self.txt(t).to_string())),
            })
            .collect();
        Some((parts, gated))
    }

    /// Rule M8, ECMA-262 13.15.3 (two Strings give their concatenation):
    /// with an exclusion entry on either side and only constants and
    /// exclusion entries on both, `X·s + t` is `X·(s t)`; `c + X·s` is
    /// `(c X)·s`, whose head holds no character of E that `c` lacks;
    /// `X1·s1 + X2·s2` is `(X1 s1 X2)·s2`, whose head holds no character
    /// excluded on both sides and absent from `s1`; `X·s + t` of a left
    /// operand with more values is `(X s)·t` likewise. Exact for the first,
    /// a superset for the others. Suffixes grow only from a left entry
    /// with an empty suffix or from the left operand's one value (a node
    /// holds one value alone during one stretch at most, sets only grow),
    /// so loops end; two constants are rule M5's, a pair of constants
    /// beside exclusion entries `c·t`.
    pub(super) fn excl_plus(&mut self, l: NodeId, r: NodeId) -> Option<(StrSet, bool)> {
        let (lp, lg) = self.excl_parts(l)?;
        let (rp, rg) = self.excl_parts(r)?;
        self.charge_step(lp.len() as u64 * rp.len() as u64);
        // An operand holding a set a rule made of several strings (rule
        // M5b, below).
        let many_run = |m: &Self, n: NodeId| {
            let x = &m.nodes[n as usize];
            x.strs & STRS_RUN != 0 && (m.str_atoms(x.strs).len() > 1 || m.strs_has_span(x.strs))
        };
        let join = many_run(self, l) || many_run(self, r);
        if lp.iter().chain(rp.iter()).all(|p| p.is_ok()) {
            // Rule OBJECT-TO-STRING: constants beside an object's
            // "[object Object]" (`excl_parts`) are the concatenations of
            // the texts; constants alone are rule M3's (`plus_const`).
            if !lp
                .iter()
                .chain(rp.iter())
                .any(|&p| p.is_ok_and(|c| self.txt(c) == "[object Object]"))
            {
                return None;
            }
            // Under rule M5b's bound too: a sum beside its own earlier
            // results (`m = {}; m = m + " u"` in a loop) would spell one
            // longer text every round. Such a sum takes the entries below.
            if !join {
                let mut out = Vec::new();
                for a in lp.iter() {
                    for b in rp.iter() {
                        if let (&Ok(c), &Ok(t)) = (a, b) {
                            let k = format!("{}{}", self.txt(c), self.txt(t));
                            out.push(self.atom(&k));
                        }
                    }
                }
                out.sort_unstable();
                out.dedup();
                return Some((self.str_set(&out), lg || rg));
            }
        }
        // Rule M5b's bound on rule M8: beside an operand holding a set a
        // rule made (`STRS_RUN`) of several strings, the entries of one
        // suffix are one entry whose excluded set is what all of them
        // exclude (a superset: each entry's strings are that entry's). A
        // product of two exclusion entries mints the mask
        // `e1 & e2 & !mask(s1)`, so products of many entries mint ever more
        // masks (the suffix argument above bounds suffixes, not masks), and
        // a `+` beside its own earlier results would mint more every round.
        // Joined, the mask of a suffix only shrinks from round to round, so
        // loops end.
        let alone = lp.len() == 1;
        let mut out = Vec::new();
        for &a in lp.iter() {
            for &b in rp.iter() {
                let k = match (a, b) {
                    (Err((e, s)), Ok(t)) if self.txt(s).is_empty() || alone => {
                        excl_key(e, &format!("{}{}", self.txt(s), self.txt(t)))
                    }
                    (Err((e, s)), Ok(t)) => excl_key(e & !ascii_mask(self.txt(s)), self.txt(t)),
                    (Ok(c), Err((e, s))) => excl_key(e & !ascii_mask(self.txt(c)), self.txt(s)),
                    (Err((e1, s1)), Err((e2, s2))) => {
                        excl_key(e1 & e2 & !ascii_mask(self.txt(s1)), self.txt(s2))
                    }
                    // Two constants beside exclusion entries: `c t` is
                    // `c·t`, whose head `c` holds no character it lacks (a
                    // suffix only from a right constant, so loops end).
                    (Ok(c), Ok(t)) => excl_key(!ascii_mask(self.txt(c)), self.txt(t)),
                };
                out.push(self.atom(&k?));
            }
        }
        if join {
            let mut by_suffix: std::collections::BTreeMap<String, u128> = Default::default();
            for &a in &out {
                let (e, s) = self
                    .atom_excl(a)
                    .or_else(|| self.atom_suffix(a).map(|s| (0, s)))?;
                *by_suffix.entry(s.to_string()).or_insert(e) &= e;
            }
            out.clear();
            for (s, e) in by_suffix {
                out.push(self.excl_atom(e, &s)?);
            }
        }
        out.sort_unstable();
        out.dedup();
        Some((self.str_set(&out), lg || rg))
    }

    /// Is `t` an object of the RegExp family (a literal's or a
    /// constructor's)?
    pub(in super::super) fn is_regexp_tok(&self, t: Tok) -> bool {
        t != TOP
            && matches!(self.toks[t as usize], TokKind::Obj(tm, _)
                if matches!(self.tmpls[tm as usize].kind, TmplKind::BObj { what: "RegExp", .. }))
    }

    /// Is `t` a native Error (a runtime ErrorHeader: `builtins::error_tok`,
    /// `Gen::error_obj`, `Model::runtime_error`)? A subclass instance, a
    /// Proxy and ⊤ are not.
    pub(in super::super) fn native_error_tok(&self, t: Tok) -> bool {
        t != TOP
            && matches!(self.toks[t as usize], TokKind::Obj(tm, _)
                if matches!(self.tmpls[tm as usize].kind, TmplKind::BObj { what: "Error", .. }))
    }

    /// Rule M9, ECMA-262 22.2.6.11 RegExp.prototype[@@replace] with a
    /// global regex `t` whose pattern is one class (or character) C and a
    /// String replacement `r` with no `$` (GetSubstitution is `r` itself)
    /// and no ASCII character of C: every match is one C character, and
    /// each one is replaced, so the result holds no ASCII character of C
    /// (an exclusion entry). Only while no unknown code exists and nothing
    /// writes what @@replace reads (`REGEXP_REPLACE_READS`) on
    /// RegExp.prototype or `t`; else any string. `None` while an operand
    /// holds no value yet.
    pub(crate) fn class_replace_strs(&mut self, t: Tok, repl: NodeId) -> Option<StrSet> {
        let empty = |m: &Self, n: NodeId| {
            let x = &m.nodes[n as usize];
            x.prim == 0 && x.pts.is_empty()
        };
        if empty(self, repl) {
            return None;
        }
        if self.unseen_builtin_writer() {
            return Some(STRS_TOP);
        }
        let lit = match self.toks[t as usize] {
            TokKind::Obj(tm, _) => self.regexp_class_of.get(&tm).copied(),
            _ => None,
        };
        let mask = match (lit, self.regexp_ctor_args.get(&t).copied()) {
            (Some(mk), _) => mk,
            (None, Some((p, f))) => {
                if empty(self, p) || empty(self, f) {
                    return None;
                }
                let (Some(pa), Some(fa)) = (self.one_str_const(p), self.one_str_const(f)) else {
                    return Some(STRS_TOP);
                };
                let (ps, fs) = (
                    self.atoms[pa as usize].clone(),
                    self.atoms[fa as usize].clone(),
                );
                match crate::builtins::regex_tail::global_class(&ps, &fs) {
                    Some(mk) => mk,
                    None => return Some(STRS_TOP),
                }
            }
            _ => return Some(STRS_TOP),
        };
        let np = crate::builtins::native_proto(self, "RegExp");
        for key in crate::builtins::string_methods::REGEXP_REPLACE_READS {
            let a = self.atom(key);
            let f = self.field(t, a);
            if crate::builtins::native_written(self, np, a) || !empty(self, f) {
                return Some(STRS_TOP);
            }
        }
        let Some(r) = self
            .one_str_const(repl)
            .map(|a| self.atoms[a as usize].clone())
        else {
            return Some(STRS_TOP);
        };
        if r.contains('$') || ascii_mask(&r) & mask != 0 {
            return Some(STRS_TOP);
        }
        match self.excl_atom(mask, "") {
            Some(a) => Some(self.str_set(&[a])),
            None => Some(STRS_TOP),
        }
    }

    /// Rule M4, ECMA-262 13.15.3: when the right operand `r` holds only
    /// Strings, each a non-empty constant or a known suffix, `l + r` is
    /// ToString(l) followed by one of them: it ends with it.
    pub(super) fn suffix_strs(&mut self, r: NodeId) -> Option<StrSet> {
        let node = &self.nodes[r as usize];
        if node.prim != prim::STR || !node.pts.is_empty() || node.strs < STRS_SET0 {
            return None;
        }
        let mut out = Vec::new();
        for a in self.str_atoms(node.strs).to_vec() {
            if let Some(sp) = self.atom_span(a) {
                // R-SUBSTR-SPAN: "ends with m" for every member m is the
                // union, per end t, of "ends with" the shortest member
                // ending at t (a longer one ending there ends with it);
                // an empty member is no suffix (as a "" constant).
                if sp.may_empty() {
                    return None;
                }
                for (f, t) in self.span_shortest_by_end(&sp) {
                    let c = self.span_text(&sp, f, t).to_string();
                    out.push(self.suffix_atom(&c));
                }
                continue;
            }
            if self.atom_suffix(a).is_some() {
                out.push(a);
            } else if let Some((_, s)) = self.atom_excl(a).filter(|x| !x.1.is_empty()) {
                let s = s.to_string();
                out.push(self.suffix_atom(&s));
            } else if self.atom_is_mark(a) || self.atoms[a as usize].is_empty() {
                return None;
            } else {
                let c = self.atoms[a as usize].clone();
                out.push(self.suffix_atom(&c));
            }
        }
        out.sort_unstable();
        out.dedup();
        Some(self.str_set(&out))
    }

    /// The one constant a String-only node holds when it holds exactly one
    /// (no prefix, infix or suffix entry, no other value).
    pub(crate) fn one_str_const(&self, n: NodeId) -> Option<Atom> {
        self.one_str_const_but(n, 0)
    }

    /// `one_str_const` of the node's values other than the primitives
    /// `but` (values the caller's operation throws on).
    pub(crate) fn one_str_const_but(&self, n: NodeId, but: u16) -> Option<Atom> {
        let x = &self.nodes[n as usize];
        if x.prim & !but != prim::STR || !x.pts.is_empty() || x.strs < STRS_SET0 {
            return None;
        }
        match self.str_atoms(x.strs) {
            &[a] if !self.atom_is_mark(a) => Some(a),
            _ => None,
        }
    }

    /// Rule M5, ECMA-262 13.15.3 (ApplyStringOrNumericBinaryOperator: two
    /// Strings give their concatenation): a left operand that holds only
    /// the String `c` and a right operand that holds only the String `d`
    /// give the one String `cd`. Sets only grow, so a node holds one constant
    /// alone during one stretch at most, and each `+` node makes at most one
    /// constant by this rule. That ends when the `+` nodes are finite: a run
    /// copies the `+` nodes of its body, so a text this rule
    /// made keys no run that leads to a further run (R-KEY-PROGTEXT,
    /// `Model::run_text`). Every other pair is rule M3's (prefixes) and M4's
    /// (suffixes).
    pub(super) fn plus_const(&mut self, l: NodeId, r: NodeId) -> Option<StrSet> {
        let (a, b) = (self.one_str_const(l)?, self.one_str_const(r)?);
        let s = format!("{}{}", self.atoms[a as usize], self.atoms[b as usize]);
        let c = self.str_const_atom(&s)?;
        Some(self.str_set(&[c]))
    }

    /// The one integer Number `n` holds (nothing else), within ±2^53.
    pub(super) fn one_int_point(&self, n: NodeId) -> Option<i64> {
        let x = &self.nodes[n as usize];
        let iv = x.range();
        (x.prim == prim::NUM
            && x.pts.is_empty()
            && !x.frac()
            && iv.lo == iv.hi
            && iv.lo >= -(1i64 << 53)
            && iv.lo <= 1i64 << 53)
            .then_some(iv.lo)
    }

    /// The String constants of `n` (no marks) when every other value is a
    /// primitive that is not a BigInt or a Symbol (no object).
    pub(super) fn str_consts_prims(&mut self, n: NodeId) -> Option<Vec<Atom>> {
        let x = &self.nodes[n as usize];
        if !x.pts.is_empty()
            || x.prim & prim::STR == 0
            || x.strs < STRS_SET0
            || x.prim & (prim::BIGINT | prim::SYMBOL) != 0
        {
            return None;
        }
        let strs = x.strs;
        // The two tests below, without a copy of the set (no span: `v` is
        // the set itself).
        let class = self.strs_class(strs);
        if class & SET_SPAN == 0
            && (class & SET_ENTRY != 0 || strs & STRS_RUN != 0 && self.str_atoms(strs).len() > 1)
        {
            return None;
        }
        let v = self.flat_atoms(strs);
        // Rule M5b's bound: a set a rule made (`STRS_RUN`) folds only as one
        // constant (rule M5's argument: sets only grow, so a node holds one
        // constant alone during one stretch); a set of several constants
        // folds only when each is a copy of a program literal (finitely
        // many). A value that depends on itself through `+` (`s = s + 1`)
        // holds its own earlier result, a set a rule made, so it ends.
        if strs & STRS_RUN != 0 && v.len() > 1 {
            return None;
        }
        (!v.iter().any(|&a| self.atom_is_mark(a))).then_some(v)
    }

    /// Rule M5b, ECMA-262 13.15.3 ApplyStringOrNumericBinaryOperator
    /// (step 1.c/1.d): a left operand of String constants (beside primitives
    /// that are not Strings, BigInts or Symbols) and a right operand that is
    /// only the integer Number `k` give, as Strings, each constant followed
    /// by Number::toString(k) (6.1.6.1.20: decimal digits, `-` when
    /// negative, "0" for -0); the other primitives with `k` give Numbers.
    /// Finite: one String per constant.
    pub(super) fn plus_const_num(&mut self, l: NodeId, r: NodeId) -> Option<StrSet> {
        let k = self.one_int_point(r)?;
        let left = self.str_consts_prims(l)?;
        let mut out = Vec::new();
        for a in left {
            let t = format!("{}{k}", self.atoms[a as usize]);
            out.push(self.str_const_atom(&t)?);
        }
        out.sort_unstable();
        out.dedup();
        Some(self.str_set(&out))
    }

    /// Rule M5b with the operands swapped: Number::toString(k) followed by
    /// each constant.
    pub(super) fn plus_const_num_rev(&mut self, l: NodeId, r: NodeId) -> Option<StrSet> {
        let k = self.one_int_point(l)?;
        let right = self.str_consts_prims(r)?;
        let mut out = Vec::new();
        for a in right {
            let t = format!("{k}{}", self.atoms[a as usize]);
            out.push(self.str_const_atom(&t)?);
        }
        out.sort_unstable();
        out.dedup();
        Some(self.str_set(&out))
    }

    /// Rule M6, ECMA-262 22.1.3.19 `String.prototype.replace(searchValue,
    /// replaceValue)` on a String receiver with a String searchValue (a
    /// primitive has no own @@replace; a program @@replace on
    /// String.prototype is the `sym_call` result beside this) and a String
    /// replaceValue (not callable): the first occurrence of the search
    /// string (StringIndexOf from 0) replaced by GetSubstitution
    /// (22.1.3.19.1 with no captures and namedCaptures undefined: `$$`,
    /// `$&`, `` $` ``, `$'` substitute; every other `$` is itself); no
    /// occurrence gives the receiver. Exact when search and replacement
    /// hold ASCII constants only (code units are bytes) and the receiver
    /// such constants or entries `replace_entry` keeps; else any string.
    /// `None` while an operand holds no value yet (its arrival runs the
    /// rule again).
    ///
    /// Rule REPLACE-RECV, 13.3.6.1 and 7.3.2 GetV: `t.replace(..)` calls
    /// what the lookup of `replace` on this value of `t` finds. The call is
    /// made per receiver (`Cons::MCall`), and a `direct` one is that of the
    /// Strings: another value beside them finds no `replace`, a method of
    /// its own, or the built-in, whose call is a converted one with its own
    /// constraint. So a direct call reads the String entries of `recv` and
    /// nothing else, and has no result before the first one; a converted
    /// call reads the node only while it holds Strings alone.
    pub(crate) fn replace_strs(
        &mut self,
        recv: NodeId,
        search: NodeId,
        repl: NodeId,
        direct: bool,
    ) -> Option<StrSet> {
        let empty = |n: NodeId| {
            let x = &self.nodes[n as usize];
            x.prim == 0 && x.pts.is_empty()
        };
        if [recv, search, repl].into_iter().any(empty) {
            return None;
        }
        // Step 1 RequireObjectCoercible: an undefined or null receiver
        // throws, it gives no result.
        let rx = &self.nodes[recv as usize];
        if direct && rx.prim & prim::STR == 0 {
            return None;
        }
        let only_strs = rx.pts.is_empty() && rx.prim & !(prim::UNDEF | prim::NULL) == prim::STR;
        let known = (direct || only_strs) && rx.strs >= STRS_SET0;
        let entries = known.then_some(rx.strs);
        // Step 2: a search value of RegExp objects only is their
        // @@replace's call (rule M9, `sym_call`), not this rule's.
        let sx = &self.nodes[search as usize];
        if sx.prim == 0
            && sx
                .pts
                .to_sorted()
                .into_iter()
                .all(|t| self.is_regexp_tok(t))
        {
            return None;
        }
        // Rule R-STR-FINITE (ii): each operand as its finite set; the
        // result is the replacement of every member triple
        // (22.1.3.19 runs on one receiver, one search string and one
        // replacement at a time), while the product stays within the
        // per-step limit `PLUS_PREFIXES_K`. Negative control `strfinite`:
        // one constant per operand only.
        let (Some(set), Some(qs), Some(rs)) = (
            entries,
            self.ascii_consts_but(search, 0).flatten(),
            self.ascii_consts_but(repl, 0).flatten(),
        ) else {
            return Some(STRS_TOP);
        };
        let ss = self.flat_atoms(set);
        let n = ss.len().saturating_mul(qs.len()).saturating_mul(rs.len());
        let one = n == 1 && !self.atom_is_mark(ss[0]);
        if n > PLUS_PREFIXES_K || self.str_finite_sabotage && !one {
            return Some(STRS_TOP);
        }
        let mut atoms: Vec<Atom> = Vec::new();
        for &s in &ss {
            for q in &qs {
                for r in &rs {
                    match self.replace_entry(s, q, r) {
                        Some(a) if !atoms.contains(&a) => atoms.push(a),
                        Some(_) => {}
                        None => return Some(STRS_TOP),
                    }
                }
            }
        }
        Some(self.str_set(&atoms))
    }

    /// 22.1.3.19 steps 9-14 on one entry of the receiver (`None`: any
    /// string).
    ///
    /// Rule REPLACE-ENTRY: an entry `p X s`, X free of `e` and maybe empty,
    /// keeps its form when the first occurrence of `q` (step 9,
    /// StringIndexOf from 0) lies in `p` or in `s` for every X, or there is
    /// none. In `p` it is the first one: any that reaches past `p` starts
    /// later. Else an occurrence that touches X or lies across `p` and `s`
    /// is a split `q = a b c`: `a` ends `p`, `b` is a part of X, `c` starts
    /// `s`, `a` and `b` not both empty. A `$` in `r` may name the text
    /// around the match, which is not known.
    pub(super) fn replace_entry(&mut self, a: Atom, q: &str, r: &str) -> Option<Atom> {
        if !self.atom_is_mark(a) {
            let t = &self.atoms[a as usize];
            let t = t.is_ascii().then(|| replace_first(t, q, r))?;
            return self.str_const_atom(&t);
        }
        let (p, e, s) = match self.atom_pfx_excl(a) {
            Some(x) => x,
            None => self.atom_excl(a).map(|(e, s)| ("", e, s))?,
        };
        if r.contains('$') || !p.is_ascii() || !s.is_ascii() {
            return None;
        }
        let (mut p, mut s) = (p.to_string(), s.to_string());
        if p.contains(q) {
            p = replace_first(&p, q, r);
        } else {
            let touches = |i: usize, k: usize| {
                p.ends_with(&q[..i])
                    && crate::solve::strs::ascii_mask(&q[i..k]) & e == 0
                    && s.starts_with(&q[k..])
            };
            let n = q.len();
            if self.replace_sabotage != Some("replentry")
                && (1..=n).any(|k| (0..=k).any(|i| touches(i, k)))
            {
                return None;
            }
            s = replace_first(&s, q, r);
        }
        if p.is_empty() {
            self.excl_atom(e, &s)
        } else {
            Some(self.pfx_excl_atom(&p, e, &s))
        }
    }

    /// Rule R-SPLIT-CONST, ECMA-262 22.1.3.23 `String.prototype.split(
    /// separator, limit)` on a String receiver S with a String or absent
    /// separator (a primitive has no own @@split; a program @@split on
    /// String.prototype is the `sym_call` result beside this): the elements
    /// of the result Array. Step 8: an undefined separator gives [S]; step
    /// 10: an empty S gives [S] unless the separator is empty too; step 11:
    /// an empty separator gives the code units of S; steps 13-17: the
    /// substrings of S between the occurrences of the separator
    /// (StringIndexOf, searched from the end of the last one). A limit only
    /// truncates that list (steps 6, 9, 11, 15.c), so the pieces without a
    /// limit hold every element with one. Exact when receiver and separator
    /// hold ASCII constants only (code units are bytes): the union over
    /// every (S, separator) pair within the per-step limit
    /// `PLUS_PREFIXES_K`. `None` while an operand holds no value yet (its
    /// arrival runs the rule again), `Some(None)`: any String, as before.
    pub(crate) fn split_strs(&mut self, recv: NodeId, sep: NodeId) -> Option<Option<StrSet>> {
        // Step 1 RequireObjectCoercible: an undefined or null receiver
        // throws, it gives no result.
        let ss = self.ascii_consts_but(recv, prim::UNDEF | prim::NULL)?;
        let (qs, undef) = match sep {
            NO_NODE => (Some(Vec::new()), true),
            q => {
                let x = &self.nodes[q as usize];
                let undef = x.prim & prim::UNDEF != 0;
                match x.prim == prim::UNDEF && x.pts.is_empty() {
                    true => (Some(Vec::new()), true),
                    false => (self.ascii_consts_but(q, prim::UNDEF)?, undef),
                }
            }
        };
        let (Some(ss), Some(qs)) = (ss, qs) else {
            return Some(None);
        };
        if ss.len().saturating_mul(qs.len() + 1) > PLUS_PREFIXES_K {
            return Some(None);
        }
        let mut atoms: Vec<Atom> = Vec::new();
        let mut put = |m: &mut Self, p: &str| -> bool {
            match m.str_const_atom(p) {
                Some(a) => {
                    if !atoms.contains(&a) {
                        atoms.push(a);
                    }
                    atoms.len() <= PLUS_PREFIXES_K
                }
                None => false,
            }
        };
        for s in &ss {
            if undef && !put(self, s) {
                return Some(None);
            }
            for q in &qs {
                let ok = match (s.is_empty(), q.is_empty()) {
                    (true, true) => true,
                    (true, false) => put(self, s),
                    (false, true) => (0..s.len()).all(|i| put(self, &s[i..i + 1])),
                    (false, false) => {
                        let mut pieces: Vec<&str> = s.split(q.as_str()).collect();
                        if self.split_const_sabotage {
                            pieces.pop();
                        }
                        pieces.into_iter().all(|p| put(self, p))
                    }
                };
                if !ok {
                    return Some(None);
                }
            }
        }
        // No pair has a piece: the result Array has no element yet.
        if atoms.is_empty() {
            return None;
        }
        Some(Some(self.str_set(&atoms)))
    }

    /// Rule R-STR-FINITE (i). ECMA-262 10.4.3.5 StringGetOwnProperty: an
    /// own property of a String under an integer index `i` is the String of
    /// its one code unit at `i` when `0 <= i < length`, and no property
    /// otherwise (the read then walks its prototype chain,
    /// `str_past_end`). `recv[key]` of a
    /// receiver node whose Strings are a finite set of ASCII constants
    /// (one code unit per byte; any other member reads as any String) and
    /// of a key that is one non-negative integer: `dst` holds the unit of
    /// each member at that index, and what `str_past_end` reads when a member is shorter.
    /// Any other receiver set or key: any one-unit String or `undefined`,
    /// as before the rule. Sets only grow, so a later member or key adds
    /// its units or that general result. The receiver's other values (an
    /// object, another primitive kind) are read by their own rules.
    pub(crate) fn str_at(&mut self, dst: NodeId, recv: NodeId, key: NodeId) {
        if self.nodes[recv as usize].prim & prim::STR == 0 {
            return;
        }
        let Some(i) = self.str_at_index(key) else {
            return;
        };
        let members = match i {
            Some(_) => self.ascii_str_members(recv),
            _ => None,
        };
        let (Some(i), Some(members)) = (i, members.filter(|m| m.len() <= PLUS_PREFIXES_K)) else {
            self.add_prim(dst, prim::STR);
            self.str_past_end(dst);
            return;
        };
        let mut atoms: Vec<Atom> = Vec::new();
        let mut undef = false;
        for s in &members {
            match s.as_bytes().get(i) {
                None => undef = true,
                Some(&b) => match self.str_const_atom(&char::from(b).to_string()) {
                    Some(a) if !atoms.contains(&a) => atoms.push(a),
                    Some(_) => {}
                    None => {
                        self.add_prim(dst, prim::STR);
                        self.str_past_end(dst);
                        return;
                    }
                },
            }
        }
        if undef {
            self.str_past_end(dst);
        }
        if !atoms.is_empty() {
            let set = self.str_set(&atoms);
            let set = self.generated_strs(set);
            self.add_s(dst, &[], prim::STR, set);
        }
    }

    /// `dst` reads an index a String has no unit at: its prototype chain
    /// (10.1.8.1 OrdinaryGet), which holds a Number key only where the
    /// program stored one; `undefined` otherwise.
    pub(super) fn str_past_end(&mut self, dst: NodeId) {
        let num = self.atom(crate::model::NUM_KEY);
        self.with_b(|m| crate::builtins::prim_load(m, prim::STR, Key::Named(num), dst));
    }

    /// The index a key node names for `str_at`: `None` while it holds no
    /// Number or BigInt (a String's or an object's key is read under the
    /// general key, `builtins::prim_load`) or a Number whose interval has
    /// not arrived, `Some(None)` when it may be anything but one
    /// non-negative integer (a BigInt, another kind beside the Number, an
    /// object, an interval, a fraction), else that integer. A constant key
    /// (`key_nodes`) is an index when its name is one (7.1.21
    /// CanonicalNumericIndexString, `index_string`).
    pub(super) fn str_at_index(&self, key: NodeId) -> Option<Option<usize>> {
        if let Some(&a) = self.key_nodes.get(&key) {
            let s = &self.atoms[a as usize];
            return Some(index_string(s).then(|| s.parse::<usize>().ok()).flatten());
        }
        let x = &self.nodes[key as usize];
        if x.prim & (prim::NUM | prim::BIGINT) == 0 {
            return None;
        }
        if x.prim != prim::NUM || !x.pts.is_empty() {
            return Some(None);
        }
        let iv = x.range();
        if iv.is_empty() {
            return None;
        }
        if iv.is_top() || iv.lo != iv.hi || iv.lo < 0 {
            return Some(None);
        }
        Some(usize::try_from(iv.lo).ok())
    }

    /// The String constants of node `n` when its Strings are a finite set
    /// of ASCII constants (code units are bytes only for ASCII); `None`
    /// for any other String set (unknown, a prefix / infix / suffix /
    /// exclusion entry, a constant that is not ASCII). The node's other
    /// values are not looked at.
    pub(super) fn ascii_str_members(&self, n: NodeId) -> Option<Vec<String>> {
        let x = &self.nodes[n as usize];
        if x.strs < STRS_SET0 {
            return None;
        }
        let mut out = Vec::new();
        for &a in self.str_atoms(x.strs) {
            if let Some(sp) = self.atom_span(a) {
                // R-SUBSTR-SPAN: each member (of an ASCII receiver).
                out.extend(
                    sp.windows()
                        .map(|(f, t)| self.span_text(&sp, f, t).to_string()),
                );
                continue;
            }
            let s = &self.atoms[a as usize];
            if self.atom_is_mark(a) || !s.is_ascii() {
                return None;
            }
            out.push(s.clone());
        }
        Some(out)
    }
}
