//! Field nodes of a token (named, any-key, numeric, private) and the spreads and export-star copies that feed them.

use super::*;

impl Model {
    /// `t` is a typed array, a Buffer or a DataView: it views an ArrayBuffer
    /// (`VIEWED_BUFFER`).
    pub(crate) fn array_buffer_view(&self, t: Tok) -> bool {
        matches!(&self.toks[t as usize], TokKind::Obj(tm, _)
            if matches!(self.tmpls[*tm as usize].kind,
                TmplKind::BObj { what: "TypedArray" | "Buffer" | "DataView", .. }))
    }

    /// `t` is a typed array or a Buffer, an integer-indexed exotic object
    /// (ECMA-262 10.4.5): its elements are Numbers (BigInts). Not a
    /// DataView, not a caller value.
    pub(crate) fn typed_array_elements(&self, t: Tok) -> bool {
        matches!(&self.toks[t as usize], TokKind::Obj(tm, _)
            if matches!(self.tmpls[*tm as usize].kind,
                TmplKind::BObj { what: "TypedArray" | "Buffer", .. }))
    }

    /// Rule C1: a [[Get]] of `length` on typed array `t` is the
    /// %TypedArray%.prototype accessor's getter, a Number (ECMA-262
    /// 23.2.3.21). A typed array has no own `length`, and no [[Set]] makes
    /// one: "length" is no CanonicalNumericIndexString (10.4.5.5), so the
    /// store is OrdinarySet, which finds the inherited accessor without a
    /// setter and fails (10.1.9.2), whatever the key or value. Only
    /// [[DefineOwnProperty]] makes an own `length` (E5 HARD, a named
    /// definition on a typed array included), and only a changed chain (E6
    /// HARD) or a redefined prototype accessor (`reshaped_keys`, DECISIONS
    /// 234) finds another `length`. Unknown code may do either to an
    /// escaped typed array. Every condition only turns false during a
    /// solve; `ta_len_open` then gives the reads the own field.
    ///
    /// Rule C1-B1: a HARD mark of kind B1 alone (a `.buffer` or
    /// `.byteOffset` read, a view over a buffer another holder has) keeps
    /// the getter. It hands out the view's BUFFER, and an ArrayBuffer
    /// refers to none of its views: a holder may write the bytes (canonical
    /// numeric keys, 10.4.5.15/16), resize (25.1.6.6), grow (25.2.5.3) or
    /// detach it (25.1.6.7/8, structuredClone's transfer), which changes
    /// only the Number the getter returns (23.2.3.21: TypedArrayLength, +0
    /// once out of bounds or detached), never where `length` is found. C1
    /// states the getter, not its value. Any other kind replaces B1 in
    /// `hard` (`mark_hard_walk`), and the replacement opens the gate.
    pub(crate) fn ta_length_getter(&self, t: Tok) -> bool {
        self.typed_array_elements(t)
            && !self.is_escaped(t)
            && self.hard.get(&t).is_none_or(|&(k, _)| k == Hard::B1Exposed)
            && !self.reshaped_any
            && !self
                .atom_index
                .get("length")
                .is_some_and(|a| self.reshaped_keys.contains(a))
            && !self.ta_len_gates.get(&t).is_some_and(|g| g.1)
            && (self.ta_len_chain_sabotage || self.birth_proto_kept(t))
    }

    /// Rule R-TALEN-CHAIN (ECMA-262 10.1.8.1 OrdinaryGet steps 2-3: an
    /// absent own property continues at [[GetPrototypeOf]]; 23.2.3.21: the
    /// `length` getter lives on `%TypedArray%.prototype` only; 10.1.14
    /// GetPrototypeFromConstructor: a typed array is born with the new
    /// target's `prototype`). How a `length` read of typed array `t` is
    /// answered: 0 by the getter (rule C1), 1 as an ordinary [[Get]] on the
    /// chain `t` was born with, 2 as an ordinary [[Get]] on another chain
    /// (the given chain's `length`, `undefined` at a chain end without
    /// one). The stage only grows during a solve.
    pub(crate) fn ta_len_stage(&self, t: Tok) -> u8 {
        if self.ta_length_getter(t) {
            0
        } else if self.ta_len_chain_sabotage || self.birth_proto_kept(t) {
            1
        } else {
            2
        }
    }

    /// Files the `length` read of typed array `t` answered at `stage`, so
    /// that a later stage answers it again (`settle_ta_len_chain`).
    pub(crate) fn ta_len_read(&mut self, origin: Tok, t: Tok, dst: NodeId, stage: u8) {
        if stage < 2 && !self.ta_len_chain_sabotage && self.ta_len_seen.insert((origin, t, dst)) {
            self.ta_len_reads
                .push((origin, t, dst, self.load_region, stage));
        }
    }

    /// Once the worklist is empty: every filed `length` read whose typed
    /// array reached a later stage (a HARD mark, an escape, a reshaped
    /// `length`, a prototype that is not the birth one) is answered again
    /// as the ordinary [[Get]] of that stage, in its own region. Whatever
    /// the order in which the read and the event were applied, the read
    /// ends with the same answer. True when that made new work.
    pub(crate) fn settle_ta_len_chain(&mut self) -> bool {
        if self.ta_len_reads.is_empty() || self.ta_len_chain_sabotage {
            return false;
        }
        let reads = std::mem::take(&mut self.ta_len_reads);
        let mut stages: crate::pts::FxHashMap<Tok, u8> = Default::default();
        let mut kept = Vec::with_capacity(reads.len());
        let mut again = Vec::new();
        for (origin, t, dst, region, stage) in reads {
            let now = match stages.get(&t) {
                Some(&s) => s,
                None => {
                    let s = self.ta_len_stage(t);
                    stages.insert(t, s);
                    s
                }
            };
            if now > stage {
                again.push((origin, t, dst, region));
            }
            if now < 2 {
                kept.push((origin, t, dst, region, now));
            }
        }
        self.ta_len_reads = kept;
        let a = self.atom("length");
        for (origin, t, dst, region) in again {
            let outer = std::mem::replace(&mut self.load_region, region);
            self.load_from(origin, t, Key::Named(a), dst);
            self.load_region = outer;
        }
        !self.wl.is_empty()
    }

    /// The node the `length` loads of `t` read under rule C1
    /// (`ta_length_getter`): empty until `ta_len_open`.
    pub(crate) fn ta_len_gate(&mut self, t: Tok) -> NodeId {
        if let Some(&(n, _)) = self.ta_len_gates.get(&t) {
            return n;
        }
        let n = self.node_named("talen", || format!("talen({t})"));
        self.ta_len_gates.insert(t, (n, false));
        n
    }

    /// `ta_length_getter(t)` no longer holds: an own `length` may exist, so
    /// the `length` loads rule C1 answered read the own field too.
    /// Also the event itself under the runtime lock: a [[Set]] that may name
    /// `length` (`store_into`).
    pub(crate) fn ta_len_open(&mut self, t: Tok) {
        if !self.typed_array_elements(t) {
            return;
        }
        let n = self.ta_len_gate(t);
        if self.ta_len_gates[&t].1 {
            return;
        }
        self.ta_len_gates.insert(t, (n, true));
        let a = self.atom("length");
        let f = self.field(t, a);
        self.edge(f, n);
    }

    /// A `length` accessor of a runtime prototype was redefined: every
    /// gate opens.
    pub(crate) fn ta_len_open_all(&mut self) {
        let mut ts: Vec<Tok> = self.ta_len_gates.keys().copied().collect();
        ts.sort_unstable();
        for t in ts {
            self.ta_len_open(t);
        }
    }

    /// `a` names the buffer the view `t` views (`VIEWED_BUFFER`).
    pub(crate) fn viewed_buffer_field(&self, t: Tok, a: Atom) -> bool {
        self.internal_atoms.get(VIEWED_BUFFER) == Some(&a) && self.array_buffer_view(t)
    }

    /// ECMA-262 22.2.3.1 RegExpAlloc: every RegExp object holds `lastIndex`
    /// as an own data property, `[[Configurable]]: false`, from birth: no
    /// delete or defineProperty removes it or makes it an accessor, so a
    /// lookup of it never reaches a prototype, whatever is written there.
    pub(crate) fn regexp_last_index(&self, t: Tok, a: Atom) -> bool {
        self.atoms[a as usize] == "lastIndex"
            && matches!(&self.toks[t as usize], TokKind::Obj(tm, _)
                if matches!(self.tmpls[*tm as usize].kind, TmplKind::BObj { what: "RegExp", .. }))
    }

    /// Field `a` of `t` as a store or a definition writes it: an enumerable
    /// own key of `t` from now on (`Node::enum_key`, ENUM3).
    pub fn field(&mut self, t: Tok, a: Atom) -> NodeId {
        let n = self.field_r(t, a);
        self.enum_key_mark(n, t, a);
        n
    }

    /// ENUM3: `n`, field `a` of `t`, is an enumerable own property: the
    /// keyed stores `t`'s for-in keys decide store under it too.
    pub(crate) fn enum_key_mark(&mut self, n: NodeId, t: Tok, a: Atom) {
        // A [[Set]] of a key born non-enumerable and non-configurable
        // changes its value alone (`born_fixed_enum`).
        if self.born_fixed_enum(t, a) {
            return;
        }
        if !self.nodes[n as usize].enum_key() {
            self.nodes[n as usize].set_enum_key(true);
            if super::own_read::enum_diag()
                && matches!(
                    self.toks[t as usize],
                    TokKind::ObjectProto | TokKind::NativeProto(..)
                )
            {
                static SEEN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
                if SEEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 6 {
                    eprintln!(
                        "perry: wpfacts enumdiag-mark tok={} key={} node={n}\n{}",
                        self.tok_name(t),
                        self.atoms[a as usize],
                        std::backtrace::Backtrace::force_capture()
                    );
                }
            }
            if let Some(&e) = self.enum_key_fields.get(&t) {
                self.edge(n, e);
            }
            self.enum_key_gained(t, a);
            // The key now passes `enum_own`: the spreads of `t` copy it
            // (an index name or an escaped token passed before).
            if !self.is_num_atom(a) && !self.is_escaped(t) {
                self.spread_replay(t, a, n);
            }
        }
    }

