use super::*;

impl Model {
    /// A keyed rule on key node `n` (FVA 4.3b) applies once per operand:
    /// `Some(Some(k))` for a for-in run's one key, `Some(None)` for any
    /// other key, `None` when it already applied.
    pub(super) fn keyed_once(&mut self, n: NodeId, rule: KeyedRule) -> Option<Option<Atom>> {
        if !self.keyed_done.insert((n, rule)) {
            return None;
        }
        Some(self.key_nodes.get(&n).copied())
    }

    /// Rule R-NUM-KEY: the name a key node holding one Number literal
    /// (`num_literal_index`) spells: ToPropertyKey of a Number is its
    /// ToString (ECMA-262 7.1.19, 6.1.6.1.20), the canonical integer form.
    pub(in crate::solve) fn num_literal_name(&mut self, n: NodeId) -> Option<Atom> {
        if self.numkey_sabotage {
            return None;
        }
        let i = self.num_literal_index(n)?;
        Some(self.atom(&i.to_string()))
    }

    /// DEF-KEY (`Cons::DefineKeyed`, `Cons::AccessorKeyed` on key node `n`,
    /// operand `x`): `Object.defineProperty(o, k, d)` with `k` the key of the
    /// for-in body being walked defines the one own property
    /// ToPropertyKey(k) names (ECMA-262 20.1.2.4 steps 2-4 -> 7.3.8 ->
    /// 10.1.6.3; 7.1.19: ToPropertyKey of a String is that String), and its
    /// accessor descriptor's get / set are installed under that key. A
    /// for-in run's one key (`key_nodes`), and a key that holds finitely
    /// many String constants only (`const_str_keys`: a shared run's keys,
    /// as `StoreKeyed` (FORIN1) and `DeleteKeyed` (DEL-KEY) take them),
    /// name each key (`Some`), made as constants arrive, once each. Any
    /// other key may name any key (`None`: E5 HARD on `o`, the accessors
    /// under every key), once. The node only grows: the named defines made
    /// before stay.
    pub(in crate::solve) fn keyed_names(
        &mut self,
        n: NodeId,
        rule: KeyedRule,
    ) -> Vec<Option<Atom>> {
        if let Some(&a) = self.key_nodes.get(&n) {
            return match self.keyed_done.insert((n, rule)) {
                true => vec![Some(a)],
                false => vec![],
            };
        }
        if let Some(a) = self.num_literal_name(n) {
            return match self.define_keyed.insert((n, rule, a)) {
                true => vec![Some(a)],
                false => vec![],
            };
        }
        let kn = &self.nodes[n as usize];
        if kn.prim == 0 && kn.pts.is_empty() {
            return vec![];
        }
        let named = self.const_str_keys(n).filter(|ks| {
            ks.iter()
                .all(|&a| !self.atom_is_mark(a) && self.atoms[a as usize] != crate::STAR_KEY)
        });
        match named {
            Some(ks) => ks
                .into_iter()
                .filter(|&a| self.define_keyed.insert((n, rule, a)))
                .map(Some)
                .collect(),
            None => match self.keyed_done.insert((n, rule)) {
                true => vec![None],
                false => vec![],
            },
        }
    }

    /// DEL-KEY (`Cons::DeleteKeyed` on key node `n`): `delete o[k]` deletes
    /// the one own property ToPropertyKey(k) names (ECMA-262 13.5.1.2 ->
    /// 10.1.10 OrdinaryDelete). A for-in run's one key (`key_nodes`) and a
    /// key that holds finitely many String constants only (`const_str_keys`;
    /// ToPropertyKey of a String is that String, 7.1.19) delete each by name
    /// (`Cons::DeleteKey`, as `delete o.name`), made as constants arrive. Any
    /// other key (an unbounded String, a Number, a Symbol, an object whose
    /// ToPropertyKey runs code, a key-shape entry) may name any key: E7 HARD
    /// on `o`, once. The node only grows: the named deletes made before stay.
    ///
    /// ENUM-DEL: in `for (k in s) delete s[k]` (`enum_subject`) such a key is
    /// one the for-in yields for the object deleted from: `Cons::DeleteEnum`
    /// on `o` decides per object.
    pub(super) fn delete_keyed(&mut self, n: NodeId, o: NodeId, reason: u32, enum_subject: bool) {
        if let Some(a) = self
            .key_nodes
            .get(&n)
            .copied()
            .or_else(|| self.num_literal_name(n))
        {
            if self.delete_keyed.insert((n, o, a)) {
                self.cons(o, Cons::DeleteKey { key: a, reason });
            }
            return;
        }
        let kn = &self.nodes[n as usize];
        if kn.prim == 0 && kn.pts.is_empty() {
            return;
        }
        let named = self.const_str_keys(n).filter(|ks| {
            ks.iter()
                .all(|&a| !self.atom_is_mark(a) && self.atoms[a as usize] != crate::STAR_KEY)
        });
        let kn = &self.nodes[n as usize];
        match named {
            Some(ks) => {
                for a in ks {
                    if self.delete_keyed.insert((n, o, a)) {
                        self.cons(o, Cons::DeleteKey { key: a, reason });
                    }
                }
            }
            // DEL-SYM-WALK: a key that holds Symbols only (no object, whose
            // ToPrimitive may give a String, no other primitive) deletes a
            // Symbol-keyed property alone (`Cons::DeleteSym`). A key that
            // grows past Symbols takes the rules below as well (their own
            // done-tags). `PERRY_FACTS_DELSYM=0`: off.
            None if del_sym_walk_on() && kn.pts.is_empty() && kn.prim == prim::SYMBOL => {
                if self.keyed_done.insert((n, KeyedRule::DeleteSym(o))) {
                    self.cons(o, Cons::DeleteSym { reason });
                }
            }
            None if enum_subject => {
                if self.keyed_done.insert((n, KeyedRule::DeleteEnum(o))) {
                    self.cons(o, Cons::DeleteEnum { reason });
                }
            }
            None => {
                if self.keyed_done.insert((n, KeyedRule::DeleteAny(o))) {
                    self.cons(
                        o,
                        Cons::Hard {
                            kind: Hard::E7Delete,
                            reason,
                        },
                    );
                }
            }
        }
    }

