//! Computed keys and computed-key calls.

use super::*;

/// Rule KEY-SYM-READ (ECMA-262 7.1.19 ToPropertyKey keeps a Symbol; a
/// Symbol key is no String key, 6.1.7): the part of a computed key the
/// general lookup reads (`index_needs_general_key`: a String, a Symbol, an
/// object or ⊤) is Symbols only, at a site with no shape of its own. That
/// lookup names every Symbol-keyed property (a well-known, a registry, a
/// unique symbol's) and no String name: the any-Symbol shape
/// (`Model::any_symbol_shape`), as a store under such a key writes (rule
/// KEY-SYM, `Cons::StoreIndexed`). A key that comes to hold a String or a
/// token later runs the general lookup as well (its own done-tag).
///
/// Rule SYM-ID (DECISIONS 243 (6)): such a key whose Symbols each have a
/// known identity (`Model::known_syms`) names exactly those Symbol-keyed
/// properties, `Key::Named` per identity (7.1.19: a Symbol is its own key);
/// one of unknown identity keeps the any-Symbol shape. A key whose
/// identities grow to unknown re-runs (`Cons::carries_syms`) and reads under
/// the any-Symbol shape as well.
fn symbol_only_general_key(toks: Tokens<'_>, p: u16, shape: KeyShapeId) -> bool {
    shape == 0 && toks.is_empty() && p & prim::SYMBOL != 0 && p & prim::STR == 0
}