    /// ENUM2/ENUM3: field `f`, key `a` of `t`, is an own key a for-in over
    /// `t` lists and a spread of `t` copies (ECMA-262 14.7.5.10 with
    /// 20.1.2.1 step 3.a.iii and 7.3.25 CopyDataProperties: own
    /// [[Enumerable]] keys only): a store or an enumerable definition made
    /// it (`Node::enum_key`), it names an index (every index write makes an
    /// enumerable data property, 10.1.9.2, 7.3.5), or `t` escaped (unknown
    /// code may redefine any configurable own key as enumerable). Not a
    /// class prototype's methods or `constructor` (15.7.14, 10.2.8), a
    /// function's `prototype`, `name`, `length` (10.2.6, 10.2.9, 10.2.10),
    /// an array's `length` (10.4.2.2): definitions `field_r` makes.
    pub(crate) fn enum_own(&self, t: Tok, f: NodeId, a: Atom) -> bool {
        self.nodes[f as usize].enum_key()
            || self.is_num_atom(a)
            || self.is_escaped(t) && !self.born_fixed_enum(t, a)
    }

    /// R-FNPROTO-NOENUM: `t` is a function object born with an own
    /// `prototype`: a function declaration or expression (ECMA-262 10.2.5
    /// MakeConstructor step 5: { [[Enumerable]]: false, [[Configurable]]:
    /// false }), a generator or an async generator function (15.5.x, 15.6.x
    /// InstantiateGeneratorFunctionObject & co.: the same two attributes).
    /// Not an arrow, a method, an accessor, an async function, a bound or a
    /// built-in function: those have no own `prototype` until a store makes
    /// one, enumerable and configurable (10.1.9.2 step 2.e
    /// CreateDataProperty). Not a generator's step closure, which stands for
    /// the generator object. The test is the kind gen registered
    /// (`Model::born_proto_fns`).
    pub(crate) fn born_proto_fn(&self, t: Tok) -> bool {
        let TokKind::Func(f, _) = self.toks[t as usize] else {
            return false;
        };
        let fi = &self.funcs[f as usize];
        (self.born_proto_fns.contains(&f) || self.fnproto_noenum_sabotage == 1 && fi.lexical_this)
            && !fi.gen_step()
    }

    /// R-FNPROTO-NOENUM: key `a` of `t` is non-enumerable and
    /// non-configurable from `t`'s birth: the `prototype` of a function born
    /// with it (`born_proto_fn`) or of a class constructor
    /// (`final_class_proto`). No [[DefineOwnProperty]] changes
    /// [[Enumerable]] of a non-configurable property (10.1.6.3
    /// ValidateAndApplyPropertyDescriptor step 5) and [[Delete]] refuses it
    /// (10.1.10), so for the object's whole life, also in unknown code's
    /// hands, no enumeration yields the key (14.7.5.10
    /// %ForInIteratorPrototype%.next, 7.3.23 EnumerableOwnProperties, 7.3.26
    /// CopyDataProperties, 20.1.2.1 Object.assign, 25.5.2
    /// SerializeJSONObject: own [[Enumerable]] keys only; an own
    /// non-enumerable key also hides an inherited one of its name from a
    /// for-in). A function's `name` and `length` and the `constructor` of
    /// its default prototype object are born non-enumerable but
    /// configurable (10.2.9, 10.2.10, 10.2.5 step 4.b): unknown code may
    /// redefine them enumerable (`enum_own`'s escape arm).
    pub(crate) fn born_fixed_enum(&self, t: Tok, a: Atom) -> bool {
        self.atoms[a as usize] == "prototype"
            && (self.born_proto_fn(t) || self.final_class_proto(t, a))
    }

    /// Key `a` of `t` (field `n`) passed `enum_own`: every spread of `t`
    /// (`spread_into`) stores it under the same key on its target.
    pub(crate) fn spread_replay(&mut self, t: Tok, a: Atom, n: NodeId) {
        if self.is_private_atom(a) || self.is_internal_atom(a) {
            return;
        }
        if let Some(v) = self.spread_to.get(&t).cloned() {
            for (d, site) in v {
                self.store_into(d, Key::Named(a), n, site);
            }
        }
        // And every JSON-RT copy of `t` has it.
        self.json_rt_replay(t, a, n);
    }

    /// `t` escaped: each own key of it may now be enumerable (`enum_own`):
    /// the fields not enumerable before join its for-in keys and its
    /// spreads.
    pub(crate) fn enum_escaped(&mut self, t: Tok) {
        self.json_rt_escaped(t);
        self.enum_lost_widen(t);
        for a in self.field_keys.get(&t).cloned().unwrap_or_default() {
            let f = self.field_r(t, a);
            if self.nodes[f as usize].enum_key()
                || self.is_num_atom(a)
                || self.born_fixed_enum(t, a)
            {
                continue;
            }
            if let Some(&e) = self.enum_key_fields.get(&t) {
                self.edge(f, e);
            }
            self.spread_replay(t, a, f);
        }
    }

    /// K3BUILD7: `a` is class constructor `t`'s own `prototype`, which
    /// ClassDefinitionEvaluation makes non-writable and non-configurable
    /// (ECMA-262 15.7.14: MakeConstructor(F, false, proto), 10.2.5): no
    /// [[Set]] (10.1.9.2 step 2.a) and no [[DefineOwnProperty]] (10.1.6.3
    /// ValidateAndApplyPropertyDescriptor step 5) by any code changes it,
    /// under a named or a computed key: its field holds what the class
    /// definition put there and nothing a store writes.
    pub(crate) fn final_class_proto(&self, t: Tok, a: Atom) -> bool {
        matches!(self.toks[t as usize], TokKind::ClassObj(tm)
            if matches!(self.tmpls[tm as usize].kind, crate::model::TmplKind::Class { literal_shape: false, .. }))
            && self.atoms[a as usize] == "prototype"
    }

    /// Field `a` of `t` as a read or a non-enumerable definition finds it:
    /// the node, without making `a` an enumerable key (`Node::enum_key`).
    pub fn field_r(&mut self, t: Tok, a: Atom) -> NodeId {
        #[cfg(test)]
        if self.packet_scope.is_some() && self.packet_protocol_depth == 0 {
            return self.packet_field_protocol(|m| m.field_r(t, a));
        }
        if let Some(&n) = self.fields.get(&(t, a)) {
            return n;
        }
        let n = self.node_named("field", || format!("field({t},{a})"));
        self.rest_front_watch(n, NO_FN);
        #[cfg(test)]
        {
            self.nodes[n as usize].field_origin = Some(crate::summary::packet::FieldOrigin {
                object: Some(t),
                key: if self.is_internal_atom(a) {
                    crate::summary::packet::FieldPort::Internal(self.atoms[a as usize].clone())
                } else {
                    crate::summary::packet::FieldPort::Named(self.atoms[a as usize].clone())
                },
            });
        }
        self.nodes[n as usize].obs = self.obs_toks.contains(&t);
        self.nodes[n as usize].frame = 0;
        self.fields.insert((t, a), n);
        // A view's [[ViewedArrayBuffer]] is an internal slot, no property:
        // only its birth writes it and only `.buffer` reads it; no key
        // lists, copies or reads it (`VIEWED_BUFFER`).
        if self.viewed_buffer_field(t, a) {
            return n;
        }
        self.field_keys.entry(t).or_default().push(a);
        // A RegExp object's `lastIndex` is the Number 0 from birth
        // (`regexp_last_index`).
        if self.regexp_last_index(t, a) {
            self.add_prim(n, prim::NUM);
        }
        self.rel(|| format!("fieldnode {n} {t} {a}"));
        // A class private field (`Model::private_atom`) is reached by its
        // name only, by its class's code: no computed key writes or reads
        // it, no spread copies it, no reflection lists it. Rule
        // R-PRIV-CELL: whatever path stored it, the class's code may find
        // the object behind an unknown value, so the field feeds
        // `private_field`; and once unknown code holds the object, it holds
        // what a store on the unknown value wrote (`private_unknown`).
        if self.is_private_atom(a) {
            if !self.nodes[n as usize].obs && self.owns_private(t) {
                let p = self.private_field(a);
                self.edge(n, p);
                if self.is_escaped(t) {
                    self.private_escaped(a, n);
                }
            }
            return n;
        }
        // An internal slot (`effects::internal_atom`, ECMA-262 6.1.7.2) is
        // no property either: only the built-in operation that owns it
        // names it. No computed key writes or reads it, no spread copies it,
        // no reflection lists it, so an object that has no such slot (a
        // value that is no promise, under [[PromiseResult]]) holds nothing
        // there.
        let slot = self.is_internal_atom(a);
        if !slot {
            // An array's (a typed array's) named non-index key is its own
            // key: its elements (`field_any`) are read under an index only
            // (`named_any`, `elems_apart`): a numeric key, the element key or
            // a read under some Number (`NUM_KEY`, the `[0]`/`[1]` of an
            // `Object.fromEntries` entry), `is_num_atom`. A module namespace's named key
            // is resolved by name (DECISIONS 215): it never reads the
            // namespace's other keys.
            let json = self.is_json_obj_pos(t);
            let named = matches!(self.toks[t as usize], TokKind::ModNs(_))
                || json
                || self.elems_apart(t) && !self.is_num_atom(a);
            let any = match named {
                true => self.named_any(t),
                // Rule LIT-POS: a read under a canonical array index name
                // (the `Get(entry, "1")` of a Map constructor or of
                // `Object.fromEntries`) of an object with that index slot
                // reads the slot (`exact_index_slot`); a merged slot holds
                // the elements.
                false => match self.named_index_slot(t, a) {
                    Some(s) => s,
                    None => self.field_any(t),
                },
            };
            let exact = !named && any != self.field_any(t);
            if !self.final_class_proto(t, a) {
                self.edge(any, n);
            }
            // A JSON object's property named here: its own position class
            // (`json_pos`), distinct from every other name's.
            // Every property of a parsed object is an own enumerable data
            // property (ECMA-262 25.5.1 CreateDataProperty): a name read
            // here may be one of its keys, which a for-in lists.
            // A JSON object has no symbol-keyed own property (JSON keys are
            // strings): a symbol or internal key read reaches the prototype
            // chain only, as on any ordinary object, and births no class.
            if json && self.enum_string_key(a) {
                // R-JSON-NAME-TEXT: a class of its own only for a name the
                // program text names (`json_names`). Under any other name
                // (one the solver asks by itself, a composed key, a name of
                // another unit or of interpreted code) the child is a
                // member of the parent's wildcard class, the same class
                // `field_any` holds for it.
                let step = match self.json_names.contains(self.atoms[a as usize].as_str()) {
                    true => Some(JsonStep::Named(a)),
                    false if self.json_name_text_sabotage => None,
                    false => Some(self.json_any_step(t)),
                };
                if let Some(step) = step {
                    self.json_child(t, step, n);
                }
                self.enum_key_mark(n, t, a);
            }
            // A Number-valued key can name this field, including NaN,
            // Infinity and exponent forms. Other named fields never read
            // numeric-only writes. The range is a value fact, not a type.
            // Rule LIT-POS: an element array's exact slot already holds
            // what its numeric field adds: the elements once the slots
            // merge, and every numeric write merges them
            // (`index_slots_merge`).
            let exact = exact && self.is_elem_array(t);
            if !exact && self.is_num_atom(a) && self.atoms[a as usize] != NUM_KEY {
                let numeric = self.numeric_field(t);
                self.edge(numeric, n);
            }
            if let Some(srcs) = self.star_from.get(&t).cloned() {
                for s in srcs {
                    self.star_key(t, s, a, n);
                }
            }
        }
        if slot {
            // Unknown code holding `t` runs the built-in operations that
            // read the slot (`Promise.prototype.then` hands on
            // [[PromiseResult]], 27.2.5.4 PerformPromiseThen): what it holds
            // leaves with `t` (`escape_inner`), a slot made later too.
            // (a host object's: `held_state_sink`).
            if let Some(&r) = self.escaped.get(&t).or_else(|| self.held_state.get(&t)) {
                self.cons(n, Cons::TopSink { reason: r });
            }
            if self.is_escaped_writer(t) {
                self.channel_top(a, n);
            }
            return n;
        }
        let all = self.all_fields(t);
        self.edge(n, all);
        // P-PROTOKEY: a field made later joins the class constructor's
        // unknown-key read, `prototype` never (`class_any_read`).
        if let Some(&w) = self.class_any_reads.get(&t)
            && self.atoms[a as usize] != "prototype"
        {
            self.edge(n, w);
        }
        if self.is_num_atom(a) || self.is_escaped(t) {
            self.enum_index_field(t, n);
        }
        // ECMA-262 7.1.19: `a["0"]` and `a[0]` are one property. What a store,
        // a define or a copy puts under an index name is an element, which
        // every reader of the elements (an index slot, `slice`) then sees.
        if (self.is_arr(t) || self.is_args(t)) && self.index_text(a).is_some() {
            let any = self.field_any(t);
            self.edge(n, any);
        }
        self.field_shaped(t, a, n);
        if let Some(&nf) = self.num_fields.get(&t)
            && self.is_num_atom(a)
        {
            self.edge(n, nf);
        }
        // A key gained after a spread of `t` that a spread copies
        // (`enum_own`): the targets get it too. Another key joins when it
        // becomes enumerable (`enum_key_mark`) or `t` escapes
        // (`enum_escaped`).
        if self.is_num_atom(a) || self.is_escaped(t) {
            self.spread_replay(t, a, n);
        }
        n
    }

