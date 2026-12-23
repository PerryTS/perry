//! Guards, record-entry and spread filters, and type narrowing.

use super::*;

impl Model {
    /// Deliver only matching alternatives to the local visible in this arm.
    /// Following Proxy targets tests their creation-time kind without invoking
    /// a trap; an accepted target contributes the outermost Proxy value.
    fn apply_declared_arm(
        &mut self,
        n: NodeId,
        owner: NodeId,
        index: u32,
        proxy: Option<Tok>,
        toks: Tokens<'_>,
        prim: u16,
    ) {
        use perry_hir::realm_manifest::RealmArmKind::*;
        let arm = self.nodes[owner as usize].cons[index as usize];
        let Cons::DeclaredArm { kind, dst, .. } = arm else {
            return;
        };
        let bits = match kind {
            Undefined => prim & prim::UNDEF,
            Defined => prim & !prim::UNDEF,
            Nullish => prim & (prim::UNDEF | prim::NULL),
            NonNullish => prim & !(prim::UNDEF | prim::NULL),
            Truthy => prim & guard::prims(guard::TRUTHY),
            Falsy => {
                prim & (prim::UNDEF
                    | prim::NULL
                    | prim::FALSE
                    | prim::NUM
                    | prim::BIGINT
                    | prim::STR)
            }
            True => prim & prim::TRUE,
            False => prim & prim::FALSE,
            Callable | Array => 0,
            Other | OtherDefined => prim & !prim::UNDEF,
        };
        let mut admits = bits != 0;
        for &t in toks {
            if self.is_marker(t) && self.beside_values(t) {
                if self.beside_markers.contains(&t) {
                    let rule = proxy.map_or(arm, |proxy| Cons::ProxyArmTarget {
                        owner,
                        index,
                        proxy,
                    });
                    let wake = GuardWake::Rule(n, rule);
                    let waiting = self.beside_guard.entry(t).or_default();
                    if !waiting.contains(&wake) {
                        waiting.push(wake);
                    }
                }
                continue;
            }
            let matches = if t == TOP || self.is_marker(t) {
                true
            } else if matches!(kind, Defined | NonNullish | Truthy) {
                true
            } else if let TokKind::Proxy(p) = self.toks[t as usize] {
                if matches!(kind, Callable | OtherDefined | Array | Other) {
                    let target = self.proxies[p as usize].target;
                    self.cons(
                        target,
                        Cons::ProxyArmTarget {
                            owner,
                            index,
                            proxy: proxy.unwrap_or(t),
                        },
                    );
                }
                false
            } else {
                match kind {
                    Undefined | Nullish | True | False | Falsy => false,
                    Array => self.is_arr(t),
                    Other => !self.is_arr(t) && !builtins::accessor_callable(self, t),
                    Defined | NonNullish | Truthy => true,
                    Callable => builtins::accessor_callable(self, t),
                    OtherDefined => !builtins::accessor_callable(self, t),
                }
            };
            if matches {
                self.add_tok(dst, proxy.unwrap_or(t));
                admits = true;
            }
        }
        if bits != 0 {
            let strs = self.nodes[n as usize].strs;
            let saved = self.cur_range.replace(self.rg(n));
            self.add_s(dst, &[], bits, strs);
            self.cur_range = saved;
        }
        if admits {
            if let Some(frame) = self.nodes[owner as usize].cons.take_arm(index) {
                frame.install(self);
            }
        }
    }