    /// ENUM-DEL (`Cons::DeleteEnum`): `delete g[k]` with `k` a key a for-in
    /// over the global object `t` yields (ECMA-262 14.7.5.9: its enumerable
    /// own String keys; an inherited key names no own property of `t`, or
    /// one the own property shadows). Those are: the keys the realm installs
    /// enumerable (`builtins::global_enumerable_keys`, derived from the
    /// runtime's realm declaration; the other realm globals are
    /// non-enumerable, clause 17), every key the program wrote on `t` (a field
    /// that holds a value, now and as fields appear, `enum_key_gained`), its
    /// numeric keys, and, once `t` is written under a key no name lists
    /// (`enum_key_watch`, a store into ⊤ there), any key
    /// (`Cons::DeleteEnumWhen`). Each named one is the named delete
    /// (`delete_global_key`); the realm's non-enumerable bindings stay.
    pub(super) fn delete_global_enum(&mut self, t: Tok, reason: u32) {
        let v = self.enum_key_deletes.entry(t).or_default();
        if v.contains(&reason) {
            return;
        }
        v.push(reason);
        for k in builtins::global_enumerable_keys() {
            let a = self.atom(k);
            self.delete_global_key(t, a);
        }
        let num = self.atom(crate::model::NUM_KEY);
        self.delete_global_key(t, num);
        let star = self.atom(crate::STAR_KEY);
        if self
            .accessor_keys
            .get(&t)
            .is_some_and(|ks| ks.contains(&star))
        {
            self.mark_hard(t, Hard::E7Delete, reason);
        }
        for a in self.field_keys.get(&t).cloned().unwrap_or_default() {
            if self.nodes[self.fields[&(t, a)] as usize].enum_key() {
                self.delete_enum_named(t, a, reason);
            }
        }
        // A key a writer other than a program store wrote (a realm binding's
        // [[Set]] or definition, an accessor installed): `enum_delete_written`.
        let written: Vec<Option<Atom>> = self
            .native_writes
            .range((t, None)..=(t, Some(Atom::MAX)))
            .filter(|(_, w)| {
                w.opaque
                    || w.accessor
                    || !w.stored.is_empty()
                    || !w.getters.is_empty()
                    || !w.setters.is_empty()
            })
            .map(|(&(_, k), _)| k)
            .collect();
        for k in written {
            self.enum_delete_written(t, k);
        }
        let w = self.enum_key_watch(t);
        self.cons(
            w,
            Cons::DeleteEnumWhen {
                t,
                key: None,
                reason,
            },
        );
        if !self.enum_obj(t) {
            let w = self.node_l("enum-delete-top-written");
            builtins::enum_top_written_any(self, t, w);
            self.cons(
                w,
                Cons::DeleteEnumWhen {
                    t,
                    key: None,
                    reason,
                },
            );
        }
    }

    /// ENUM-DEL: field `a` of global object `t` (made by a store, a data
    /// definition or a read, `builtins::global_field`): once it holds a
    /// value the program wrote `a` there, a key a for-in over `t` may
    /// yield, and the for-in delete of `t` (`delete_global_enum`) deletes
    /// it (`Cons::DeleteEnumWhen`). A read alone leaves the field empty: a
    /// realm binding only read stays.
    pub(super) fn delete_enum_named(&mut self, t: Tok, a: Atom, reason: u32) {
        if !self.enum_string_key(a) || !self.enum_delete_watched.insert((t, a, reason)) {
            return;
        }
        let key = (self.atoms[a as usize] != crate::STAR_KEY).then_some(a);
        let f = self.fields[&(t, a)];
        self.cons(f, Cons::DeleteEnumWhen { t, key, reason });
    }

    /// ENUM-DEL: a native write (`builtins::note_write`: not a delete) of
    /// global object `t` under `k`: if a for-in delete reaches `t`
    /// (`delete_global_enum`), `k` is a key the for-in may yield: the named
    /// delete of it, or under a key no name lists the E7 delete under any key.
    pub(crate) fn enum_delete_written(&mut self, t: Tok, k: Option<Atom>) {
        let Some(&reason) = self.enum_key_deletes.get(&t).and_then(|v| v.first()) else {
            return;
        };
        match k {
            Some(a)
                if self.atoms[a as usize] != crate::STAR_KEY
                    && self.atoms[a as usize] != crate::PROGRAM_GLOBAL_KEY =>
            {
                if self.enum_string_key(a) {
                    self.delete_global_key(t, a);
                }
            }
            _ => {
                self.mark_hard(t, Hard::E7Delete, reason);
            }
        }
    }

    /// DEL-KEY: `delete g.name` on the global object, whole program. The
    /// global object is an ordinary object whose own properties are the
    /// global bindings (ECMA-262 9.1.1.4); OrdinaryDelete (10.1.10) removes
    /// that one property, stores no value, runs no code and hands the
    /// object nowhere. A read of the binding may find it absent: a native
    /// write of that key alone that only deletes (`global_maybe_deleted`:
    /// `undefined` beside its values). No other key is written: no any-key
    /// write, no HARD mark, as the named define there (`Cons::DefineKey`).
    /// Its enumerable reads may go on to the chain (B-del, `enum_lose`).
    pub(super) fn delete_global_key(&mut self, t: Tok, key: Atom) {
        self.enum_lose(t);
        crate::builtins::note_native_data_write(
            self,
            t,
            Some(Key::Named(key)),
            "E7 delete",
            crate::builtins::WriteValue::Absent,
        );
    }

    /// A typed array element store (`store_into`): the element field holds
    /// the Number (BigInt) TypedArraySetElement converts `src` to; the
    /// conversion's ToPrimitive runs `src`'s `@@toPrimitive` / `valueOf` /
    /// `toString` (once per value and site).
    /// What an element of typed array (Buffer) `t` is: a Number, or a
    /// BigInt for a BigInt64Array / BigUint64Array (ECMA-262 10.4.5.15
    /// TypedArrayGetElement, 23.2.7 element types); a Buffer's is a Number.
    /// A template whose kind the model does not keep may be either.
    pub(crate) fn typed_array_elem_prim(&self, t: Tok) -> u16 {
        match self.toks[t as usize] {
            TokKind::Obj(tm, _) => match self.tmpls[tm as usize].kind {
                TmplKind::BObj { what: "Buffer", .. } => prim::NUM,
                _ => match self.ta_elem.get(&tm).copied() {
                    Some(
                        perry_hir::TYPED_ARRAY_KIND_BIGINT64
                        | perry_hir::TYPED_ARRAY_KIND_BIGUINT64,
                    ) => prim::BIGINT,
                    Some(_) => prim::NUM,
                    None => prim::NUM | prim::BIGINT,
                },
            },
            _ => prim::NUM | prim::BIGINT,
        }
    }

    /// Rule R-TA-KIND-READ: the interval of an element of typed array
    /// (Buffer) `t` when its kind is an integer kind the allocation proves
    /// (`Model::ta_elem`; a Buffer is a Uint8Array): the kind's whole range
    /// (23.2 element types), never one a store narrows, since other views,
    /// DataView and Atomics write the same bytes. Float, BigInt and unknown
    /// kinds have none.
    pub(crate) fn typed_array_elem_range(&self, t: Tok) -> Option<crate::model::Iv> {
        use perry_hir::{
            TYPED_ARRAY_KIND_INT8, TYPED_ARRAY_KIND_INT16, TYPED_ARRAY_KIND_INT32,
            TYPED_ARRAY_KIND_UINT8, TYPED_ARRAY_KIND_UINT8_CLAMPED, TYPED_ARRAY_KIND_UINT16,
            TYPED_ARRAY_KIND_UINT32,
        };
        let TokKind::Obj(tm, _) = self.toks[t as usize] else {
            return None;
        };
        if matches!(
            self.tmpls[tm as usize].kind,
            TmplKind::BObj { what: "Buffer", .. }
        ) {
            return Some(crate::model::Iv::int(0, 255));
        }
        let (lo, hi) = match self.ta_elem.get(&tm).copied()? {
            TYPED_ARRAY_KIND_INT8 => (-128, 127),
            TYPED_ARRAY_KIND_UINT8 | TYPED_ARRAY_KIND_UINT8_CLAMPED => (0, 255),
            TYPED_ARRAY_KIND_INT16 => (-32768, 32767),
            TYPED_ARRAY_KIND_UINT16 => (0, 65535),
            TYPED_ARRAY_KIND_INT32 => (i64::from(i32::MIN), i64::from(i32::MAX)),
            TYPED_ARRAY_KIND_UINT32 => (0, i64::from(u32::MAX)),
            _ => return None,
        };
        Some(crate::model::Iv::int(lo, hi))
    }