    /// U8: the key node `n` of a computed own key may be `"__proto__"`
    /// (7.1.19 ToPropertyKey): a String entry that is or may be it, or an
    /// object (ToPrimitive may yield any String); a Number, Symbol, boolean,
    /// `null` or `undefined` key names another key.
    pub(super) fn key_may_be_proto(&mut self, n: NodeId) -> bool {
        let node = &self.nodes[n as usize];
        if node.pts.is_empty() && node.prim & prim::STR == 0 {
            return false;
        }
        match self.key_entry_shapes(n) {
            Some(es) => es
                .keys
                .iter()
                .any(|&k| self.key_may_name_str(k, "__proto__")),
            None => true,
        }
    }

    /// Object spread of source `s` into target `d` (`{...s}`,
    /// `Object.assign(d, s)`): every own enumerable key of `s`
    /// (`enum_own`), now and later, is stored under the same key on `d`; computed keys and getter results
    /// of `s` reach `d`'s any-key field. An unmodeled source makes `d`'s
    /// keys unknown; an unmodeled target takes `s`'s values.
    pub(super) fn spread_into(&mut self, s: Tok, d: Tok, site: SiteId, from: NodeId) {
        self.rest_used(s);
        // U8: an `Object.assign` copy writes each own key by Set(d, key, v,
        // true) (20.1.2.1 step 3.a.iii.2.b): a computed own key of `s` that
        // may be `"__proto__"` runs the setter (B.2.2.1.2) on `d`
        // (`Model::own_proto_value`). A spread / rest copy defines (13.2.5.5).
        let assign = self.stores.get(site as usize).is_some_and(|x| x.assign);
        // U8-OWN: a spread / rest copy (CopyDataProperties, 7.3.25) makes
        // each own computed key of `s` an own key of `d` (`Model::own_copy`).
        if !assign && d != TOP {
            self.own_copy(s, OwnCopy::Into(d));
        }
        if s != TOP && d != TOP && assign {
            self.charge_step(1);
            if self.assign_into.entry(s).or_default().insert((d, site)) {
                self.own_getters_read(s);
                let held = self.own_computed.get(&s).and_then(|e| e.proto);
                if let (false, Some(pn)) = (self.assign_pairs_sabotage, held) {
                    let pk = Key::Named(self.atom("__proto__"));
                    self.store_into(d, pk, pn, site);
                }
            }
        }
        if d == TOP {
            // A copy into ⊤ takes no store of its own (below).
            self.top_sites.insert(site);
        }
        if !self.spread_done.insert((s, d, site)) {
            return;
        }
        if let Some(&tm) = self.lit_spread_site.get(&site)
            && self.tmpl_of(d) == Some(tm)
        {
            let keys = self.spread_source_keys(s);
            self.spread_source(tm, site, keys);
        }
        if d == TOP {
            let r = self.reason("spread into a value from unmodeled code");
            let all = if s == TOP {
                self.top_src_bounded(
                    "spread of ⊤ into ⊤",
                    Some(crate::family_reach::TopBound::Propagated),
                )
            } else if builtins::builtin_function(self, s) {
                let read = self.node_l("spread-native-fields");
                self.builtin_field_use(s, Key::any(), ChainAct::Load(read, self.thrown));
                read
            } else {
                self.all_fields(s)
            };
            self.sink_node(all, r);
            return;
        }
        // SPREAD-GLOBAL (`builtins::global_own_copy`): the copy names every
        // own key of the global object.
        let global = builtins::global_copy_declared(self, s);
        let opaque = !global && !self.own_props_modelled(s);
        // Rule PXASSIGN: `Object.assign( px, s )` (20.1.2.1 step
        // 4.b.iii.2.b): each copied key is Set( px, key, v, true ), the
        // Proxy's [[Set]] (`store_into`); the values of keys the model does
        // not name gather in `fa_d`, a [[Set]] of some key once one is there
        // (`Cons::UnnamedSet`). A Proxy has no own fields of its own.
        let px = matches!(self.toks[d as usize], TokKind::Proxy(_));
        // `idx_d`: where the values of the source's index keys go.
        let (fa_d, idx_d) = if px {
            let w = self.node_l("proxy-assign-unnamed");
            self.cons(
                w,
                Cons::UnnamedSet {
                    target: d,
                    site,
                    index: false,
                },
            );
            (w, w)
        } else {
            // Any key of the source may be an index of an Array target.
            self.mark_hole(d);
            self.map_open(d);
            let any = self.any_key_node(d);
            // Rule ASSIGN-KEY: on a builtin object the copy's Set of a key
            // the model does not name (20.1.2.1 step 3.a.iii.2.b -> 10.1.9.2
            // OrdinarySet: CreateDataProperty on the target) is a property
            // write under that key, as a computed store is
            // (`builtin_property_writes`: such an object's any-key node
            // holds its internal data too, so the node alone cannot say).
            // Every value the copy takes under such a key (a computed or
            // unlisted own key of the source, a getter's result, the own
            // keys of a builtin function or of the global object, an
            // unmodeled source's) passes one node of the copy, whose rule
            // (`Cons::UnnamedSet`) notes the write once a value is there.
            // A source whose keys are all named holds none.
            if self.builtin_instance(d) {
                let w = self.node_l("copy-unnamed");
                self.cons(
                    w,
                    Cons::UnnamedSet {
                        target: d,
                        site,
                        index: false,
                    },
                );
                self.edge(w, any);
                (w, any)
            } else {
                (any, any)
            }
        };
        // Values under keys the model does not name take no store of their own:
        // on an object with an entry the runtime reads they are its to call.
        if assign && builtins::realm_reads_entry(self, d, Key::any()) {
            let r = self.reason("value copied on an object the runtime reads");
            for n in [fa_d, idx_d, self.numeric_field(d)] {
                self.sink_node(n, r);
            }
        }
        // A String wrapper's own indices are its characters (10.4.3.5).
        if !opaque && self.may_wrap_string(s) {
            self.add_prim(idx_d, prim::STR);
        }
        self.builtin_own_copy(s, fa_d);
        if global {
            self.with_b(|m| builtins::global_own_copy(m, s, d, fa_d, site));
        }
        // A typed array's integer indices are own enumerable keys whose
        // values are its elements (ECMA-262 10.4.5.7, 10.4.5.15): the copy
        // stores them under index keys of the target (7.3.25).
        if !opaque && self.typed_array_elements(s) {
            let p = self.typed_array_elem_prim(s);
            self.add_prim(idx_d, p);
        }
        if opaque && self.explain {
            let from_why = match (s == TOP, from != NO_NODE) {
                (true, true) => format!(
                    "{}; path {}",
                    self.top_origin(from),
                    self.top_path(from, 24)
                ),
                _ => String::new(),
            };
            let from_l = match from != NO_NODE {
                true => self.labels[from as usize].to_string(),
                false => "-".to_string(),
            };
            eprintln!(
                "perry: wpfacts explain: spread of an unmodeled object: src {} into {} site {site} from {from_l} {from_why}",
                self.tok_name(s),
                self.tok_name(d),
            );
        }
        if opaque {
            // Census only: a spread of ⊤ is propagation of the ⊤ its source value holds, so the
            // injection is attributed to that source node, not to the target node whose rule runs.
            let saved = match self.diagnostic.as_mut() {
                Some(dg) if s == TOP && from != NO_NODE => Some(dg.cause_node.replace(from)),
                _ => None,
            };
            let bound = if s == TOP {
                Some(crate::family_reach::TopBound::Propagated)
            } else {
                crate::family_reach::tok_bound(self, s)
            };
            self.add_top_bounded(fa_d, bound, |_| "spread of an unmodeled object".into());
            if let (Some(dg), Some(saved)) = (self.diagnostic.as_mut(), saved) {
                dg.cause_node = saved;
            }
            self.add_prim(fa_d, prim::ALL);
            // An unmodeled source may hold any key (rule ASSIGN-KEY).
            self.note_copied_key(d, site, false);
            if s == TOP {
                return;
            }
            // An enumerable own member of the source's declaration that
            // references a node module object is copied under its key
            // (`{...Module}._cache`: the program's require cache).
            for (k, ns, enumerable) in builtins::declared_own_module_members(self, s) {
                if !enumerable {
                    continue;
                }
                let v = self.node_l("spread-declared-module-object");
                builtins::module_object_value(self, ns, v);
                let a = self.atom(k);
                self.store_into(d, Key::Named(a), v, site);
            }
        }
        // The global object's own fields may sit on either of its tokens
        // (`builtins::global_tokens`).
        let srcs = match global {
            true => builtins::global_tokens(self).to_vec(),
            false => vec![s],
        };
        for t in srcs {
            if t != s && !self.spread_done.insert((t, d, site)) {
                continue;
            }
            self.spread_fields(t, d, site, [fa_d, idx_d], px, opaque);
        }
    }

