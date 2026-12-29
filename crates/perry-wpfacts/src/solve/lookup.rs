//! Property reads: `load_from` and the `__proto__`, plain-key and index
//! reads it routes, the accessor walk, and the chain predicates they share.

use crate::builtins;
use crate::model::*;

impl Model {
    /// A read that rule 3 answers: filed, so that a later writer, escape or
    /// re-link gives it `undefined` after all (`settle_proto_first`).
    fn proto_first_read(&mut self, t: Tok, a: Atom, dst: NodeId) -> bool {
        if !self.proto_first_holds(t, a) {
            return false;
        }
        if self.proto_first_seen.insert((t, a, dst)) {
            self.proto_first_reads.push((t, a, dst));
        }
        true
    }

    /// Rule R-NULL-END (ECMA-262 10.1.8.1 OrdinaryGet step 2: a null
    /// [[GetPrototypeOf]] ends the lookup with undefined; 10.1.2.1
    /// OrdinarySetPrototypeOf, B.2.2.1.2, 13.2.5.5 `__proto__: null`): a
    /// locked member of the receiver's intrinsic chain is found only while
    /// the receiver's chain reaches it. May `t`'s own prototype be null?
    pub(crate) fn proto_may_be_null(&self, t: Tok) -> bool {
        self.proto_node.get(&t).is_some_and(|&pn| {
            let n = &self.nodes[pn as usize];
            n.dropped() || n.prim & prim::NULL != 0
        }) || matches!(self.toks[t as usize], TokKind::ModNs(_))
            || self.tmpl_of(t).is_some_and(|tm| {
                let tp = &self.tmpls[tm as usize];
                tp.null_proto
                    || matches!(tp.kind, TmplKind::BObj { what, .. }
                        if builtins::born_without_proto(what))
            })
    }

    /// A read of `a` on `t` that the locked intrinsic chain answers
    /// without `undefined` (rule R-NULL-END): filed, and its chain followed
    /// to the end once the worklist is empty (`settle_null_end`). False when
    /// the receiver's own prototype may be null already.
    fn null_end_read(&mut self, t: Tok, a: Atom, dst: NodeId) -> bool {
        if self.null_end_sabotage {
            return true;
        }
        if self.proto_may_be_null(t) {
            return false;
        }
        if self.null_end_seen.insert((t, a, dst)) {
            self.null_end_reads.push((t, a, dst));
        }
        true
    }

    /// Rule R-NULL-END: may OrdinaryGet (10.1.8.1) of `a` on `t` end without
    /// a holder? `t`'s birth chain defines `a` under a lock
    /// (`builtins::locked_chain_defines`), but every link the chain may pass
    /// is followed: an object with a sure own `a` ends the lookup there, a
    /// prototype that may be null ends it with `undefined`, an intrinsic
    /// prototype a link was born with answers where that link's chain
    /// defines `a` under a lock, and a Proxy passes it on to its target where
    /// its forward arm is open (10.5.8 step 6; a trap's result reaches the
    /// read by itself). ⊤ may be any object. A prototype node still empty is
    /// a link the solve has not reached: no path yet. Every answer only
    /// turns from false to true as the solve grows.
    fn chain_may_miss(&mut self, t: Tok, a: Atom) -> bool {
        let mut seen: Vec<Tok> = vec![t];
        let mut work: Vec<Tok> = vec![t];
        while let Some(o) = work.pop() {
            if o == TOP {
                return true;
            }
            let links = if let TokKind::Proxy(p) = self.toks[o as usize] {
                self.proxy_forward(p, "get", None)
            } else {
                if o != t && (self.stops_at(o, Key::Named(a)) || self.surely_own_data(o, a)) {
                    continue;
                }
                self.proto_node(o)
            };
            if !matches!(self.toks[o as usize], TokKind::Proxy(_)) && self.proto_may_be_null(o) {
                return true;
            }
            for p in self.nodes[links as usize].pts.to_sorted() {
                if self.collapsed_end(o, p) {
                    if o == t || builtins::locked_chain_defines(self, o, a) {
                        continue;
                    }
                    if matches!(self.toks[p as usize], TokKind::ObjectProto) {
                        if self.ends_at_object_proto(o)
                            && builtins::object_final_read(&self.atoms[a as usize])
                            && !builtins::object_proto_lacks(&self.atoms[a as usize])
                        {
                            continue;
                        }
                        return true;
                    }
                }
                if !seen.contains(&p) {
                    seen.push(p);
                    work.push(p);
                }
            }
        }
        false
    }

    /// Does `ObjectProto` on the chain of link `o` stand for a chain that
    /// passes `%Object.prototype%`? An ordinary object's or a class
    /// prototype's does, and an intrinsic prototype's whose [[Prototype]] the
    /// realm declares; a built-in object the model does not describe may
    /// have any chain.
    fn ends_at_object_proto(&self, o: Tok) -> bool {
        match self.toks[o as usize] {
            TokKind::Obj(tm, _) => !matches!(self.tmpls[tm as usize].kind, TmplKind::BObj { .. }),
            TokKind::Proto(_) | TokKind::Func(..) | TokKind::ClassObj(_) => true,
            TokKind::NativeProto(..) => self.birth_protos.contains_key(&o),
            _ => false,
        }
    }

    /// Once the worklist is empty: the reads rule R-NULL-END filed whose
    /// chain may now end without the member read `undefined`. True when that
    /// made new work.
    pub(crate) fn settle_null_end(&mut self) -> bool {
        if self.null_end_reads.is_empty() {
            return false;
        }
        let reads = std::mem::take(&mut self.null_end_reads);
        let mut kept = Vec::with_capacity(reads.len());
        let mut miss: crate::pts::FxHashMap<(Tok, Atom), bool> = Default::default();
        for (t, a, dst) in reads {
            let m = match miss.get(&(t, a)) {
                Some(&m) => m,
                None => {
                    let m = self.chain_may_miss(t, a);
                    miss.insert((t, a), m);
                    m
                }
            };
            if m {
                self.add_prim(dst, prim::UNDEF);
            } else {
                kept.push((t, a, dst));
            }
        }
        self.null_end_reads = kept;
        !self.wl.is_empty()
    }

    /// EvaluateCall's GetV then Call (ECMA-262 13.3.6.1, 7.3.20) of the
    /// method call `call` on object `t` under `key`: it calls what [[Get]]
    /// of the key on `t` reads, with `t` as `this`.
    pub(crate) fn call_read_member(&mut self, t: Tok, key: Key, call: CallId) {
        let callee = self.member_value(t, key);
        self.bind_via(callee, call, t);
    }