    pub(in crate::solve::apply) fn apply_narrow(
        &mut self,
        n: NodeId,
        c: &Cons,
        toks: Tokens<'_>,
        prim: u16,
    ) {
        if matches!(
            c,
            Cons::GreaterThan { .. }
                | Cons::IntegerEqual { .. }
                | Cons::PrimEqual { .. }
                | Cons::PrimNoneOf { .. }
                | Cons::TypeofValue { .. }
                | Cons::SameObject { .. }
        ) {
            for &t in toks.iter().filter(|t| self.beside_markers.contains(t)) {
                let wake = GuardWake::Rule(n, *c);
                let waiting = self.beside_guard.entry(t).or_default();
                if !waiting.contains(&wake) {
                    waiting.push(wake);
                }
            }
        }
        match *c {
            Cons::GreaterThan { left, right, dst } => {
                let alternatives = |n: NodeId| {
                    let node = &self.nodes[n as usize];
                    let objects = node
                        .pts
                        .to_sorted()
                        .into_iter()
                        .any(|t| !self.beside_values(t));
                    (node.prim, objects, node.range)
                };
                let (a, a_objects, ai) = alternatives(left);
                let (b, b_objects, bi) = alternatives(right);
                if (a == 0 && !a_objects) || (b == 0 && !b_objects) {
                    return;
                }
                // A Symbol conversion throws. Undefined converts to NaN.
                let a = a & !prim::SYMBOL;
                let b = b & !prim::SYMBOL;
                if (a == 0 && !a_objects) || (b == 0 && !b_objects) {
                    return;
                }
                let mut out = 0;
                if a & prim::UNDEF != 0 || b & prim::UNDEF != 0 {
                    out |= prim::FALSE;
                }
                let a = a & !prim::UNDEF;
                let b = b & !prim::UNDEF;
                if (a != 0 || a_objects) && (b != 0 || b_objects) {
                    if a_objects
                        || b_objects
                        || a & (prim::STR | prim::BIGINT) != 0
                        || b & (prim::STR | prim::BIGINT) != 0
                    {
                        // The comparison may be lexical, numeric, or compare BigInts.
                        out |= prim::BOOL;
                    } else {
                        let numeric = |bits, numbers: Iv| {
                            let mut range = if bits & prim::NUM != 0 {
                                numbers
                            } else {
                                Iv::EMPTY
                            };
                            if bits & (prim::NULL | prim::FALSE) != 0 {
                                range = range.join(Iv::int(0, 0));
                            }
                            if bits & prim::TRUE != 0 {
                                range = range.join(Iv::int(1, 1));
                            }
                            range
                        };
                        let l = numeric(a, ai);
                        let r = numeric(b, bi);
                        if !l.is_empty() && !r.is_empty() {
                            if l.hi > r.lo {
                                out |= prim::TRUE;
                            }
                            if l.lo <= r.hi || l.is_top() || r.is_top() {
                                out |= prim::FALSE;
                            }
                        }
                    }
                }
                if out != 0 {
                    self.add_prim(dst, out);
                }
            }
            Cons::PrimEqual { lit, ne, dst } => self.prim_equal(n, lit, ne, dst, toks, prim),
            Cons::PrimNoneOf { kinds, strs, dst } => {
                self.prim_none_of(n, kinds, strs, dst, toks, prim)
            }
            Cons::TypeofValue { dst } => self.typeof_value(dst, toks, prim),
            Cons::IntegerEqual { value, dst } => {
                let mut out = 0;
                for &t in toks {
                    if self.beside_values(t) {
                        continue;
                    }
                    out |= if t == TOP || self.is_marker(t) {
                        prim::BOOL
                    } else {
                        prim::FALSE
                    };
                }
                if prim & !prim::NUM != 0 {
                    out |= prim::FALSE;
                }
                if prim & prim::NUM != 0 {
                    let iv = self.nodes[n as usize].range;
                    let k = i64::from(value);
                    if !iv.is_empty() {
                        if iv.lo <= k && k <= iv.hi {
                            out |= prim::TRUE;
                        }
                        if iv.lo != k || iv.hi != k {
                            out |= prim::FALSE;
                        }
                    }
                }
                if out != 0 {
                    self.add_prim(dst, out);
                }
            }
            Cons::SameObject {
                left,
                right,
                dst,
                same_binding,
                primitives,
            } => {
                let a = &self.nodes[left as usize];
                let b = &self.nodes[right as usize];
                let concrete = |values: &crate::pts::Pts| {
                    values
                        .to_sorted()
                        .into_iter()
                        .filter(|&t| !self.beside_values(t))
                        .collect::<Vec<_>>()
                };
                let av = concrete(&a.pts);
                let bv = concrete(&b.pts);
                if (a.prim == 0 && av.is_empty()) || (b.prim == 0 && bv.is_empty()) {
                    return;
                }
                let mut out = 0;
                if primitives && a.prim != 0 && b.prim != 0 {
                    let shared = a.prim & b.prim;
                    if shared
                        & (prim::UNDEF
                            | prim::NULL
                            | prim::BOOL
                            | prim::STR
                            | prim::BIGINT
                            | prim::SYMBOL)
                        != 0
                    {
                        out |= prim::TRUE;
                    }
                    if shared & prim::NUM != 0
                        && a.range.lo <= b.range.hi
                        && b.range.lo <= a.range.hi
                    {
                        out |= prim::TRUE;
                    }
                    let one_number =
                        shared == prim::NUM && a.range.lo == a.range.hi && a.range == b.range;
                    let one_constant = shared.count_ones() == 1
                        && shared & (prim::UNDEF | prim::NULL | prim::BOOL) != 0;
                    if a.prim != b.prim || !(one_number || one_constant) {
                        out |= prim::FALSE;
                    }
                }
                if (!primitives && (a.prim != 0 || b.prim != 0))
                    || (a.prim != 0 && !bv.is_empty())
                    || (b.prim != 0 && !av.is_empty())
                {
                    out |= prim::FALSE;
                }
                if !av.is_empty() && !bv.is_empty() {
                    let unknown = |&t: &Tok| t == TOP || self.is_marker(t);
                    let shared = av.iter().any(|&t| b.pts.contains_tok(t));
                    if same_binding || shared || av.iter().any(unknown) || bv.iter().any(unknown) {
                        out |= prim::TRUE;
                    }
                    // Equal site tokens can denote different executions of an allocation.
                    if !same_binding || av.iter().any(unknown) {
                        out |= prim::FALSE;
                    }
                }
                if out != 0 {
                    self.add_prim(dst, out);
                }
            }
            Cons::DeclaredArm { index, .. } => {
                self.apply_declared_arm(n, n, index, None, toks, prim);
            }
            Cons::ProxyArmTarget {
                owner,
                index,
                proxy,
            } => {
                self.apply_declared_arm(n, owner, index, Some(proxy), toks, 0);
            }
            Cons::Guard { test, from, dst } => {
                // The intrinsic buffer constructor a failed `instanceof`
                // narrows by (`Cons::NotBuffer`): any other value admits.
                let ctor = match test {
                    guard::NOT_BUFFER_CTOR => {
                        Some(self.tok(TokKind::Builtin(BuiltinNs::ArrayBuffer)))
                    }
                    guard::NOT_SHARED_BUFFER_CTOR => {
                        Some(self.tok(TokKind::Builtin(BuiltinNs::SharedArrayBuffer)))
                    }
                    guard::NOT_OBJECT_CTOR => Some(self.tok(TokKind::Builtin(BuiltinNs::Object))),
                    guard::NOT_ERROR_CTOR => Some(self.tok(TokKind::Builtin(BuiltinNs::Error))),
                    guard::NOT_ARRAY_CTOR => Some(self.tok(TokKind::Builtin(BuiltinNs::Array))),
                    guard::NOT_DATE_CTOR => Some(self.tok(TokKind::Builtin(BuiltinNs::Date))),
                    _ => None,
                };
                // A marker beside its values is no value (DECISIONS 74):
                // the test waits for them, and fires if the marker leaves
                // (75). A marker with none beside it holds anything.
                let admits = prim & guard::prims(test) != 0
                    || toks.iter().any(|&t| {
                        t == TOP
                            || if self.is_marker(t) {
                                !self.beside_values(t)
                            } else if let Some(c) = ctor {
                                t != c
                            } else if test == guard::NOT_CALLABLE {
                                !crate::builtins::surely_callable(self, t)
                            } else if matches!(test, guard::ITER_SELF | guard::PX_FORWARD) {
                                !matches!(
                                    self.toks[t as usize],
                                    TokKind::Func(..) | TokKind::BuiltinFn(_) | TokKind::Bound(_)
                                )
                            } else if matches!(test, guard::TYPEOF_OBJ | guard::NOT_TYPEOF_FN) {
                                // R-DEAD-REGION (A): any object but a sure
                                // function may give "object". A Proxy's
                                // [[Call]] is found during the solve: it
                                // admits both sides, so no edge waits on a
                                // fact that may still change.
                                matches!(self.toks[t as usize], TokKind::Proxy(_))
                                    || !self.typeof_function_tok(t)
                            } else if matches!(test, guard::NOT_TYPEOF_OBJ | guard::TYPEOF_FN) {
                                // Any object but a sure non-callable one
                                // may give "function".
                                matches!(self.toks[t as usize], TokKind::Proxy(_))
                                    || !crate::builtins::never_callable(self, t)
                            } else {
                                guard::objects(test)
                            }
                    });
                if admits {
                    self.edge(from, dst);
                } else {
                    for &t in toks {
                        if self.beside_markers.contains(&t) {
                            self.beside_guard
                                .entry(t)
                                .or_default()
                                .push(GuardWake::Edge(from, dst));
                        }
                    }
                }
            }
            // Rule RP2: an ordinary Array the runtime takes the array arm
            // for is held back (`solve/record_entry.rs`).
            Cons::RecordEntry { dst } => {
                for &t in toks {
                    if self.record_entry_holds(t) {
                        if !self.record_entry_held.contains(&(t, dst)) {
                            self.record_entry_held.push((t, dst));
                        }
                    } else {
                        self.add_tok(dst, t);
                    }
                }
                if prim != 0 {
                    let strs = self.nodes[n as usize].strs;
                    let saved = self.cur_range.replace(self.rg(n));
                    self.add_sy(dst, &[], prim, strs, self.nodes[n as usize].syms);
                    self.cur_range = saved;
                }
            }
            // Rule RP2-false: the array arm sees only a value the runtime
            // may take it for (`solve/record_entry.rs`); a primitive never.
            // Rule SPREAD-POS: a token the call binds by position is held
            // back from the join (`solve/record_entry.rs`).
            Cons::SpreadOther { dst } => {
                for &t in toks {
                    if self.spread_positional(t) {
                        if !self.spread_other_held.contains(&(t, dst)) {
                            self.spread_other_held.push((t, dst));
                        }
                    } else {
                        self.add_tok(dst, t);
                    }
                }
                if prim != 0 {
                    let strs = self.nodes[n as usize].strs;
                    let saved = self.cur_range.replace(self.rg(n));
                    self.add_sy(dst, &[], prim, strs, self.nodes[n as usize].syms);
                    self.cur_range = saved;
                }
            }
            Cons::SpreadForeign { tm, dst } => {
                for &t in toks {
                    let own =
                        t != TOP && matches!(self.toks[t as usize], TokKind::Obj(x, _) if x == tm);
                    if !own {
                        self.add_tok(dst, t);
                    }
                }
            }
            Cons::SpreadPosSrc { dst } => {
                for &t in toks {
                    if self.spread_pos_kind(t) {
                        self.add_tok(dst, t);
                    }
                }
            }
            // Rule EE-ADD: the parts of an emitter's `_events` a
            // registration models (`builtins::program_events_add`).
            Cons::EventsPart { part, dst } => {
                // EE-NEW: the primitives alone (no token: ⊤ is no
                // primitive the runtime replaces).
                if part == events_part::PRIM {
                    if prim != 0 {
                        self.add_prim(dst, prim);
                    }
                    return;
                }
                // Rule EE-STORE: an emitter's runtime maps, or the mirror
                // lists, alone (no ⊤, no marker).
                if part == events_part::OWNED_MAP || part == events_part::MIRROR_LIST {
                    for &t in toks {
                        let pass = t != TOP
                            && !self.is_marker(t)
                            && match part {
                                events_part::OWNED_MAP => self.ee_owned_map(t),
                                _ => self.ee_mirror_list(t),
                            };
                        if pass {
                            self.add_tok(dst, t);
                        }
                    }
                    return;
                }
                if part == events_part::OWNER {
                    for &t in toks {
                        let program = t != TOP
                            && (self.is_marker(t)
                                || self
                                    .tmpl_of(t)
                                    .is_some_and(|tm| self.tmpls[tm as usize].kind.is_fact_unit()));
                        if program {
                            self.add_tok(dst, t);
                        }
                    }
                    return;
                }
                for &t in toks {
                    let pass = if t == TOP {
                        part != events_part::MAP
                    } else if self.is_marker(t) {
                        true
                    } else {
                        match part {
                            // Rule EE-REALM: the map an emitter's birth
                            // made is the runtime's (a native emitter's
                            // layout `_events`), no program map; rule
                            // EE-STORE routes the program's writes into it.
                            // Rule EE-CELL: the record `super()` into
                            // EventEmitter made is the runtime's map of
                            // the instance, no program map.
                            events_part::MAP => !(self.ee_owned_map(t) && self.ee_map_rule_on(t)),
                            events_part::STORED_LIST if self.ee_mirror_list(t) => false,
                            p => {
                                let callable = match self.toks[t as usize] {
                                    TokKind::Proxy(x) => self.proxies[x as usize].callable,
                                    _ => builtins::surely_callable(self, t),
                                };
                                callable == (p == events_part::FN)
                            }
                        }
                    };
                    if pass {
                        self.add_tok(dst, t);
                    }
                }
            }
            Cons::ArrayRecordEntry { dst } => {
                for &t in toks {
                    if self.array_arm_may_see(t) {
                        self.add_tok(dst, t);
                    }
                }
            }
            Cons::Defined { dst }
            | Cons::NotNullish { dst }
            | Cons::NotUndefined { dst }
            | Cons::NotNull { dst } => {
                let strip = match c {
                    Cons::Defined { .. } | Cons::NotUndefined { .. } => prim::UNDEF,
                    Cons::NotNull { .. } => prim::NULL,
                    _ => prim::NULL | prim::UNDEF,
                };
                for &t in toks {
                    self.add_tok(dst, t);
                }
                if prim & !strip != 0 {
                    // A filter of the host's values: its Numbers keep the
                    // host's interval, its strings the host's constants.
                    let strs = self.nodes[n as usize].strs;
                    let saved = self.cur_range.replace(self.rg(n));
                    self.add_sy(dst, &[], prim & !strip, strs, self.nodes[n as usize].syms);
                    self.cur_range = saved;
                }
            }
            // Rule T6: the primitives of `mask`; ⊤ and markers (values
            // of other units, which may be of that type) pass, no other
            // token (an object's typeof is "object" or "function").
            Cons::TypeIs { mask, dst } => {
                for &t in toks {
                    if t == TOP || self.is_marker(t) {
                        self.add_tok(dst, t);
                    }
                }
                if prim & mask != 0 {
                    let strs = self.nodes[n as usize].strs;
                    let saved = self.cur_range.replace(self.rg(n));
                    self.add_sy(dst, &[], prim & mask, strs, self.nodes[n as usize].syms);
                    self.cur_range = saved;
                }
            }
            Cons::CallableValues { dst } => {
                for &t in toks {
                    if let TokKind::Proxy(p) = self.toks[t as usize] {
                        self.proxy_call(n, c.clone(), p);
                    } else if self.is_marker(t) || builtins::accessor_callable(self, t) {
                        self.add_tok(dst, t);
                    }
                }
            }
            Cons::StackOverride { dst } => {
                for &t in toks {
                    let k = &self.toks[t as usize];
                    if !matches!(
                        k,
                        TokKind::BuiltinFn(Native::Member {
                            identity: "Error.prepareStackTrace",
                            ..
                        })
                    ) && (t == TOP
                        || self.is_marker(t)
                        || builtins::accessor_callable(self, t)
                        || matches!(k, TokKind::Proxy(_)))
                    {
                        self.add_tok(dst, t);
                    }
                }
            }
            Cons::ProtoObjects { dst } => {
                for &t in toks {
                    self.add_tok(dst, t);
                }
                if prim & prim::NULL != 0 {
                    self.add_prim(dst, prim::NULL);
                }
            }
            Cons::NotBuffer { shared, dst } => {
                let kind = if shared {
                    "SharedArrayBuffer"
                } else {
                    "ArrayBuffer"
                };
                for &t in toks {
                    let buffer = match self.toks[t as usize] {
                        TokKind::Obj(tm, _) => matches!(
                            self.tmpls[tm as usize].kind,
                            TmplKind::BObj { what, .. } if what == kind
                        ),
                        _ => false,
                    };
                    if !buffer {
                        self.add_tok(dst, t);
                    }
                }
                if prim != 0 {
                    let strs = self.nodes[n as usize].strs;
                    let saved = self.cur_range.replace(self.rg(n));
                    self.add_sy(dst, &[], prim, strs, self.nodes[n as usize].syms);
                    self.cur_range = saved;
                }
            }
            // HOSTSURF: the WebIDL brand check of interface type `proto`
            // (`host::effects::branded`); ⊤ and markers may be one.
            // A program class instance passes once `super()` into an
            // interface's construct made it a platform object
            // (`host::construct::brand_slot`).
            Cons::Brand { proto, dst } => {
                let (pass, rest): (Vec<Tok>, Vec<Tok>) = toks.iter().copied().partition(|&t| {
                    t == TOP
                        || self.is_marker(t)
                        || crate::host::effects::branded(self, t, &self.atoms[proto as usize])
                });
                for t in pass {
                    self.add_tok(dst, t);
                }
                let p = self.atoms[proto as usize].clone();
                for t in rest {
                    if let Some(slot) = crate::host::construct::brand_slot(self, t, &p) {
                        self.edge(slot, dst);
                    }
                }
            }
            // Rule T7: every value but `%Object.prototype%`.
            Cons::NotObjectProto { dst } => {
                for &t in toks {
                    if !matches!(self.toks[t as usize], TokKind::ObjectProto) {
                        self.add_tok(dst, t);
                    }
                }
                if prim != 0 {
                    let strs = self.nodes[n as usize].strs;
                    let saved = self.cur_range.replace(self.rg(n));
                    self.add_sy(dst, &[], prim, strs, self.nodes[n as usize].syms);
                    self.cur_range = saved;
                }
            }
            // Rules NOT-ERROR, NOT-INSTANCE (`solve/not_error.rs`): every
            // value but the ones whose chain surely reaches `%C.prototype%`;
            // a dropped token is held for `settle_not_error`.
            Cons::NotInstance { ns, hook, dst } => {
                for &t in toks {
                    if self.not_instance_drops(t, ns, hook) {
                        if self.not_instance_seen.insert((t, ns, hook, dst)) {
                            self.not_instance_held.push((t, ns, hook, dst));
                        }
                    } else {
                        self.add_tok(dst, t);
                    }
                }
                if prim != 0 {
                    let strs = self.nodes[n as usize].strs;
                    let saved = self.cur_range.replace(self.rg(n));
                    self.add_sy(dst, &[], prim, strs, self.nodes[n as usize].syms);
                    self.cur_range = saved;
                }
            }
            // Rule R-IDX-MEMBER (`Cons::MemberOf`). Monotone: a pass-all
            // edge stays, each value adds what it passes, and a String set
            // that grows only adds constants.
            Cons::MemberOf {
                src,
                arr,
                callee,
                elems,
                dst,
                includes,
            } => {
                use crate::model::{strs_unrestricted, Native, STRS_NONE};
                let want = match includes {
                    true => "Array.prototype.includes",
                    false => "Array.prototype.indexOf",
                };
                let unknown = |s: &Self, t: Tok| t == TOP || s.is_marker(t);
                // The values that arrived (at any of the four nodes) decide
                // by the node they are in.
                let other = toks.iter().any(|&t| {
                    (self.nodes[callee as usize].pts.contains_tok(t)
                        && !matches!(
                            self.toks[t as usize],
                            TokKind::BuiltinFn(Native::Member { identity, .. }) if identity == want
                        ))
                        || (unknown(self, t)
                            && (self.nodes[elems as usize].pts.contains_tok(t)
                                || self.nodes[arr as usize].pts.contains_tok(t)))
                });
                let ap = self.nodes[arr as usize].prim;
                let ep = self.nodes[elems as usize].prim;
                let sp = self.nodes[src as usize].prim;
                let any = |s: crate::model::StrSet| strs_unrestricted(s) || s == STRS_NONE;
                let ss = self.nodes[src as usize].strs;
                let es = self.nodes[elems as usize].strs;
                if other
                    || ap & !(prim::UNDEF | prim::NULL) != 0
                    || ep & !prim::ALL != 0
                    || (sp & ep & prim::STR != 0 && any(es))
                {
                    self.edge(src, dst);
                    return;
                }
                // Objects by identity: a program object is an element only
                // when the element read holds its token; a realm object
                // has more than one token (`native_proto_alias`) and passes.
                for &t in toks {
                    if !self.nodes[src as usize].pts.contains_tok(t) {
                        continue;
                    }
                    let program = matches!(
                        self.toks[t as usize],
                        TokKind::Obj(..)
                            | TokKind::Func(..)
                            | TokKind::ClassObj(_)
                            | TokKind::Proto(_)
                            | TokKind::Bound(_)
                            | TokKind::Proxy(_)
                    );
                    if !program
                        || unknown(self, t)
                        || self.nodes[elems as usize].pts.contains_tok(t)
                    {
                        self.add_tok(dst, t);
                    }
                }
                if sp & !prim::ALL != 0 {
                    self.add_prim(dst, sp & !prim::ALL);
                }
                // Primitives by type (7.2.15 step 1); a Number keeps the
                // host's interval and zero sign (+0 is -0 for both tests,
                // NaN is NaN for `includes`).
                let m = sp & ep & prim::ALL;
                if m & !prim::STR != 0 {
                    let syms = self.nodes[src as usize].syms;
                    let saved = self.cur_range.replace(self.rg(src));
                    self.add_sy(dst, &[], m & !prim::STR, STRS_NONE, syms);
                    self.cur_range = saved;
                }
                // Strings by text: the elements' constants when the host
                // may be any String, else the host's constants an element
                // may be (an entry of the host stays: it is no one text).
                if m & prim::STR != 0 {
                    let ea = self.str_atoms(es).to_vec();
                    let mut out: Vec<crate::model::Atom> = if any(ss) {
                        ea
                    } else {
                        self.str_atoms(ss)
                            .iter()
                            .copied()
                            .filter(|&a| {
                                self.atom_is_mark(a)
                                    || ea.iter().any(|&e| {
                                        e == a || (self.atom_is_mark(e) && self.entry_may_be(e, a))
                                    })
                            })
                            .collect()
                    };
                    // Negative control (`PERRY_FACTS_SABOTAGE=idxmember`):
                    // one element is dropped, a wrong claim.
                    if !out.is_empty()
                        && crate::provenance::env("PERRY_FACTS_SABOTAGE").as_deref()
                            == Some("idxmember")
                    {
                        out.remove(0);
                    }
                    if !out.is_empty() {
                        let s = self.str_set(&out);
                        self.add_sy(dst, &[], prim::STR, s, STRS_NONE);
                    }
                }
            }
            Cons::NotRegExp { dst } => {
                for &t in toks {
                    if !self.is_regexp_tok(t) {
                        self.add_tok(dst, t);
                    }
                }
                if prim != 0 {
                    let strs = self.nodes[n as usize].strs;
                    let saved = self.cur_range.replace(self.rg(n));
                    self.add_sy(dst, &[], prim, strs, self.nodes[n as usize].syms);
                    self.cur_range = saved;
                }
            }
            _ => unreachable!(),
        }
    }
}

