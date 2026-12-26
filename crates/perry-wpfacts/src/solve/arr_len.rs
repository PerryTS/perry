//! Array lengths as intervals (`model::range`): the `length` an Array token
//! holds.
//!
//! A program array literal of `n` elements is born with length `n`, and
//! `new Array(k)` of an integer literal `k` with length `k` when the runtime
//! backs it densely (`k <= perry_abi::MAX_FRESH_DENSE_ARRAY_LENGTH`):
//! `Model::arr_birth_len`, recorded only with intervals on. Either birth
//! allocates at least that many slots, so its capacity starts at or above
//! its length.
//!
//! With the length floor on (the default; `Model::arr_floor_off`,
//! `PERRY_FACTS_ARRAY_FLOOR=0`, restores the rules after the list) the
//! interval `[lo, hi]` keeps its birth `lo` for good, and only `hi` grows:
//! - an index store whose index interval is `[a, b]` with `b >= 0`
//!   (`Cons::LenIndex`) raises `hi` to `b + 1` (at most `u32::MAX`): it
//!   sets `length` to at most `max(length, b + 1)`;
//! - an index store whose every index is negative changes nothing: a
//!   negative key is a named property in the array's separate bag
//!   (`perry-runtime/src/array/named_props.rs`), which moves neither the
//!   length nor the element storage;
//! - an append (`push`, a spread into it, a native's element write: an
//!   element store at a site that is not an index store) raises `hi` to
//!   `u32::MAX`. A rule runs once per token, not once per runtime append,
//!   so `hi + 1` would be a false upper bound;
//! - `reverse` and `copyWithin` keep the length, but once `hi > lo` they
//!   make it ⊤ (`Cons::LenPermuted`): with `lo == hi` at the fixpoint no
//!   index below the length is ever a hole, so a permutation moves none
//!   there; past the birth length it may.
//!
//! A push-filled birth (`push_fills`: `k = []` filled by `this.k.push(v)` in
//! the constructor before anything else can see the Array) is born with its
//! final length: its fill pushes are the steps of that birth, no appends.
//!
//! Every other event makes the length ⊤, and nothing narrows it again:
//! - a store of `length`, of a numeric name, or under a computed key
//!   (`arr_len_store`);
//! - an index store whose index is not an integer interval (a fraction,
//!   NaN, an unbounded key);
//! - a builtin method that may change the length (`array_method`), and
//!   the HIR's own `pop` (`Expr::ArrayPop`, a ⊤ `Cons::LenIndex`);
//! - a copy of another object's own properties into it (`Object.assign`:
//!   `Cons::SpreadFrom`) and a `defineProperty` of an index or `length`;
//! - an escape or a hard marker (`mark_escaped`, `mark_hard`);
//! - another unit's array, whose stores this unit does not see.
//!
//! So `length >= lo` and `capacity >= lo` hold for the token's whole life
//! while the interval is not ⊤ (every `capacity` write in the runtime
//! keeps it: `perry-runtime/src/array/capacity_writes_tests.rs`), and
//! `lo == hi` means the element storage never grows, so it is never
//! reallocated or forwarded.
//!
//! With the floor off the length stays `[n, n]` while every write that could
//! move it is an index store whose index interval lies inside `[0, n - 1]`;
//! every other event, growth and appends included, makes it ⊤.
//!
//! A read of an Array's `length` (`arr_len_into`) is an edge from the
//! token's length node, so it carries the interval and follows its growth.

use super::*;