    /// GETV1: the node of what [[Get]] of `key` on `t` reads with `t` as
    /// the receiver (7.3.2 GetV, 10.1.8 OrdinaryGet): one per (token,
    /// key), shared by every call that reads it (the value depends on
    /// neither the call nor its run; `bind_via` binds each call's own
    /// `this` and result to it). A node per call held the same set once
    /// per method call site and receiver.
    /// F3: the receiver node `label` of a native body for `call`, one per
    /// (call, body), and whether this run made it. A body that only loads
    /// from its receiver (`Object.prototype.toString`'s `@@toStringTag`
    /// read, 20.1.3.6 step 15) makes its loads once on that node; each
    /// receiver token the call runs with is added to it (the split
    /// `bind_via` makes for program functions: one body per call, the
    /// receivers flowing in), instead of fresh nodes per receiver.
    pub(crate) fn native_recv(&mut self, call: CallId, label: &'static str) -> (NodeId, bool) {
        if let Some(&n) = self.native_recvs.get(&(call, label)) {
            return (n, false);
        }
        let n = self.node_l(label);
        self.native_recvs.insert((call, label), n);
        (n, true)
    }

    pub(crate) fn member_value(&mut self, t: Tok, key: Key) -> NodeId {
        if let Some(&n) = self.member_values.get(&(t, key)) {
            return n;
        }
        let n = self.node_l("builtin-function-read");
        self.member_values.insert((t, key), n);
        self.load_from(t, t, key, n);
        n
    }

    pub(crate) fn internal_read_atom(&self, key: Key, dst: NodeId) -> Option<Atom> {
        match key {
            Key::Named(a)
                if self.is_internal_atom(a) && !self.ordinary_channel_reads.contains(&dst) =>
            {
                Some(a)
            }
            _ => None,
        }
    }

    /// The throw region of the read being applied (`Model::load_region`),
    /// THROWN outside a read: a getter the read runs throws into it
    /// (ECMA-262 10.1.8.1 step 7). `PERRY_FACTS_LOADREGION=0` (sabotage):
    /// THROWN always.
    pub(crate) fn read_region(&self) -> NodeId {
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let on =
            *ON.get_or_init(|| std::env::var("PERRY_FACTS_LOADREGION").map_or(true, |v| v != "0"));
        match self.load_region {
            Some(r) if on => r,
            _ => self.thrown,
        }
    }

