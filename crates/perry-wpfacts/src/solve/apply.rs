//! Applying a constraint to a node's new tokens: `apply_inner` dispatches
//! each `Cons` to the rule group that owns it.

use super::*;

mod calls;
mod define;
mod filters;
mod keyed;
mod loads;
mod proto;
mod store_out;

impl Model {
    pub(super) fn apply_inner(&mut self, n: NodeId, c: &Cons, toks: Tokens<'_>, prim: u16) {
        match *c {
            Cons::Identity { .. }
            | Cons::Detached { .. }
            | Cons::HasProp { .. }
            | Cons::ChainSet { .. }
            | Cons::ChainRecv { .. }
            | Cons::DefineOwn { .. }
            | Cons::FwdLoad { .. }
            | Cons::FwdStore { .. }
            | Cons::OwnProp { .. }
            | Cons::DeleteIdx { .. }
            | Cons::Meta { .. }
            | Cons::Load { .. }
            | Cons::ProtoKey { .. }
            | Cons::CjsPublish { .. }
            | Cons::LenIndex { .. }
            | Cons::LenPermuted { .. }
            | Cons::IndexHole { .. }
            | Cons::IndexHoleIn { .. }
            | Cons::IndexKept { .. }
            | Cons::MapEntryAt { .. }
            | Cons::OwnValues { .. }
            | Cons::OwnKeys { .. }
            | Cons::OwnNames { .. }
            | Cons::OwnDescValues { .. }
            | Cons::Store { .. } => self.apply_loads(n, c, toks, prim),
            Cons::Call { .. }
            | Cons::CallThis { .. }
            | Cons::New { .. }
            | Cons::NewProgram { .. }
            | Cons::FromArrayLike { .. }
            | Cons::ReflectNew { .. }
            | Cons::ReflectNewTarget { .. }
            | Cons::NewNamed { .. }
            | Cons::MCall { .. }
            | Cons::Chain { .. }
            | Cons::Raise { .. }
            | Cons::HandRaise { .. }
            | Cons::InterpRuns { .. }
            | Cons::TopSink { .. }
            | Cons::RuntimeStore { .. }
            | Cons::OwnOnly { .. }
            | Cons::CallerValue { .. }
            | Cons::HandOver { .. } => self.apply_invoke(n, c, toks, prim),
            Cons::StoreOut { .. } | Cons::ContractThis { .. } | Cons::OverrideThis { .. } => {
                self.apply_store_out(c, toks, prim)
            }
            Cons::Guard { .. }
            | Cons::RecordEntry { .. }
            | Cons::SpreadOther { .. }
            | Cons::SpreadForeign { .. }
            | Cons::SpreadPosSrc { .. }
            | Cons::ArrayRecordEntry { .. }
            | Cons::Defined { .. }
            | Cons::NotNullish { .. }
            | Cons::NotUndefined { .. }
            | Cons::NotNull { .. }
            | Cons::TypeIs { .. }
            | Cons::ProtoObjects { .. }
            | Cons::NotBuffer { .. }
            | Cons::NotObjectProto { .. }
            | Cons::NotError { .. }
            | Cons::NotRegExp { .. } => self.apply_narrow(n, c, toks, prim),
            Cons::FieldTruthy { .. }
            | Cons::Objects { .. }
            | Cons::Fulfil { .. }
            | Cons::Falsy { .. }
            | Cons::TopIfAny { .. }
            | Cons::RequireSpec { .. }
            | Cons::TopIfTop { .. } => self.apply_truthy(n, c, toks, prim),
            Cons::DeleteKey { .. }
            | Cons::Hard { .. }
            | Cons::Miss { .. }
            | Cons::DefineKey { .. }
            | Cons::DefineAll { .. }
            | Cons::DefineDesc { .. }
            | Cons::AddsKeys { .. }
            | Cons::Implicit { .. }
            | Cons::BoundCall { .. }
            | Cons::HasInstance { .. }
            | Cons::UnnamedSet { .. }
            | Cons::CreateProto { .. } => self.apply_define(n, c, toks, prim),
            Cons::ChainUnion { .. }
            | Cons::ProtoClosure { .. }
            | Cons::AnyAccessors { .. }
            | Cons::ProtoMethods { .. }
            | Cons::StoreTopProto { .. }
            | Cons::Super { .. }
            | Cons::SuperFrom { .. }
            | Cons::HolderStep { .. }
            | Cons::VisitHolders { .. }
            | Cons::VisitStop { .. } => self.apply_proto_chain(c, toks),
            Cons::SuperCtor { .. }
            | Cons::SuperCtorParent { .. }
            | Cons::BirthField { .. }
            | Cons::ThisFrom { .. } => self.apply_super_ctor(c, toks),
            Cons::Accessor { .. }
            | Cons::AnnexBDefine { .. }
            | Cons::AnnexBLookup { .. }
            | Cons::AccessorInstall { .. } => self.apply_accessor(n, c, toks, prim),
            Cons::ProtoFrom { .. }
            | Cons::ProtoGiven { .. }
            | Cons::ParentGiven { .. }
            | Cons::ProtoOf { .. }
            | Cons::ProtoValues { .. }
            | Cons::PlainKey { .. } => self.apply_proto_given(c, toks, prim),
            Cons::IterNext { .. }
            | Cons::IdxLoad { .. }
            | Cons::EnumLoad { .. }
            | Cons::EnumChain { .. }
            | Cons::ForInAcc { .. }
            | Cons::OwnDescAcc { .. }
            | Cons::ForInMeet { .. }
            | Cons::ElemUndef { .. }
            | Cons::IdxOwnLoad { .. }
            | Cons::IdxOwnKey { .. }
            | Cons::OwnGate { .. }
            | Cons::OwnTest { .. } => self.apply_enumerate(n, c, toks, prim),
            Cons::IdxKey { .. }
            | Cons::IdxMCall { .. }
            | Cons::IdxKeyCall { .. }
            | Cons::ForInBody { .. }
            | Cons::ForInKeys { .. } => self.apply_idx_key(n, c, toks, prim),
            Cons::DefineAnyKey {
                o,
                key,
                value,
                get,
                set,
                site,
                reason,
                accessor,
                desc,
            } => {
                let d = crate::model::DefineAny {
                    o,
                    key,
                    value,
                    get,
                    set,
                    site,
                    reason,
                    accessor,
                    desc,
                };
                self.define_computed_key(d);
            }
            Cons::DefineKeyed {
                o,
                reason,
                accessor,
            } => {
                if let Some(k) = self.keyed_once(n, o, 0) {
                    let dk = k.unwrap_or_else(|| self.atom(crate::STAR_KEY));
                    self.define_on.insert((o, dk, !accessor));
                    match k {
                        Some(key) => self.cons(
                            o,
                            Cons::DefineKey {
                                key,
                                data: !accessor,
                                reason,
                            },
                        ),
                        None => self.cons(
                            o,
                            Cons::Hard {
                                kind: Hard::E5DefineProperty,
                                reason,
                            },
                        ),
                    }
                }
            }
            Cons::DeleteKeyed {
                o,
                reason,
                enum_subject,
            } => self.delete_keyed(n, o, reason, enum_subject),
            Cons::DeleteEnum { reason } => {
                for &t in toks {
                    if t != TOP && builtins::global_object(self, t) && !self.unit_mode {
                        self.delete_global_enum(t, reason);
                    } else {
                        self.mark_hard(t, Hard::E7Delete, reason);
                    }
                }
            }
            Cons::DeleteEnumWhen { t, key, reason } => {
                if !toks.is_empty() || prim != 0 {
                    match key {
                        Some(a) => self.delete_global_key(t, a),
                        None => {
                            self.mark_hard(t, Hard::E7Delete, reason);
                        }
                    }
                }
            }
            Cons::StoreKeyed {
                o,
                src,
                site,
                subj,
                region,
            } => {
                // FORIN1: a key that holds String constants only (a shared
                // for-in run over the keys `for_in_keys` lists,
                // `for_in_named_run`) is one of them: a named store per
                // constant, made as constants arrive. A key that turns any
                // String later takes the rule below, and so does one holding
                // a solver spelling (`const_str_key`): the any-String entry
                // of a reflective key (`reflective_key_strs`) names every
                // key, not the one its spelling is.
                let ks = self.nodes[n as usize].strs;
                if !self.key_nodes.contains_key(&n) && self.const_str_key(n) {
                    for i in 0..self.str_atoms(ks).len() {
                        let a = self.str_atoms(ks)[i];
                        if self.keyed_named.insert((n, src, a)) {
                            self.cons(
                                o,
                                Cons::Store {
                                    key: Key::Named(a),
                                    src,
                                    site,
                                    region,
                                },
                            );
                        }
                    }
                } else if let Some(k) = self.keyed_once(n, src, 1) {
                    // The key of a for-in run is a String: EnumerateObjectProperties
                    // never returns a Symbol key (ECMA-262 14.7.5.9, 14.7.5.10).
                    // An unknown one stores under the keys the subject
                    // enumerates (ENUM3), or else under the any-String shape,
                    // which never names a symbol-keyed property (`key_may_name_str`).
                    match k {
                        Some(a) => self.cons(
                            o,
                            Cons::Store {
                                key: Key::Named(a),
                                src,
                                site,
                                region,
                            },
                        ),
                        None if subj != NO_NODE => self.cons(
                            subj,
                            Cons::EnumKeyStore {
                                o,
                                src,
                                site,
                                from: None,
                            },
                        ),
                        None => self.enum_key_any(o, src, site),
                    }
                }
            }
            Cons::EnumKeyStore { o, src, site, from } => {
                self.enum_key_store(n, o, src, site, from, toks, prim)
            }
            Cons::EnumKeyAny { o, src, site } => {
                if !toks.is_empty() || prim != 0 {
                    if super::own_read::enum_diag() {
                        self.enum_diag_any(n, site, toks);
                    }
                    self.enum_key_any(o, src, site);
                }
            }
            Cons::StoreIndexed {
                o,
                src,
                site,
                shape,
                region,
            } => {
                // DECISIONS 217(c) for stores: a Number key (ToPropertyKey:
                // its ToString, a numeric name, `numeric_key`) writes an
                // holder's numeric properties, never a nonnumeric name.
                // A key's string constants (`Node::strs`, DESIGN SEEDKV)
                // and `true`, `false`, `null`, `undefined` are the names
                // they spell, an index string the numeric properties;
                // any string, a symbol, a BigInt or an object retains an
                // Any store.
                let strs = self.nodes[n as usize].strs;
                let mut index = prim & prim::NUM != 0;
                let mut names: Vec<Atom> = Vec::new();
                let mut index_strs: Vec<i64> = Vec::new();
                // Rule M3: a known prefix writes the names it admits
                // (`prefix_key_shape`); one that may spell a Number key is
                // any string.
                let mut prefixed: Vec<(Atom, KeyShapeId)> = Vec::new();
                let mut any_prefix = false;
                if prim & prim::STR != 0 {
                    for i in 0..self.str_atoms(strs).len() {
                        let a = self.str_atoms(strs)[i];
                        if self.atom_is_mark(a) {
                            // Rule STORE-ENTRY: an entry writes the names it
                            // may spell, as its read reads them.
                            match self.entry_key_shape(a) {
                                0 => any_prefix = true,
                                s => prefixed.push((a, s)),
                            }
                        } else if super::strs::index_string(&self.atoms[a as usize]) {
                            index = true;
                            index_strs.push(self.atoms[a as usize].parse::<i64>().unwrap_or(-1));
                        } else {
                            names.push(a);
                        }
                    }
                }
                for (bit, keys) in [
                    (prim::BOOL, &["true", "false"][..]),
                    (prim::NULL, &["null"][..]),
                    (prim::UNDEF, &["undefined"][..]),
                ] {
                    if prim & bit != 0 {
                        names.extend(keys.iter().map(|k| self.atom(k)));
                    }
                }
                // Every index store names its index interval before the
                // element store below reaches the holders (`Cons::LenIndex`,
                // `arr_len`): a Number key its interval, an index string
                // its value.
                let mut len_ivs: Vec<Iv> = Vec::new();
                if prim & prim::NUM != 0 {
                    len_ivs.push(self.range_input(n));
                }
                len_ivs.extend(index_strs.iter().map(|&v| Iv::int(v, v)));
                for iv in len_ivs {
                    self.indexed_store_sites.insert(site);
                    self.len_index_stores.insert(o);
                    if self.len_index_done.insert((site, o, iv.lo, iv.hi)) {
                        self.cons(
                            o,
                            Cons::LenIndex {
                                lo: iv.lo,
                                hi: iv.hi,
                            },
                        );
                    }
                }
                if index && self.index_store_done.insert((n, o, src, site, 1)) {
                    // A key that is one numeric literal and nothing else
                    // writes that index alone: a rest array's index slot
                    // (`store_into`), an ordinary object's own property of
                    // that name, any other holder's elements. So does the
                    // key of a run of one Number (rule REQLIT, `key_nodes`).
                    let one = self
                        .num_literal_index(n)
                        .or_else(|| self.num_run_key(n))
                        .filter(|_| prim == prim::NUM && index_strs.is_empty());
                    let ek = match one {
                        Some(i) => Key::Named(self.atom(&format!("[[Index{i}]]"))),
                        None => self.elem_key(),
                    };
                    self.cons(
                        o,
                        Cons::Store {
                            key: ek,
                            src,
                            site,
                            region,
                        },
                    );
                }
                if index {
                    // `a[i] = v` may write past the end; `push` appends. At
                    // a site whose key is at most the length
                    // (`inbounds_sites`) it does not, while the key is a
                    // Number and nothing else (a key that may be anything
                    // else was not what gen compared).
                    let node = &self.nodes[n as usize];
                    let kept = self.inbounds_store
                        && (self.inbounds_sabotage || self.inbounds_sites.contains(&site))
                        && node.prim == prim::NUM
                        && node.pts.is_empty()
                        && index_strs.is_empty();
                    // A key of Numbers only: its interval against the
                    // length decides the hole (`index_hole_in`).
                    let num =
                        node.prim == prim::NUM && node.pts.is_empty() && index_strs.is_empty();
                    let (kind, c) = match (kept, num) {
                        (true, _) => (3, Cons::IndexKept),
                        (false, true) => (5, Cons::IndexHoleIn { key: n }),
                        (false, false) => (4, Cons::IndexHole),
                    };
                    if self.index_store_done.insert((n, o, src, site, kind)) {
                        self.cons(o, c);
                    }
                }
                // A key that may be no String (an object to ToPrimitive, a
                // symbol, a BigInt) keeps the any-key store; any String
                // stores under the any-String shape, which never names a
                // symbol-keyed property (`key_may_name_str`).
                // ECMA-262 7.1.19 ToPropertyKey: an object key is
                // ToPrimitive(key, string) (7.1.1): what its `@@toPrimitive` /
                // `toString` / `valueOf` returns (`to_prim_ret`; an object
                // result is no key: TypeError or the next method). It
                // stores under that result's key (this rule on that node).
                // ⊤, a marker or a token without the protocol's result keep
                // the any-key store. For every receiver (R-INSPKEY): a
                // String result never writes a symbol-keyed property such as
                // the inspect hook. In a result node, ⊤ or a marker (no
                // primitive bits: `add_top_inner`) may be a Symbol and keeps
                // the any-key store.
                let ret_node = self.to_prim_ret_nodes.contains(&n);
                let mut obj_key = false;
                if ret_node {
                    obj_key = toks.iter().any(|&t| t == TOP || self.is_marker(t));
                } else {
                    let r = self.reason("ToPropertyKey");
                    for &t in toks {
                        let ret = match t != TOP && !self.is_marker(t) {
                            true => {
                                self.implicit(
                                    t,
                                    r,
                                    crate::model::Protocol::ToPrimitive,
                                    self.thrown,
                                );
                                self.to_prim_ret.get(&t).copied()
                            }
                            false => None,
                        };
                        match ret {
                            Some(ret) => {
                                if self.to_prim_key_done.insert((ret, o, site)) {
                                    self.cons(
                                        ret,
                                        Cons::StoreIndexed {
                                            o,
                                            src,
                                            site,
                                            shape,
                                            region,
                                        },
                                    );
                                }
                            }
                            None => obj_key = true,
                        }
                    }
                }
                let not_str = obj_key || prim & (prim::SYMBOL | prim::BIGINT) != 0;
                // ECMA-262 7.1.19: a key that is a Number or a BigInt and
                // nothing else (no String, no Symbol, no object, not ⊤) is
                // ToString of one: decimal digits, never a non-digit name.
                // Its store is the `DIGITS` key's (`store_into`); a key
                // that later holds more stores the Any key as well.
                let digits = (toks.is_empty() || ret_node)
                    && prim & prim::BIGINT != 0
                    && prim & !(prim::NUM | prim::BIGINT) == 0;
                let any = not_str || (prim & prim::STR != 0 && strs == STRS_TOP) || any_prefix;
                // An Any store under no shape or the any-String shape (this
                // pop's or an earlier one's) is every name's.
                if shape == 0
                    && (any
                        || self.index_store_done.contains(&(n, o, src, site, 0))
                        || self.index_store_done.contains(&(n, o, src, site, 2)))
                {
                    names.clear();
                    prefixed.clear();
                }
                for (a, s) in prefixed {
                    if self.str_store_done.insert((n, o, src, site, a)) {
                        self.cons(
                            o,
                            Cons::Store {
                                key: Key::Any(s),
                                src,
                                site,
                                region,
                            },
                        );
                    }
                }
                for a in names {
                    if self.str_store_done.insert((n, o, src, site, a)) {
                        self.cons(
                            o,
                            Cons::Store {
                                key: Key::Named(a),
                                src,
                                site,
                                region,
                            },
                        );
                    }
                }
                let (kind, shape) = match shape == 0 && !not_str {
                    true => (2, self.any_string_shape()),
                    false => (0, shape),
                };
                if digits {
                    if self.index_store_done.insert((n, o, src, site, 5)) {
                        let key = self.digits_key();
                        self.cons(
                            o,
                            Cons::Store {
                                key,
                                src,
                                site,
                                region,
                            },
                        );
                    }
                } else if any && self.index_store_done.insert((n, o, src, site, kind)) {
                    // Diagnostic (off: one flag read): why a store keeps the any key.
                    if shape == 0 && crate::derive::why_indexed() {
                        let f = self
                            .stores
                            .get(site as usize)
                            .and_then(|x| self.funcs.get(x.func as usize))
                            .map_or("?", |f| f.name.as_str());
                        let nd = &self.nodes[n as usize];
                        eprintln!(
                            "WHY_ANYKEY {f} site={site} key={n} prim={:#x} strs_top={} dropped={} toks={:?}",
                            prim, strs == STRS_TOP, nd.dropped,
                            toks.iter().take(4).map(|&t| self.tok_name(t)).collect::<Vec<_>>()
                        );
                    }
                    self.cons(
                        o,
                        Cons::Store {
                            key: Key::Any(shape),
                            src,
                            site,
                            region,
                        },
                    );
                }
            }
            Cons::AccessorKeyed { holder, f, setter } => {
                if let Some(k) = self.keyed_once(n, f, 2 + setter as u8) {
                    let key = k.unwrap_or_else(|| self.atom(crate::STAR_KEY));
                    self.cons(
                        f,
                        Cons::Accessor {
                            holder,
                            key,
                            setter,
                        },
                    );
                }
            }
            Cons::Range {
                op,
                other,
                dst,
                right,
            } => {
                // A code rule clips the operand's Strings by the literal's
                // code; its result is a code interval (`Node::crange`).
                if let RangeOp::SClip(k) = op {
                    let me = self.crange_input(n);
                    let ot = if other == NO_NODE {
                        Iv::TOP
                    } else {
                        self.crange_input(other)
                    };
                    let (l, r) = if right { (ot, me) } else { (me, ot) };
                    let iv = crate::model::range::eval(RangeOp::Clip(k), l, r);
                    if crate::solve::grow_crange(&mut self.nodes[dst as usize], iv) {
                        let d = &mut self.nodes[dst as usize];
                        if !d.in_wl {
                            d.in_wl = true;
                            self.wl.push_back(dst);
                        }
                    }
                    return;
                }
                let iv = if op == RangeOp::ToNumber {
                    self.to_number_range(n)
                } else {
                    // Rule NUM-PART: of an operand holding Numbers and
                    // Strings only, its Numbers alone take part (a) in a
                    // Number sum (ECMA-262 13.15.3 step 1.c: a pair with a
                    // String is a concatenation) and (b) as the guarded
                    // value of a clip (the clip bounds the guarded value's
                    // Numbers; its Strings pass as they are). A clip's bound
                    // operand converts (7.2.13, 7.2.14), so it keeps
                    // `range_input`.
                    let clip = matches!(op, RangeOp::Clip(_));
                    let input = |m: &Self, x: NodeId, part: bool| {
                        let nd = &m.nodes[x as usize];
                        if part
                            && nd.pts.is_empty()
                            && nd.prim & prim::NUM != 0
                            && nd.prim & !(prim::NUM | prim::STR) == 0
                        {
                            nd.range
                        } else {
                            m.range_input(x)
                        }
                    };
                    let me = input(self, n, op == RangeOp::Add || (clip && !right));
                    let ot = if other == NO_NODE {
                        Iv::EMPTY
                    } else {
                        input(self, other, op == RangeOp::Add || (clip && right))
                    };
                    let (l, r) = if right { (ot, me) } else { (me, ot) };
                    if self.range_sabotage && op == RangeOp::Add {
                        l
                    } else if self.exact_rule_sabotage && op == RangeOp::Add {
                        // Negative control (`exactrule`): a sum is the hull
                        // of its operands, not their sum.
                        l.join(r)
                    } else {
                        self.const_numbers
                            .then(|| crate::model::range::eval_exact(op, l, r))
                            .flatten()
                            .unwrap_or_else(|| {
                                crate::model::range::eval_with(op, l, r, self.zero_sign)
                            })
                    }
                };
                // Rule INT-OR-NAN: ToNumber/ToNumeric of an operand with no
                // fraction (NaN, an infinity, an integer within 2^53) has
                // none; `x + 1`, `x - 1` and `++`/`--` of one keep it (past
                // 2^53 a unit step rounds back to 2^53; NaN and the
                // infinities stay).
                let frac = !iv.within(Iv::int(-(1i64 << 53), 1i64 << 53))
                    && match op {
                        RangeOp::ToNumber => !self.no_frac_number(n, false),
                        RangeOp::Step(_) => !self.no_frac_number(n, true),
                        RangeOp::Add | RangeOp::Sub if other != NO_NODE => {
                            let one = Iv::int(-1, 1);
                            let (a, b) = if right { (other, n) } else { (n, other) };
                            let (ia, ib) = (self.range_input(a), self.range_input(b));
                            !((ib.within(one) && self.no_frac_number(a, true))
                                || (op == RangeOp::Add
                                    && ia.within(one)
                                    && self.no_frac_number(b, true)))
                        }
                        _ => true,
                    };
                let d = &mut self.nodes[dst as usize];
                let mut grew = if self.exact_rules {
                    crate::solve::grow_rule_range(d, iv)
                } else {
                    crate::solve::grow_range(d, iv)
                };
                if frac && !d.frac {
                    d.frac = true;
                    d.drange = true;
                    grew = true;
                }
                if grew {
                    let d = &mut self.nodes[dst as usize];
                    if !d.in_wl {
                        d.in_wl = true;
                        self.wl.push_back(dst);
                    }
                }
            }
            Cons::Arith { dst, other } => {
                let mut out = 0u16;
                // Objects go through ToPrimitive (user valueOf/toString).
                // ECMA-262 13.15.3: a BigInt beside a Number throws, so the
                // BigInt reaches the result only when `other` may be one.
                let big = if self.may_be_bigint(other) {
                    prim::BIGINT
                } else {
                    0
                };
                let objs = prim::NUM | big;
                // A described parameter's marker is no value (DECISIONS 74);
                // an argument marker is none while it stands for such
                // markers alone, and adds the kinds if it leaves (75).
                if toks.iter().any(|&t| !self.beside_values(t)) {
                    out |= objs;
                } else {
                    for &t in toks {
                        if self.beside_markers.contains(&t) {
                            self.beside_arith.entry(t).or_default().push((dst, objs));
                        }
                    }
                }
                if prim & prim::BIGINT != 0 {
                    out |= big;
                }
                if prim & (prim::NUM | prim::STR | prim::BOOL | prim::NULL | prim::UNDEF) != 0 {
                    out |= prim::NUM;
                }
                if out != 0 {
                    self.add_prim(dst, out);
                }
            }
            // Rule K7: the case map of the receiver keeps its infix entries.
            // Rule CONSOLE-PCT: a first argument that may hold `%` lets the
            // specifiers consume the later arguments.
            Cons::ConsoleFormat {
                reason,
                agg,
                region,
            } => {
                // Rule R2: `%o` formats its argument with depth 4
                // (util_format.rs:415), every other specifier under the
                // call's limit.
                let floor = if self.may_hold_pct_o(n) {
                    INSPECT_PCT_O_LIMIT
                } else {
                    INSPECT_DEFAULT_LIMIT
                };
                let fired = self.nodes[agg as usize]
                    .cons
                    .iter()
                    .filter_map(|c| match c {
                        Cons::Implicit {
                            proto: Protocol::Inspect(at),
                            ..
                        } => Some(at.limit),
                        _ => None,
                    })
                    .max()
                    .is_some_and(|l| l >= floor.max(self.inspect_raised));
                if !fired && self.may_hold_percent(n) {
                    // `PERRY_WPF_IMPLSRC=1`: the first argument that lets
                    // the specifiers consume (its tokens and String entries).
                    if crate::solve::implsrc_on() {
                        self.console_pct_why(n);
                    }
                    self.console_inspect(agg, reason, false, region, floor, true);
                }
            }
            Cons::ObjTagProbe { t, key } => {
                // What each [[Get]] may give without another string: 7.1.1
                // GetMethod(@@toPrimitive) is undefined for undefined and
                // null; 7.1.1.1 OrdinaryToPrimitive skips a `toString` or
                // `valueOf` that is not callable (every primitive: with
                // neither left it throws, no string), so only the
                // intrinsic functions may be objects there; 20.1.3.6 step
                // 15 uses the builtin tag for a @@toStringTag that is not
                // a String. The read gives `undefined` beside the inherited
                // member while the own key is not surely present.
                let prim_ok = match key {
                    0 => prim::UNDEF | prim::NULL,
                    3 => !prim::STR,
                    _ => !0,
                };
                let name = if key == 1 { "toString" } else { "valueOf" };
                let ok = prim & !prim_ok == 0
                    && toks
                        .iter()
                        .all(|&f| (key == 1 || key == 2) && self.object_proto_native(f, name));
                if !ok {
                    self.objtag_widen(t);
                }
            }
            Cons::CaseMap { dst, upper } => {
                let strs = self.case_map_strs(n, upper);
                let strs = self.run_born(strs);
                self.add_s(dst, &[], prim::STR, strs);
            }
            Cons::Plus {
                str,
                num,
                other,
                right,
            } => {
                let mut s = 0u16;
                let mut k = 0u16;
                // Objects go through ToPrimitive (user valueOf/toString): a
                // String or a numeric value. Markers as in `Arith`; a BigInt
                // sum needs both operands to be BigInts (as in `Arith`).
                let big = if self.may_be_bigint(other) {
                    prim::BIGINT
                } else {
                    0
                };
                if toks.iter().any(|&t| !self.beside_values(t)) {
                    s |= prim::STR;
                    k |= prim::NUM | big;
                } else {
                    for &t in toks {
                        if self.beside_markers.contains(&t) {
                            let later = self.beside_arith.entry(t).or_default();
                            later.push((str, prim::STR));
                            later.push((num, prim::NUM | prim::BIGINT));
                        }
                    }
                }
                if prim & prim::STR != 0 {
                    s |= prim::STR;
                }
                if prim & prim::BIGINT != 0 {
                    k |= big;
                }
                if prim & (prim::NUM | prim::BOOL | prim::NULL | prim::UNDEF) != 0 {
                    k |= prim::NUM;
                }
                if s != 0 {
                    // Rule M3: the result's strings are the pair's
                    // (`plus_strs`); nothing while one operand holds no
                    // value yet (its own rule adds them when it does).
                    let (strs, gated) = match (other, right) {
                        (NO_NODE, _) => (STRS_TOP, false),
                        (o, false) => {
                            self.objtag_sink = Some(str);
                            let r = self.plus_strs(n, o);
                            self.objtag_sink = None;
                            r
                        }
                        (o, true) => {
                            self.objtag_sink = Some(str);
                            let r = self.plus_strs(o, n);
                            self.objtag_sink = None;
                            r
                        }
                    };
                    if gated && strs != STRS_TOP {
                        self.realm_str_dsts.push(str);
                    }
                    if strs != STRS_NONE {
                        let strs = self.run_born(strs);
                        self.add_s(str, &[], s, strs);
                    }
                }
                if k != 0 {
                    self.add_prim(num, k);
                }
            }
            Cons::ArrayLenArg { dst } => {
                self.add_tokens(dst, toks, prim & !prim::NUM);
            }
            Cons::ViewedBuffer { view, fresh, share } => {
                let a = self.atom(VIEWED_BUFFER);
                let f = self.field(view, a);
                let mut made = prim != 0;
                for &t in toks {
                    if t == TOP {
                        self.add_top(f, |_| {
                            "buffer of a view over a value of unknown code".into()
                        });
                        continue;
                    }
                    let what = match self.toks[t as usize] {
                        TokKind::Obj(tm, _) => match self.tmpls[tm as usize].kind {
                            TmplKind::BObj { what, .. } => what,
                            _ => "",
                        },
                        _ => "",
                    };
                    match (share, what) {
                        (true, "TypedArray" | "Buffer" | "DataView") => {
                            let src = self.field(t, a);
                            self.edge(src, f);
                        }
                        (false, "ArrayBuffer" | "SharedArrayBuffer") => self.add_tok(f, t),
                        _ => made = true,
                    }
                }
                if let (true, false, Some(fresh)) = (made, share, fresh) {
                    self.add_tok(f, fresh);
                }
            }
            // Rule RT: an `exec` record's derived captures.
            // Rule M6: String.prototype.replace of constants.
            Cons::StrReplace {
                dst,
                recv,
                search,
                repl,
            } => {
                if let Some(s) = self.replace_strs(recv, search, repl) {
                    let s = self.run_born(s);
                    self.add_s(dst, &[], prim::STR, s);
                }
            }
            // Rules KEY2a / KEY2b: indexOf / lastIndexOf and substring of
            // constants.
            Cons::StrIndex {
                dst,
                recv,
                search,
                last,
            } => self.str_index(dst, recv, search, last),
            Cons::StrSubstring {
                dst,
                recv,
                start,
                end,
            } => self.str_substring(dst, recv, start, end),
            // Rule M9: RegExp.prototype[@@replace] of a global one-class
            // pattern.
            Cons::ClassReplace { dst, tok, repl } => {
                if let Some(s) = self.class_replace_strs(tok, repl) {
                    if s != STRS_TOP {
                        self.realm_str_dsts.push(dst);
                    }
                    let s = self.run_born(s);
                    self.add_s(dst, &[], prim::STR, s);
                }
            }
            // Rule M7: the pattern of `new RegExp(P)`.
            Cons::RegExpPattern { tok } => self.regexp_pattern(n, tok),
            Cons::Captures { rec, pat } => {
                for (g, p, s) in self.capture_strs(n, pat) {
                    if p != 0 {
                        let slot = self.index_slot(rec, g);
                        let s = self.run_born(s);
                        self.add_s(slot, &[], p, s);
                    }
                }
            }
            Cons::ShareBuffer { ta } => {
                for &t in toks {
                    let shared = t == TOP
                        || matches!(self.toks[t as usize], TokKind::Obj(tm, _)
                            if self.tmpls[tm as usize].kind.typed_storage());
                    if shared {
                        let r = self.reason("B1 typed array over a shared buffer");
                        self.mark_hard(ta, Hard::B1Exposed, r);
                    }
                }
            }
            Cons::ThisTo { origin } => {
                let calls = self
                    .via_calls
                    .get(&(n, origin))
                    .cloned()
                    .unwrap_or_default();
                for &t in toks {
                    // Each receiver binds every call looked up through
                    // this node: solve work per call.
                    self.charge_work(calls.len() as u64);
                    if self.past_work_bound() {
                        break;
                    }
                    self.this_to(t, origin, &calls);
                    self.this_calls(t, origin, &calls);
                }
            }
            Cons::CallArgs { call } => {
                for &t in toks {
                    self.call_args(call, t);
                }
            }
            Cons::RetInto { call, run } => {
                // The run's result is the call's: its Numbers keep their
                // interval.
                let saved = self.cur_range.replace(self.rg(n));
                self.ret_into(call, run, toks, prim);
                self.cur_range = saved;
            }
            Cons::ArgInto { call, run, i } => self.arg_into(call, run, i, toks),
            Cons::Spread { into, site } => {
                // A primitive source copies no key surely (`null`,
                // `undefined`: none at all).
                if prim != 0 {
                    if let Some(&tm) = self.lit_spread_site.get(&site) {
                        self.spread_source(tm, site, Vec::new());
                    }
                }
                // A String source is ToObject'd (20.1.2.1 step 3.a.i, 13.2.5.5
                // CopyDataProperties): its own enumerable keys are its indices,
                // their values its one-character Strings (10.4.3.5); each
                // target gets a String under an index key.
                if prim & prim::STR != 0
                    && self
                        .idx_done
                        .insert((n, TOP, into, crate::model::IDX_SPREAD_STR))
                {
                    let v = self.node_l("spread-string-chars");
                    self.add_prim(v, prim::STR);
                    let key = self.elem_key();
                    self.cons(
                        into,
                        Cons::Store {
                            key,
                            src: v,
                            site,
                            region: self.thrown,
                        },
                    );
                }
                for &s in toks {
                    self.cons(
                        into,
                        Cons::SpreadFrom {
                            src: s,
                            site,
                            from: n,
                        },
                    );
                }
            }
            Cons::JsonCopy { dst, site, arr, at } => {
                self.json_rt_apply(dst, site, arr, at, toks, prim)
            }
            Cons::SpreadFrom { src, site, from } => {
                for &d in toks {
                    // A copy into an Array (`Object.assign`) may write any
                    // index, past its end too.
                    self.len_event(d, site, false);
                    self.arr_len_top(d);
                    self.spread_into(src, d, site, from);
                }
            }
            Cons::OwnComputedKey { key, val } => {
                for &t in toks {
                    if t == TOP {
                        continue;
                    }
                    let e = self.own_computed.entry(t).or_default();
                    if e.contains(&(key, val)) {
                        continue;
                    }
                    e.push((key, val));
                    for (d, site) in self.assign_into.get(&t).cloned().unwrap_or_default() {
                        self.cons(
                            key,
                            Cons::ProtoKeySet {
                                target: d,
                                val,
                                site,
                            },
                        );
                    }
                }
            }
            Cons::ProtoKeySet { target, val, site } => {
                if self.key_may_be_proto(n) && self.proto_key_set.insert((n, target, site)) {
                    let pk = Key::Named(self.atom("__proto__"));
                    self.store_into(target, pk, val, site);
                }
            }
            Cons::NativeThis { call, f } => self.native_this(call, f, toks, prim),
            Cons::ThisInst { call, ft } => {
                for &t in toks {
                    self.bind_layout(call, ft, Some(t), 0);
                }
                if prim != 0 {
                    self.bind_layout(call, ft, None, prim);
                }
            }
            // Rule PXCALL: a value of Proxy `p`'s target that may be
            // callable (not an ordinary object without [[Call]],
            // `no_call_tok`; a marker, ⊤ or a builtin may be one) gives `p`
            // its [[Call]]. A Proxy here reaches `proxy_apply` instead.
            Cons::ProxyCallee { p } => {
                if toks.iter().any(|&t| !self.no_call_tok(t)) {
                    self.proxy_callable(p);
                }
            }
            Cons::BuiltinCallee => {
                for &t in toks {
                    if self.per_receiver_callee(t) {
                        self.builtin_callee.insert(n);
                        let sites = self.callee_sites.get(&n).cloned().unwrap_or_default();
                        for (call, origin) in sites {
                            self.call_tok(call, t, Some(origin));
                        }
                    }
                }
            }
            Cons::NativeParent {
                tm,
                expected,
                reason,
            } => {
                // Rule NULLPARENT: a `null` among the values makes no
                // instance. ClassDefinitionEvaluation (ECMA-262 15.7.14 step
                // 8.b) gives the class object %Function.prototype% as its
                // [[Prototype]]; the derived [[Construct]] binds no `this`
                // before `super()` (10.2.2), and SuperCall finds no
                // constructor there and throws a TypeError (13.3.7.1 steps
                // 4-5). No instance exists under the null and nothing reaches
                // unknown code; the instances the other values make are the
                // only ones.
                let mut other = false;
                let mut class_parent = false;
                for &t in toks {
                    if t == expected {
                        continue;
                    }
                    match self.toks[t as usize] {
                        // A program class (`g[k] = P` lets the global name
                        // `Error` read `P`) is modeled code, not unknown
                        // code: `super()` follows the live edge and runs its
                        // constructor, the class object's [[Prototype]]
                        // receives it (`feed_parent`), and the instances'
                        // chain continues at its prototype object
                        // (ClassDefinitionEvaluation: protoParent is the
                        // value's `prototype`, which a class keeps
                        // non-writable). As for a name-linked program parent
                        // whose evaluated value is not one class
                        // (`settle_parent_values`), the instance is hard E11
                        // and its parent unsettled; nothing escapes. A class
                        // with `tm` on its own chain does not exist yet when
                        // the `extends` of `tm` is evaluated: never its value.
                        TokKind::ClassObj(p) => {
                            class_parent = true;
                            if !self.has_ancestor(p, tm) {
                                let own = self.tok(TokKind::Proto(self.constructor_origin(tm)));
                                let pn = self.proto_node(own);
                                let pp = self.tok(TokKind::Proto(self.constructor_origin(p)));
                                self.add_tok(pn, pp);
                            }
                        }
                        _ => {
                            self.escape(t, reason);
                            other = true;
                        }
                    }
                }
                if other || class_parent {
                    let inst = self.tok(TokKind::Obj(tm, NO_CTX));
                    if other {
                        self.escape(inst, reason);
                    }
                    self.mark_hard(inst, Hard::E11ReflectConstruct, reason);
                }
            }
            Cons::NewTargetHard { reason } => {
                for &t in toks {
                    match self.toks[t as usize] {
                        TokKind::ClassObj(tm) => {
                            let inst = self.tok(TokKind::Obj(tm, NO_CTX));
                            self.mark_hard(inst, Hard::E11ReflectConstruct, reason);
                        }
                        // DECISIONS 210: another unit's constructor function:
                        // the hard mark lands on its owner's layout (a census
                        // report); unpublished, the function escapes.
                        TokKind::Func(f, _) if self.foreign_ctor.contains_key(&f) => {
                            match self.foreign_ctor[&f] {
                                Some((_, tm)) => {
                                    let inst = self.tok(TokKind::Obj(tm, NO_CTX));
                                    self.mark_hard(inst, Hard::E11ReflectConstruct, reason);
                                }
                                None => self.escape(t, reason),
                            }
                        }
                        TokKind::Func(f, _) => {
                            let tm = self.fn_inst_template(f);
                            let inst = self.tok(TokKind::Obj(tm, NO_CTX));
                            self.mark_hard(inst, Hard::E11ReflectConstruct, reason);
                        }
                        _ => {}
                    }
                }
            }
        }
    }
}

impl Model {
    /// ECMA-262 13.15.3 ApplyStringOrNumericBinaryOperator: ToNumeric of
    /// both operands, and a TypeError when one is a BigInt and the other a
    /// Number. `other` (a binary operator's other operand) may be a BigInt
    /// after ToNumeric when it holds a BigInt or any value whose
    /// ToPrimitive may return one (an object, ⊤, a marker); `NO_NODE` (a
    /// unary operator) puts no condition.
    pub(super) fn may_be_bigint(&self, other: NodeId) -> bool {
        if other == NO_NODE {
            return true;
        }
        let o = &self.nodes[other as usize];
        o.prim & prim::BIGINT != 0 || !o.pts.is_empty()
    }
}