impl Model {
    /// Rule EE-STORE: `t` is the runtime map an emitter's birth made
    /// (`[[EventsOwner]]`, `native_protocol::ee_events_birth`).
    pub(crate) fn ee_owned_map(&self, t: Tok) -> bool {
        self.internal_atoms
            .get("[[EventsOwner]]")
            .is_some_and(|&a| self.fields.contains_key(&(t, a)))
    }

    /// The switch of the rule that made `t` no program map: EE-CELL for
    /// the EE-INIT record (`Model::ee_init_maps`), EE-REALM for a native
    /// emitter's layout map.
    fn ee_map_rule_on(&self, t: Tok) -> bool {
        if self
            .tmpl_of(t)
            .is_some_and(|tm| self.ee_init_maps.contains(&tm))
        {
            ee_cell_on()
        } else {
            ee_realm_on()
        }
    }

    /// Rule EE-STORE: `t` is the mirror list of an emitter's runtime map
    /// (`[[EventsListOwner]]`).
    pub(crate) fn ee_mirror_list(&self, t: Tok) -> bool {
        self.internal_atoms
            .get("[[EventsListOwner]]")
            .is_some_and(|&a| self.fields.contains_key(&(t, a)))
    }
}

/// Rule EE-REALM's switch: `PERRY_FACTS_EEREALM=0` lets a realm-made map
/// pass `events_part::MAP` (the steps run on a native emitter's map).
fn ee_realm_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_EEREALM").as_deref() != Ok("0"))
}