impl Model {
    pub(in crate::solve::apply) fn apply_idx_key(
        &mut self,
        n: NodeId,
        c: &Cons,
        toks: Tokens<'_>,
        prim: u16,
    ) {
        match *c {
            Cons::IdxKey {
                obj: TOP,
                prim: recv,
                dst,
                shape,
                ..
            } => {
                // Rule NUM-KEY-PRIM (ECMA-262 7.3.2 GetV, 7.1.19
                // ToPropertyKey, 6.1.6.1.20 Number::toString): `p[k]` of a
                // primitive `p`. A String, Symbol or object key (⊤ among
                // them) may spell any name: the read under the site's shape.
                // A Number or BigInt key is ToString of one, a numeric
                // name ("12", "-0.5", "1e+21", "NaN", "Infinity"), which no
                // member of an intrinsic prototype has: a String's
                // one-character Strings or `undefined`, and only a number
                // key a store into ⊤ wrote on the prototype (`NUM_KEY`,
                // as `Cons::IdxMCall`'s `prim_plain_key`). `true`, `false`,
                // `null`, `undefined` are their names (rule K8).
                //
                // Rule M3 on a primitive receiver (as on an object, below):
                // a key of String constants and solver entries
                // (`key_entry_shapes`) reads, per entry, the names that
                // entry admits (7.1.19: a String key is itself); any other
                // key reads under the site's shape. Each entry's read is
                // `prim_load` of that key, which only adds to `dst`.
                if index_needs_general_key(toks, prim) {
                    match self.key_entry_shapes(n) {
                        Some(entries) => {
                            for (a, s) in entries {
                                let key = match self.atom_is_mark(a) {
                                    true => Key::Any(s),
                                    false => Key::Named(a),
                                };
                                self.with_b(|m| builtins::prim_load(m, recv, key, dst));
                            }
                        }
                        None if symbol_only_general_key(toks, prim, shape) => {
                            match self.known_syms(n) {
                                // Rule SYM-ID: the named reads, which only add.
                                Some(atoms) => {
                                    for a in atoms {
                                        self.with_b(|m| {
                                            builtins::prim_load(m, recv, Key::Named(a), dst)
                                        });
                                    }
                                }
                                None => {
                                    if self.idx_done.insert((
                                        n,
                                        TOP,
                                        dst,
                                        crate::model::IDX_PRIM_SYM | recv,
                                    )) {
                                        let key = Key::Any(self.any_symbol_shape());
                                        self.with_b(|m| builtins::prim_load(m, recv, key, dst));
                                    }
                                }
                            }
                        }
                        None => {
                            if self.idx_done.insert((
                                n,
                                TOP,
                                dst,
                                crate::model::IDX_PRIM_GENERAL | recv,
                            )) {
                                self.with_b(|m| builtins::prim_load(m, recv, Key::Any(shape), dst));
                            }
                        }
                    }
                }
                if index_has_numeric_key(prim)
                    && self
                        .idx_done
                        .insert((n, TOP, dst, crate::model::IDX_PRIM_NUM | recv))
                {
                    // A String's index is one of its characters (10.4.3.5).
                    // Rule R-STR-FINITE (i): where the receiver's node is
                    // known (`str_at_keys`) `Cons::StrAt` gives them, and
                    // the chain read of an index past them.
                    let recv = match self.str_at_keys.contains(&(n, dst)) {
                        true => recv & !prim::STR,
                        false => recv,
                    };
                    if recv & prim::STR != 0 {
                        self.add_prim(dst, prim::STR | prim::UNDEF);
                    }
                    if recv != 0 {
                        let num = self.atom(crate::model::NUM_KEY);
                        self.with_b(|m| builtins::prim_load(m, recv, Key::Named(num), dst));
                    }
                }
                for (bit, keys) in [
                    (prim::BOOL, &["true", "false"][..]),
                    (prim::NULL, &["null"][..]),
                    (prim::UNDEF, &["undefined"][..]),
                ] {
                    if prim & bit != 0 {
                        for k in keys {
                            let a = self.atom(k);
                            self.with_b(|m| builtins::prim_load(m, recv, Key::Named(a), dst));
                        }
                    }
                }
            }
            Cons::IdxKey {
                obj,
                origin,
                dst,
                shape,
                ..
            } => {
                let named = index_needs_general_key(toks, prim);
                // Rule M3: a key of string constants and known prefixes
                // reads, per entry, the names that entry admits; any other
                // key reads under the site's shape.
                // ECMA-262 13.3.2.1, 7.1.19: `o[k]` of a String constant
                // `k` is the named [[Get]] of `k` (OrdinaryGet 10.1.8.1):
                // the named read, which decides presence (`load_from`). A
                // non-Array object read under such a key got no `undefined`
                // up front (`idx_load_tok`); once the key holds anything
                // else, it does. Rule TA-LEN: a Number key of a typed array
                // whose length rule watches the read names an element or
                // no property at all (10.4.5.4); its `Cons::ElemUndef`
                // decides `undefined`. A key that grows past a Number runs
                // this again.
                let ta_floor = toks.is_empty()
                    && prim == prim::NUM
                    && self.typed_array_number_key(obj, prim, named)
                    && self.idx_done.contains(&(n, obj, dst, 0))
                    && self.elem_undef_watched(obj);
                if !self.is_arr(obj) && !self.const_str_key(n) && !ta_floor {
                    self.add_prim(dst, prim::UNDEF);
                }
                match named.then(|| self.key_entry_shapes(n)).flatten() {
                    Some(entries) => {
                        for (a, s) in entries {
                            if self.idx_atom_done.insert((n, obj, dst, a)) {
                                let key = match self.atom_is_mark(a) {
                                    true => Key::Any(s),
                                    // Rule NUM-CONST-KEY: on an array-like
                                    // receiver (an Array 10.4.2, arguments,
                                    // a typed array 10.4.5, a builtin with
                                    // internal entries) a constant that
                                    // spells a Number key reads as that
                                    // Number does: the element read.
                                    false
                                        if self.is_array_like(obj)
                                            && crate::solve::numeric_key(
                                                &self.atoms[a as usize],
                                            ) =>
                                    {
                                        self.elem_key()
                                    }
                                    // An ordinary object's "1" is its named
                                    // property "1" (10.1.8.1 OrdinaryGet).
                                    false => Key::Named(a),
                                };
                                self.load_from(origin, obj, key, dst);
                                // P-PROTOKEY: a reflective own name of a
                                // builtin constructor (an entry that may
                                // spell it) reads its `prototype`, which no
                                // shape read of the function gives.
                                if matches!(key, Key::Any(_))
                                    && matches!(
                                        self.toks[obj as usize],
                                        TokKind::Builtin(_) | TokKind::BuiltinFn(_)
                                    )
                                    && self.key_may_name_str(key, "prototype")
                                {
                                    let a = self.atom("prototype");
                                    if self.idx_atom_done.insert((n, obj, dst, a)) {
                                        self.load_from(origin, obj, Key::Named(a), dst);
                                    }
                                }
                            }
                        }
                    }
                    None => {
                        let sym_ids = match named && symbol_only_general_key(toks, prim, shape) {
                            true => self.known_syms(n),
                            false => None,
                        };
                        if let Some(atoms) = sym_ids {
                            // Rule SYM-ID: each known Symbol's named read.
                            for a in atoms {
                                if self.idx_atom_done.insert((n, obj, dst, a)) {
                                    self.load_from(origin, obj, Key::Named(a), dst);
                                }
                            }
                        } else if named && symbol_only_general_key(toks, prim, shape) {
                            if self
                                .idx_done
                                .insert((n, obj, dst, crate::model::IDX_SYM_KEY))
                            {
                                if self.prov.is_some()
                                    && crate::provenance::env("PERRY_FACTS_WHY_SYMREAD").is_some()
                                {
                                    eprintln!(
                                        "WHY SYMREAD n{n} [{}|{}] obj=t{obj} dst=n{dst} prim={prim:#x} syms={} work={}",
                                        self.labels.get(n as usize).copied().unwrap_or("?"),
                                        self.why_fn(n),
                                        self.nodes[n as usize].syms,
                                        self.work.get()
                                    );
                                }
                                let key = Key::Any(self.any_symbol_shape());
                                self.load_from(origin, obj, key, dst);
                            }
                        } else if named && self.idx_done.insert((n, obj, dst, 1)) {
                            self.load_from(origin, obj, Key::Any(shape), dst);
                        }
                        // P-PROTOKEY: a reflective own key beside other
                        // values (a Symbol of `Reflect.ownKeys`) reads
                        // under its shape too: a class's `prototype`.
                        if named
                            && self.key_may_be_reflective(n)
                            && self
                                .idx_done
                                .insert((n, obj, dst, crate::model::IDX_REFL_KEY))
                        {
                            let s = self.any_string_shape();
                            self.load_from(origin, obj, Key::Any(s), dst);
                        }
                        // A computed read under a mixed key still sees every
                        // class prototype its string arm can name.
                        if named
                            && self.key_may_name_str(Key::Any(shape), "prototype")
                            && self.strs_can_spell(self.nodes[n as usize].strs, "prototype")
                        {
                            let a = self.atom("prototype");
                            if self.idx_atom_done.insert((n, obj, dst, a)) {
                                self.load_from(origin, obj, Key::Named(a), dst);
                            }
                        }
                    }
                }
                // ToPropertyKey of a Number or BigInt is a numeric string: the
                // own fields a number key may name (DECISIONS 217); the chain
                // is `plain_key`'s. A marker has no own fields (`Model::field`:
                // its fields are its reach markers): what a number key reads
                // from it is its `[]` path step, which `IdxLoad` edged in
                // under the path's loop collapse (DECISIONS 158). An own-field
                // node of a marker stands outside that collapse: in
                // `x = x.next[0]` per unit it made a marker per iteration
                // (CHB11: 27k markers and 25 GB on tssrc).
                // HOSTINDEX: a legacy platform object's indexed (and named)
                // properties under a Number key (WebIDL §3.9.1), beside the
                // element read below.
                if !self.is_marker(obj) && index_has_numeric_key(prim) {
                    let i = self.num_literal_index(n);
                    crate::host::legacy::load_number(self, obj, i, dst);
                }
                let exact = match !self.is_marker(obj) && index_has_numeric_key(prim) {
                    true => self.exact_index_slot(n, obj),
                    false => None,
                };
                if let Some(slot) = exact {
                    // An index-exact object read under the constant key `i`:
                    // its index `i` (`Model::index_slot`) and the chain's.
                    if self
                        .idx_done
                        .insert((n, obj, dst, crate::model::IDX_NUM_EXACT))
                    {
                        let key = self.elem_key();
                        self.builtin_field_use(obj, key, ChainAct::Load(dst, self.thrown));
                        self.edge(slot, dst);
                    }
                } else if !self.is_marker(obj)
                    && index_has_numeric_key(prim)
                    && self
                        .idx_done
                        .insert((n, obj, dst, crate::model::IDX_NUM_OWN))
                {
                    let key = self.elem_key();
                    self.builtin_field_use(obj, key, ChainAct::Load(dst, self.thrown));
                    if self.typed_array_number_key(obj, prim, named) {
                        // Rule TYPED-ELEM (`typed_array_number_key`): the
                        // element, a Number (BigInt) or `undefined`. Under
                        // rule TA-LEN (`elem_undef_watched`) the read's
                        // `Cons::ElemUndef` decides `undefined` (`idx_load_tok`
                        // registered it, or added `undefined` itself).
                        let p = self.typed_array_elem_prim(obj);
                        let floor = self.idx_done.contains(&(n, obj, dst, 0))
                            && self.elem_undef_watched(obj);
                        let undef = if floor { 0 } else { prim::UNDEF };
                        // Rule R-TA-KIND-READ: an integer kind's element is
                        // an integer in the kind's interval, never -0 or NaN
                        // (10.4.5.15 TypedArrayGetElement, 25.1.3.17
                        // RawBytesToNumeric). The interval bounds the Numbers
                        // only: `undefined` stays the separate member above.
                        let kind = self
                            .typed_array_elem_range(obj)
                            .map(|num| crate::model::Rg {
                                num,
                                chr: crate::model::Iv::TOP,
                                frac: false,
                            });
                        let saved = match kind {
                            Some(rg) => self.cur_range.replace(rg),
                            None => self.cur_range,
                        };
                        self.add_prim(dst, p | undef);
                        self.cur_range = saved;
                    } else {
                        let f = self.num_fields(obj);
                        self.edge(f, dst);
                    }
                }
                // Rule KEY-SYM-CHAIN: the Number-key chain walk, owed to a key
                // that may hold a value other than a Symbol.
                if crate::solve::sym_chain_on()
                    && self.shape_may_be_numeric(shape)
                    && crate::solve::key_may_be_non_symbol(toks, prim)
                {
                    self.plain_key_from(origin, obj, ChainAct::Load(dst, self.thrown));
                }
                // ToPropertyKey of `true`, `null`, `undefined` is a named key,
                // also beside Strings read per entry (rule K8).
                for (bit, keys) in [
                    (prim::BOOL, &["true", "false"][..]),
                    (prim::NULL, &["null"][..]),
                    (prim::UNDEF, &["undefined"][..]),
                ] {
                    if prim & bit != 0 && self.idx_done.insert((n, obj, dst, 2 + bit)) {
                        for k in keys {
                            let a = self.atom(k);
                            self.load_program_key_from(origin, obj, a, dst);
                        }
                    }
                }
            }
            Cons::IdxMCall { idx, call, shape } => 'idxm: {
                crate::family_reach::dispatch_route(self, |_| "a call under a computed key".into());
                // A run's one key (a for-in run's key, rule REQLIT's Number:
                // `key_nodes`): `o[k](...)` calls the method under that key
                // alone, as `o.k(...)` does (ECMA-262 13.3.2.1 the property
                // key is ToPropertyKey of the one value, 13.3.6.1
                // EvaluateCall): the `MCall` rule, as `IdxLoad` reads that
                // key (`idx_load_from`). The key of a run of one Number on an
                // array-like (or ⊤) is any Number key, as there.
                if let Some(&a) = self.key_nodes.get(&idx) {
                    let num = self.num_run_key(idx).is_some();
                    if prim != 0 && !self.nodes[n as usize].pts.contains_tok(TOP) {
                        self.with_native(call, |m, call| {
                            builtins::prim_method(m, prim, Key::Named(a), call)
                        });
                    }
                    let mut rest = Vec::new();
                    for &t in toks {
                        if num && (t == TOP || self.is_array_like(t)) {
                            rest.push(t);
                            continue;
                        }
                        self.method_on(t, Key::Named(a), call);
                    }
                    for t in rest {
                        if t == TOP || (self.is_marker(t) && !self.virt_protos.contains_key(&t)) {
                            self.method_on(t, Key::any(), call);
                            continue;
                        }
                        if self.idx_done.insert((idx, t, call, IDX_MCALL_TOKEN)) {
                            self.mark_use(t, crate::model::MARK_ESCAPE);
                            if self.index_needs_all_own_fields(t) {
                                let own = self.key_fields(t, Key::Any(shape));
                                self.bind_via(own, call, t);
                            }
                            if self.shape_may_be_numeric(shape) {
                                self.plain_key(t, ChainAct::Call(call));
                            }
                            self.cons(
                                idx,
                                Cons::IdxKeyCall {
                                    obj: t,
                                    prim: 0,
                                    call,
                                    shape,
                                },
                            );
                        }
                    }
                    break 'idxm;
                }
                // Primitive receivers (`MCall`'s rule): a number key calls
                // a key a store into ⊤ wrote on their prototype.
                if prim != 0 && !self.nodes[n as usize].pts.contains_tok(TOP) {
                    self.with_native(call, |m, call| builtins::prim_plain_key(m, prim, call));
                    let p = prim & !(prim::NULL | prim::UNDEF);
                    if p != 0 && self.idx_done.insert((idx, TOP, call, IDX_MCALL_PRIM | p)) {
                        self.cons(
                            idx,
                            Cons::IdxKeyCall {
                                obj: TOP,
                                prim: p,
                                call,
                                shape,
                            },
                        );
                    }
                }
                for &t in toks {
                    // ⊤ and a parameter marker take any key (the call
                    // escapes; the marker's reader replays the call).
                    if t == TOP || (self.is_marker(t) && !self.virt_protos.contains_key(&t)) {
                        self.method_on(t, Key::any(), call);
                        continue;
                    }
                    if self.idx_done.insert((idx, t, call, IDX_MCALL_TOKEN)) {
                        self.mark_use(t, crate::model::MARK_ESCAPE);
                        if self.index_needs_all_own_fields(t) {
                            let own = self.key_fields(t, Key::Any(shape));
                            self.bind_via(own, call, t);
                        }
                        // Rule KEY-SYM-CHAIN: the Number-key chain walk is
                        // `IdxKeyCall`'s, per value the key holds.
                        if self.shape_may_be_numeric(shape) && !crate::solve::sym_chain_on() {
                            self.plain_key(t, ChainAct::Call(call));
                        }
                        self.cons(
                            idx,
                            Cons::IdxKeyCall {
                                obj: t,
                                prim: 0,
                                call,
                                shape,
                            },
                        );
                    }
                }
            }
            Cons::IdxKeyCall {
                obj,
                prim: recv_prim,
                call,
                shape,
            } => {
                let named = index_needs_general_key(toks, prim);
                // Rule KEY-SYM-CHAIN: the Number-key chain walk of a token
                // receiver, owed to a key that may hold a non-Symbol value.
                if obj != TOP
                    && crate::solve::sym_chain_on()
                    && self.shape_may_be_numeric(shape)
                    && crate::solve::key_may_be_non_symbol(toks, prim)
                {
                    self.plain_key(obj, ChainAct::Call(call));
                }
                // One rule per receiver: a token, or (⊤) primitive kinds.
                let rule = match obj {
                    TOP => 128 | recv_prim,
                    _ => IDX_CALL_ANY,
                };
                // Rule KEY-SYM-READ: a Symbols-only key calls the
                // Symbol-keyed methods alone.
                // Rule SYM-ID: a Symbols-only key of known identities calls
                // the methods under those keys alone.
                let sym_ids = match named && symbol_only_general_key(toks, prim, shape) {
                    true => self.known_syms(n),
                    false => None,
                };
                if let Some(atoms) = &sym_ids {
                    for &a in atoms {
                        match obj {
                            TOP => self.with_native(call, |m, call| {
                                builtins::prim_method(m, recv_prim, Key::Named(a), call)
                            }),
                            _ if self.idx_atom_done.insert((n, obj, call, a)) => {
                                self.method_on(obj, Key::Named(a), call)
                            }
                            _ => {}
                        }
                    }
                }
                let (rule, shape) = match symbol_only_general_key(toks, prim, shape) {
                    true => (
                        match obj {
                            TOP => crate::model::IDX_PRIM_SYM | recv_prim,
                            _ => crate::model::IDX_CALL_SYM,
                        },
                        self.any_symbol_shape(),
                    ),
                    false => (rule, shape),
                };
                // Rule M3-CALL (ECMA-262 13.3.6.1 EvaluateCall of a
                // computed member: the callee is the [[Get]] of
                // ToPropertyKey(k), 13.3.2.1, as `o[k]` reads): a key of
                // String constants and solver entries (`key_entry_shapes`)
                // calls, per entry, the methods under the names that entry
                // admits, as `IdxKey` reads them (`String(b)` of a Boolean
                // `b` is "true" or "false", 7.1.17: those two methods). A
                // constant that spells a Number key on an array-like
                // receiver is its element: the site's shape, as before.
                // Any other key calls under the site's shape.
                // `PERRY_FACTS_CALL_KEY_ENTRIES=0` (sabotage): the site's
                // shape for every key.
                let entries = match (named && sym_ids.is_none(), obj) {
                    (true, TOP) => None,
                    (true, _) if call_key_entries_exact() => self.key_entry_shapes(n),
                    _ => None,
                };
                match entries {
                    Some(entries) => {
                        for (a, s) in entries {
                            let key = match self.atom_is_mark(a) {
                                true => Key::Any(s),
                                false
                                    if self.is_array_like(obj)
                                        && crate::solve::numeric_key(&self.atoms[a as usize]) =>
                                {
                                    Key::Any(shape)
                                }
                                false => Key::Named(a),
                            };
                            if self.idx_call_atom_done.insert((n, obj, call, a)) {
                                self.method_on(obj, key, call);
                            }
                        }
                    }
                    None => {
                        if named && sym_ids.is_none() && self.idx_done.insert((n, obj, call, rule))
                        {
                            match obj {
                                TOP => self.with_native(call, |m, call| {
                                    builtins::prim_method(m, recv_prim, Key::Any(shape), call)
                                }),
                                _ => self.method_on(obj, Key::Any(shape), call),
                            }
                        }
                    }
                }
                if obj != TOP && !self.is_marker(obj) && index_has_numeric_key(prim) {
                    let exact = self.exact_index_slot(n, obj);
                    let tag = if exact.is_some() {
                        crate::model::IDX_CALL_NUM_EXACT
                    } else {
                        IDX_CALL_NUM_OWN
                    };
                    if self.idx_done.insert((n, obj, call, tag)) {
                        let key = self.elem_key();
                        self.builtin_field_use(obj, key, ChainAct::Call(call));
                        // An index-exact call reads the same element as an
                        // indexed load and binds its receiver for the call.
                        if !self.typed_array_number_key(obj, prim, named) {
                            let own = exact.unwrap_or_else(|| self.num_fields(obj));
                            self.bind_via(own, call, obj);
                        }
                    }
                }
                // ToPropertyKey of `true`, `null`, `undefined` is a named key.
                if !named && obj != TOP {
                    for (bit, keys) in [
                        (prim::BOOL, &["true", "false"][..]),
                        (prim::NULL, &["null"][..]),
                        (prim::UNDEF, &["undefined"][..]),
                    ] {
                        if prim & bit != 0
                            && self.idx_done.insert((n, obj, call, IDX_CALL_NAMED + bit))
                        {
                            for k in keys {
                                let a = self.atom(k);
                                self.method_on(obj, Key::Named(a), call);
                            }
                        }
                    }
                }
            }
            Cons::ForInBody { obj, call, list } => {
                for &t in toks {
                    if matches!(self.toks[t as usize], TokKind::Func(..))
                        && self.for_in_on.insert((obj, t, call))
                    {
                        self.cons(obj, Cons::ForInKeys { ft: t, call, list });
                    }
                }
            }
            Cons::ForInKeys { ft, call, list } => {
                // A primitive's keys (a string's indices, rule FORIN-KEYS
                // (a)). `undefined` and `null` run no iteration (ECMA-262
                // 14.7.5.6 ForIn/OfHeadEvaluation step 6.a).
                let p = prim & !(prim::NULL | prim::UNDEF);
                if p != 0 {
                    self.for_in_prim(call, ft, list, p);
                }
                for &t in toks {
                    self.for_in_tok(call, ft, t, list);
                }
            }
            _ => unreachable!(),
        }
    }
}

/// Rule M3-CALL on (`PERRY_FACTS_CALL_KEY_ENTRIES=0` turns it off: sabotage).
fn call_key_entries_exact() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_CALL_KEY_ENTRIES").as_deref() != Ok("0"))
}