    /// The program-owned own keys of source `s` a copy into `d` takes
    /// (`spread_into`; `fa_d`: where the values under keys the model does
    /// not name go, `idx_d`: the ones under index keys; both `d`'s any-key
    /// field but on a builtin object, rule ASSIGN-KEY), now and later.
    fn spread_fields(
        &mut self,
        s: Tok,
        d: Tok,
        site: SiteId,
        [fa_d, idx_d]: [NodeId; 2],
        px: bool,
        opaque: bool,
    ) {
        self.spread_to.entry(s).or_default().push((d, site));
        let keys = self.field_keys.get(&s).cloned().unwrap_or_default();
        self.charge_step(keys.len() as u64 + 1);
        for a in keys {
            if self.is_private_atom(a) || self.is_internal_atom(a) {
                continue;
            }
            // The copy READS the key ([[GetOwnProperty]], [[Get]]): that
            // makes no key enumerable (`field_r`).
            let f = self.field_r(s, a);
            if !self.enum_own(s, f, a) {
                continue;
            }
            self.store_into(d, Key::Named(a), f, site);
        }
        // A computed key of the source with a known shape (`s["k" + i] = v`)
        // is stored apart from its any-key field (`key_store_node`): the copy
        // stores it under that shape on the target, meeting the setters it
        // can name. Later ones replay from `key_store_node`.
        let shaped = self.shaped_of.get(&s).cloned().unwrap_or_default();
        self.charge_step(shaped.len() as u64);
        for (sh, n, store) in shaped {
            if store {
                self.store_into(d, Key::Any(sh), n, site);
            }
        }
        let fa_s = self.field_any(s);
        // R-ASSIGN-INDEX: the own keys under which an Array, an arguments
        // object or a typed array holds its elements are its indices
        // (ECMA-262 10.4.2, 10.4.4, 10.4.5.7 [[OwnPropertyKeys]]: canonical
        // numeric Strings), and the copy takes the source's own keys one by
        // one (20.1.2.1 Object.assign step 3.a.iii, 7.3.25
        // CopyDataProperties). So the elements are stored under the index
        // key of the target (`elem_key`: the numeric range of an ordinary
        // target, the elements of an Array), and only the values under a
        // key that may be no index (`named_any`) reach the target's any-key
        // field. A Map or Set keeps its entries in internal slots, a Proxy
        // or unmodeled source may list any key: those copy as before.
        let index_src = !px
            && !opaque
            && self.elems_apart(s)
            && !matches!(self.toks[s as usize], TokKind::Obj(tm, _)
                if matches!(self.tmpls[tm as usize].kind, TmplKind::BObj { what, .. } if builtins::is_collection(what)));
        // Rule ASSIGN-KEY: is every key of the values left in `fa_s` an index?
        // `store_into` records the index write of an R-ASSIGN-INDEX source,
        // whose rest (`named_any`) may sit under any key.
        let index = !index_src && self.elems_apart(s);
        let fa_s = if index_src {
            let ek = match self.assign_index_sabotage {
                true => Key::any(),
                false => self.elem_key(),
            };
            self.store_into(d, ek, fa_s, site);
            let na_s = self.named_any(s);
            self.edge(na_s, fa_d);
            na_s
        } else {
            // Rule ASSIGN-KEY keeps the two apart for the other sources whose
            // elements sit under index keys (a Proxy target has one node for
            // both): only a key that may be no index names a member.
            if index && fa_d != idx_d {
                let na_s = self.named_any(s);
                self.edge(na_s, fa_d);
                self.edge(fa_s, idx_d);
            } else {
                self.edge(fa_s, fa_d);
            }
            fa_s
        };
        // A key of the source the model does not name (computed, symbol) is
        // a [[Set]] of some key on the target, as a named one is
        // (`store_into`): the setters on the target's chain run with the
        // target as `this` (ECMA-262 20.1.2.1 step 4.b.iii.2), once the
        // source has such a key (an unmodeled source may have any).
        // It is a write of the target under some key as well: onto a
        // builtin prototype, every key of it (`note_native_write`).
        if px {
            // `fa_s` reaches `fa_d` (above), whose rule is the Set.
        } else if opaque {
            self.accessor_walk(d, d, Key::any(), ChainAct::Store(fa_s, self.thrown));
            self.note_unnamed_set(d);
        } else {
            self.cons(
                fa_s,
                Cons::UnnamedSet {
                    target: d,
                    site,
                    index,
                },
            );
        }
        if !px {
            // Numeric-only source properties keep their range through a copy.
            let numeric_s = self.numeric_field(s);
            let numeric_d = self.numeric_field(d);
            self.edge(numeric_s, numeric_d);
        }
        // Getters of `s` (own and on the chain) run; their results have no
        // known key here.
        let act = ChainAct::Load(fa_d, self.thrown);
        self.any_walk_holders
            .entry(s)
            .or_default()
            .push((s, Key::any(), act));
        self.accessor_hit(s, s, Key::any(), act);
    }

    /// A copied key the model does not name was [[Set]] on `t`
    /// (`spread_into`): a store under some key, as `store_into` notes one.
    pub(super) fn note_unnamed_set(&mut self, t: Tok) {
        if !builtins::builtin_function(self, t) {
            builtins::note_native_write(self, t, None, "copy of an unnamed key");
        }
    }

    /// Is `t` an instance of a builtin template, whose property writes are
    /// kept apart from its internal data (`builtin_property_writes`)?
    pub(crate) fn builtin_instance(&self, t: Tok) -> bool {
        matches!(self.toks[t as usize], TokKind::Obj(tm, _)
            if matches!(self.tmpls[tm as usize].kind, TmplKind::BObj { .. }))
    }

    /// Rule ASSIGN-KEY: the copy at `site` Set a key the model does not
    /// name on `t` (`spread_into`). On a builtin object that is a property
    /// write of it under a key of the source's key shape, the record a
    /// computed store makes (`store_into`): any key, or (`index`) a
    /// canonical numeric name, which names no other property (10.1.9.2).
    pub(super) fn note_copied_key(&mut self, t: Tok, site: SiteId, index: bool) {
        let TokKind::Obj(tm, ctx) = self.toks[t as usize] else {
            return;
        };
        if self.assign_key_sabotage || !self.builtin_instance(t) {
            return;
        }
        let key = match index {
            true => Key::Any(self.number_key_shape()),
            false => Key::any(),
        };
        self.builtin_property_writes
            .entry(tm)
            .or_default()
            .insert((ctx, key, site));
    }

    /// Values stored under an unknown Number key, plus arbitrary-key
    /// writes that may name a number. This is the NUM_KEY range in the
    /// ordinary field space, not a concrete own key: do not publish it as
    /// a layout key or a definite key copied by a spread.
    pub(super) fn numeric_field(&mut self, t: Tok) -> NodeId {
        #[cfg(test)]
        if self.packet_scope.is_some() && self.packet_protocol_depth == 0 {
            return self.packet_field_protocol(|m| m.numeric_field(t));
        }
        let a = self.atom(NUM_KEY);
        let n = match self.fields.get(&(t, a)).copied() {
            Some(n) => n,
            None => {
                let n = self.node_named("numericfield", || format!("numericfield({t})"));
                #[cfg(test)]
                {
                    self.nodes[n as usize].field_origin =
                        Some(crate::summary::packet::FieldOrigin {
                            object: Some(t),
                            key: crate::summary::packet::FieldPort::Numeric,
                        });
                }
                self.nodes[n as usize].obs = self.obs_toks.contains(&t);
                self.nodes[n as usize].frame = 0;
                self.fields.insert((t, a), n);
                self.rel(|| format!("fieldnode {n} {t} {a}"));
                n
            }
        };
        let any = self.field_any(t);
        self.edge(any, n);
        if self.is_elem_array(t) {
            // Array algorithms and iteration consume these properties too.
            self.edge(n, any);
        }
        let all = self.all_fields(t);
        self.edge(n, all);
        self.enum_index_field(t, n);
        if let Some(&numeric) = self.num_fields.get(&t) {
            self.edge(n, numeric);
        }
        n
    }

    pub fn field_any(&mut self, t: Tok) -> NodeId {
        #[cfg(test)]
        if self.packet_scope.is_some() && self.packet_protocol_depth == 0 {
            return self.packet_field_protocol(|m| m.field_any(t));
        }
        if let Some(&n) = self.field_any.get(&t) {
            return n;
        }
        let n = self.node_named("fieldany", || format!("fieldany({t})"));
        self.rest_front_watch(n, NO_FN);
        #[cfg(test)]
        {
            self.nodes[n as usize].field_origin = Some(crate::summary::packet::FieldOrigin {
                object: Some(t),
                key: crate::summary::packet::FieldPort::Any,
            });
        }
        self.nodes[n as usize].obs = self.obs_toks.contains(&t);
        self.nodes[n as usize].frame = 0;
        self.field_any.insert(t, n);
        self.rel(|| format!("fieldany {n} {t}"));
        // A JSON object's properties under keys no read names, or an
        // array's elements: their own position class (`json_pos`).
        if self.json_pos.contains_key(&t) {
            // R-JSON-WILD-PARENT: the wildcard class is keyed by the last
            // step of its parent as well. ParseJSON (ECMA-262 25.5.1) makes
            // a fresh object for every JSON value, so an object of a parse
            // has one tree position: the unnamed children of `P.nodes` and
            // those of `P.extras` are distinct objects, until the program
            // aliases one, and an alias flows through the ordinary edges.
            // The set stays finite: one class per name the program text
            // names, one for the root, one for every other parent.
            let step = self.json_any_step(t);
            self.json_child(t, step, n);
        }
        let all = self.all_fields(t);
        self.edge(n, all);
        // Arrays and primitive boxes hold primitives at unknown indices.
        n
    }