/// Rule EE-CELL's switch: `PERRY_FACTS_EECELL=0` lets the EE-INIT record
/// pass `events_part::MAP` (node's steps run on a subclass instance's map).
fn ee_cell_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_EECELL").as_deref() != Ok("0"))
}

impl Model {
    /// Rule R-PRIM-EQ: IsStrictlyEqual (ECMA-262 7.2.15) of each value of
    /// `n` and the literal `lit` (`PrimLit`), `!==` (13.11.1) its
    /// negation. A value of another type than the literal gives `false`
    /// (7.2.15 step 1), so does every object (a function, a Proxy, a class
    /// instance: never a primitive); `undefined`, `null`, `true` and
    /// `false` are each the one value of their kind (SameValueNonNumber,
    /// 7.2.12 step 2); two Strings are equal exactly when their code units
    /// are (7.2.12 step 3): a String constant decides, a solver String
    /// entry (prefix, suffix, infix, exclusion, span) is unequal always and
    /// equal when the literal's text is one of its Strings, any String
    /// both. Rule R-PRIM-EQ-SYM, `lit` a well-known Symbol: two Symbols
    /// are equal exactly when they are the same Symbol value (7.2.12
    /// SameValueNonNumber, last step: "x is y"), and each well-known Symbol is one
    /// value (6.1.5.1), so a Symbol whose identity atom (`Node::syms`) is
    /// the literal's is equal, one with another identity atom (another
    /// well-known Symbol, a `Symbol.for` key, a `Symbol()` site) is not,
    /// and a Symbol of unknown identity gives both. ⊤ and a marker alone
    /// may be anything: both. A marker beside
    /// values waits for them (`beside_guard`). Monotone: each value adds
    /// its own Booleans, and nothing is taken back when more arrive
    /// (`syms` only grows).
    pub(in crate::solve::apply) fn prim_equal(
        &mut self,
        n: NodeId,
        lit: PrimLit,
        ne: bool,
        dst: NodeId,
        toks: Tokens<'_>,
        prim: u16,
    ) {
        let mut out = 0u16;
        self.prim_vals(n, toks, prim, &mut |v| out |= self.prim_val_equal(v, lit));
        // Negative control (`PERRY_FACTS_SABOTAGE=primeq`): a String
        // literal is never equal, a wrong claim the dead-site trap
        // of a verify-facts build must stop on. `primeqsym`: the same
        // for a well-known Symbol literal.
        if (self.prim_eq_sabotage && matches!(lit, PrimLit::Str(_)) && prim & prim::STR != 0)
            || (self.prim_eq_sym_sabotage
                && matches!(lit, PrimLit::Sym(_))
                && prim & prim::SYMBOL != 0)
        {
            out = (out & !prim::TRUE) | prim::FALSE;
        }
        if ne && out != 0 && out != prim::BOOL {
            out ^= prim::BOOL;
        }
        if out != 0 {
            self.add_prim(dst, out);
        }
    }