impl Model {
    /// The node holding token `t`'s `length` (an Array of the program).
    pub(crate) fn arr_len(&mut self, t: Tok) -> NodeId {
        if let Some(&n) = self.arr_len.get(&t) {
            return n;
        }
        let n = self.node_named("arr-len", || format!("arr-len({t})"));
        self.nodes[n as usize].set_ruled(true);
        self.arr_len.insert(t, n);
        // A literal's or `new Array(k)`'s birth length, or the interval a
        // copy is born with (rule COPY-LEN, `arr_copy_len`).
        let birth = match self.toks[t as usize] {
            TokKind::Obj(tm, _) if !self.foreign.contains_key(&tm) && !self.is_escaped(t) => self
                .arr_birth_len
                .get(&tm)
                .map(|&k| Iv::int(k, k))
                .or_else(|| self.arr_copy_birth.get(&t).copied()),
            _ => None,
        };
        // Rule R-REST-LEN: a rest array is as long as the arguments its
        // calls leave behind the formal parameters; none is bound yet.
        let birth = match birth {
            None if self.rest_len_born(t) && !self.is_escaped(t) => {
                self.rest_len_watch.push(t);
                Some(Iv::EMPTY)
            }
            b => b,
        };
        // Rule TA-LEN: a typed array's construction length while it holds.
        let birth = birth.or_else(|| {
            let k = self.ta_fixed_len(t)?;
            self.ta_len_watch.push(t);
            Some(Iv::int(k, k))
        });
        let iv = birth.unwrap_or(Iv::TOP);
        self.nodes[n as usize].range = iv;
        self.add_prim(n, prim::NUM);
        n
    }

    /// Rule COPY-LEN: Array `out` is born at a builtin call as a copy of
    /// Array `src`'s indices: `slice()` without arguments (ECMA-262
    /// 23.1.3.28: `count` = `len`, ArraySpeciesCreate(O, count), at last
    /// `Set(A, "length", count)`), and a species result that keeps the
    /// receiver's indices (`map`, 23.1.3.21: ArraySpeciesCreate(O, len),
    /// the manifest's `species(this, indices, ..)`). Its length at birth is
    /// `src`'s length when the call runs, which lies in `src`'s interval
    /// `[lo, hi]` (Invariant L: `src` never drops below `lo` while the
    /// interval is not ⊤). The first source sets the birth interval
    /// (`arr_copy_birth`, read by `arr_len`); an edge from `src`'s length
    /// node follows its growth and its ⊤. Another source of the same token
    /// (another receiver of the call) whose interval is ⊤ or reaches below
    /// the copy's `lo` makes the copy's length ⊤: its `lo` never drops.
    /// After the birth the copy's own events move its length as any
    /// Array's. Negative control `copylen`: the copy is born one longer.
    pub(crate) fn arr_copy_len(&mut self, out: Tok, src: Tok) {
        if out == TOP || !self.is_arr(out) {
            return;
        }
        let sn = (src != TOP && self.is_arr(src)).then(|| self.arr_len(src));
        let mut siv = sn.map_or(Iv::TOP, |n| self.nodes[n as usize].range);
        if self.copy_len_sabotage && !siv.is_top() {
            siv = Iv::int(siv.lo + 1, siv.hi.saturating_add(1));
        }
        if !self.arr_len.contains_key(&out) {
            self.arr_copy_birth.insert(out, siv);
        } else if !self.arr_copy_birth.contains_key(&out) {
            // A length made before the copy birth was registered: ⊤ or a
            // birth length of its own, kept.
            return;
        }
        let n = self.arr_len(out);
        let len = self.nodes[n as usize].range;
        if siv.is_top() || (!len.is_top() && siv.lo < len.lo) {
            self.arr_len_grow(n, Iv::TOP);
            return;
        }
        // The source's later growth reaches the copy through a rule on the
        // source's length node: an edge into a length node carries no
        // interval (it is `ruled`), so an edge would freeze the copy at the
        // source's interval of this moment.
        if let (Some(sn), false) = (sn, self.copy_len_sabotage) {
            let seen = self.nodes[sn as usize]
                .cons
                .iter()
                .any(|c| matches!(c, Cons::CopyLen { out: x } if *x == out));
            if !seen {
                self.cons(sn, Cons::CopyLen { out });
            } else {
                self.arr_copy_len_check(sn, out);
            }
        }
    }

    /// `Cons::CopyLen` on a source length node `sn`: copy `out`'s length
    /// covers the source's interval. A source that may be shorter than the
    /// copy's lowest length makes it ⊤ (the copy's floor no longer holds).
    pub(crate) fn arr_copy_len_check(&mut self, sn: NodeId, out: Tok) {
        let siv = self.nodes[sn as usize].range;
        if siv.is_empty() {
            return;
        }
        let n = self.arr_len(out);
        let len = self.nodes[n as usize].range;
        if siv.is_top() || (!len.is_top() && !len.is_empty() && siv.lo < len.lo) {
            self.arr_len_grow(n, Iv::TOP);
        } else {
            self.arr_len_first(n, out, siv);
        }
    }