    /// An Array of the program: its elements (`field_any`: what its
    /// construction, `push` and the like put at an index, and every store
    /// under a computed key) are no value of a named non-index key, which
    /// reads `named_any` instead.
    ///
    /// A Map, Set, WeakMap or WeakSet (`builtins::is_collection`) likewise:
    /// its entries (`field_any`) sit in internal slots and are no property
    /// at all, so a named key (`map.get`) never reads them; a store under a
    /// computed key is a property and reaches both.
    pub fn is_elem_array(&self, t: Tok) -> bool {
        matches!(self.toks[t as usize], TokKind::Obj(tm, _)
        if match self.tmpls[tm as usize].kind {
            TmplKind::Arr { .. } | TmplKind::Args { .. } => true,
            TmplKind::BObj { what, .. } => builtins::is_collection(what),
            _ => false,
        })
    }

    /// `t` keeps its elements apart from its names: an Array, an arguments
    /// object or a collection (`is_elem_array`), or a typed array
    /// (`typed_array_elements`): ECMA-262 10.4.5.4 / 10.4.5.5, only a
    /// CanonicalNumericIndexString key names an element of an
    /// integer-indexed exotic object; any other key is an ordinary
    /// property (OrdinaryGet / OrdinarySet), and `length` is the
    /// %TypedArray%.prototype getter's Number (23.2.3.21). Its elements are
    /// `field_any`; a named non-index key reads `named_any`.
    pub fn elems_apart(&self, t: Tok) -> bool {
        self.is_elem_array(t) || self.typed_array_elements(t)
    }

    /// The values of `t` under a key no store named: for an Array or a
    /// typed array (`elems_apart`) the ones its named non-index keys read
    /// (`named_any`, flowing on into its elements: the key may be an index
    /// too), else `field_any`. Every write under an unknown key goes here:
    /// a computed-key store, unknown code's writes (escape, hard), a
    /// spread, a computed-key accessor.
    pub fn any_key_node(&mut self, t: Tok) -> NodeId {
        match self.elems_apart(t) || self.is_json_obj_pos(t) {
            true => self.named_any(t),
            false => self.field_any(t),
        }
    }

    /// DECISIONS 215 (ECMAScript ResolveExport): `export * from` the module
    /// of namespace `src` (`TOP`: a source outside the program) makes each
    /// name of `src` a name of namespace `ns`, unless `ns`'s module exports
    /// that name itself; `default` is never one. A computed key reads every
    /// key (`field_any`); a named key reads only that name of each source.
    pub(crate) fn export_star(&mut self, ns: Tok, src: Tok) {
        let fa = self.field_any(ns);
        if src == TOP {
            self.add_top(fa, |_| "unresolved export * source".into());
        } else {
            let all = self.all_fields(src);
            self.edge(all, fa);
        }
        let v = self.star_from.entry(ns).or_default();
        if v.contains(&src) {
            return;
        }
        v.push(src);
        // The names asked of `ns` before this source was known.
        let keys = self.field_keys.get(&ns).cloned().unwrap_or_default();
        for a in keys {
            let n = self.fields[&(ns, a)];
            self.star_key(ns, src, a, n);
        }
    }

    /// Name `a` of namespace `ns` (node `n`) through its `export *` source
    /// `src` (`export_star`).
    fn star_key(&mut self, ns: Tok, src: Tok, a: Atom, n: NodeId) {
        if self.ns_own.contains(&(ns, a)) || &*self.atoms[a as usize] == "default" {
            return;
        }
        if src == TOP {
            self.add_top(n, |_| "unresolved export * source".into());
        } else {
            let f = self.field(src, a);
            self.edge(f, n);
        }
    }

    /// An Array's values under a computed key that may be no index
    /// (`is_elem_array`): its named non-index keys read them, and they are
    /// among its elements as well.
    pub fn named_any(&mut self, t: Tok) -> NodeId {
        #[cfg(test)]
        if self.packet_scope.is_some() && self.packet_protocol_depth == 0 {
            return self.packet_field_protocol(|m| m.named_any(t));
        }
        if let Some(&n) = self.named_any.get(&t) {
            return n;
        }
        let n = self.node_named("namedany", || format!("namedany({t})"));
        #[cfg(test)]
        {
            self.nodes[n as usize].field_origin = Some(crate::summary::packet::FieldOrigin {
                object: Some(t),
                key: crate::summary::packet::FieldPort::NamedAny,
            });
        }
        self.nodes[n as usize].obs = self.obs_toks.contains(&t);
        self.nodes[n as usize].frame = 0;
        self.named_any.insert(t, n);
        self.rel(|| format!("namedany {n} {t}"));
        let any = self.field_any(t);
        self.edge(n, any);
        n
    }

    /// Are the own properties of every object `t` denotes in the model, so
    /// that a copy of them (`spread_into`, `own_values_of`) reads its
    /// fields: the named fields, the any-key field and the numeric field,
    /// each fed by everything that defines a property on it? A program
    /// object's are: every store, `defineProperty` and accessor goes through
    /// the field funnel. A builtin object's are when its template is a
    /// container the model fills (`builtins::own_values_filled`): its birth
    /// puts every value the runtime gives it under its any key, and the
    /// runtime gives it no own accessor. A builtin namespace or constructor
    /// the realm gives no enumerable own property
    /// (`builtins::realm_own_props_unenumerable`) holds, for a copy, only
    /// what the program stored on it: its fields. A typed array or a Buffer
    /// born at a site of this unit (`typed_array_elements`) owns its integer
    /// indices, then the keys the program gave it (ECMA-262 10.4.5.7
    /// [[OwnPropertyKeys]]): its elements, each a Number or a BigInt
    /// (10.4.5.15, `typed_array_elem_prim`), and its fields; its `length`,
    /// `buffer` and the rest are prototype accessors (23.2.3), not own.
    /// A primitive's wrapper born at a site of this unit (`Object(x)`,
    /// `new Object(x)`, the ToObject of `Object.assign`'s target, `new
    /// Number(x)` …: `builtins::wrapper_own_props_are_stores`) is born with
    /// no own enumerable property but a String wrapper's indices (ECMA-262
    /// 10.4.3.3, 20.1.1.1, 7.1.18): it owns what the program stored on it,
    /// its fields, and a String wrapper's indices, each a String
    /// (`builtins::wrapper_may_wrap_string`; the copy adds them).
    /// The core error (`Model::runtime_error`) owns its fields: the realm
    /// declares every non-primitive value a producer gives it.
    /// An Error born here owns, as enumerable properties, what the program
    /// stored on it (rule ERR-OWN, `builtins::error_own_props_are_stores`).
    /// A builtin iterator born here owns what the program stored on it
    /// (rule R-ITER-OWN, `builtins::iterator_born_without_own_props`).
    /// Every other builtin object
    /// (Date, collections), host namespaces, builtin functions, native prototypes
    /// and TOP can have properties outside the field table.
    pub(crate) fn own_props_modelled(&self, t: Tok) -> bool {
        // The core error's own properties are its fields: the strings and
        // primitives `runtime_error` gives it and the values its producers
        // declare (`feed_core_error_own`, R-CEOWN).
        if self.runtime_err == Some(t) {
            return true;
        }
        match &self.toks[t as usize] {
            TokKind::Builtin(ns) => {
                builtins::realm_own_props_unenumerable(*ns)
                    || builtins::realm_declares_own_props(*ns)
            }
            TokKind::BuiltinFn(Native::Member { identity, .. }) => {
                builtins::realm_function_own_props_unenumerable(identity)
            }
            // Rule R-FAM: the summary's own properties are each member's.
            TokKind::BuiltinFn(Native::Family(_)) => {
                builtins::summary_natives(self, t).iter().all(|n| match n {
                    Native::Member { identity, .. } => {
                        builtins::realm_function_own_props_unenumerable(identity)
                    }
                    _ => false,
                })
            }
            TokKind::Top | TokKind::BuiltinFn(_) | TokKind::NativeProto(..) => false,
            TokKind::Obj(tm, _) => match self.tmpls[*tm as usize].kind {
                TmplKind::BObj { what, site, .. } => {
                    (site != u32::MAX && builtins::own_values_filled(what))
                        || builtins::realm_object_own_props_unenumerable(what)
                        || (site != u32::MAX && builtins::realm_born_without_own_props(what))
                        || (site != u32::MAX && self.typed_array_elements(t))
                        || (site != u32::MAX && builtins::wrapper_own_props_are_stores(what))
                        || (site != u32::MAX && builtins::error_own_props_are_stores(what))
                        || (site != u32::MAX
                            && !self.iter_own_sabotage
                            && builtins::iterator_born_without_own_props(what))
                }
                _ => true,
            },
            _ => true,
        }
    }

    /// May `t` be a String wrapper born at a site of this unit, whose own
    /// index properties are the characters of its string?
    pub(super) fn may_wrap_string(&self, t: Tok) -> bool {
        match &self.toks[t as usize] {
            TokKind::Obj(tm, _) => match self.tmpls[*tm as usize].kind {
                TmplKind::BObj { what, site, .. } => {
                    site != u32::MAX && builtins::wrapper_may_wrap_string(what)
                }
                _ => false,
            },
            _ => false,
        }
    }

    /// dst ⊇ the values of `t`'s own properties (`Cons::OwnValues`).
    pub(crate) fn own_values_of(&mut self, t: Tok, dst: NodeId) {
        self.rest_used(t);
        // A host instance owns its fields and its declared [LegacyUnforgeable]
        // members (`host::instance_own`).
        let host = t != TOP && crate::host::instance_own::host_instance(self, t);
        let opaque = !host && !self.own_props_modelled(t);
        if host {
            crate::host::instance_own::own_values(self, t, dst);
        }
        // The node module objects a host object or builtin function the
        // realm declares holds (`Module._cache`: the program's require cache).
        if t != TOP {
            crate::builtins::declared_own_module_objects(self, t, dst);
            // The own values the realm declares on a host object.
            crate::builtins::declared_own_values(self, t, dst);
        }
        if opaque {
            let bound = if t == TOP {
                Some(crate::family_reach::TopBound::Propagated)
            } else {
                crate::family_reach::tok_bound(self, t)
            };
            self.add_top_bounded(dst, bound, |_| "own values of an unmodeled object".into());
            self.add_prim(dst, prim::ALL);
        }
        if t == TOP {
            return;
        }
        // A String wrapper's own indices are its characters (10.4.3.5).
        if !opaque && self.may_wrap_string(t) {
            self.add_prim(dst, prim::STR);
        }
        // A typed array's index values (`own_props_modelled`).
        if !opaque && self.typed_array_elements(t) {
            let p = self.typed_array_elem_prim(t);
            self.add_prim(dst, p);
        }
        self.builtin_field_use(t, Key::any(), ChainAct::Load(dst, self.read_region()));
        let fields = self.all_fields(t);
        self.edge(fields, dst);
        let act = ChainAct::Load(dst, self.read_region());
        // Any-key lookups subscribe through the holder relation;
        // named-key replay in `visits` does not cover them.
        self.any_walk_holders
            .entry(t)
            .or_default()
            .push((t, Key::any(), act));
        self.accessor_hit(t, t, Key::any(), act);
    }