    /// The values of node `n` as IsStrictlyEqual (ECMA-262 7.2.15) tells
    /// them apart from a String, Boolean, `null`, `undefined` or
    /// well-known Symbol literal, one call of `f` per value (`PrimVal`).
    /// A marker beside values waits for them (`beside_guard`) and is no
    /// value here.
    fn prim_vals(&self, n: NodeId, toks: Tokens<'_>, prim: u16, f: &mut dyn FnMut(PrimVal)) {
        for &t in toks.iter() {
            if self.beside_values(t) {
                continue;
            }
            f(if t == TOP || self.is_marker(t) {
                PrimVal::Any
            } else {
                PrimVal::Object
            });
        }
        // The decline sentinel of a settled resume is no language value:
        // nothing says what a compare with it gives.
        if prim & prim::DECLINED != 0 {
            f(PrimVal::Any);
        }
        let kinds = prim & prim::ALL;
        for k in [
            prim::NUM,
            prim::TRUE,
            prim::FALSE,
            prim::NULL,
            prim::UNDEF,
            prim::BIGINT,
        ] {
            if kinds & k != 0 {
                f(PrimVal::Kind(k));
            }
        }
        if kinds & prim::SYMBOL != 0 {
            // Rule SYM-ID: the identity atoms of the node's Symbols, or
            // no finite set (a Symbol of unknown identity).
            let s = self.nodes[n as usize].syms;
            if s < crate::model::STRS_SET0 {
                f(PrimVal::AnySym);
            } else {
                for &x in self.str_atoms(s) {
                    f(PrimVal::Sym(x));
                }
            }
        }
        if kinds & prim::STR != 0 {
            let s = self.nodes[n as usize].strs;
            if crate::model::strs_unrestricted(s) || s == crate::model::STRS_NONE {
                f(PrimVal::AnyStr);
            } else {
                for &x in self.str_atoms(s) {
                    f(PrimVal::Str(x));
                }
            }
        }
    }