    /// Rule R-REST-LEN (ECMA-262 10.2.11 step 26 with 8.6.3
    /// BindingRestElement: the rest array is CreateArrayFromList of the
    /// arguments behind the formal parameters): the length of a rest array
    /// at its birth is `max(0, argc - n)` of the call that makes it. Its
    /// token stands for the arrays of every call bound to its run, so the
    /// interval is the union over those calls (`Cons::RestLen` on the run's
    /// rest node, one per bound call); it is empty until the first call is
    /// bound, and a call found later widens it. After the birth the array's
    /// own events move the length as any Array's. Not in a per-unit solve
    /// (the other units' calls are not seen), nor with the floor off.
    pub(crate) fn rest_len_born(&self, t: Tok) -> bool {
        t != TOP
            && self.len_u32
            && !self.arr_floor_off
            && !self.unit_mode
            && matches!(self.toks[t as usize], TokKind::Obj(tm, _)
                if self.rest_param_tmpls.contains(&tm) && !self.foreign.contains_key(&tm))
    }

    /// A call bound to the run of rest node `rest` leaves `lo..=hi`
    /// arguments behind the formal parameters.
    pub(crate) fn rest_len_bind(&mut self, rest: NodeId, lo: i64, hi: i64) {
        let c = Cons::RestLen { lo, hi };
        if !self.nodes[rest as usize].cons.iter().any(|x| *x == c) {
            self.cons(rest, c);
        }
    }

    /// `Cons::RestLen`: rest array `t` may be born with a length in `iv`.
    pub(crate) fn rest_len_join(&mut self, t: Tok, iv: Iv) {
        if !self.rest_len_born(t) {
            return;
        }
        let n = self.arr_len(t);
        if self.nodes[n as usize].range.is_top() {
            return;
        }
        let iv = match self.rest_len_sabotage {
            true => Iv::int(iv.lo - 1, iv.hi - 1),
            false => iv,
        };
        self.arr_len_first(n, t, iv);
    }

    /// A birth interval `iv` of Array `t` joins its length node `n`; what
    /// an append or index store asked for before any birth was known
    /// (`len_raised_empty`) raises it.
    fn arr_len_first(&mut self, n: NodeId, t: Tok, iv: Iv) {
        let iv = match self.len_raised_empty.get(&t) {
            Some(&h) if !iv.is_top() && !iv.is_empty() && h > iv.hi => Iv::int(iv.lo, h),
            _ => iv,
        };
        self.arr_len_grow(n, iv);
    }

    /// Once the worklist is empty: a rest array whose length was asked for
    /// and that no call binding has given a length gets ⊤, so a binder
    /// this rule does not count can never leave both arms of a length
    /// test closed. Monotone: a widened length stays ⊤.
    pub(crate) fn settle_rest_len(&mut self) -> bool {
        if self.rest_len_watch.is_empty() {
            return false;
        }
        for t in std::mem::take(&mut self.rest_len_watch) {
            let n = self.arr_len(t);
            if self.nodes[n as usize].range.is_empty() {
                self.arr_len_grow(n, Iv::TOP);
            }
        }
        !self.wl.is_empty()
    }

    /// Something may change Array `t`'s length or move its elements
    /// (`held_lengths`): a store at `at`, or with `call` the builtin method
    /// call `at`; `u32::MAX` when the solve cannot place it.
    pub(crate) fn len_event(&mut self, t: Tok, at: u32, call: bool) {
        // The receiver of the store being applied (`Cons::Store`).
        let recv = match call {
            false => self.store_at.unwrap_or(crate::model::NO_NODE),
            true => crate::model::NO_NODE,
        };
        self.len_event_through(t, at, call, recv);
    }

    /// `len_event` of a store whose receiver was read from node `recv`.
    pub(crate) fn len_event_through(&mut self, t: Tok, at: u32, call: bool, recv: NodeId) {
        if (self.held_lengths || self.named_lengths) && t != TOP && self.is_arr(t) {
            self.len_events.insert((t, at, call, recv));
        }
    }