    /// What class private field `a` (`Model::private_atom`) holds on any
    /// object: every object's own field under it (`field_r`) and every store
    /// on a receiver without one (`store_into`) land here. Only the class's
    /// code names it, all of it in this unit, and an object holds it only
    /// once the class's own initializer ran on it (the brand). A read or
    /// call through TOP uses the same private field node.
    pub fn private_field(&mut self, a: Atom) -> NodeId {
        #[cfg(test)]
        if self.packet_scope.is_some() && self.packet_protocol_depth == 0 {
            return self.packet_field_protocol(|m| m.private_field(a));
        }
        if let Some(&n) = self.private_fields.get(&a) {
            return n;
        }
        let n = self.node_named("private", || format!("private({a})"));
        #[cfg(test)]
        {
            self.nodes[n as usize].field_origin = Some(crate::summary::packet::FieldOrigin {
                object: None,
                key: crate::summary::packet::FieldPort::Private(self.atoms[a as usize].clone()),
            });
        }
        self.private_fields.insert(a, n);
        n
    }

    /// What the class's code stored under private field `a` through the
    /// unknown value: some object unknown code holds has it now, and every
    /// one of them may (`private_escaped`).
    pub(crate) fn private_unknown(&mut self, a: Atom) -> NodeId {
        #[cfg(test)]
        if self.packet_scope.is_some() && self.packet_protocol_depth == 0 {
            return self.packet_field_protocol(|m| m.private_unknown(a));
        }
        if let Some(&n) = self.private_unknown.get(&a) {
            return n;
        }
        let n = self.node_named("private", || format!("private-unknown({a})"));
        #[cfg(test)]
        {
            self.nodes[n as usize].field_origin = Some(crate::summary::packet::FieldOrigin {
                object: Some(TOP),
                key: crate::summary::packet::FieldPort::Private(self.atoms[a as usize].clone()),
            });
        }
        self.private_unknown.insert(a, n);
        let p = self.private_field(a);
        self.edge(n, p);
        n
    }

    /// `n` is private field `a` of an object unknown code holds: the class's
    /// code writes it through the unknown value too (`private_unknown`).
    fn private_escaped(&mut self, a: Atom, n: NodeId) {
        if self.private_escape_off {
            return;
        }
        let w = self.private_unknown(a);
        self.edge(w, n);
    }

    /// `t` came into unknown code's hands (`mark_escaped`): so did its
    /// private fields, for a store through the unknown value. Unknown code
    /// itself names none of them (ECMA-262 6.2.12): they are no part of what
    /// it reads or writes (`all_fields`, `any_key_node`).
    pub(super) fn private_fields_escape(&mut self, t: Tok) {
        if self.private_atoms.is_empty() || !self.owns_private(t) || self.obs_toks.contains(&t) {
            return;
        }
        for a in self.field_keys.get(&t).cloned().unwrap_or_default() {
            if self.is_private_atom(a) {
                let n = self.fields[&(t, a)];
                self.private_escaped(a, n);
            }
        }
    }

    /// `t` is an object of this unit (⊤ or stand-in): its
    /// private fields are its own field nodes.
    pub(crate) fn owns_private(&self, t: Tok) -> bool {
        matches!(
            self.toks[t as usize],
            TokKind::Obj(..) | TokKind::ClassObj(_)
        )
    }

    /// What Array `t`'s iteration reads at a hole: `undefined` once `t`
    /// may hold one. A birth may (`TmplKind::Arr` `hole_free` false; another
    /// unit's array, whose stores this unit does not see); so does a store
    /// under an index or a computed key, or of `length` (`mark_hole`). An
    /// append (`push`, `unshift`, `splice`: the element key) fills the next
    /// index and leaves none. Unknown code's writes (escape, HARD) put
    /// every primitive among the elements already (`any_key_node`).
    /// Negative control `PERRY_FACTS_SABOTAGE=nohole`: no Array has one.
    pub fn hole(&mut self, t: Tok) -> NodeId {
        #[cfg(test)]
        if self.packet_scope.is_some() && self.packet_protocol_depth == 0 {
            return self.packet_field_protocol(|m| m.hole(t));
        }
        if let Some(&n) = self.holes.get(&t) {
            return n;
        }
        let n = self.node_named("hole", || format!("hole({t})"));
        #[cfg(test)]
        {
            self.nodes[n as usize].field_origin = Some(crate::summary::packet::FieldOrigin {
                object: Some(t),
                key: crate::summary::packet::FieldPort::Hole,
            });
        }
        self.nodes[n as usize].frame = 0;
        self.holes.insert(t, n);
        let born_dense = match self.toks[t as usize] {
            TokKind::Obj(tm, _) => {
                matches!(
                    self.tmpls[tm as usize].kind,
                    TmplKind::Arr {
                        hole_free: true,
                        ..
                    }
                )
            }
            _ => false,
        };
        if !born_dense && !self.no_hole_sabotage {
            self.add_prim(n, prim::UNDEF);
        }
        n
    }

    /// A write that may leave Array `t` with a hole (`hole`).
    pub fn mark_hole(&mut self, t: Tok) {
        if t != TOP && self.is_arr(t) && !self.no_hole_sabotage {
            let h = self.hole(t);
            self.add_prim(h, prim::UNDEF);
        }
    }

    pub fn all_fields(&mut self, t: Tok) -> NodeId {
        #[cfg(test)]
        if self.packet_scope.is_some() && self.packet_protocol_depth == 0 {
            return self.packet_field_protocol(|m| m.all_fields(t));
        }
        if let Some(&n) = self.all_fields.get(&t) {
            return n;
        }
        let n = self.node_named("allfields", || format!("allfields({t})"));
        #[cfg(test)]
        {
            self.nodes[n as usize].field_origin = Some(crate::summary::packet::FieldOrigin {
                object: Some(t),
                key: crate::summary::packet::FieldPort::All,
            });
        }
        self.nodes[n as usize].obs = self.obs_toks.contains(&t);
        self.nodes[n as usize].frame = 0;
        self.all_fields.insert(t, n);
        self.rel(|| format!("allfields {n} {t}"));
        n
    }

    /// Rule TYPED-ELEM (read). ECMA-262 10.4.5.4 [[Get]] of typed array
    /// `t`: a key that is a Number (and no BigInt, String, Symbol or
    /// object) is ToString of a Number, always a CanonicalNumericIndexString
    /// (7.1.21: ToString(ToNumber(s)) is s), so the read is
    /// TypedArrayGetElement (10.4.5.15): a Number (a BigInt on a BigInt
    /// array, `typed_array_elem_prim`) or `undefined`, never an own
    /// property, the chain or a value a store wrote; a store under such a
    /// key stores the converted number only (10.4.5.16,
    /// `typed_array_element_store`). An own property under an unknown
    /// String key stays an ordinary field (the model has no fact for
    /// "canonical numeric string": coarser, not wrong); a BigInt key
    /// may spell a non-canonical digit name (10.4.5.5: OrdinarySet /
    /// OrdinaryGet), and a key that may be a String or an object
    /// (`named`, `index_needs_general_key`) may spell any name: each keeps
    /// `num_fields`.
    pub(crate) fn typed_array_number_key(&self, t: Tok, prim: u16, named: bool) -> bool {
        !named && prim & prim::BIGINT == 0 && self.typed_array_elements(t)
    }

    /// The fields of `t` a number key may name (DECISIONS 217): those under
    /// a numeric key or the element key, and what it holds under a
    /// computed key. ToPropertyKey of a number names no other.
    pub fn num_fields(&mut self, t: Tok) -> NodeId {
        #[cfg(test)]
        if self.packet_scope.is_some() && self.packet_protocol_depth == 0 {
            return self.packet_field_protocol(|m| m.num_fields(t));
        }
        if let Some(&n) = self.num_fields.get(&t) {
            return n;
        }
        let n = self.node_named("numfields", || format!("numfields({t})"));
        #[cfg(test)]
        {
            self.nodes[n as usize].field_origin = Some(crate::summary::packet::FieldOrigin {
                object: Some(t),
                key: crate::summary::packet::FieldPort::NumberKeys,
            });
        }
        self.nodes[n as usize].obs = self.obs_toks.contains(&t);
        self.nodes[n as usize].frame = 0;
        self.num_fields.insert(t, n);
        // Rule W10-IDX: the global object's Number-key stores
        // (`builtins::global_num_field`).
        if let Some(g) = self
            .global_num_field
            .filter(|_| builtins::global_object(self, t))
        {
            self.edge(g, n);
        }
        let fa = self.field_any(t);
        self.edge(fa, n);
        let numeric = self.numeric_field(t);
        self.edge(numeric, n);
        for a in self.field_keys.get(&t).cloned().unwrap_or_default() {
            if self.is_num_atom(a) {
                let f = self.field_r(t, a);
                self.edge(f, n);
            }
        }
        n
    }

    /// Rule W10-IDX: `t` keeps the elements an Array.prototype method
    /// reads and writes in its any-key field (`field_any`): an Array, an
    /// arguments object, a collection, a box the runtime fills as an Array
    /// (`iterates_indices`), and the tokens that stand for any object
    /// (⊤) or trap every key (a Proxy).
    pub(crate) fn elems_in_any(&self, t: Tok) -> bool {
        t == TOP
            || self.is_elem_array(t)
            || match self.toks[t as usize] {
                TokKind::Proxy(_) => true,
                TokKind::Obj(tm, _) => match self.tmpls[tm as usize].kind {
                    TmplKind::Arr { .. } => true,
                    TmplKind::BObj { what, .. } => builtins::iterates_indices(what),
                    _ => false,
                },
                _ => false,
            }
    }