    /// The Booleans `v === lit` may give (`prim` bits `TRUE`, `FALSE`),
    /// the one per-value test of rules R-PRIM-EQ, R-PRIM-EQ-SYM and
    /// R-SWITCH-TOTAL.
    fn prim_val_equal(&self, v: PrimVal, lit: PrimLit) -> u16 {
        // The `prim` bit of a literal that is the one value of its kind.
        let k_lit = match lit {
            PrimLit::Undef => prim::UNDEF,
            PrimLit::Null => prim::NULL,
            PrimLit::True => prim::TRUE,
            PrimLit::False => prim::FALSE,
            PrimLit::Str(_) | PrimLit::Sym(_) => 0,
        };
        match (v, lit) {
            (PrimVal::Any, _) => prim::BOOL,
            (PrimVal::Object, _) => prim::FALSE,
            (PrimVal::Kind(k), _) if k == k_lit => prim::TRUE,
            (PrimVal::Kind(_), _) => prim::FALSE,
            (PrimVal::AnyStr, PrimLit::Str(_)) => prim::BOOL,
            (PrimVal::Str(x), PrimLit::Str(a)) => {
                if x == a {
                    prim::TRUE
                } else if self.atom_is_mark(x) && self.entry_may_be(x, a) {
                    prim::BOOL
                } else {
                    prim::FALSE
                }
            }
            (PrimVal::AnyStr | PrimVal::Str(_), _) => prim::FALSE,
            (PrimVal::AnySym, PrimLit::Sym(_)) => prim::BOOL,
            // One identity atom: the literal's Symbol, or another one.
            (PrimVal::Sym(x), PrimLit::Sym(a)) if x == a => prim::TRUE,
            (PrimVal::AnySym | PrimVal::Sym(_), _) => prim::FALSE,
        }
    }