    /// dst ⊇ value of `key` read on object `t` (receiver `origin`).
    pub fn load_from(&mut self, origin: Tok, t: Tok, key: Key, dst: NodeId) {
        #[cfg(test)]
        if self.packet_emit(crate::summary::packet::Emission::LoadFrom(
            origin, t, key, dst,
        )) {
            return;
        }
        if self.is_native_value(t) {
            return self.native_value_get(t, key, dst);
        }
        if let Some(a) = self.internal_read_atom(key, dst) {
            // A missing internal slot contributes no value. A present slot
            // contributes exactly its contents, including a stored undefined.
            if t == TOP {
                self.add_tok(dst, TOP);
            } else {
                let slot = self.field_r(t, a);
                self.edge(slot, dst);
            }
            return;
        }
        self.symbol_access(origin, t, key, ChainAct::Load(dst, self.read_region()));
        // A class private field on an object this unit does not own: what
        // the class's code stored (`private_field`).
        if let Key::Named(a) = key
            && self.is_private_atom(a)
            && !self.owns_private(t)
        {
            let p = self.private_field(a);
            self.edge(p, dst);
            return;
        }
        // HOSTINDEX: a legacy platform object's indexed and named
        // properties (WebIDL §3.9.1), beside the ordinary lookup below.
        crate::host::legacy::load(self, t, key, dst);
        if self.is_yield_key(key) {
            let builtin_result = self.tmpl_of(t).is_some_and(|tm| {
                matches!(
                    self.tmpls[tm as usize].kind,
                    TmplKind::BObj {
                        what: "IterResult",
                        ..
                    }
                )
            });
            if !builtin_result {
                let va = self.atom("value");
                return self.load_from(origin, t, Key::Named(va), dst);
            }
            let Key::Named(ya) = key else { unreachable!() };
            let y = self.field_r(t, ya);
            self.edge(y, dst);
            return;
        }
        if self.is_iter_key(key) {
            match self.toks[t as usize] {
                TokKind::Top | TokKind::Builtin(_) | TokKind::NativeProto(..) => {}
                // JSON records have no internal iteration. Both makers of
                // #iter follow the iterator protocol separately. Array-like
                // consumers such as Array.from also issue their own #elem.
                TokKind::Obj(tm, _)
                    if matches!(
                        self.tmpls[tm as usize].kind,
                        TmplKind::BObj { what: "json", .. }
                    ) =>
                {
                    return;
                }
                TokKind::Obj(_, _) if self.is_array_like(t) => {}
                // A program object/function iterates only through its
                // protocol, which `Gen::iterate` follows separately. So does
                // a builtin function: it has no own `@@iterator` and no list
                // of entries, nor has `%Function.prototype%` (ECMA-262
                // 20.2.3, 20.2.4); an `@@iterator` the program installs on
                // its chain is that protocol call.
                _ => return,
            }
            // An Array's iteration reads each index below its length: an
            // element, or `undefined` at a hole (`hole`); never past the end.
            if t != TOP && self.is_arr(t) {
                let indices = self.num_fields(t);
                self.edge(indices, dst);
                let h = self.hole(t);
                self.edge(h, dst);
                self.plain_key_from(origin, t, ChainAct::Load(dst, self.read_region()));
                return;
            }
            // A Map's iteration yields a fresh `[key, value]` array per entry
            // (ECMA-262 24.1.3.12 Map.prototype[@@iterator] is entries,
            // 24.1.5.1 CreateArrayFromList), never a key or a value itself:
            // the pairs come from its `@@iterator` call, which the iteration
            // makes beside this read (`builtins::iterate`, `Gen::iterate`). A
            // WeakMap is not iterable (24.3.3: no @@iterator).
            if self.keyed_collection(t) {
                return;
            }
            // A builtin object other than an array the runtime made walks
            // its own internal entries (a Set's list, an iterator's steps, a
            // string's code points): no [[Get]] of an index, so no index
            // accessor runs.
            if self.iterates_internal(t) {
                let all = self.all_fields(t);
                self.edge(all, dst);
                // A builtin iterator yields its `#elems`, the values its
                // `next` gives on a step that is not done
                // (`builtins::iterator_method`); the done step's `undefined`
                // is no iterated value (ECMA-262 7.4.8 IteratorStepValue).
                // A for-of record's payload holds the iterator GetIterator
                // returned (R-ITER-SELF): its loop value never takes it.
                if !self.sync_builtin_iterator(t) {
                    self.add_prim(dst, prim::UNDEF);
                }
                return;
            }
            let ek = self.elem_key();
            return self.load_from(origin, t, ek, dst);
        }
        if self.is_elem_key(key) {
            // An element read is [[Get]] of an index: an accessor under a
            // numeric name runs (an HIR array operation's read, as the
            // native's in `native_index_access`).
            // Array.from's array-like arm reads the numeric names below
            // length (23.1.2.1). A JSON record can have such properties,
            // but its other named data are never array elements.
            if t != TOP
                && (self.is_arr(t)
                    || self.tmpl_of(t).is_some_and(|tm| {
                        matches!(
                            self.tmpls[tm as usize].kind,
                            TmplKind::BObj { what: "json", .. }
                        )
                    }))
            {
                let indices = self.num_fields(t);
                self.edge(indices, dst);
                self.add_prim(dst, prim::UNDEF);
                self.plain_key_from(origin, t, ChainAct::Load(dst, self.read_region()));
                return;
            }
            if t != TOP && self.is_array_like(t) {
                let all = self.all_fields(t);
                self.edge(all, dst);
                self.add_prim(dst, prim::UNDEF);
                self.index_accessors(origin, t, ChainAct::Load(dst, self.read_region()));
                return;
            }
            // A builtin function value: its own number-named fields and,
            // along its chain, only number-named members and accessors
            // (rule SPREAD-FN-ELEMS below), never `caller`/`arguments`.
            if builtins::builtin_function(self, t) {
                self.builtin_field_use(t, key, ChainAct::Load(dst, self.read_region()));
                self.add_prim(dst, prim::UNDEF);
                self.plain_key(t, ChainAct::Load(dst, self.read_region()));
                return;
            }
            // An element of ⊤ is ⊤. Its key is an index, never
            // `constructor`: no Function constructor (DECISIONS 235).
            if t == TOP {
                self.add_tok(dst, TOP);
                return;
            }
            // ToPropertyKey of an index is a canonical numeric String
            // (ECMA-262 7.1.19, 10.1.8.1 [[Get]]): an ordinary object's
            // number-named own fields (`num_fields`: numeric keys, the
            // element key, what a computed store wrote) and, along its
            // chain, only number-named members and accessors (`plain_key`),
            // never an identifier-named method. A global object or namespace keeps
            // the computed read.
            // Rule SPREAD-FN-ELEMS: so does a function value. The element
            // read of a spread or an array-like argument list (7.3.18
            // CreateListFromArrayLike; a bound function's list, which holds
            // the bound value itself for the arguments routed through it,
            // `bound_merged`) reads its index keys, and no index names a
            // member of `%Function.prototype%` or `%Object.prototype%`
            // (20.2.3, 20.1.3): no `Object.prototype` method.
            if origin == t
                && (matches!(self.toks[t as usize], TokKind::Obj(..))
                    || matches!(
                        self.toks[t as usize],
                        TokKind::Func(..) | TokKind::Bound(_) | TokKind::ClassObj(_)
                    ))
            {
                self.builtin_field_use(t, key, ChainAct::Load(dst, self.read_region()));
                let f = self.num_fields(t);
                self.edge(f, dst);
                self.add_prim(dst, prim::UNDEF);
                self.plain_key(t, ChainAct::Load(dst, self.read_region()));
                return;
            }
            return self.load_from(origin, t, Key::any(), dst);
        }
        if t == TOP {
            self.add_tok(dst, TOP);
            // Any function's `.constructor` is the Function constructor (E14).
            if self.is_constructor_key(key) {
                let f = self.tok(TokKind::Builtin(BuiltinNs::Function));
                self.add_tok(dst, f);
                // ⊤ may be a native small handle (a registered native's
                // result: `readline.createInterface`, a server). Its
                // `constructor` read is the handle readers' (perry-runtime
                // ic_miss.rs, get_field_by_name_tail.rs,
                // http_handle_prototype.rs `constructor_or_stub`): the
                // registered constructor or dispatcher value, else the one
                // its prototype has (⊤ as the prototype is), else the
                // realm's one empty stub object (`null_stub_value`).
                let stub = builtins::unresolved_namespace(self);
                self.add_tok(dst, stub);
            }
            return;
        }
        self.builtin_field_use(t, key, ChainAct::Load(dst, self.read_region()));
        if self.is_array_length(t, key) {
            self.arr_len_into(t, dst);
            return;
        }
        // Rule C1 (`ta_length_getter`): the getter's Number, and no own field
        // until one may exist (`ta_len_open`).
        let ta_len = matches!(key, Key::Named(a) if self.atoms[a as usize] == "length")
            && self.typed_array_elements(t);
        // Rule R-TALEN-CHAIN: the stage this read is answered at, filed so
        // that a later stage answers it again (`settle_ta_len_chain`).
        let ta_stage = if ta_len { self.ta_len_stage(t) } else { 0 };
        if ta_len {
            self.ta_len_read(origin, t, dst, ta_stage);
        }
        if ta_len && ta_stage == 0 {
            self.len_u32_into(dst);
            let g = self.ta_len_gate(t);
            self.edge(g, dst);
            if let Key::Named(a) = key {
                builtins::typed_length_written(self, t, a, dst);
            }
            return;
        }
        // An absent key reads `undefined`: only a definite birth key of a
        // fact unit is known to be present.
        // Rule R-NS-GET (ECMA-262 10.4.6.8): a module namespace's [[Get]] of
        // a name that resolves to one binding (`derive::ns_binding`) is that
        // binding's value: no `undefined` (the name is bound; a binding read
        // before its module runs carries its own `undefined`, R-NS-VAR-EARLY
        // in `link_exports`), no prototype (null, 10.4.6.1), no accessor.
        // Every other namespace load (a computed key, an absent, ambiguous
        // or unknown name) takes the path below.
        // Rule R-NS-TAG (10.4.6.8 step 2: a Symbol key is OrdinaryGet;
        // 28.3.1): the namespace's own `@@toStringTag` is the String it is
        // born with, present for life and not writable: that field alone,
        // no `undefined`, no chain. (A string export of the same spelling
        // shares the atom: its binding is read too.)
        if let Key::Named(a) = key
            && matches!(self.toks[t as usize], TokKind::ModNs(_))
            && !self.ns_tag_sabotage
            && &*self.atoms[a as usize] == crate::model::WK_TO_STRING_TAG
        {
            let f = self.field_r(t, a);
            self.edge(f, dst);
            if let Some(b) = crate::derive::ns_binding(self, t, a) {
                let f = self.field_r(b, a);
                self.edge(f, dst);
            }
            return;
        }
        if let Key::Named(a) = key
            && let Some(b) = crate::derive::ns_binding(self, t, a)
        {
            let f = self.field_r(b, a);
            self.edge(f, dst);
            return;
        }
        self.note_chain_miss(t, key);
        let present = match (key, self.tmpl_of(t)) {
            (Key::Named(a), Some(tm)) => {
                let sure = (self.tmpls[tm as usize].kind.is_fact_unit()
                    || self.realm_born.contains(&tm))
                    && !self.keys_unsure.contains(&tm)
                    && (self.tmpls[tm as usize].definite.contains(&a)
                        || self.spread_sure(tm, a)
                        || self.inert_sure(tm, a));
                let exports =
                    !sure && self.exports_load == Some((key, dst)) && self.exports_sure(tm, a);
                if (sure || exports) && self.present_seen.insert((tm, a, dst)) {
                    self.present_reads
                        .entry(tm)
                        .or_default()
                        .push((a, dst, exports));
                }
                sure || exports
            }
            _ => false,
        };
        // A class private field (`Model::private_atom`) is never read
        // absent: its class's guard throws on an object without it first
        // (ECMA-262 PrivateGet).
        let private = matches!(key, Key::Named(a) if self.is_private_atom(a));
        // REALM-PRESENT (`builtins::declared_present`): a declared realm
        // global or a builtin namespace's own native member is present; a
        // write or delete that can reach it gives the read every primitive
        // (`undefined` too) where `tok_load` answers it. Not `present`: what
        // reaches the read through the chain keeps its `undefined`.
        let realm = matches!(key, Key::Named(a) if builtins::declared_present(self, t, a));
        // ECMA-262 10.1.8.1 OrdinaryGet: a sure own data property is the
        // read's value; the lookup ends at the object.
        let stop = match key {
            Key::Named(a) => self.surely_own_data(t, a),
            Key::Any(_) => false,
        };
        // Rule 3 (`proto_first_holds`): the chain holds the key from every
        // receiver's birth on; what the chain holds (a stored `undefined`
        // too) reaches the read as it is.
        let first = !present
            && match key {
                Key::Named(a) => self.proto_first_read(t, a, dst),
                Key::Any(_) => false,
            };
        // R9BIRTH4: a class constructor's own `prototype` (`surely_own_data`)
        // is present for life: the read is the field's value alone.
        let ctor_proto = stop && matches!(self.toks[t as usize], TokKind::ClassObj(_));
        // A final chain read whose intrinsic chain defines the key
        // (`builtins::locked_chain_defines`: the locked member can be
        // neither replaced nor deleted) finds that member past every own
        // key; what an own key holds reaches the read through its field.
        // Rule R-NULL-END: only while the receiver's chain reaches it
        // (`null_end_read` files the read: its chain is followed later).
        let chain_defined = match key {
            Key::Named(a) => {
                !present
                    && !private
                    && !realm
                    && !first
                    && !ctor_proto
                    // Rule R-TALEN-CHAIN: a typed array on another chain
                    // than its birth one finds `length` only where that
                    // chain holds one.
                    && ta_stage < 2
                    && builtins::locked_chain_defines(self, t, a)
                    && self.null_end_read(t, a, dst)
            }
            Key::Any(_) => false,
        };
        if !present && !private && !realm && !first && !ctor_proto && !chain_defined {
            self.add_prim(dst, prim::UNDEF);
        }
        let own_field = |m: &mut Self, src: NodeId| m.load_relay_edge(origin, t, key, src, dst);
        match key {
            Key::Named(a) if stop => {
                let f = self.field_r(t, a);
                own_field(self, f);
                self.note_own_stopped(origin, t, a, ChainAct::Load(dst, self.read_region()));
                return;
            }
            // A method key on a published receiver finds the class chain's
            // value, not the receiver's unknown own field (DECISIONS 59).
            Key::Named(a) => {
                let f = self.field_r(t, a);
                own_field(self, f);
            }
            Key::Any(_) => {
                let all = self.key_fields(t, key);
                own_field(self, all);
            }
        }
        // A private field is the object's own: its read consults no
        // prototype and no accessor (ECMA-262 PrivateGet).
        if private {
            return;
        }
        // DECISIONS 217: `__proto__` is Object.prototype's accessor, found on
        // every chain: it reads the Receiver's prototype, as a value (B.2.2.1.1
        // step 2, O.[[GetPrototypeOf]]() with O the `this` of the getter: a
        // Proxy whose [[Get]] the target `t` forwards, not `t`).
        if self.is_proto_key(key) {
            self.proto_value(origin, dst);
        }
        // An own data key the object surely holds stops the lookup at the
        // object: the chain's end, where a key no link defines reads
        // `undefined`, is never reached. Its values stay (a superset).
        let defined = present && !self.is_proto_key(key);
        // Rule 3: every link holds the key or passes the lookup on to the
        // holder, which holds it: no link's absence and no chain end gives
        // `undefined` (a stored `undefined` ends the rule:
        // `proto_first_holds`).
        let chain = if defined || first {
            self.defined_into(dst)
        } else {
            dst
        };
        // DECISIONS 234: a key every object `t` denotes holds as an own data
        // property never reaches the builtin prototypes, nor the builtin
        // members of `t`'s own kind.
        let shadow_key = self.shadow_key(t, key);
        let shadow = shadow_key.is_some();
        if !shadow {
            if self.json_key_optimistic(t, key) {
                // OPTIMISTIC (`json_key_optimistic`): no built-in member,
                // only what a store into ⊤ may have written on the chain.
                self.json_key_fired.push((false, dst));
                self.with_b(|m| builtins::chain_written_only(m, t, chain));
            } else {
                self.with_b(|m| builtins::tok_load(m, t, key, chain));
            }
        }
        if let Some(a) = shadow_key {
            self.note_shadowed(t, a, ChainAct::Load(dst, self.read_region()));
        }
        if matches!(self.toks[t as usize], TokKind::ObjectProto) && !self.is_proto_key(key) {
            self.with_b(|m| builtins::intrinsic_proto_own(m, key, dst));
        }
        // Element reads of array-likes stop at their own elements: their
        // builtin prototype members are approximated by `tok_load`. An
        // `arguments` object's chain is an ordinary one (`Object.prototype`).
        // Its own properties are ordinary ones, though: an accessor the
        // program defines on it after its birth (`defineProperty` on a
        // `JSON.parse` record) runs with the receiver as `this`, now or
        // when it is defined later in the solve (as in `own_values_of`).
        if key == Key::any() && self.is_array_like(t) && !self.is_args(t) {
            let act = ChainAct::Load(dst, self.read_region());
            self.any_walk_holders
                .entry(t)
                .or_default()
                .push((origin, Key::any(), act));
            self.accessor_hit(origin, t, Key::any(), act);
            // An ordinary object a builtin made finds `Object.prototype`'s
            // members in `tok_load`; a prototype the program gave it
            // (`Object.setPrototypeOf`) is on its chain: its values and,
            // where it is a builtin object (a builtin function, a builtin
            // prototype), that object's members and its own chain's
            // (ECMA-262 10.1.8.1 OrdinaryGet walks every link): with
            // `Object.prototype.valueOf` the prototype of a `JSON.parse`
            // record, `rec[k]` may be `Function.prototype.call`. The birth
            // chain's builtin links add what `tok_load` read already.
            if crate::builtins::ordinary_box(self, t) || crate::builtins::array_chain(self, t) {
                let cv = self.cv_recv(origin, t, key, true);
                self.edge(cv, dst);
            }
            return;
        }
        // ECMA-262 10.1.8.1 OrdinaryGet: an own property ends the lookup.
        // A namespace object's own static (`Promise.all`) never reads its
        // chain: what a store wrote onto `Function.prototype` or
        // `Object.prototype` under that key, a data value or an accessor,
        // is not its value. A store or definition that may replace or
        // delete the static is the namespace's own written key (`tok_load`
        // reads the opaque member, or replays the read). So is a declared
        // realm global (`realm`, REALM-PRESENT): the global object's own
        // property, which `tok_load` read with every write that can reach it.
        if let Key::Named(a) = key {
            if realm && builtins::global_object(self, t) {
                // DEFGLOBAL: the program's own accessor under the declared
                // key (`Object.defineProperty(globalThis, "navigator",
                // { get })`, 10.1.6.3) replaced that own property: the read
                // runs its getter with the global object as `this`
                // (10.1.8.1 step 7), now or once it is installed later in
                // the solve (`accessor_installed` replays `visits`).
                // `tok_load` no longer counts it as an unmodeled write
                // (`global_value_stored`).
                // GLOBGET: the accessor is the global object's, whichever
                // token the read was made on (`global_holder`).
                let (origin, holder) = (self.global_holder(origin), self.global_holder(t));
                let act = ChainAct::Load(dst, self.read_region());
                self.visit_insert(holder, (origin, key, act));
                self.accessor_hit(origin, holder, key, act);
            }
            let owns = builtins::namespace_owns(self, t, a);
            // NS-OWN-ACC: so is every other builtin object's own property
            // the realm declares (`Math.sign`, `JSON.parse`,
            // `Atomics.load`, `console.log`): an accessor the program
            // defines over it (`Object.defineProperty(Math, "sign",
            // { get })`, 10.1.6.3 ValidateAndApplyPropertyDescriptor) is
            // that own property from then on, and [[Get]] calls its getter
            // with the receiver as `this` (10.1.8.1 OrdinaryGet steps 5-8).
            // The lookup still ends at the object: only its own accessor
            // runs, now or once it is installed later in the solve
            // (`accessor_installed` replays `visits`). A builtin function
            // value made this visit already (`builtin_field_use`), and the
            // global object above. Without a define the visit runs nothing.
            // `PERRY_FACTS_SABOTAGE=nsownacc`: the read ends without it.
            if (owns || realm)
                && !self.ns_own_acc_sabotage
                && !builtins::global_object(self, t)
                && !builtins::builtin_function(self, t)
            {
                let act = ChainAct::Load(dst, self.read_region());
                self.visit_insert(t, (origin, key, act));
                self.accessor_hit(origin, t, key, act);
            }
            if owns || realm {
                return;
            }
        }
        // The prototype chain's values, shared by every receiver of `t`.
        let cv = self.cv_recv(origin, t, key, !shadow);
        if defined || first {
            // A rule on the chain node, not an edge into a relay: an
            // observation node feeds only observation nodes (`edge`), and
            // `sum_skip` applies that to this rule by its `dst`.
            self.defined_from(cv, dst);
        } else {
            self.edge(cv, dst);
        }
        // Accessors run with the receiver as `this`: walk per receiver, only
        // for keys an accessor may be defined under.
        self.accessor_walk(origin, t, key, ChainAct::Load(dst, self.read_region()));
    }