    /// Rule W10-IDX: what an Array.prototype method run on `t`, an object
    /// that keeps no elements in its any-key field (`elems_in_any`), reads
    /// as its elements. ECMA-262 23.1.3 reads `this` at index keys only
    /// (Get(O, ! ToString(𝔽(k)))): the fields a number key names
    /// (`num_fields`: numeric names, the numeric field and what a computed
    /// key stored) and past them its chain (`plain_key`: program
    /// prototypes' numeric fields). One node per receiver.
    pub(crate) fn array_like_elems(&mut self, t: Tok) -> NodeId {
        if self.elems_in_any(t) {
            return self.field_any(t);
        }
        if let Some(&n) = self.array_like_elems.get(&t) {
            return n;
        }
        let n = self.node_l("array-like-elems");
        self.array_like_elems.insert(t, n);
        let own = self.num_fields(t);
        self.edge(own, n);
        let region = self.thrown;
        self.plain_key(t, ChainAct::Load(n, region));
        n
    }

    /// Rule R-GET-ABSENT: what a builtin reads from `t` by Get(O, k) for an
    /// index `k` below the length it read at its entry, with no HasProperty
    /// test before it (ECMA-262 23.1.3.9-12 FindViaPredicate, 23.1.3.33/35/39
    /// toReversed/toSpliced/with, 23.1.3.34 toSorted): the elements, and
    /// `undefined` where the index is absent when the Get runs. An Array of
    /// this unit lacks an index below that length only at a hole (`hole`)
    /// or once it was shortened after the length was read
    /// (`arr_grow_only`; a later shrink adds it, `arr_len_top`), the facts a
    /// program read `a[i]` below a tested length uses (`kept_reads`). An
    /// integer-indexed exotic object has every index below its length
    /// (10.4.5.15). Any other receiver may lack any index.
    pub(crate) fn index_get(&mut self, t: Tok) -> NodeId {
        if let Some(&n) = self.index_gets.get(&t) {
            return n;
        }
        let elems = self.array_like_elems(t);
        let n = self.node_l("index-get");
        self.index_gets.insert(t, n);
        self.edge(elems, n);
        if self.no_absent_sabotage {
            return n;
        }
        if t != TOP && self.is_arr(t) {
            let h = self.hole(t);
            self.edge(h, n);
            if !self.arr_grow_only(t) {
                self.add_prim(n, prim::UNDEF);
            }
        } else if !self.typed_array_elements(t) {
            self.add_prim(n, prim::UNDEF);
        }
        n
    }

    /// Rule W10-IDX: the values an Array.prototype method run on `t` (as in
    /// `array_like_elems`) writes. ECMA-262 23.1.3 writes `this` at index
    /// keys only (Set(O, ! ToString(𝔽(k)), v, true), CreateDataPropertyOrThrow
    /// of an index) and at `length`: the program's own [[Set]] under the
    /// element key on a node holding `t`, which names the numeric range
    /// (`store_into`: `num_only`), never another name. One node per receiver.
    pub(crate) fn array_like_put(&mut self, t: Tok) -> NodeId {
        if self.elems_in_any(t) {
            return self.field_any(t);
        }
        if let Some(&n) = self.array_like_put.get(&t) {
            return n;
        }
        let n = self.node_l("array-like-put");
        self.array_like_put.insert(t, n);
        let recv = self.node_l("array-like-put-this");
        self.add_tok(recv, t);
        let key = self.elem_key();
        let site = self.anon_store_site();
        let region = self.thrown;
        self.cons(
            recv,
            Cons::Store {
                key,
                src: n,
                site,
                region,
            },
        );
        n
    }

    /// Index `i` of an index-exact object (ECMA-262 24.1.5.1: the
    /// CreateArrayFromList(« key, value ») of a Map iterator): an internal
    /// slot field, so no computed key, spread or reflection reaches it; it
    /// flows into the object's elements (`field_any`), which every other
    /// reader reads. The object is index-exact while it has these slots and
    /// nothing wrote it, moved its elements or handed it to unknown code
    /// (`index_slots_merge`): a read under the constant key `i` reads the
    /// slot only (`exact_index_slot`).
    pub(crate) fn index_slot(&mut self, t: Tok, i: u32) -> NodeId {
        let a = self.internal_atom(&format!("[[Index{i}]]"));
        let fresh = !self.fields.contains_key(&(t, a));
        let s = self.field(t, a);
        let fa = self.field_any(t);
        self.edge(s, fa);
        if self.index_merged.contains(&t) {
            self.edge(fa, s);
        }
        // Rule R-FROM-ARGS: slot `i` of an `Array.from(arguments)` copy
        // holds what slot `i` of its run's `arguments` object holds.
        if fresh {
            if let Some(src) = self.args_copy_source(t) {
                let from = self.index_slot(src, i);
                self.edge(from, s);
            }
            // Rule R-SPREAD-REST: and what each spread call that binds `t`
            // by position gives index `i`.
            self.rest_spread_slot_born(t, i);
            // Rules R-SLICE-POS, R-CONCAT-POS: and what each copy into `t`
            // gives index `i`.
            self.index_copy_slot_born(t, i);
            // Rule R-IDX-SELF: and what each `a[i] = f(a[i])` gives it.
            self.idx_self_slot_born(t, i);
        }
        s
    }

    /// Rule R-FROM-ARGS: the `arguments` token whose run made copy `t`
    /// (`Model::args_copies`): the token of the copy's own context, born
    /// in the same run beside it (R-ARGS-BIRTH: both are births of the run,
    /// `born_per_run`). With none (a context no run of that function
    /// made), the copy is no longer index-exact: every slot holds every
    /// element and a `shift` reads any (sound: the elements hold all that
    /// the iteration of the source yields).
    pub(crate) fn args_copy_source(&mut self, t: Tok) -> Option<Tok> {
        let TokKind::Obj(tm, c) = self.toks[t as usize] else {
            return None;
        };
        let &atm = self.args_copies.get(&tm)?;
        if let Some(&src) = self.args_copy_pairs.get(&t) {
            return Some(src);
        }
        // The run's own `arguments` token (R-ARGS-RUN: born beside the copy
        // in the same context), else the template token: a run whose
        // summary births no `arguments` object reads the template token,
        // the body's object of every call (each call binds its arguments
        // into its index slots), so slot `i` holds every run's index `i`.
        let own = self.tok_index.get(&TokKind::Obj(atm, c)).copied();
        match own.or_else(|| {
            self.tok_index
                .get(&TokKind::Obj(atm, crate::model::NO_CTX))
                .copied()
        }) {
            Some(src) => {
                self.args_copy_pairs.insert(t, src);
                Some(src)
            }
            None => {
                self.args_copy_lost(t);
                None
            }
        }
    }

    /// Rule R-FROM-ARGS withdrawn for copy `t`: it reads as an array whose
    /// index may hold any element (monotone).
    #[track_caller]
    fn args_copy_lost(&mut self, t: Tok) {
        self.index_slots_merge(t);
        self.rest_front_widen(t);
    }

    /// Rule R-FROM-ARGS holds while the source iterates as its intrinsic
    /// %Array.prototype.values% does (`iterates_intrinsically`: no own or
    /// inherited `@@iterator` and no `%ArrayIteratorPrototype%` member was
    /// written, the object reached no unknown code). Checked once the
    /// worklist is empty, since a later write may end it: then the copy is
    /// what the protocol yields, its elements (`args_copy_lost`).
    pub(crate) fn settle_args_copies(&mut self) -> bool {
        if self.args_copy_pairs.is_empty() {
            return false;
        }
        let mut lost: Vec<Tok> = self
            .args_copy_pairs
            .iter()
            .filter(|&(&t, &src)| {
                !(self.index_merged.contains(&t) && self.rest_front_open.contains(&t))
                    && (!self.iterates_intrinsically(src)
                        // A copy runs read (not born per run, so no
                        // observation token) paired with an `arguments`
                        // template that runs birth afresh: that template
                        // only observes, no run's write through its own
                        // object reaches it (R-OBS-BIRTH).
                        || (!self.obs_toks.contains(&t) && self.obs_toks.contains(&src)))
            })
            .map(|(&t, _)| t)
            .collect();
        lost.sort_unstable();
        for t in lost {
            self.args_copy_lost(t);
        }
        !self.wl.is_empty()
    }

    /// Rule LIT-POS: the index slot of `t` that a read under the named key
    /// `a` reads, when `a` is a canonical array index `i` (ECMA-262 7.1.21
    /// CanonicalNumericIndexString, an integer below 2^32 - 1) and `t` has
    /// slot `i`.
    pub(crate) fn named_index_slot(&self, t: Tok, a: Atom) -> Option<NodeId> {
        if self.litpos_off {
            return None;
        }
        let i = self.index_text(a)?;
        let slot = *self.internal_atoms.get(&format!("[[Index{i}]]"))?;
        self.fields.get(&(t, slot)).copied()
    }

    /// The array index the name `a` spells (ECMA-262 6.1.7: a canonical
    /// numeric String below 2^32 - 1).
    fn index_text(&self, a: Atom) -> Option<u32> {
        let s = &self.atoms[a as usize];
        s.parse::<u32>()
            .ok()
            .filter(|i| *i != u32::MAX && i.to_string() == *s)
    }

    /// The index of slot atom `a` (`[[Index i]]`).
    /// Rule REQLIT: the one Number a key node of a run of one Number holds
    /// (`key_nodes` of a Number-only node: a for-in run's key is a String).
    pub(crate) fn num_run_key(&self, n: NodeId) -> Option<u32> {
        let nd = &self.nodes[n as usize];
        if nd.prim != prim::NUM || !nd.pts.is_empty() {
            return None;
        }
        self.key_nodes
            .get(&n)
            .and_then(|&a| self.atoms[a as usize].parse().ok())
    }

    pub(crate) fn index_slot_atom(&self, a: Atom) -> Option<u32> {
        if !self.is_internal_atom(a) {
            return None;
        }
        let s = &self.atoms[a as usize];
        s.strip_prefix("[[Index")?.strip_suffix("]]")?.parse().ok()
    }

    /// The first write of `t` that does not name one fixed index (an
    /// append, a computed key, `length`), a move of its elements or its
    /// escape: from now on any index may hold any element, so each slot
    /// holds them all (monotone: a constant read then sees what a numeric
    /// read sees), a slot born later too.
    pub(crate) fn index_slots_merge(&mut self, t: Tok) {
        if !self.index_merged.insert(t) {
            return;
        }
        for a in self.field_keys.get(&t).cloned().unwrap_or_default() {
            if self.index_slot_atom(a).is_some() {
                self.index_slot_merges += 1;
                let s = self.field_r(t, a);
                let fa = self.field_any(t);
                self.edge(fa, s);
            }
        }
    }