    /// Rule R-SWITCH-TOTAL (`Cons::PrimNoneOf`): `dst` gains `undefined`
    /// when a value of `n` may be strictly equal to none of the case
    /// literals (`kinds`, `strs`): for every literal, `v === lit` may be
    /// `false` (`prim_val_equal`). So the gate opens for ⊤, a marker, an
    /// object, a kind no case literal has, any String and a String constant
    /// that is no case literal; a constant that is one of them, and the
    /// one value of a kind a case names, keep it shut. Monotone: a value
    /// can only open it, and nothing is taken back.
    pub(in crate::solve::apply) fn prim_none_of(
        &mut self,
        n: NodeId,
        kinds: u16,
        strs: crate::model::StrSet,
        dst: NodeId,
        toks: Tokens<'_>,
        prim: u16,
    ) {
        // Negative control (`PERRY_FACTS_SABOTAGE=switchtotal`): the gate
        // never opens, so a body whose discriminant matches no case is
        // said never to return `undefined`: a wrong claim the fact check
        // of a verify-facts build must stop on.
        if self.switch_total_sabotage {
            return;
        }
        let no = |v: PrimVal, lit: PrimLit| self.prim_val_equal(v, lit) & prim::FALSE != 0;
        let mut open = false;
        self.prim_vals(n, toks, prim, &mut |v| {
            open |= [
                (prim::UNDEF, PrimLit::Undef),
                (prim::NULL, PrimLit::Null),
                (prim::TRUE, PrimLit::True),
                (prim::FALSE, PrimLit::False),
            ]
            .into_iter()
            .all(|(k, lit)| kinds & k == 0 || no(v, lit))
                && self.str_atoms(strs).iter().all(|&a| no(v, PrimLit::Str(a)));
        });
        if open {
            self.add_prim(dst, prim::UNDEF);
        }
    }