    /// `t` is the host object of a `values = string` declaration
    /// (`Model::host_string_record`).
    pub(crate) fn string_record(&self, t: Tok) -> bool {
        matches!(self.toks[t as usize], TokKind::Obj(tm, _)
            if matches!(self.tmpls[tm as usize].kind, TmplKind::BObj { what: "stringrecord", .. }))
    }

    /// `t`'s elements are integers or BigInts whatever is stored: a Buffer
    /// (a Uint8Array), or a program `new K(n)` of an integer or BigInt
    /// kind (`Model::ta_elem`).
    fn typed_array_int_kind(&self, t: Tok) -> bool {
        match self.toks[t as usize] {
            TokKind::Obj(tm, _) => match self.tmpls[tm as usize].kind {
                TmplKind::BObj { what: "Buffer", .. } => true,
                _ => self.ta_elem.get(&tm).is_some_and(|&k| {
                    !matches!(
                        k,
                        perry_hir::TYPED_ARRAY_KIND_FLOAT32
                            | perry_hir::TYPED_ARRAY_KIND_FLOAT64
                            | perry_hir::TYPED_ARRAY_KIND_FLOAT16
                    )
                }),
            },
            _ => false,
        }
    }

    fn typed_array_element_store(&mut self, t: Tok, src: NodeId, site: SiteId) {
        let f = match self.is_elem_array(t) {
            true => self.field_any(t),
            false => self.numeric_field(t),
        };
        let p = self.typed_array_elem_prim(t);
        self.add_prim(f, p);
        // The sign of a zero the store writes (`crate::zero_sign`): an
        // integer kind stores ToIntN / ToUintN(v) (23.2.5.1.2
        // NumericToRawBytes; Uint8Clamped rounds), where `-0` and `0` are
        // the same; a Float16/32/64 element keeps `-0`. The element's reads
        // take the kind's Numbers, no edge from the store, so a kind that
        // keeps the sign, or an unknown one, observes the stored value.
        if !self.typed_array_int_kind(t) {
            self.zs_observe(&[src]);
        }
        if self.ta_store_done.insert((src, site)) {
            builtins::string_methods::to_prim(
                self,
                src,
                "typed array element store's ToNumber / ToBigInt",
            );
        }
    }

    /// Rule BD-A: a constructor on `tm`'s chain defined `a` at birth
    /// (`Model::birth_attrs` is keyed by the defining class's template, and
    /// a subclass instance runs its parent's constructor on itself): the
    /// descriptor's attributes, not a plain slot, decide a [[Set]] of `a`
    /// (10.1.9.2 OrdinarySetWithOwnDescriptor step 2.a).
    pub(crate) fn birth_defined(&self, tm: TmplId, a: Atom) -> bool {
        if self.birth_attrs.is_empty() {
            return false;
        }
        let mut cur = Some(tm);
        while let Some(c) = cur {
            if self.birth_attrs.contains_key(&(c, a)) {
                return true;
            }
            cur = self.tmpls[c as usize].parent;
        }
        false
    }

    /// Rule BD-A: `a` is a birth key of `tm` (definite) that a constructor
    /// on its chain defined non-writable and non-configurable
    /// (`Model::birth_attrs`).
    pub(crate) fn birth_immutable(&self, tm: TmplId, a: Atom) -> bool {
        if self.birth_attrs.is_empty() || !self.tmpls[tm as usize].definite.contains(&a) {
            return false;
        }
        let mut cur = Some(tm);
        while let Some(c) = cur {
            if let Some(&attrs) = self.birth_attrs.get(&(c, a)) {
                let fixed =
                    perry_abi::LAYOUT_KEY_NON_WRITABLE | perry_abi::LAYOUT_KEY_NON_CONFIGURABLE;
                return attrs & fixed == fixed;
            }
            cur = self.tmpls[c as usize].parent;
        }
        false
    }