    /// Token `t`'s length may be any Number from now on.
    pub(crate) fn arr_len_top(&mut self, t: Tok) {
        if t == TOP || !self.is_arr(t) {
            return;
        }
        // Every event that lands here may shrink the Array: an in-bounds
        // store (`index_kept`) is no proof for it from now on, and the
        // hole it withheld is marked.
        if self.arr_shrunk.insert(t) {
            if self.inbounds_kept.contains(&t) {
                self.mark_hole(t);
            }
            // A builtin's Get below its entry length may be past the end
            // from now on (`index_get`).
            if let (Some(&n), false) = (self.index_gets.get(&t), self.no_absent_sabotage) {
                self.add_prim(n, prim::UNDEF);
            }
            // An in-bounds read of it may be past its end from now on.
            if let Some(reads) = self.kept_reads.remove(&t) {
                for (_, dst) in reads {
                    self.add_prim(dst, prim::UNDEF);
                }
            }
        }
        if self.arr_floor_sabotage {
            return;
        }
        let n = self.arr_len(t);
        self.arr_len_grow(n, Iv::TOP);
    }

    /// `Cons::IndexKept`: an index store into Array `t` at a site whose key
    /// is at most `t`'s length when the store runs (gen compared the key
    /// with the `length` the Array held earlier, `gen/in_bounds.rs`). It
    /// overwrites an element or appends, so it leaves no hole, while `t` is
    /// an Array of this unit whose length never shrinks: between the
    /// comparison and the store the length only grew. Any other Array may
    /// have been shortened in between (through another name, in a callee):
    /// the store may land past its end.
    pub(crate) fn index_kept(&mut self, t: Tok) {
        if t == TOP || !self.is_arr(t) {
            return;
        }
        if self.arr_grow_only(t) {
            self.inbounds_kept.insert(t);
        } else {
            self.mark_hole(t);
        }
    }

    /// `Cons::IndexHoleIn`: an index store into Array `t` under the Number
    /// key node `key`. ECMA-262 10.4.2.1: a store at an index below the
    /// length writes that element (a hole there is filled, none is made);
    /// only an index past the end leaves the indices between as holes. On
    /// a program Array of this unit with a length interval
    /// (`elem_undef_watched`) the hole node (`hole`) is the destination of
    /// the watched read rule: `Cons::ElemUndef` gives it `undefined` once a
    /// key may reach the lower bound of the length (Invariant L: the length
    /// never drops below it) or the length is ⊤. Any other Array may get a
    /// hole at once (`mark_hole`).
    pub(crate) fn index_hole_in(&mut self, t: Tok, key: NodeId) {
        // A typed array has no holes: a store under an invalid index is a
        // no-op (10.4.5.5, TypedArraySetElement), and `mark_hole` marks
        // Arrays only.
        if t == TOP || !self.is_arr(t) {
            return;
        }
        if !self.elem_undef_watched(t) {
            self.mark_hole(t);
            return;
        }
        let h = self.hole(t);
        if self.idx_done.insert((key, t, h, crate::model::IDX_HOLE_IN)) {
            let c = Cons::ElemUndef {
                obj: t,
                key,
                dst: h,
            };
            self.cons(key, c);
            let len = self.arr_len(t);
            self.cons(len, c);
        }
    }

    /// Array `t` is born in this unit and no event may shrink it
    /// (`arr_shrunk`). One unit of a per-unit solve sees the other units'
    /// writes only through contracts: no Array is grow-only there.
    pub(crate) fn arr_grow_only(&self, t: Tok) -> bool {
        if self.unit_mode || self.arr_shrunk.contains(&t) || self.is_marker(t) {
            return false;
        }
        match self.toks[t as usize] {
            TokKind::Obj(tm, _) => !self.foreign.contains_key(&tm),
            _ => false,
        }
    }

    /// Token `t`'s length may be up to `hi` from now on (the floor).
    fn arr_len_raise(&mut self, t: Tok, hi: i64) {
        let n = self.arr_len(t);
        let len = self.nodes[n as usize].range;
        if len.is_empty() {
            // No birth is known yet: the first one is raised to `hi`.
            let h = self.len_raised_empty.entry(t).or_insert(hi);
            *h = (*h).max(hi);
            return;
        }
        if len.is_top() || hi <= len.hi {
            return;
        }
        self.arr_len_grow(n, Iv::int(len.lo, hi));
    }