    /// May the solver String entry `x` (an atom spelled with `\u{1}`,
    /// `solve/strs.rs`, `strs_span.rs`) stand for the program constant `a`?
    /// Decided by the entry's definition; an entry kind not listed here:
    /// yes.
    fn entry_may_be(&self, x: crate::model::Atom, a: crate::model::Atom) -> bool {
        let lit = self.atoms[a as usize].clone();
        let free = |mid: &str, e: u128| {
            !mid.chars()
                .any(|c| c.is_ascii() && e & (1u128 << (c as u32)) != 0)
        };
        if let Some(sp) = self.atom_span(x) {
            return self.span_admits(&sp, &lit);
        }
        if let Some((p, e, sfx)) = self.atom_pfx_excl(x) {
            return lit.len() >= p.len() + sfx.len()
                && lit.starts_with(p)
                && lit.ends_with(sfx)
                && free(&lit[p.len()..lit.len() - sfx.len()], e);
        }
        if let Some((e, sfx)) = self.atom_excl(x) {
            return lit.ends_with(sfx) && free(&lit[..lit.len() - sfx.len()], e);
        }
        if let Some(p) = self.atom_prefix(x) {
            return lit.starts_with(p);
        }
        if let Some(sfx) = self.atom_suffix(x) {
            return lit.ends_with(sfx);
        }
        if let Some(c) = self.atom_infix(x) {
            return lit.contains(c);
        }
        true
    }

    /// Rule R-TYPEOF-STR: `typeof x` (ECMA-262 13.5.3, its table) is one
    /// String per value of `x`: "undefined", "object" for `null` and an
    /// object without [[Call]], "function" for one with it, "boolean",
    /// "number", "string", "symbol", "bigint". A Proxy (its [[Call]] is
    /// found during the solve) and an object of unsure callability give
    /// both "object" and "function", the same split as `guard::TYPEOF_OBJ`
    /// / `TYPEOF_FN`; the runtime has no [[IsHTMLDDA]] object. ⊤ and a
    /// marker alone give every name; a marker beside values waits for them.
    pub(in crate::solve::apply) fn typeof_value(
        &mut self,
        dst: NodeId,
        toks: Tokens<'_>,
        prim: u16,
    ) {
        const ALL: [&str; 8] = [
            "undefined",
            "object",
            "boolean",
            "number",
            "string",
            "symbol",
            "function",
            "bigint",
        ];
        let mut names: Vec<&'static str> = Vec::new();
        let mut push = |s: &'static str| {
            if !names.contains(&s) {
                names.push(s);
            }
        };
        for (b, s) in [
            (prim::UNDEF, "undefined"),
            (prim::NULL, "object"),
            (prim::BOOL, "boolean"),
            (prim::NUM, "number"),
            (prim::STR, "string"),
            (prim::SYMBOL, "symbol"),
            (prim::BIGINT, "bigint"),
        ] {
            if prim & b != 0 {
                push(s);
            }
        }
        // The decline sentinel of a settled resume is no language value.
        if prim & prim::DECLINED != 0 {
            ALL.into_iter().for_each(&mut push);
        }
        for &t in toks {
            if t == TOP || (self.is_marker(t) && !self.beside_values(t)) {
                ALL.into_iter().for_each(&mut push);
            } else if self.is_marker(t) {
                continue;
            } else if matches!(self.toks[t as usize], TokKind::Proxy(_)) {
                push("object");
                push("function");
            } else if self.typeof_function_tok(t) {
                push("function");
            } else if crate::builtins::never_callable(self, t) {
                push("object");
            } else {
                push("object");
                push("function");
            }
        }
        // Negative control (`PERRY_FACTS_SABOTAGE=typeofstr`): never
        // "function", a wrong claim the dead-site trap must stop on.
        if self.typeof_str_sabotage {
            names.retain(|&s| s != "function");
        }
        if names.is_empty() {
            return;
        }
        let mut atoms: Vec<crate::model::Atom> = names.iter().map(|s| self.atom(s)).collect();
        atoms.sort_unstable();
        atoms.dedup();
        let set = self.str_set(&atoms);
        self.add_s(dst, &[], prim::STR, set);
    }
}

/// One value of a node for a strict compare with a String, Boolean, `null`,
/// `undefined` or well-known Symbol literal (`Model::prim_vals`).
#[derive(Clone, Copy)]
enum PrimVal {
    /// ⊤, a marker alone or the decline sentinel: anything.
    Any,
    /// An object.
    Object,
    /// The values of one primitive kind but String and Symbol (one `prim`
    /// bit).
    Kind(u16),
    /// Any String.
    AnyStr,
    /// One entry of a finite String set: a constant or a solver entry.
    Str(crate::model::Atom),
    /// A Symbol of unknown identity.
    AnySym,
    /// The Symbols of one identity atom (`Node::syms`): one well-known
    /// Symbol, one `Symbol.for` key, or the Symbols of one `Symbol()` site.
    Sym(crate::model::Atom),
}