    pub fn is_proto_key(&self, key: Key) -> bool {
        matches!(key, Key::Named(a) if self.atoms[a as usize] == "__proto__")
    }

    /// dst ⊇ `t`'s prototypes as values (DECISIONS 217): what
    /// `Object.getPrototypeOf(t)` and `t.__proto__` return. A literal's
    /// class prototype is its layout, no object (`Cons::ProtoValues`);
    /// `ObjectProto` is %Object.prototype%, whose prototype is null (rule
    /// OPROTO); a module record's (`module.exports` or a namespace) may be null.
    /// A Proxy's [[GetPrototypeOf]] is 10.5.1: its trap and the forward
    /// (`proxy_proto_trap`).
    pub fn proto_value(&mut self, t: Tok, dst: NodeId) {
        if let TokKind::Proxy(p) = self.toks[t as usize] {
            let pn = self.proxy_proto_trap(p);
            if pn != dst {
                self.edge(pn, dst);
            }
            return;
        }
        // A bound value's [[Prototype]] is its root target's
        // (BoundFunctionCreate, ECMA-262 10.4.1.3 step 1); its prototype
        // node holds the root's (`proto_node`).
        let r = builtins::bound_root(self, t);
        if builtins::builtin_function(self, r) {
            let key = Key::Named(self.atom("__proto__"));
            self.builtin_field_use(r, key, ChainAct::Load(dst, self.read_region()));
        }
        self.proto_value_at(t, dst);
        if let TokKind::Func(f, _) = self.toks[r as usize] {
            // Rule GEN-PROTO-OF: a generator object (its step closure) is
            // made by OrdinaryCreateFromConstructor(G,
            // "%GeneratorFunction.prototype.prototype%") (ECMA-262 27.5.3.1,
            // 27.6.3.2): its [[Prototype]] is what `G.prototype` holds when
            // that is an Object (`proto_node` holds `FuncInfo::gen_proto`),
            // else the realm's generator prototype (GetPrototypeFromConstructor,
            // 10.1.14 step 4).
            if self.funcs[f as usize].gen_step() {
                let p = builtins::generator_realm_proto(self, f);
                self.add_tok(dst, p);
                return;
            }
            // Rule FN-KIND-PROTO: a program function's [[Prototype]] is the
            // intrinsic one of its kind (`builtins::fn_kind_proto`). A
            // function no lowered body gives a kind has an unknown one.
            if !builtins::born_with_function_proto(self, f) {
                let p = match builtins::fn_kind_proto(self, f) {
                    Some(name) => builtins::realm_proto_tok(self, name),
                    None => TOP,
                };
                self.add_tok(dst, p);
                return;
            }
        }
        if let TokKind::Obj(tm, _) = self.toks[t as usize] {
            let error = matches!(
                self.tmpls[tm as usize].kind,
                TmplKind::BObj { what: "Error", .. }
            );
            if error && !self.err_proto_sabotage {
                self.with_b(|m| builtins::error_kind_proto_values(m, dst));
            }
        }
        match builtins::chain_ns(self, t) {
            Some(ns) => self.with_b(|m| builtins::builtin_proto_value(m, Some(ns), dst)),
            None => self.with_b(|m| builtins::stand_in_proto_value(m, t, dst)),
        }
    }