    pub(crate) fn store_into(&mut self, t: Tok, key: Key, src: NodeId, site: SiteId) {
        // One rule can store into every object there is (`apply_rule`).
        if self.stopped() {
            return;
        }
        if t == TOP {
            self.top_sites.insert(site);
        }
        if self.is_native_value(t) {
            let region = self.store_region.unwrap_or(self.thrown);
            return self.native_value_set(t, key, src, region);
        }
        // Rule PXASSIGN: [[Set]] of a Proxy is its own internal method
        // (10.5.9) with the Proxy the Receiver (`proxy_store`).
        if let TokKind::Proxy(p) = self.toks[t as usize] {
            let region = self.thrown;
            return self.proxy_store(p, key, src, site, region);
        }
        // Rule EE-STORE: a write into an emitter's runtime map reaches its
        // listener cells.
        builtins::ee_store(self, t, key, src, site);
        // A host object of strings (`process.env`): the runtime's [[Set]]
        // hook (`process_env_set_field` -> `js_setenv`) runs before any
        // other step and stores ToString(v), never `v` (a program
        // `toString` / `@@toPrimitive` runs); no setter of the chain is met.
        if self.string_record(t) {
            let f = match key {
                Key::Named(a) => self.field(t, a),
                Key::Any(_) => self.field_any(t),
            };
            self.add_prim(f, prim::STR);
            if self.ta_store_done.insert((src, site)) {
                builtins::string_methods::to_prim(
                    self,
                    src,
                    "a host string record's [[Set]] ToString",
                );
            }
            return;
        }
        // DECISIONS 217 (owner 2026-12-13, OPT2): without
        // `--allow-computed-proto-writes` a [[Set]] site the program checks
        // (`StoreSite::proto_checked`: a computed key that is not the literal
        // `"__proto__"` by `perry_hir::proto_key`, an `Object.assign` copy,
        // `Reflect.set`) never has the key `"__proto__"`: the program stops
        // before such a write (`js_proto_key_guard`, the runtime funnels). It
        // runs no setter and writes no own property. A definition is no
        // [[Set]]; an unchecked site keeps the Node treatment.
        if !self.computed_proto_writes
            && self.is_proto_key(key)
            && self
                .stores
                .get(site as usize)
                .is_some_and(|s| s.proto_checked)
            && !self.own_define_site(site)
        {
            return;
        }
        // SKINROOT12: a same-key copy's named `__proto__` store runs into
        // `t` only once the copy's own store into `t` may name `__proto__`
        // (its key is the copy's key: B.2.2.1.2 applies under that key only).
        if let Some(copy) = self.stores.get(site as usize).and_then(|s| s.proto_of)
            && !self.proto_copy_hit.contains(&(copy, t))
        {
            self.proto_copy_wait
                .entry((copy, t))
                .or_default()
                .push((src, site));
            return;
        }
        // A call binding its rest array's argument at a known position
        // (`Model::rest_elem_node`), or a store under one constant index
        // (`Cons::StoreIndexed`): an element store, into index slot `i` of
        // a rest array.
        let given = key;
        let slot = match key {
            Key::Named(a) => self.index_slot_atom(a),
            _ => None,
        };
        // Rule REQLIT: on an ordinary object (no array-like, no String
        // wrapper, no rest array) the one index is the own property its
        // canonical numeric String names (ECMA-262 7.1.19, 10.1.9.2
        // OrdinarySetWithOwnDescriptor: CreateDataProperty of that key).
        let named_index = match slot {
            Some(i)
                if t != TOP
                    && !self.is_index_exact(t)
                    && !self.is_array_like(t)
                    && !self.may_wrap_string(t) =>
            {
                Some(self.atom(&i.to_string()))
            }
            _ => None,
        };
        let slot = slot.filter(|_| named_index.is_none());
        let key = match (named_index, slot) {
            (Some(a), _) => Key::Named(a),
            (None, Some(_)) => self.elem_key(),
            (None, None) => key,
        };
        let slot = slot.filter(|_| self.is_index_exact(t));
        // HOSTINDEX: [[Set]] on a legacy platform object that is the
        // receiver runs its indexed or named setter (WebIDL §3.9.3).
        if self.store_recv.is_none_or(|r| r == t)
            && !self.own_define_site(site)
            && crate::host::legacy::store(self, t, given, src)
        {
            return;
        }
        // Rule R-PRIV-CELL: a class private field of an object of this unit
        // is its own field node, which feeds `private_field` (`field_r`).
        // PrivateSet (ECMA-262 7.3.32) on the unknown value writes some
        // object unknown code holds (`private_unknown`); on any other
        // receiver, what no node of its own holds.
        if let Key::Named(a) = key
            && self.is_private_atom(a)
            && !self.owns_private(t)
        {
            let p = match t == TOP {
                true => self.private_unknown(a),
                false => self.private_field(a),
            };
            self.edge(src, p);
            return;
        }
        // A String key set on a declared object whose prototype declares a
        // `strkey(this)` store (a Web Storage object): that store instead
        // (`effects::strkey_set`: WebIDL 3.9.2, the named property setter).
        let (key, src) = if builtins::declared_box(self, t) {
            match builtins::strkey_set(self, t, key, src) {
                Some(Some(ks)) => ks,
                Some(None) => return,
                None => (key, src),
            }
        } else {
            (key, src)
        };
        // An element store (`push`, `unshift`, `splice`: the element key) is
        // an index store: on an Array it writes its elements only, which no
        // named non-index key reads (`is_elem_array`); on another holder
        // it writes the numeric range, never an arbitrary string key.
        // ECMA-262 10.4.5.5 with 7.1.19: a Number-or-BigInt key (`DIGITS`)
        // on a typed array is a CanonicalNumericIndexString (an element
        // store, below) or a BigInt's digits that are none: an
        // OrdinarySet of a digit-only name, the numeric range (`#num`,
        // `numeric_field`), never another name. On any other holder
        // (10.4.2.1 an Array, 10.1.9 an ordinary object) it names an index
        // or another Number::toString / BigInt::toString form: the
        // numeric range of that holder (`num_only`, below), never a
        // non-numeric name. Which index it is stays unknown: the length,
        // the hole and the chain's setters are the unknown key's.
        let digits_key = self.is_digits_key(key);
        // A named constant can also be a canonical numeric index
        // ("-0", "1.5", "Infinity", ...). Even an invalid index
        // converts the RHS and never visits a prototype setter.
        if let Key::Named(a) = key
            && self.typed_array_elements(t)
            && !self.own_define_site(site)
            && self.store_recv.is_none_or(|r| r == t)
            && super::typed_stores::canonical(&self.atoms[a as usize])
        {
            self.typed_array_element_store(t, src, site);
            return;
        }
        let digits = digits_key && self.typed_array_elements(t);
        if digits {
            self.typed_array_element_store(t, src, site);
        }
        let digits_other = digits_key && !digits;
        // A store that may name "length" keeps the own-length gate
        // open. A replacement descriptor or a relink can let the store
        // succeed. A Number-or-BigInt key never names "length".
        if !self.is_elem_key(key)
            && !digits_key
            && match key {
                Key::Named(a) => self.atoms[a as usize] == "length",
                Key::Any(_) => true,
            }
        {
            self.ta_len_open(t);
        }
        let key = if digits_key { Key::any() } else { key };
        let elem = self.is_elem_key(key) || digits;
        // The key names a number only: the numeric range's field.
        let num_only = elem || digits_other;
        let key = if elem { Key::any() } else { key };
        // Rule NUM-ACC (store side): a Number-or-BigInt key is a numeric
        // name (7.1.19 ToPropertyKey, 6.1.6.1.20 / 6.1.6.2.21 ToString), and
        // OrdinarySetWithOwnDescriptor (10.1.9.2) meets a setter only under
        // that name or one defined under a computed key: the setter walks
        // run under the Number key's shape (`number_key_shape`).
        let walk_key = match num_only {
            true => Key::Any(self.number_key_shape()),
            false => key,
        };
        // ECMA-262 10.4.5.5 / 10.4.5.16: an integer-indexed exotic object's
        // [[Set]] under a numeric key (an element-key store is one: a Number
        // key, an index string, an append) runs TypedArraySetElement, which
        // stores ToNumber(v), or ToBigInt(v) on a BigInt64/BigUint64 array,
        // never `v`; no prototype setter is met.
        if elem && !digits && self.typed_array_elements(t) {
            self.typed_array_element_store(t, src, site);
            return;
        }
        // A computed key that may be a String (ECMA-262 10.4.5.5 [[Set]]):
        // when it is a CanonicalNumericIndexString (7.1.21, `"0"`, `"1.5"`,
        // `"-0"`), the store is TypedArraySetElement (10.4.5.16:
        // ToNumber(v) or ToBigInt(v) runs, `valueOf` / `@@toPrimitive` of an
        // object included); any other String is an OrdinarySet (below).
        if !elem && !digits_key && matches!(key, Key::Any(_)) && self.typed_array_elements(t) {
            self.typed_array_element_store(t, src, site);
        }
        // A computed store may be a runtime helper's write of a Map's
        // contents (`solve/map_vals.rs`).
        if matches!(key, Key::Any(_)) {
            self.map_open(t);
        }
        // DECISIONS 242(2): a [[Set]] of a key the object does not own
        // definitely meets the chain's setters (and may add the key).
        if t != TOP {
            self.note_chain_miss(t, key);
        }
        if t == TOP {
            self.top_store(match key {
                Key::Named(a) => Some(a),
                Key::Any(_) => None,
            });
        }
        // An ordinary Receiver of `Reflect.set(target, ..)` may gain the key as
        // its own (10.1.9.2 step 2.e), over the accessor its chain has. A Proxy
        // Receiver forwards the definition to its target (10.5.6 step 7).
        if matches!(self.toks[t as usize], TokKind::Obj(..))
            && self
                .stores
                .get(site as usize)
                .is_some_and(|s| s.reflect_receiver)
        {
            let reason = self.reason("E5 Reflect.set receiver");
            match key {
                Key::Named(key) => {
                    let data = true;
                    let define = Cons::DefineKey {
                        key,
                        data,
                        reason,
                        en: NO_NODE,
                    };
                    self.apply_define(NO_NODE, &define, Tokens::Slice(&[t]), 0);
                }
                Key::Any(_) => self.mark_hard_as(t, Hard::E5DefineProperty, reason, false),
            }
        }
        if builtins::global_object(self, t) && !self.own_define_site(site) {
            let origin = self.store_recv.unwrap_or(t);
            let region = self.store_region.unwrap_or(self.thrown);
            self.symbol_access(origin, t, key, ChainAct::Store(src, region));
        }
        // GLOBK G2: a store on the global object under a String key the
        // solver cannot name (a nonzero key shape never names a symbol;
        // `Cons::StoreIndexed`) creates or replaces one string-named own
        // property of the global object (ECMA-262 10.1.9 OrdinarySet,
        // 10.1.6.3) and writes no other object: its value goes into the
        // global's any-key field, which every global binding read takes
        // (`global_any_read`) whose name the key's shape can spell (GLOBS4;
        // shape 0, a Number key, spells every name). OPTIMISTIC (owner): an unknown String key
        // never names `__proto__`; a key whose known strings do keeps the
        // path below.
        // A Number key (`num_only`: an element or digits key) names an
        // index property of the global object (ToString, 7.1.19): a
        // canonical numeric String, which no global binding read names
        // unless its name is one (rule W10-IDX: its own field,
        // `global_num_field`, never the any-String field).
        if let Key::Any(shape) = key
            && (shape != 0 || num_only)
            && builtins::global_object(self, t)
            && (!self.global_any_off || self.symbol_only_shape(shape))
            && !self.key_names_known_str(key, "__proto__")
        {
            // With `--allow-computed-proto-writes` the unknown String
            // may be `"__proto__"` (`store_key_names_proto`): that one
            // case is the named store, which runs the setter on the
            // global object (B.2.2.1.2); every other String is the own
            // property below.
            if !num_only && !self.own_define_site(site) && self.store_key_names_proto(key) {
                let pk = Key::Named(self.atom("__proto__"));
                self.store_into(t, pk, src, site);
            }
            let (ga, replay) = if num_only {
                (builtins::global_num_field(self), self.elem_key())
            } else {
                (builtins::global_any_field(self, shape), key)
            };
            self.edge(src, ga);
            // G2's native global lookup reads a String name. Its replay
            // cannot consume a property whose key is always a Symbol.
            if !self.symbol_only_shape(shape) {
                self.global_any_stores.push((t, replay, src, site));
            }
            return;
        }
        // A program-owned global: an ordinary field of the global object
        // (one field per key, whichever token stored it).
        if let Key::Named(a) = key
            && builtins::global_object(self, t)
            && (builtins::global_user_key(self, &self.atoms[a as usize])
                || builtins::program_global_fn(self, &self.atoms[a as usize]))
        {
            // The field takes the value whichever was solved first, this
            // store or an unmodeled write of the key: code that holds
            // the global object reads the key by name off this field
            // (`global_field_read_by_unknown`). Past such a write the
            // store also keeps the path below.
            let written = builtins::native_written_but_program_accessor(self, t, a);
            let g = self.tok(TokKind::Builtin(BuiltinNs::GlobalThis));
            let f = builtins::global_field(self, g, a);
            self.edge(src, f);
            if !written {
                // NS-OWN-ACC: a [[Set]] of the key finds the accessor the
                // program defined under it on the global object
                // (`Object.defineProperty(globalThis, "parseInt", { set })`)
                // and calls its setter with the receiver as `this`
                // (ECMA-262 10.1.9.2 OrdinarySetWithOwnDescriptor step 7),
                // now or once it is installed (`accessor_walk` files the
                // visit). A definition is no [[Set]] (`own_define_site`).
                if !self.own_define_site(site) && !self.ns_own_acc_sabotage {
                    let origin = self.store_recv.unwrap_or(t);
                    let region = self.store_region.unwrap_or(self.thrown);
                    self.accessor_walk(origin, t, key, ChainAct::Store(src, region));
                }
                // A key the global-store escape rule keeps (owner 11-24;
                // a run-time-read name is not one: its runtime call hangs
                // on this field, `Gen::runtime_global_handlers`) hands the
                // stored value on (`tok_store`), beside the field.
                if builtins::global_store_escapes(self, t, key) {
                    self.with_b(|m| builtins::tok_store(m, t, key, src));
                }
                return;
            }
        }
        // `undefined`, `NaN` and `Infinity` are non-writable,
        // non-configurable own data properties of the global object
        // (ECMA-262 19.1.1-19.1.4; the runtime installs them so, populate.rs):
        // a [[Set]] of one writes nothing (10.1.9.2 OrdinarySetWithOwnDescriptor
        // step 2.a; a strict store throws the runtime's TypeError) and no
        // code can make it writable again (10.1.6.3 step 5), as for a store
        // under an unknown String key (`global_any_names`). The entries loop
        // of rule EK stores its done branch's `undefined` key so.
        if let Key::Named(a) = key
            && !elem
            && builtins::global_object(self, t)
            && matches!(
                self.atoms[a as usize].as_str(),
                "undefined" | "NaN" | "Infinity"
            )
        {
            return;
        }
        // A class constructor's own `prototype` is non-writable and
        // non-configurable (`final_class_proto`): a [[Set]] writes nothing (a
        // strict one throws the runtime's TypeError), a definition throws.
        if let Key::Named(a) = key
            && self.final_class_proto(t, a)
        {
            return;
        }
        // A [[Set]] that meets the realm's accessor without a setter
        // (`navigator` on the global object) writes nothing; in strict code
        // it throws the runtime's TypeError (`Model::thrown`). Until a
        // native write may have replaced the accessor: then the store runs
        // again on the ordinary path (`NativeMiss::Store`). A definition's
        // value (`Gen::define_property`, `define_by_data`: a store site of
        // `defineProperty`) is no [[Set]]: [[DefineOwnProperty]] replaces
        // the accessor (ECMA-262 10.1.6.3 step 2-3, ValidateAndApply...
        // with a data descriptor over a configurable accessor), so it takes
        // the ordinary path: a write of that key and no other. A class field
        // too (DefineField: CreateDataPropertyOrThrow, `own_define_site`).
        if let Key::Named(a) = key {
            let define = self.own_define_site(site);
            if !elem
                && !define
                && builtins::getter_only(self, t, &self.atoms[a as usize])
                && !builtins::native_written(self, t, a)
            {
                self.native_missing
                    .push((t, a, NativeMiss::Store(src, site)));
                return;
            }
            // HOSTSURF §2.1: a [[Set]] on a host object whose declared chain
            // finds an accessor with a declared setter runs that setter with
            // the receiver as `this` (ECMA-262 10.1.9.2 step 7) and writes no
            // own property. Until a native write may have replaced the
            // accessor: then the store runs again on the ordinary path. A
            // definition takes the ordinary path (as above).
            // With no host-surface manifest `chain_setter` returns at once.
            if !elem && !define {
                let setter = crate::host::effects::chain_setter(self, t, &self.atoms[a as usize])
                    .filter(|_| !builtins::native_written(self, t, a));
                if let Some(e) = setter {
                    let origin = self.store_recv.unwrap_or(t);
                    self.with_b(|m| builtins::realm_setter_store(m, e, origin, a, src));
                    self.native_missing
                        .push((t, a, NativeMiss::Store(src, site)));
                    return;
                }
            }
        }
        // Native function values use ordinary fields below. Constructors
        // and namespaces retain the realm-declared boundary: the runtime
        // itself consumes some declared statics (Error.prepareStackTrace),
        // even when the program never hands the constructor to an operand
        // protocol. Only their undeclared keys are program-owned (R1).
        if let Some(f) = self.builtin_field(t, key) {
            self.edge(src, f);
            if !self.own_define_site(site) {
                self.accessor_walk(
                    self.store_recv.unwrap_or(t),
                    t,
                    walk_key,
                    ChainAct::Store(src, self.store_region.unwrap_or(self.thrown)),
                );
                let region = self.store_region.unwrap_or(self.thrown);
                self.chain_set_rule(self.store_recv.unwrap_or(t), t, key, src, region);
            }
            let cp = self.cp(t);
            let origin = self.store_recv.unwrap_or(t);
            if self.store_top_done.insert((cp, origin, src)) {
                self.cons(cp, Cons::StoreTopProto { origin, src });
            }
            return;
        }
        // An element store writes an index of a builtin prototype at most.
        let wkey = match num_only {
            true => Key::Named(self.atom(NUM_KEY)),
            false => key,
        };
        self.note_fnproto_write(t, Some(wkey), "store");
        self.note_array_member_write(t, Some(wkey), Some(site), "store");
        // Explain: the first store into ⊤ under a key names its site and why
        // the receiver is ⊤.
        let what = match (self.explain && t == TOP, self.store_at) {
            (true, Some(n)) => {
                let (desc, func) = self
                    .stores
                    .get(site as usize)
                    .map_or(("(no site)", u32::MAX), |s| (s.desc.as_str(), s.func));
                let f = self
                    .funcs
                    .get(func as usize)
                    .map_or("(no function)", |f| f.name.as_str());
                format!(
                    "store `{desc}` in {f} (receiver: {}; path {})",
                    self.top_origin(n),
                    self.top_path(n, 24)
                )
            }
            _ => "store".to_string(),
        };
        self.census_store_ctx(Some((site, self.store_at)));
        if !builtins::builtin_function(self, t) {
            // A named [[Set]] (no definition, no element) keeps a realm
            // accessor it meets (10.1.9.2): `note_native_set_write`.
            if matches!(wkey, Key::Named(_)) && !num_only && !self.own_define_site(site) {
                builtins::note_native_set_write(self, t, Some(wkey), &what, src);
            } else {
                let value = if self.non_enumerable_define(site) {
                    builtins::WriteValue::NonEnumerable(src)
                } else {
                    builtins::WriteValue::Value(src)
                };
                builtins::note_native_data_write(self, t, Some(wkey), &what, value);
            }
        }
        self.census_store_ctx(None);
        // OPTIMISTIC (`json_key_optimistic`): the key names no built-in
        // member, so no `__proto__`: the store writes an own property.
        let json_key = self.json_key_optimistic(t, key);
        if json_key {
            self.json_key_fired.push((true, src));
        }
        // An element store's key is a number: it never names `__proto__`.
        // OPTIMISTIC (owner 2026-11-16): without
        // `--allow-computed-proto-writes` an unknown string key of a store
        // is never "__proto__" (DECISIONS 217, as for computed reads): only
        // a key whose KNOWN strings include it runs the setter, and only at
        // a site the program does not check: at a checked site no computed
        // key does (`proto_checked`). With the flag no site is checked and
        // the program stores as Node does: every key that MAY be the String
        // "__proto__" may run the setter (`store_key_names_proto`), so each
        // value it stores may become the receiver's prototype.
        if (key.is_any()
            && (self.computed_proto_writes
                || !self
                    .stores
                    .get(site as usize)
                    .is_some_and(|s| s.proto_checked))
            && !num_only
            && !json_key
            && self.store_key_names_proto(key)
            || matches!(key, Key::Named(a) if self.is_proto_key(Key::Named(a))))
            && !self.own_define_site(site)
        {
            self.super_relink.insert(t);
            self.settle_fn_changed(t);
            // SKINROOT11: a same-key copy's `__proto__` case is its own
            // named store `D["__proto__"] = S["__proto__"]` (gen).
            let named_copy = self
                .stores
                .get(site as usize)
                .is_some_and(|s| s.proto_named);
            if named_copy && self.proto_copy_hit.insert((site, t)) {
                let pk = Key::Named(self.atom("__proto__"));
                for (s, ps) in self.proto_copy_wait.remove(&(site, t)).unwrap_or_default() {
                    self.store_into(t, pk, s, ps);
                }
            }
            // The setter (B.2.2.1.2) runs O.[[SetPrototypeOf]](V) on every
            // ordinary object: a builtin prototype, a `JSON.parse` object, a
            // class object, a class instance or prototype, a literal. Each
            // store gives `src`'s objects (or null) as `t`'s prototype, which
            // every lookup on `t`'s chain then walks (10.1.8.1), the call
            // included, as for Object.setPrototypeOf.
            let json = matches!(&self.toks[t as usize], &TokKind::Obj(tm, _)
                if matches!(self.tmpls[tm as usize].kind, TmplKind::BObj { what: "json", .. }));
            if !named_copy && t != TOP {
                if json {
                    self.json_relink.insert(t);
                }
                self.given_prototype(t, src);
            }
            // The setter's O is the Receiver: a Proxy whose [[Set]] the
            // target `t` forwards runs its own [[SetPrototypeOf]].
            if let Some(r) = self.store_recv
                && let TokKind::Proxy(p) = self.toks[r as usize]
            {
                self.proxy_set_proto(p, src);
            }
            // Rule PROTO-SET: a computed key known to spell `"__proto__"`
            // makes an own property only where the setter may not run, as
            // the named store does (`realm_set_skip`); its shaped store
            // writes no `__proto__` field (`key_store_node`).
            if key.is_any() {
                let pk = Key::Named(self.atom("__proto__"));
                self.store_into(t, pk, src, site);
            }
        }
        if t == TOP {
            // DECISIONS 149b: ⊤ reached from the receiver is the reader's.
            let r = self.reason("stored into a value from unmodeled code");
            // `hold_ledger`: what the store sinks belongs to the receiver's
            // ⊤ root, not to a root of its own.
            let origin = match self.ledger {
                Some(_) => self.store_at.and_then(|n| self.top_origin_id(n)),
                None => None,
            };
            let saved = self.ledger.as_mut().map(|l| l.enter_top(origin));
            self.sink_node(src, r);
            if let (Some(l), Some(c)) = (self.ledger.as_mut(), saved) {
                l.leave(c);
            }
            return;
        }
        // Rule BD-A: a key the constructor defined non-writable AND
        // non-configurable is an own data property of every instance from
        // birth on that no delete (10.1.10.1 step 4) or redefinition
        // (10.1.6.3 step 5) can change; [[Set]] finds it first and stores
        // nothing (10.1.9.2 OrdinarySetWithOwnDescriptor step 2.a: no setter
        // runs, strict code throws a TypeError). A configurable one may be
        // redefined writable or deleted (by code the object escapes to as
        // well): its stores flow as any store's.
        let tm = match self.toks[t as usize] {
            TokKind::Obj(tm, _) | TokKind::ClassObj(tm) | TokKind::Proto(tm) => Some(tm),
            _ => None,
        };
        if let (Key::Named(a), TokKind::Obj(otm, _)) = (&key, &self.toks[t as usize]) {
            let define = self.stores.get(site as usize).and_then(|s| s.define_attrs);
            if define.is_none() && self.birth_immutable(*otm, *a) {
                return;
            }
        }
        if self.is_arr(t) {
            self.arr_len_store(t, key, elem, site);
            // A store under one fixed index of a rest array writes that
            // index only (`index_slot`) and moves no other element.
            let fixed = match key {
                Key::Named(a) if self.is_rest_arr(t) => self.atoms[a as usize]
                    .parse::<u32>()
                    .ok()
                    .filter(|i| i.to_string() == self.atoms[a as usize]),
                _ => None,
            };
            if let Some(i) = fixed {
                let s = self.index_slot(t, i);
                self.edge(src, s);
            }
            // DEADFN15: the front (`rest_front`) gets index 0's stores and
            // the stores at an index not known; a `length` store may move
            // index 0 (C1).
            if self.is_rest_arr(t) {
                if self.is_array_length(t, key) {
                    self.rest_front_widen(t);
                } else if matches!(
                    (slot, fixed, key),
                    (Some(0), _, _) | (_, Some(0), _) | (None, None, Key::Any(_))
                ) {
                    let n = self.rest_front(t);
                    self.edge(src, n);
                }
            }
            // Rule R-SPREAD-REST: so does the store of a positional spread's
            // values into the elements (`rest_spread_sites`).
            // Rule R-IDX-SELF: and the store of `a[i] = f(a[i])`, whose
            // slots take the call per slot (`idx_self_store`).
            match slot.is_some()
                || fixed.is_some()
                || self.rest_spread_sites.contains(&site)
                || self.idx_self_store(t, elem, src, site)
            {
                true => self.arr_written_at(t),
                false => self.arr_written(t),
            }
        }
        // Rule ARGS-POS: an exact `arguments` object (no Array, so none of
        // the above): a store under one fixed index writes that index's slot
        // too; any other store (a computed key, a name, `length`) ends its
        // exactness (`index_slots_merge`).
        if self.is_args_exact(t) {
            let fixed = match key {
                Key::Named(a) => self.atoms[a as usize]
                    .parse::<u32>()
                    .ok()
                    .filter(|i| i.to_string() == self.atoms[a as usize]),
                _ => None,
            };
            if let Some(i) = fixed {
                let s = self.index_slot(t, i);
                self.edge(src, s);
            } else if slot.is_none() {
                self.index_slots_merge(t);
            }
        }
        // An index past the end, a computed key or a `length` store may
        // leave a hole; an append (`elem`) never does (`hole`).
        let index = match key {
            Key::Named(a) => numeric_key(&self.atoms[a as usize]) || self.is_array_length(t, key),
            Key::Any(_) => !elem,
        };
        if index {
            self.mark_hole(t);
        }
        if self.is_array_length(t, key) {
            let r = self.reason("ToNumber of an array length store");
            self.cons(
                src,
                Cons::Implicit {
                    reason: r,
                    proto: Protocol::ToPrimitive,
                    region: self.thrown,
                },
            );
            return;
        }
        // OrdinarySet (10.1.9.2): a key whose lookup surely finds a realm
        // accessor calls its setter (or, getter-only, fails) and defines no
        // own data property; where the lookup cannot prove it, both run.
        let realm_set = match key {
            Key::Named(a) => slot.is_none() && self.realm_set_skip(t, a, src, site),
            Key::Any(_) => false,
        };
        if let TokKind::Obj(tm, ctx) = self.toks[t as usize]
            && !realm_set
            && matches!(self.tmpls[tm as usize].kind, TmplKind::BObj { .. })
        {
            self.builtin_property_writes
                .entry(tm)
                .or_default()
                .insert((ctx, walk_key, site));
        }
        match key {
            Key::Named(_) if realm_set => {}
            Key::Named(a) => {
                // A BD-A define of a non-enumerable key makes no for-in key
                // (`field_r`, as a method definition).
                let hidden = self.non_enumerable_define(site);
                let f = match slot {
                    Some(i) => self.index_slot(t, i),
                    None if hidden => self.field_r(t, a),
                    None => self.field(t, a),
                };
                self.edge(src, f);
                if let Some(tm) = tm {
                    let ctor = self.stores[site as usize].birth || self.is_ctor_phase(site, tm);
                    if matches!(self.toks[t as usize], TokKind::Obj(..)) {
                        self.tok_writers.entry((tm, a)).or_default().insert(t);
                    }
                    // Writers per object: an instance's, the class object's,
                    // the prototype's.
                    let w = match self.toks[t as usize] {
                        TokKind::ClassObj(_) => self.class_writers.entry((tm, a)),
                        TokKind::Proto(_) => self.proto_writers.entry((tm, a)),
                        _ => {
                            let key = &self.atoms[a as usize];
                            if key != crate::model::NUM_KEY
                                && key != crate::model::ELEM
                                && !(if self.typed_array_elements(t) {
                                    super::typed_stores::canonical(key)
                                } else {
                                    crate::solve::numeric_key(key)
                                })
                            {
                                if self.seal_name(t, a) {
                                    self.seal_named.insert(tm);
                                } else if let Some(tpl) = self.tmpls.get_mut(tm as usize) {
                                    tpl.named_writes = true;
                                }
                            }
                            self.writers.entry((tm, a))
                        }
                    }
                    .or_default();
                    if ctor {
                        // The birth sites stay a short list: its scan is work.
                        if !self.work_sabotage {
                            self.work.set(self.work.get() + 1 + w.ctor.len() as u64);
                        }
                        if !w.ctor.contains(&site) {
                            w.ctor.push(site);
                        }
                    } else {
                        // One set probe.
                        if !self.work_sabotage {
                            self.work.set(self.work.get() + 1);
                        }
                        w.post.insert(site);
                    }
                    // A store effect's key exists in the defining unit's layout.
                    // A rule 3 store (`gen::proto_first`) makes its key on the
                    // prototype while the class is evaluated, before any
                    // instance or any other code can reach the prototype
                    // (15.7.14): the chain every instance has holds it from
                    // the first instance on, so it adds no key to a layout.
                    let first = matches!(self.toks[t as usize], TokKind::Proto(_))
                        && self.stores[site as usize].proto_first == Some(tm);
                    // R-STATICNAME: a key the program stores on the class
                    // object is a key of the class object (its statics), never
                    // an instance's: the instance layout gains no key
                    // (`class_writers`). A class object that escaped is held
                    // by unknown code, which reaches its `prototype` as well
                    // and may add a key every instance's chain sees: that store
                    // still counts.
                    let class_obj = matches!(self.toks[t as usize], TokKind::ClassObj(_))
                        && !self.escaped.contains_key(&t);
                    if !self.tmpls[tm as usize].birth_keys.contains(&a)
                        && !ctor
                        && !first
                        && !class_obj
                    {
                        *self.adds_keys.entry(tm).or_default() += 1;
                        *self.adds_named.entry((tm, a)).or_default() += 1;
                        *self.adds_by_key.entry(tm).or_default() += 1;
                        self.relay_count(0, tm, a);
                    }
                    if !matches!(self.toks[t as usize], TokKind::ClassObj(_)) {
                        self.recheck_map_store(tm, Some(a));
                    }
                }
            }
            Key::Any(_) => {
                // A rest array's argument at its position (`slot`): its index
                // slot, which flows into its elements (`index_slot`).
                let f = if let Some(i) = slot {
                    self.index_slot(t, i)
                } else if num_only && self.is_elem_array(t) {
                    self.field_any(t)
                } else if num_only {
                    self.numeric_field(t)
                } else {
                    self.key_store_node(t, key)
                };
                // Relations: a store under a key not known here writes the
                // object's any-key (or numeric) field node.
                let (sf, sm) = (
                    self.stores[site as usize].func,
                    self.stores[site as usize].module,
                );
                self.rel(|| format!("anystore {t} {src} {f} site={site} fn={sf} m={sm}"));
                self.edge(src, f);
                if let Some(tm) = tm {
                    let bit = match self.toks[t as usize] {
                        TokKind::Obj(..) => 1,
                        TokKind::ClassObj(_) => 2,
                        _ => 4,
                    };
                    // Rule NUMAPP: this application names a non-numeric key
                    // only if its key is not a number-only key.
                    let bit = if num_only { bit } else { bit | 8 };
                    let flags = self.any_writer_objs.entry((tm, site)).or_default();
                    let refuses =
                        (*flags & 8 == 0 && !num_only) || (*flags == 0 && self.mapkeys_sabotage);
                    *flags |= bit;
                    let birth = self.stores[site as usize].birth;
                    let w = self.any_writers.entry(tm).or_default();
                    if birth {
                        w.ctor.push(site);
                    } else {
                        // One set probe.
                        if !self.work_sabotage {
                            self.work.set(self.work.get() + 1);
                        }
                        w.post.insert((site, key));
                        // A store effect (DECISIONS 188): its defining unit
                        // opens the key set, performing it. A store into the
                        // class object adds a key to it, not to an instance
                        // (R-STATICNAME; `any_writer_objs` bit 2).
                        let class_obj = bit & 2 != 0 && !self.escaped.contains_key(&t);
                        if !class_obj {
                            *self.adds_keys.entry(tm).or_default() += 1;
                            if num_only {
                                *self.adds_by_key.entry(tm).or_default() += 1;
                            }
                            self.relay_count(1 + u8::from(num_only), tm, 0);
                        }
                    }
                    if refuses {
                        self.recheck_map_store(tm, None);
                    }
                }
            }
        }
        // Setters on the chain (and own accessors), including an accessor
        // installed through another token that may denote this native. A
        // definition runs none: [[DefineOwnProperty]] calls no setter
        // (ECMA-262 10.1.6.3), so no setter's throw reaches any region. A
        // class field is one (DefineField, 10.2.10: CreateDataPropertyOrThrow),
        // as is every `own_define_site`. A class private field's store is
        // PrivateSet (ECMA-262 7.3.32; PrivateFieldAdd 7.3.31 for its
        // initializer): it finds the element in the object's own
        // [[PrivateElements]] and never reads [[Prototype]], so no setter on
        // the chain, and no prototype the model holds as unknown, gets the
        // value or the receiver.
        let private = matches!(key, Key::Named(a) if self.is_private_atom(a));
        if !private && !self.own_define_site(site) {
            if self.typed_array_elements(t) {
                self.typed_store_prototypes(t, walk_key, src);
            }
            self.builtin_field_use(
                t,
                key,
                ChainAct::Store(src, self.store_region.unwrap_or(self.thrown)),
            );
            // A setter a declaration made the receiver with (`onabort`).
            self.with_b(|m| builtins::declared_setter_store(m, t, key, src));
            self.accessor_walk(
                self.store_recv.unwrap_or(t),
                t,
                walk_key,
                ChainAct::Store(src, self.store_region.unwrap_or(self.thrown)),
            );
            let region = self.store_region.unwrap_or(self.thrown);
            self.chain_set_rule(self.store_recv.unwrap_or(t), t, key, src, region);
        }
        if !private && !self.is_array_like(t) {
            let cp = self.cp(t);
            let origin = self.store_recv.unwrap_or(t);
            if self.store_top_done.insert((cp, origin, src)) {
                self.cons(cp, Cons::StoreTopProto { origin, src });
            }
        }
        // A callable namespace's own property is the realm's only under a
        // static the realm itself reads (`realm_reads_store`). Every other
        // key is a field of the function graph (above), which program
        // reads and the protocols run on it read.
        let described = !matches!(
            self.toks[t as usize],
            TokKind::Builtin(BuiltinNs::ObjectProtoOwn(_) | BuiltinNs::ObjectProtoMethod)
        );
        // A number key names no declared static (the realm declares no
        // index) and the runtime reads no index of a built-in function or
        // namespace: an element store there writes that object's own
        // numeric field (above), which its reads see; no E20 sink. Not the
        // global object's (its indices are globals unmodeled code reads),
        // not one whose every key the runtime reads,
        // not a prototype's (the lock's, `note_native_write`).
        let own_index = elem
            && match self.toks[t as usize] {
                _ if builtins::global_object(self, t) => false,
                _ if builtins::realm_reads_every_key(self, t) => false,
                TokKind::Builtin(_) | TokKind::BuiltinFn(_) => true,
                _ => false,
            };
        // A plain (non-callable) namespace object (`performance`, `console`,
        // `Math`, a builtin module namespace) is the same: a named key the
        // runtime never reads by name is that object's own property, which
        // only program reads see (the field above and the native data write
        // replayed on its reads). Closed world (owner 2026-11-14) and
        // R-GLOBAL (owner 2026-11-18): only program code reads it by name, so
        // the stored value reaches no unknown code and the realm stays the
        // program's (no E20 sink, no `hold_realm`).
        let plain_ns = !elem && builtins::plain_namespace_own_store(self, t, key);
        if (!builtins::builtin_function(self, t)
            || (described && builtins::realm_reads_store(self, t, key)))
            && !own_index
            && !plain_ns
        {
            self.with_b(|m| builtins::tok_store(m, t, key, src));
        }
    }
}