    fn arr_len_grow(&mut self, n: NodeId, iv: Iv) {
        if crate::solve::grow_range(&mut self.nodes[n as usize], iv) {
            let d = &mut self.nodes[n as usize];
            if !d.in_wl() {
                d.set_in_wl(true);
                self.wl.push_back(n);
            }
        }
    }

    /// A read of Array `t`'s `length` into `dst`. Rule R-LEN: the read
    /// sees the length node's interval, `[0, 2^32 - 1]` where that is ⊤
    /// (`RangeOp::ULen`; ECMA-262 10.4.2: an Array's `length` is a uint32,
    /// perry's `ArrayHeader.length` a `u32`).
    pub(crate) fn arr_len_into(&mut self, t: Tok, dst: NodeId) {
        let n = self.arr_len(t);
        if !self.len_u32 {
            self.edge(n, dst);
            return;
        }
        let u = match self.arr_len_u32.get(&t) {
            Some(&u) => u,
            None => {
                let u = self.node_named("arr-len-u32", || format!("arr-len-u32({t})"));
                self.arr_len_u32.insert(t, u);
                self.add_prim(u, prim::NUM);
                self.cons(
                    n,
                    Cons::Range {
                        op: RangeOp::ULen,
                        other: crate::model::NO_NODE,
                        dst: u,
                        right: false,
                    },
                );
                u
            }
        };
        self.edge(u, dst);
    }

    /// Rule R-LEN: a length the runtime keeps below 2^32 reaches `dst`, a
    /// Number in `[0, 2^32 - 1]`: a String's `length` (`StringHeader`'s
    /// `utf16_len` is a `u32`) and a typed array's or Buffer's `length`
    /// getter (`BufferHeader.length` is a `u32`; every allocation of
    /// 2^32 or more elements or bytes throws a RangeError). Off
    /// (`PERRY_FACTS_LEN_U32=0`, no intervals): any Number.
    pub(crate) fn len_u32_into(&mut self, dst: NodeId) {
        if !self.len_u32 {
            self.add_prim(dst, prim::NUM);
            return;
        }
        let n = match self.len_u32_src {
            Some(n) => n,
            None => {
                let n = self.node_named("len-u32", || "len-u32".to_string());
                self.nodes[n as usize].set_ruled(true);
                self.nodes[n as usize].range = Iv::U32;
                self.add_prim(n, prim::NUM);
                self.len_u32_src = Some(n);
                n
            }
        };
        self.edge(n, dst);
    }

    /// A store into Array `t` under `key` (`elem`: the element key, which
    /// `store_into` has turned into the any key) at `site`.
    pub(crate) fn arr_len_store(&mut self, t: Tok, key: Key, elem: bool, site: SiteId) {
        // Rule R-REST-LEN: a call binding fills the rest array it makes;
        // its arguments are the birth length (`Cons::RestLen`), no append.
        if (self.rest_bind_sites.contains(&site) || self.rest_spread_sites.contains(&site))
            && self.rest_len_born(t)
        {
            return;
        }
        let moves = match key {
            Key::Named(a) => {
                let k = &self.atoms[a as usize];
                k == "length" || numeric_key(k)
            }
            Key::Any(_) => !elem || !self.indexed_store_sites.contains(&site),
        };
        // An index store may grow the Array too (`held_lengths`).
        if moves || matches!(key, Key::Any(_)) {
            self.len_event(t, site, false);
        }
        if !moves {
            return;
        }
        // A fill push is one of the steps the Array is born in
        // (`push_fills`): its birth length counts it already.
        if elem
            && self
                .push_fill_of(t)
                .is_some_and(|f| self.push_fill_sites.get(&site) == Some(&f))
        {
            return;
        }
        // An element store at a site that is no index store appends.
        if elem && matches!(key, Key::Any(_)) {
            self.arr_len_append(t);
        } else {
            self.arr_len_top(t);
        }
    }

    /// The fill that births Array `t` (`push_fills`), if one does.
    pub(crate) fn push_fill_of(&self, t: Tok) -> Option<u32> {
        match self.toks.get(t as usize) {
            Some(&TokKind::Obj(tm, _)) => self.push_fill_tmpls.get(&tm).copied(),
            _ => None,
        }
    }