    pub(super) fn proto_value_at(&mut self, t: Tok, dst: NodeId) {
        match self.toks[t as usize] {
            TokKind::Top => self.add_tok(dst, TOP),
            // Rule OPROTO: %Object.prototype%.[[Prototype]] is null (ECMA-262
            // 20.1.3); `ObjectProto` is no other prototype.
            TokKind::ObjectProto => self.add_prim(dst, prim::NULL),
            _ => {
                if matches!(self.toks[t as usize], TokKind::ModNs(_)) {
                    let op = self.tok(TokKind::ObjectProto);
                    self.add_tok(dst, op);
                    self.add_prim(dst, prim::NULL);
                }
                let pn = self.proto_node(t);
                if self.idx_done.insert((pn, t, dst, IDX_PROTO_VALUE)) {
                    self.cons(pn, Cons::ProtoValues { dst });
                }
            }
        }
    }

    /// `t` read (called) under a key that names no member of an intrinsic
    /// prototype and is not `__proto__`: a number (DECISIONS 217; its own
    /// fields under any key are the caller's). Its program prototypes'
    /// members under any key, a key a store into ⊤ wrote on an intrinsic
    /// prototype (`Cons::PlainKey`), and accessors that key may name.
    pub(crate) fn plain_key(&mut self, t: Tok, act: ChainAct) {
        self.plain_key_from(t, t, act)
    }