impl Model {
    /// A site that defines an own property ([[DefineOwnProperty]], no
    /// [[Set]]): `defineProperty`, a class field (CreateDataPropertyOrThrow,
    /// 7.3.6 / 10.2.10 DefineField), a literal-descriptor or birth define,
    /// an object spread / rest copy (CopyDataProperties 7.3.25:
    /// CreateDataPropertyOrThrow, `StoreSite::copy_define`).
    pub(crate) fn own_define_site(&self, site: SiteId) -> bool {
        self.define_site(site)
            || self.stores.get(site as usize).is_some_and(|s| {
                s.define_attrs.is_some()
                    || s.copy_define
                    || s.reflect_receiver
                    || s.desc.starts_with("field ")
                    || s.desc.starts_with("define ")
            })
    }

    /// The named store of `src` into `t` under `a` at `site` writes no own
    /// property (`realm_accessor_sure`); filed for `settle_realm_set`. A
    /// definition makes the own property: the pair's lookup no longer finds
    /// the accessor.
    fn realm_set_skip(&mut self, t: Tok, a: Atom, src: NodeId, site: SiteId) -> bool {
        if self.own_define_site(site) {
            if self.realm_set_open.insert((t, a)) {
                self.reopen_realm_set();
            }
            return false;
        }
        if !self.realm_accessor_sure(t, a) {
            return false;
        }
        self.realm_set_skips.push((t, a, src, site));
        true
    }