    /// An append to Array `t` (`push`, an element store at a site that is
    /// no index store): it may run any number of times.
    pub(crate) fn arr_len_append(&mut self, t: Tok) {
        if t == TOP || !self.is_arr(t) {
            return;
        }
        if self.arr_floor_off {
            self.arr_len_top(t);
        } else if self.arr_append_sabotage {
            let n = self.arr_len(t);
            let len = self.nodes[n as usize].range;
            self.arr_len_raise(t, len.hi.saturating_add(1));
        } else if !self.arr_fwd_sabotage {
            self.arr_len_raise(t, i64::from(u32::MAX));
        }
    }

    /// An index store whose index lies in `iv`, into Array `t`.
    pub(crate) fn arr_len_index(&mut self, t: Tok, iv: Iv) {
        if t == TOP || !self.is_arr(t) {
            return;
        }
        let n = self.arr_len(t);
        let len = self.nodes[n as usize].range;
        if self.arr_floor_off {
            // Off: the length is kept only inside the birth length.
            let inside = !len.is_top()
                && (self.arr_len_sabotage || len.lo >= 1 && iv.within(Iv::int(0, len.lo - 1)));
            if !inside {
                self.arr_len_top(t);
            }
            return;
        }
        if self.arr_len_sabotage || iv.is_empty() || (!iv.is_top() && iv.hi < 0) {
            return;
        }
        if iv.is_top() {
            self.arr_len_top(t);
            return;
        }
        // `a[i] = v` at an index `i <= b` sets `length` to at most
        // `max(length, b + 1)`; an index of `u32::MAX` or more is a named
        // property.
        self.arr_len_raise(t, iv.hi.saturating_add(1).min(i64::from(u32::MAX)));
    }

    /// `reverse` or `copyWithin` of Array `t` (Q1): its length becomes ⊤
    /// once its interval is not a point (`Cons::LenPermuted`). A rule on the
    /// length node, so a later growth re-runs it.
    pub(crate) fn arr_len_permuted(&mut self, t: Tok) {
        if self.arr_floor_off || t == TOP || !self.is_arr(t) {
            return;
        }
        let n = self.arr_len(t);
        let seen = self.nodes[n as usize]
            .cons
            .iter()
            .any(|c| matches!(c, Cons::LenPermuted { t: x } if *x == t));
        if !seen {
            self.cons(n, Cons::LenPermuted { t });
        }
    }

    /// `Cons::LenPermuted` on token `t`'s length node `n`.
    pub(crate) fn arr_len_permuted_check(&mut self, n: NodeId, t: Tok) {
        let len = self.nodes[n as usize].range;
        if !len.is_top() && !len.is_empty() && len.hi > len.lo {
            self.arr_len_top(t);
        }
    }

    /// PR-C1 (DESIGN-p4l1 §2.8): does a computed-key read of `t` take its
    /// past-the-end `undefined` from `Cons::ElemUndef`? A program Array of
    /// this unit whose birth recorded a length and whose length is not ⊤
    /// yet. Any other token's read adds it at once, as before.
    pub(crate) fn elem_undef_watched(&mut self, t: Tok) -> bool {
        if !self.elem_undef || t == TOP || self.is_marker(t) {
            return false;
        }
        // Rule TA-LEN: a typed array whose length never moves from its
        // construction length reads `undefined` past it only.
        if self.typed_array_elements(t) {
            if self.ta_fixed_len(t).is_none() {
                return false;
            }
            let n = self.arr_len(t);
            return !self.nodes[n as usize].range.is_top();
        }
        if !self.is_arr(t) {
            return false;
        }
        let TokKind::Obj(tm, _) = self.toks[t as usize] else {
            return false;
        };
        let born = self.arr_birth_len.contains_key(&tm) || self.arr_copy_birth.contains_key(&t);
        if !born || self.foreign.contains_key(&tm) {
            return false;
        }
        let n = self.arr_len(t);
        !self.nodes[n as usize].range.is_top()
    }