    /// `plain_key` with receiver `origin` (rule PXRECV): `this` of the
    /// accessors it runs, the receiver passed to a Proxy on `t`'s chain.
    pub(crate) fn plain_key_from(&mut self, origin: Tok, t: Tok, act: ChainAct) {
        if t == TOP {
            return;
        }
        let cp = self.cp(t);
        let at = match act {
            ChainAct::Load(n, _) | ChainAct::Store(n, _) | ChainAct::Lookup { dst: n, .. } => n,
            ChainAct::Call(c) => c,
        };
        let tag = match act {
            ChainAct::Load(_, _) => IDX_PLAIN_LOAD,
            ChainAct::Store(_, _) | ChainAct::Lookup { .. } => return,
            ChainAct::Call(_) => IDX_PLAIN_CALL,
        };
        if self.idx_done.insert((cp, t, at, tag)) {
            self.cons(cp, Cons::PlainKey { origin, act });
            // An accessor under a numeric name (one under a computed key
            // made the object's fields ⊤ already). Rule NUM-ACC: only one
            // a Number key may name (`number_key_shape`).
            if self.numeric_accessor {
                let nk = Key::Any(self.number_key_shape());
                self.accessor_walk(origin, t, nk, act);
            } else {
                let num = self.atom(NUM_KEY);
                self.visit_insert(t, (origin, Key::Named(num), act));
            }
        }
    }

    /// A native's [[Get]] and [[Set]] of `t`'s indices (an Array.prototype
    /// method on its receiver) are the program's element read and write: an
    /// accessor under a numeric name on `t` or its chain runs with `t` as
    /// `this`. A getter's result is an element the native reads and a setter
    /// takes the elements it writes, so both go through `elems`, the
    /// receiver's element node. Registered before the first numeric
    /// accessor, the visit waits for it (`add_accessor_atom`), as
    /// `plain_key`'s does.
    pub(crate) fn native_index_access(&mut self, t: Tok, elems: NodeId) {
        if t == TOP {
            return;
        }
        // The [[Get]] of a hole reads the chain's data too (`plain_key`).
        self.plain_key(t, ChainAct::Load(elems, self.thrown));
        self.index_accessors(t, t, ChainAct::Store(elems, self.thrown));
    }

    /// An index read or write of `t` with `origin` as `this`: an accessor
    /// under a numeric name runs, once one exists (until then the visit
    /// waits for it).
    pub(crate) fn index_accessors(&mut self, origin: Tok, t: Tok, act: ChainAct) {
        if self.numeric_accessor {
            let nk = Key::Any(self.number_key_shape());
            self.accessor_walk(origin, t, nk, act);
        } else {
            let num = self.atom(NUM_KEY);
            self.visit_insert(t, (origin, Key::Named(num), act));
        }
    }

    /// A key no builtin prototype defines (ToPropertyKey of `true`, `false`,
    /// `null`, `undefined`; ECMA-262 has no such member): the receiver's own
    /// field and its program prototype chain, else `undefined`. The builtin
    /// member approximation (`tok_load`) has nothing under it.
    pub fn load_program_key(&mut self, t: Tok, a: Atom, dst: NodeId) {
        self.load_program_key_from(t, t, a, dst)
    }

    /// `load_program_key` with receiver `origin` (rule PXRECV).
    pub fn load_program_key_from(&mut self, origin: Tok, t: Tok, a: Atom, dst: NodeId) {
        if t == TOP || matches!(self.toks[t as usize], TokKind::BuiltinFn(_)) {
            return self.load_from(origin, t, Key::Named(a), dst);
        }
        self.add_prim(dst, prim::UNDEF);
        let f = self.field_r(t, a);
        self.edge(f, dst);
        let cv = self.cv_recv(origin, t, Key::Named(a), true);
        self.edge(cv, dst);
        self.accessor_walk(
            origin,
            t,
            Key::Named(a),
            ChainAct::Load(dst, self.read_region()),
        );
    }