    /// Stores filed by `realm_set_skip` whose lookup is no longer sure write
    /// their own property after all.
    fn reopen_realm_set(&mut self) {
        let skips = std::mem::take(&mut self.realm_set_skips);
        let mut kept = Vec::with_capacity(skips.len());
        let mut replay = Vec::new();
        for (t, a, src, site) in skips {
            if self.realm_accessor_sure(t, a) {
                kept.push((t, a, src, site));
            } else {
                self.realm_set_open.insert((t, a));
                replay.push((t, a, src, site));
            }
        }
        self.realm_set_skips = kept;
        for (t, a, src, site) in replay {
            self.store_into(t, Key::Named(a), src, site);
        }
    }

    pub(crate) fn settle_realm_set(&mut self) -> bool {
        if self.realm_set_skips.is_empty() {
            return false;
        }
        self.reopen_realm_set();
        !self.wl.is_empty()
    }

    fn non_enumerable_define(&self, site: SiteId) -> bool {
        self.hidden_data_defines.contains(&site)
            || self
                .stores
                .get(site as usize)
                .and_then(|s| s.define_attrs)
                .is_some_and(|attrs| attrs & perry_abi::LAYOUT_KEY_NON_ENUMERABLE != 0)
    }

    pub(crate) fn define_site(&self, site: SiteId) -> bool {
        self.stores
            .get(site as usize)
            .is_some_and(|s| s.desc.starts_with("defineProperty"))
    }
}

/// DEL-SYM-WALK (`Model::delete_keyed`): `PERRY_FACTS_DELSYM=0` turns it off.
fn del_sym_walk_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_DELSYM").as_deref() != Ok("0"))
}