    /// `Cons::ElemUndef`: the read of `t` under key node `key` into `dst`
    /// may be at or past the end of `t` once its length is ⊤ or the key may
    /// be anything but an integer Number below the length's lower bound
    /// (Invariant L: the length never drops below it). Monotone: a length
    /// only widens, a key only grows. A key with no value yet decides
    /// nothing; the rule runs again when one arrives.
    pub(crate) fn elem_undef(&mut self, t: Tok, key: NodeId, dst: NodeId) {
        if self.nodes[dst as usize].prim & prim::UNDEF != 0 {
            return;
        }
        // An in-bounds read (`kept_read`) needs no floor: its key was
        // below the length, so it is past the end only as no index.
        if self.kept_read_at(t, key, dst) && self.elem_index_key(key) != Some(false) {
            return;
        }
        if self.elem_in_floor(t, key) == Some(false) {
            self.add_prim(dst, prim::UNDEF);
        }
    }

    /// Rule TA-ATTACHED: nothing the program can reach detaches, transfers
    /// or resizes the storage of typed array `t`. ECMA-262 25.1.3.5
    /// DetachArrayBuffer empties the ONE data block of a buffer, and every
    /// typed array over it is then out of bounds (10.4.5.x
    /// IsTypedArrayOutOfBounds): the array itself, and every view made from
    /// it or it was made from (`subarray`, `new K(t.buffer)`, a DataView, a
    /// view of a view). They all name the same buffer tokens
    /// (`VIEWED_BUFFER`), so the rule asks
    /// - `t` itself: neither escaped nor HARD (B1 `.buffer` read and every
    ///   other mark);
    /// - every buffer it views: an ArrayBuffer of the program, no marker,
    ///   neither escaped nor HARD. A detach is a `transfer` (B2), a
    ///   transfer list (B3), or a byte stream taking a view (`enqueue`,
    ///   BYOB `read`, `respondWithNewView`) on the buffer itself, also when
    ///   another view exposed it; a `resize` needs the buffer too. A buffer
    ///   that is not a program ArrayBuffer (a WebAssembly memory's, a
    ///   foreign or unknown one) may change at any time.
    /// The one predicate of the length rule (`ta_fixed_len`) and of the
    /// owner seal (`bindings::sealed_owner`): a length that is fixed is the
    /// length of an attached owner. Every condition only turns false during
    /// a solve.
    pub(crate) fn ta_attached(&self, t: Tok) -> bool {
        if t == TOP {
            return false;
        }
        let sabotage = self.seal_setter_sabotage(t);
        if (self.is_escaped(t) || self.hard.contains_key(&t)) && !sabotage {
            return false;
        }
        let vb = self
            .internal_atoms
            .get(VIEWED_BUFFER)
            .and_then(|a| self.fields.get(&(t, *a)));
        let Some(&f) = vb else {
            return true;
        };
        let nd = &self.nodes[f as usize];
        if nd.prim != 0 {
            return false;
        }
        sabotage
            || nd.pts.to_sorted().into_iter().all(|b| {
                b != TOP
                    && matches!(self.toks[b as usize], TokKind::Obj(bm, _)
                        if matches!(self.tmpls[bm as usize].kind,
                            TmplKind::BObj { what: "ArrayBuffer", .. })
                            && !self.foreign.contains_key(&bm))
                    && !self.is_marker(b)
                    && !self.is_escaped(b)
                    && !self.hard.contains_key(&b)
            })
    }

    /// Rule TA-LEN: the length typed array `t` keeps for its whole life, if
    /// it is known. ECMA-262 10.4.5.4 / 10.4.5.15: a [[Get]] under a
    /// numeric key never reaches the prototype; it is `undefined` exactly
    /// when the key is no valid integer index (not an integer, negative, at
    /// or past the length, or the buffer detached), else a Number or
    /// BigInt. A view that does not track its length over a buffer that is
    /// not resizable keeps its construction length until the buffer is
    /// detached. So the length is the birth length (`ta_birth_len`, a fresh
    /// buffer) while
    /// - `t` is a typed array of this program (not foreign, no marker, not
    ///   a per-unit solve);
    /// - nothing detaches or resizes its storage (rule TA-ATTACHED,
    ///   `ta_attached`: the array and every buffer it views);
    /// - each Array literal it was built from still iterates intrinsically
    ///   (`record_entry_holds`: its own and inherited `@@iterator` and
    ///   `%ArrayIteratorPrototype%.next` are the builtins), so the
    ///   construction listed exactly its elements.
    /// Every condition only turns false during a solve (`settle_ta_len`).
    pub(crate) fn ta_fixed_len(&self, t: Tok) -> Option<i64> {
        if t == TOP
            || self.unit_mode
            || !self.typed_array_elements(t)
            || self.is_marker(t)
            || !self.ta_attached(t)
        {
            return None;
        }
        let TokKind::Obj(tm, _) = self.toks[t as usize] else {
            return None;
        };
        if self.foreign.contains_key(&tm) {
            return None;
        }
        let (len, srcs) = self.ta_birth_len.get(&tm)?;
        if *len < 0 {
            return None;
        }
        for &s in srcs {
            let nd = &self.nodes[s as usize];
            if nd.prim != 0
                || nd
                    .pts
                    .to_sorted()
                    .into_iter()
                    .any(|v| !self.record_entry_holds(v, crate::model::RecordOf::Array))
            {
                return None;
            }
        }
        Some(*len)
    }