    /// Rule GLOBGET: the token whose accessors a lookup on `t` finds and
    /// whose value a getter or setter it runs receives as `this`. The HIR
    /// global sentinel (`BuiltinNs::Other`, the receiver a bare global name
    /// is read, called or stored on) is no object of its own: a bare name
    /// resolves in the global environment's object record, whose binding
    /// object is the global object (ECMA-262 9.1.1.4.6 GetBindingValue ->
    /// 9.1.1.2.6 -> [[Get]](globalObject, N, globalObject); a store:
    /// 9.1.1.2.5 SetMutableBinding -> [[Set]]). An accessor the program
    /// defines on the global object (`Object.defineProperty(globalThis,
    /// "Map", { get })`, 10.1.6.3) is installed on the global object's token
    /// (`Cons::AccessorInstall`, `Model::accessors`), so a lookup made on the
    /// sentinel visits that token and runs the accessor with the global
    /// object as receiver (10.1.8.1 OrdinaryGet step 7, 10.1.9.2 step 6).
    /// Keyed on the sentinel, the lookup found no accessor: the getter's
    /// body stayed inactive and the read kept the realm's declared value
    /// alone. Whole program only: a unit sees no other unit's defines.
    /// `PERRY_FACTS_SABOTAGE=globget`: the sentinel keeps its own table.
    pub(crate) fn global_holder(&mut self, t: Tok) -> Tok {
        if t == TOP
            || self.globget_sabotage
            || !matches!(self.toks[t as usize], TokKind::Builtin(BuiltinNs::Other))
        {
            return t;
        }
        self.tok(TokKind::Builtin(BuiltinNs::GlobalThis))
    }

    /// Accessors run with the receiver as `this`. Named keys an accessor
    /// may be defined under walk the chain per receiver; computed keys
    /// visit, through the prototype closure, only holders with accessors.
    pub(crate) fn accessor_walk(&mut self, origin: Tok, t: Tok, key: Key, act: ChainAct) {
        // GLOBGET: a walk that starts at the global sentinel starts at the
        // global object, which is also its receiver (`global_holder`).
        let (origin, t) = (self.global_holder(origin), self.global_holder(t));
        self.symbol_access(origin, t, key, act);
        if !self.symbol_descriptors.is_empty()
            && let Key::Named(a) = key
            && !self.accessor_atoms.contains(&a)
            && self.overlaps_global_symbol(key)
        {
            self.add_accessor_atom(a);
        }
        // A computed key keeps its shape: a [[Get]]/[[Set]] of key P runs
        // only an accessor defined under P (ECMA-262 10.1.8.1 OrdinaryGet,
        // 10.1.9.2 OrdinarySetWithOwnDescriptor), so on a holder the shape
        // splits (`shape_splits`) only the accessors it names run
        // (`accessor_hit`); the walk itself is per shape (`shared_act`).
        if matches!(act, ChainAct::Lookup { .. }) {
            if let Some(act) = self.shared_act(origin, t, key, act) {
                self.chain_step(0, origin, t, key, act);
            }
            return;
        }
        if !self.needs_accessor_walk(key) {
            // An Annex B call may install this key later. Remember the
            // lookup in the existing visit relation, without creating a
            // walk or charging solver work before an install exists.
            self.visit_insert(t, (origin, key, act));
            return;
        }
        let Some(act) = self.shared_act(origin, t, key, act) else {
            return;
        };
        match key {
            Key::Named(_) => self.holder_walk(origin, t, key, act, false),
            Key::Any(_) => {
                self.accessor_hit(origin, t, key, act);
                let cp = self.cp(t);
                if self.any_walk_done.insert((cp, origin, act)) {
                    self.any_walks.push((cp, origin, t, act));
                    self.any_walk_holders
                        .entry(t)
                        .or_default()
                        .push((origin, key, act));
                    self.cons(cp, Cons::AnyAccessors { origin, key, act });
                }
            }
        }
    }

    /// A prototype of the runtime an instance's chain can reach
    /// (`ObjectProto` stands for each of them): redefining a key there may
    /// intercept the store that makes an own key (a setter, a read-only
    /// value). A namespace object or a builtin function is no instance's
    /// prototype.
    pub(crate) fn is_chain_proto(&self, q: Tok) -> bool {
        matches!(
            self.toks[q as usize],
            TokKind::ObjectProto | TokKind::NativeProto(..)
        )
    }

    /// ENUM1: a built-in object a for-in visits only program-written keys
    /// of (`builtins::enum_free_ns`): a language namespace or constructor,
    /// or its prototype. Not `ObjectProto` as a receiver (it stands for
    /// every builtin prototype, a host one whose methods are enumerable
    /// among them). A builtin function value only when it is the realm's
    /// (`builtins::enum_free_fn`, F-B); a host function may hold enumerable
    /// data, `fs.realpath.native`.
    pub(crate) fn enum_free(&self, t: Tok) -> bool {
        match &self.toks[t as usize] {
            TokKind::Builtin(ns) => builtins::enum_free_ns(*ns),
            TokKind::NativeProto(_, ns) => ns.is_some_and(builtins::enum_free_proto_ns),
            TokKind::BuiltinFn(crate::model::Native::Member { identity, .. }) => {
                builtins::enum_free_fn(identity)
            }
            _ => false,
        }
    }

    /// ENUM2: a value whose properties are its program-written fields as a
    /// for-in sees them (its built-in own properties, a function's `name`,
    /// `length`, `prototype`, an array's `length`, are not enumerable): a
    /// program object, array, function, class object or class prototype,
    /// or a `JSON.parse` object (ECMA-262 25.5.1 ParseJSON /
    /// InternalizeJSONProperty: an ordinary object whose own properties are
    /// all CreateDataProperty-made, so enumerable; its arrays are `Arr`).
    /// Not not another builtin-made object (`BObj`), not a
    /// generator's step closure (it stands for the generator object).
    pub(crate) fn enum_obj(&self, t: Tok) -> bool {
        if t == TOP {
            return false;
        }
        match &self.toks[t as usize] {
            TokKind::Obj(tm, _) => matches!(
                self.tmpls[*tm as usize].kind,
                TmplKind::Lit { .. }
                    | TmplKind::Class { .. }
                    | TmplKind::FnInst { .. }
                    | TmplKind::ObjCreate { .. }
                    | TmplKind::Arr { .. }
                    | TmplKind::BObj { what: "json", .. }
            ),
            TokKind::Proto(_) | TokKind::ClassObj(_) => true,
            TokKind::Func(f, _) => !self.funcs[*f as usize].gen_step(),
            _ => false,
        }
    }

    /// ENUM2: prototype `q` of chain link `from` has no enumerable built-in
    /// member: a built-in object of `enum_free`, a program value
    /// (`enum_obj`), or the collapsed `ObjectProto` (or an intrinsic
    /// prototype `from` was born with, `Model::collapsed_end`) where the seed of
    /// `from` makes it such an intrinsic prototype
    /// (`builtins::enum_free_seed`), or a built-in instance whose own
    /// enumerable properties are its program-written fields and, for a
    /// typed array, its elements (`builtins::enum_free_link_obj`). GIVEN-OP:
    /// `ObjectProto` on a chain whose prototypes are values
    /// (`builtins::given_chain`) is %Object.prototype%.
    pub(crate) fn enum_link(&self, from: Tok, q: Tok) -> bool {
        self.enum_free(q)
            || self.enum_obj(q)
            || builtins::enum_free_link_obj(self, q)
            || self.collapsed_end(from, q) && builtins::enum_free_seed(self, from)
            || matches!(self.toks[q as usize], TokKind::ObjectProto)
                && builtins::given_chain(self, from)
    }