    /// Rule RT: `rec` of an `exec` with input `s` holds tail `pat`'s
    /// captures in the index slots of the derived groups; a second tail at
    /// the same record merges its slots.
    pub(crate) fn exec_attach_tail(&mut self, rec: Tok, pat: u32, s: NodeId) {
        if *self.regexp_exec_tail.entry(rec).or_insert(pat) != pat {
            self.index_slots_merge(rec);
            return;
        }
        for g in self.regexp_tails[pat as usize].derived() {
            self.index_slot(rec, g);
        }
        self.cons(s, Cons::Captures { rec, pat });
    }

    /// Rule M7: `rec` of an `exec` of the `new RegExp(P)` object `t` once P
    /// is decided (tail `p`, or none): the tail's captures, and each slot a
    /// read made while P was pending that the tail does not derive holds
    /// any capture (`field_any`); no tail: every index any capture.
    pub(crate) fn exec_attach(&mut self, t: Tok, rec: Tok, p: Option<u32>, s: NodeId) {
        self.regexp_pending_recs.remove(&rec);
        let Some(pat) = p else {
            self.index_slots_merge(rec);
            return;
        };
        self.regexp_ctor_recs.entry(t).or_default().push(rec);
        let derived = self.regexp_tails[pat as usize].derived();
        for a in self.field_keys.get(&rec).cloned().unwrap_or_default() {
            match self.index_slot_atom(a) {
                Some(i) if !derived.contains(&i) => {
                    let (sl, fa) = (self.field_r(rec, a), self.field_any(rec));
                    self.edge(fa, sl);
                }
                _ => {}
            }
        }
        self.exec_attach_tail(rec, pat, s);
    }

    /// A rest parameter's array (gen: `new_arr_template(.., "rest")`): born
    /// with its arguments in order, each at its index (10.2.11, 8.6.3), so
    /// it is index-exact (`index_slot`) until a write that does not name one
    /// fixed index (`index_slots_merge`).
    pub(crate) fn is_rest_arr(&self, t: Tok) -> bool {
        matches!(self.toks[t as usize], TokKind::Obj(tm, _)
            if self.rest_param_tmpls.contains(&tm) || self.args_copies.contains_key(&tm))
    }

    /// A template each run of its function makes afresh and keeps apart from
    /// every other run (R-RUN-IMAGE never images it): a call-filled one
    /// (`call_filled`), and an `Array.from(arguments)` copy (rule
    /// R-FROM-ARGS), which pairs with its run's `arguments` object by the
    /// run's context (`args_copy_source`).
    pub(crate) fn born_per_run(&self, tm: crate::model::TmplId) -> bool {
        self.call_filled(tm) || self.args_copies.contains_key(&tm)
    }

    /// A template whose contents the call's binding writes, not its birth:
    /// a rest parameter's array (10.2.11 step 26, CreateArrayFromList 8.6.3)
    /// and a function's `arguments` object (rule R-ARGS-BIRTH: 10.2.11 step
    /// 22 creates it per call; 10.4.4.6 step 6 / 10.4.4.7 step 17 put every
    /// element of the call's argumentsList at its index). Each run of the
    /// function has its own, so R-RUN-IMAGE never images it.
    pub(crate) fn call_filled(&self, tm: crate::model::TmplId) -> bool {
        self.rest_param_tmpls.contains(&tm)
            || (!self.argsbirth_off
                && matches!(
                    self.tmpls[tm as usize].kind,
                    crate::model::TmplKind::Args { .. }
                ))
    }

    /// Rule ARGS-POS: an `arguments` object born index-exact
    /// (`Model::args_exact_tmpls`).
    pub(crate) fn is_args_exact(&self, t: Tok) -> bool {
        matches!(self.toks[t as usize], TokKind::Obj(tm, _) if self.args_exact_tmpls.contains(&tm))
    }

    /// Born index-exact: a rest array or an exact `arguments` object; a
    /// call binding stores its arguments into their index slots.
    pub(crate) fn is_index_exact(&self, t: Tok) -> bool {
        self.is_rest_arr(t) || self.is_args_exact(t)
    }

    /// The function whose rest parameter makes rest array `t`.
    pub(crate) fn rest_owner_of(&self, t: Tok) -> Option<FnIdx> {
        match self.toks[t as usize] {
            TokKind::Obj(tm, _) => self.rest_owner.get(&tm).copied(),
            _ => None,
        }
    }

    /// DEADFN15: the front of rest array `t`: what was stored directly at
    /// its index 0 (the first rest argument of each creating call, a store
    /// under the constant index 0), and what was stored at an index not
    /// known (an unknown caller's arguments, a computed key, a spread
    /// call's arguments). While `t` is confined to its activation
    /// (`rest_front_widen`), a `shift()` of it reads this.
    pub(crate) fn rest_front(&mut self, t: Tok) -> NodeId {
        if let Some(&n) = self.rest_fronts.get(&t) {
            return n;
        }
        let n = self.node_named("rest-front", || format!("rest-front({t})"));
        self.rest_fronts.insert(t, n);
        // Rule R-FROM-ARGS: the front of a copy is what index 0 of its run's
        // `arguments` object held (the copy's own slot 0 merges at a shift).
        if let Some(src) = self.args_copy_source(t) {
            let from = self.index_slot(src, 0);
            self.edge(from, n);
        }
        n
    }

    /// DEADFN15: rest array `t` may be shifted twice, reordered, or reached
    /// by another activation: every shift that read its front reads any
    /// element (monotone: the answer only widens).
    #[track_caller]
    pub(crate) fn rest_front_widen(&mut self, t: Tok) {
        if !self.rest_front_open.insert(t) {
            return;
        }
        if rest_front_diag() {
            let f = self
                .rest_owner_of(t)
                .and_then(|f| self.funcs.get(f as usize))
                .map(|fi| fi.name.clone());
            eprintln!(
                "restfrontdiag widen t{t} fn={f:?} at={}",
                std::panic::Location::caller()
            );
        }
        let fa = self.field_any(t);
        for r in self.rest_front_reads.get(&t).cloned().unwrap_or_default() {
            self.edge(fa, r);
        }
    }

    /// DEADFN15 C3: watch node `n` for rest arrays. `f == NO_FN`: a heap
    /// or shared location (a field, an element, a captured variable, a
    /// closure context): any rest array arriving there may be reached by
    /// another activation of its function. Else a parameter or `this` of
    /// `f`: only `f`'s own rest arrays are lost there (another function's
    /// parameter holding it is a callee beneath the activation).
    pub(crate) fn rest_front_watch(&mut self, n: NodeId, f: FnIdx) {
        if n == NO_NODE || self.nodes[n as usize].front_watch() {
            return;
        }
        self.nodes[n as usize].set_front_watch(true);
        if f != NO_FN {
            self.rest_front_watch_fn.insert(n, f);
        }
        if !self.nodes[n as usize].pts.is_empty() {
            let ts = self.nodes[n as usize].pts.to_sorted();
            self.rest_front_arrived(n, &ts);
        }
    }

    /// Tokens `ts` arrived at watched node `n` (`rest_front_watch`).
    pub(crate) fn rest_front_arrived(&mut self, n: NodeId, ts: &[Tok]) {
        let f = self.rest_front_watch_fn.get(&n).copied().unwrap_or(NO_FN);
        for &t in ts {
            if self.is_rest_arr(t) && (f == NO_FN || self.rest_owner_of(t) == Some(f)) {
                self.rest_front_widen(t);
            }
        }
    }

    /// The slot a read of `obj` under key node `key` reads alone: `key` is
    /// a numeric literal (`Gen::num_literal`: one fixed integer `i`) and
    /// `obj` has that index slot, or is a rest array or an exact `arguments`
    /// object (its slot `i` holds what its index `i` holds).
    pub(crate) fn exact_index_slot(&mut self, key: NodeId, obj: Tok) -> Option<NodeId> {
        let i = self.num_literal_index(key)?;
        // Rule M7: an `exec` record waiting for its RegExp's pattern: the
        // slot, which the decided pattern fills (`exec_attach`).
        if self.is_index_born(obj) || self.regexp_pending_recs.contains(&obj) {
            return Some(self.index_slot(obj, i));
        }
        let a = self.internal_atom(&format!("[[Index{i}]]"));
        self.fields.get(&(obj, a)).copied()
    }

    /// 22.2.7.2 RegExpBuiltinExec steps 22, 33: the match Array `rec` is
    /// born with every index 0 ..= the pattern's group count (a capture
    /// that did not participate is an own `undefined`, its slot's value).
    /// A read of `rec` under the constant index `key` up to that count is
    /// an in-bounds read (`Model::kept_read`: withdrawn once `rec` may
    /// shrink); a pending record (rule M7) waits for its pattern, which
    /// gives an index it does not derive any capture (`exec_attach`).
    pub(crate) fn exec_index_present(&self, rec: Tok, key: NodeId) -> bool {
        let Some(i) = self.num_literal_index(key) else {
            return false;
        };
        if self.regexp_pending_recs.contains(&rec) {
            return true;
        }
        self.regexp_exec_tail
            .get(&rec)
            .is_some_and(|&p| i == 0 || self.regexp_tails[p as usize].derived().contains(&i))
    }

    /// The one array index key node `key` holds: a numeric literal
    /// (`Gen::num_literal`) of one integer in index range.
    /// A key node holding the one integer `i` (`Gen::num_literal`'s node,
    /// made by a rule): a read under it is the read `a[i]` is.
    pub(crate) fn index_literal(&mut self, i: u32) -> NodeId {
        let n = self.node_named("NUMLIT", || format!("NUMLIT{i}"));
        let nd = &mut self.nodes[n as usize];
        nd.set_ruled(true);
        nd.set_range(crate::model::Iv::literal(i as f64));
        self.add_prim(n, prim::NUM);
        n
    }

    pub(crate) fn num_literal_index(&self, key: NodeId) -> Option<u32> {
        let k = &self.nodes[key as usize];
        let (lo, hi) = (k.range().lo, k.range().hi);
        (self.labels[key as usize] == "NUMLIT" && lo == hi && (0..=u32::MAX as i64).contains(&lo))
            .then_some(lo as u32)
    }

    pub(super) fn is_num_atom(&self, a: Atom) -> bool {
        let s = &self.atoms[a as usize];
        numeric_key(s) || s == ELEM || s == NUM_KEY
    }
}

/// `PERRY_WPF_RESTFRONTDIAG`: print where a rest array's front widens.
fn rest_front_diag() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("PERRY_WPF_RESTFRONTDIAG").is_some())
}