    /// Once the worklist is empty: every typed array whose length rule
    /// TA-LEN no longer fixes gets a ⊤ length, which re-runs the reads
    /// watching it (`Cons::ElemUndef`). Monotone: a widened length stays ⊤.
    pub(crate) fn settle_ta_len(&mut self) -> bool {
        if self.ta_len_watch.is_empty() {
            return false;
        }
        let watch = std::mem::take(&mut self.ta_len_watch);
        let mut kept = Vec::with_capacity(watch.len());
        for t in watch {
            if self.ta_fixed_len(t).is_some() {
                kept.push(t);
            } else {
                let n = self.arr_len(t);
                self.arr_len_grow(n, Iv::TOP);
            }
        }
        self.ta_len_watch = kept;
        !self.wl.is_empty()
    }

    /// The in-bounds read (`Cons::IdxLoad` with `kept`; gen compared the
    /// key with the `length` the Array held at a test of the walked code,
    /// `gen/in_bounds.rs`): does a read of `t` there stay below its length?
    /// While `t` is an Array of this unit that never shrinks
    /// (`arr_grow_only`): between the test and the read its length only
    /// grew. Any other Array may have been shortened in between (through
    /// another name, in a callee). `arr_len_top` withdraws it
    /// (`kept_reads`). Not with `PERRY_FACTS_ELEM_UNDEF=0`: every computed
    /// read then yields `undefined`.
    pub(crate) fn kept_read(&self, t: Tok) -> bool {
        self.inbounds_read && self.elem_undef && t != TOP && self.is_arr(t) && self.arr_grow_only(t)
    }

    /// The read of `t` under `key` into `dst` is a kept in-bounds read.
    pub(crate) fn kept_read_at(&self, t: Tok, key: NodeId, dst: NodeId) -> bool {
        self.kept_reads
            .get(&t)
            .is_some_and(|rs| rs.contains(&(key, dst)))
    }

    /// Every value of `key` is an index: a non-negative integer Number
    /// (`-0` is the index 0). `None` while the key holds nothing. The text
    /// bounds the key from above only; a negative key, a fraction, NaN or
    /// a String names a property the Array may not have. The negative
    /// control `inread` admits any Number.
    pub(crate) fn elem_index_key(&self, key: NodeId) -> Option<bool> {
        let k = self.range_input(key);
        if k.is_empty() {
            return None;
        }
        if self.inbounds_read_sabotage {
            let nd = &self.nodes[key as usize];
            return Some(nd.pts.is_empty() && nd.prim == prim::NUM);
        }
        Some(!k.is_top() && k.lo >= 0)
    }

    /// The `ElemUndef` verdict of reading `t` under `key` now: `Some(true)`
    /// when every key is an integer in `[0, lo)` of `t`'s length interval
    /// `[lo, hi]`, `None` while the key holds nothing. The negative control
    /// `arrundef` admits a key that reaches `lo`.
    pub(crate) fn elem_in_floor(&self, t: Tok, key: NodeId) -> Option<bool> {
        let Some(&ln) = self.arr_len.get(&t) else {
            return Some(false);
        };
        let len = self.nodes[ln as usize].range;
        let k = self.range_input(key);
        if k.is_empty() {
            return None;
        }
        if len.is_top() || k.is_top() {
            return Some(false);
        }
        let last = if self.elem_undef_sabotage {
            len.lo
        } else {
            len.lo - 1
        };
        Some(k.lo >= 0 && k.hi <= last)
    }
}