    /// A builtin prototype on a chain (`ObjectProto` stands for each of
    /// them): its members are the runtime's, and what stores into ⊤ wrote.
    pub(crate) fn is_builtin_proto(&self, q: Tok) -> bool {
        matches!(
            self.toks[q as usize],
            TokKind::ObjectProto
                | TokKind::NativeProto(..)
                | TokKind::Builtin(_)
                | TokKind::BuiltinFn(_)
        )
    }

    /// dst ⊇ `src`'s values without `undefined`: a rule on `src`, not an
    /// edge into a relay (an observation node feeds only observation nodes,
    /// `edge`; `sum_skip` applies that to this rule by its `dst`).
    pub(crate) fn defined_from(&mut self, src: NodeId, dst: NodeId) {
        if self.defined_done.insert((src, dst)) {
            self.cons(src, Cons::Defined { dst });
        }
    }

    /// The node whose values reach `dst` without `undefined` (`Cons::Defined`):
    /// `tok_load` writes into it (no edge, so an observation `dst` is fine).
    fn defined_into(&mut self, dst: NodeId) -> NodeId {
        if let Some(&n) = self.defined_via.get(&dst) {
            return n;
        }
        let n = self.node_l("defined");
        self.defined_via.insert(dst, n);
        self.cons(n, Cons::Defined { dst });
        n
    }

    /// Every prototype of `t`, transitively.
    pub fn cp(&mut self, t: Tok) -> NodeId {
        if let Some(&n) = self.cp_nodes.get(&t) {
            return n;
        }
        let n = self.node_l("protoclosure");
        self.cp_nodes.insert(t, n);
        let pn = self.proto_node(t);
        self.cons(pn, Cons::ProtoClosure { dst: n });
        n
    }

    /// Descriptors which still end an OrdinaryGet at this prototype (ECMA-262
    /// 10.1.8.1 steps 1-3): the members it was born with, until it escapes or
    /// a mark that is no definition reaches it (R-STOP-OWN, `stop_lost`;
    /// only OrdinaryDelete, 10.1.10, removes an own property). A definition
    /// of such a member changes what the property holds, and the value or
    /// the accessors it gives are read at this prototype as before.
    fn stopping_members(&self, q: Tok) -> &[Atom] {
        match self.toks[q as usize] {
            TokKind::Proto(tm)
                if !self.stop_lost.contains(&q) && !self.escaped.contains_key(&q) =>
            {
                &self.tmpls[tm as usize].proto_members
            }
            _ => &[],
        }
    }

    pub(super) fn stops_at(&self, q: Tok, key: Key) -> bool {
        matches!(key, Key::Named(a) if self.stopping_members(q).contains(&a))
    }

    /// OrdinaryGet continues only for keys without an own descriptor
    /// (10.1.8.1). On an escaped or `stop_lost` prototype the stopped lookup is
    /// replayed with every original alternative (`resume_stopped`).
    pub(super) fn unshadowed_chain_key(&mut self, q: Tok, key: Key) -> Option<Key> {
        let Key::Any(s) = key else {
            return (!self.stops_at(q, key)).then_some(key);
        };
        let stops: Vec<_> = self
            .stopping_members(q)
            .iter()
            .copied()
            .filter(|&a| self.key_may_name(key, a))
            .collect();
        if stops.is_empty() {
            Some(key)
        } else {
            self.remaining_keys(s, &stops)
        }
    }

    /// A builtin object whose iteration is not Array iteration: every
    /// builtin object template but the arrays the runtime makes
    /// (`builtins::iterates_indices`).
    /// A builtin sync iterator (`members::Family::Iterator`, but not the
    /// async-from-sync wrapper, whose `next` settles a promise).
    fn sync_builtin_iterator(&self, t: Tok) -> bool {
        use builtins::members::{ASYNC_FROM_SYNC_ITERATOR, Family, bobj_family};
        matches!(self.toks[t as usize], TokKind::Obj(tm, _)
            if matches!(self.tmpls[tm as usize].kind,
                TmplKind::BObj { what, .. }
                    if what != ASYNC_FROM_SYNC_ITERATOR && bobj_family(what) == Family::Iterator))
    }

    fn iterates_internal(&self, t: Tok) -> bool {
        matches!(self.toks[t as usize], TokKind::Obj(tm, _)
            if matches!(self.tmpls[tm as usize].kind,
                TmplKind::BObj { what, .. } if !builtins::iterates_indices(what)))
    }

    pub fn is_array_like(&self, t: Tok) -> bool {
        match self.toks[t as usize] {
            TokKind::Obj(tm, _) => match self.tmpls[tm as usize].kind {
                TmplKind::Arr { .. } | TmplKind::Args { .. } => true,
                TmplKind::BObj { .. } => true,
                _ => false,
            },
            _ => false,
        }
    }

    /// An Array's own `length` (design §17.8, DECISIONS 54): a data property
    /// that always holds a Number and is never an element. A read is that
    /// Number; a store converts its value with ToNumber and only moves the
    /// end of the element range (a new slot reads `undefined`, which every
    /// element read already has). Neither touches a field, so `length` never
    /// joins the elements (`all_fields`) nor reads them (`field_any`).
    /// A function's `arguments` object (`TmplKind::Args`).
    pub fn is_args(&self, t: Tok) -> bool {
        matches!(self.toks[t as usize], TokKind::Obj(tm, _)
            if matches!(self.tmpls[tm as usize].kind, TmplKind::Args { .. }))
    }

    /// An Array exotic object of the program (`TmplKind::Arr`).
    pub fn is_arr(&self, t: Tok) -> bool {
        matches!(self.toks[t as usize], TokKind::Obj(tm, _)
            if matches!(self.tmpls[tm as usize].kind, TmplKind::Arr { .. }))
    }

    pub fn is_array_length(&self, t: Tok, key: Key) -> bool {
        matches!(key, Key::Named(a) if self.atoms[a as usize] == "length")
            && matches!(self.toks[t as usize], TokKind::Obj(tm, _)
                if matches!(self.tmpls[tm as usize].kind, TmplKind::Arr { .. }))
    }

    pub fn is_constructor_key(&self, key: Key) -> bool {
        self.key_may_name_str(key, "constructor")
    }
}
