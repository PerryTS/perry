//! Key definitions and deletions, HARD marks, and bound calls.

use super::*;

impl Model {
    pub(in crate::solve) fn apply_define(
        &mut self,
        n: NodeId,
        c: &Cons,
        toks: Tokens<'_>,
        prim: u16,
    ) {
        match *c {
            Cons::DeleteKey { key, reason } => {
                for &t in toks {
                    if t == TOP {
                        // Deleting `key` of an unknown object changes that
                        // key of whatever it is, a builtin prototype
                        // included, and no other key.
                        let k = Some(Key::Named(key));
                        self.note_fnproto_write(TOP, k, Hard::E7Delete.code());
                        builtins::note_native_data_write(
                            self,
                            TOP,
                            k,
                            "E7 delete",
                            builtins::WriteValue::Absent,
                        );
                        self.top_reshape(Some(key));
                        self.enum_top_lose();
                        let k = self.atoms[key as usize].clone();
                        self.note_shared(SharedWrite::Removed(Some(k)));
                    } else if builtins::global_object(self, t) && !self.unit_mode {
                        self.delete_global_key(t, key);
                    } else if self.laid_out_delete(t, key, reason) {
                        // R-DEL-HOLE: one key of a laid-out literal.
                    } else {
                        // HOSTINDEX: a legacy platform object's named deleter.
                        crate::host::legacy::delete(self, t, Some(key));
                        self.mark_named_delete(t, key, reason);
                    }
                }
            }
            Cons::Hard { kind, reason } => {
                for &t in toks {
                    if self.explain && t == TOP {
                        eprintln!(
                            "perry: wpfacts explain: {} on ⊤: {} (receiver: {})",
                            kind.code(),
                            self.reasons[reason as usize],
                            self.top_origin(n)
                        );
                    }
                    // DECISIONS 242 (contract half): a defineProperty under
                    // a computed key on another unit's argument: the caller
                    // runs it there (`FnContract::param_defines`).
                    if kind == Hard::E5DefineProperty && self.is_marker(t) {
                        self.note_marker_define(t, None, false);
                    }
                    // HOSTINDEX: a computed delete may name a supported name.
                    if kind == Hard::E7Delete && t != TOP {
                        crate::host::legacy::delete(self, t, None);
                    }

                    // SETPROTO-NOSEED: a prototype change
                    // (`Object.setPrototypeOf`, `Reflect.setPrototypeOf`, a
                    // `__proto__` set, a Proxy forwarding the trap) is
                    // OrdinarySetPrototypeOf (ECMA-262 10.1.2): it sets
                    // [[Prototype]] and writes no own property, so no field
                    // of `t` is written by unknown code (`hard_unseeded`);
                    // the new chain is the `ProtoFrom` the same operation
                    // records. `PERRY_FACTS_E6NOSEED=0`: off.
                    let seed = kind != Hard::E6SetPrototypeOf
                        || std::env::var("PERRY_FACTS_E6NOSEED").as_deref() == Ok("0");
                    self.mark_hard_as(t, kind, reason, seed);
                }
            }
            Cons::Miss { key } => {
                for &t in toks {
                    if t != TOP {
                        self.note_chain_miss(t, key);
                    }
                }
            }
            // Rule R-MAP-KEYS: a definition under the numeric class
            // (`NUM_KEY`: a numeric name of unknown value) on a program
            // object or prototype (`num_class_holder`) defines numeric names
            // only: a prototype gains them as accessor keys (as a named
            // key, under the class), an ordinary object is E5 HARD without
            // the unknown write of every field (rules D1 / D3). On any other
            // holder it is a definition under a computed key (E5), as
            // before the rule.
            Cons::DefineKey {
                key, reason, en, ..
            } if self.atoms[key as usize] == NUM_KEY => {
                for &t in toks {
                    if !self.num_class_holder(t) {
                        let hard = Cons::Hard {
                            kind: Hard::E5DefineProperty,
                            reason,
                        };
                        self.apply_define(n, &hard, Tokens::Slice(&[t]), prim);
                        continue;
                    }
                    self.define_enum_key(t, key, en);
                    self.mark_hole(t);
                    self.len_event_through(t, u32::MAX, false, NO_NODE);
                    self.arr_len_top(t);
                    match self.toks[t as usize] {
                        TokKind::Proto(_) => {
                            self.virt_revoke(t, None);
                            let ks = self.accessor_keys.entry(t).or_default();
                            if !ks.contains(&key) {
                                ks.push(key);
                                self.note_proto_key_defined(t, key);
                            }
                        }
                        _ => self.mark_hard_as(t, Hard::E5DefineProperty, reason, false),
                    }
                }
            }
            Cons::DefineKey {
                key,
                data,
                reason,
                en,
            } => {
                for &t in toks {
                    self.define_enum_key(t, key, en);
                    // Whether the property is enumerable from now on is the
                    // descriptor's [[Enumerable]] (`member_enumerable`).
                    if matches!(self.toks[t as usize], TokKind::Proto(_)) {
                        let v = self.member_defs.entry((t, key)).or_default();
                        if !v.contains(&en) {
                            v.push(en);
                        }
                    }
                    // Defining an index or `length` may leave a hole (`hole`).
                    let k = &self.atoms[key as usize];
                    if crate::solve::numeric_key(k) || k == "length" {
                        self.mark_hole(t);
                        self.len_event_through(t, u32::MAX, false, NO_NODE);
                        self.arr_len_top(t);
                    }
                    if self.is_marker(t) {
                        self.note_inst(t, true);
                        self.note_marker_define(t, Some(key), data);
                    }
                    // A key the layout already holds as data may move into an
                    // accessor pair in its slot, and a class instance's layout
                    // is the class's: E5 HARD, as any defineProperty was. (On
                    // another unit's layout the accessor is beyond its contract
                    // in any case: the census breaks it.)
                    //
                    // Rule D3: an ACCESSOR descriptor under a named key
                    // (`data` false: its keys are get / set / enumerable /
                    // configurable only, `accessor_desc`) creates or replaces
                    // that one own property (ECMA-262 20.1.2.4 -> 7.3.8 ->
                    // 10.1.6.3 ValidateAndApplyPropertyDescriptor: step 2 for
                    // an absent key, steps 6-9 for a present one; only the
                    // target's own entry for `key` changes) and writes no
                    // other key. Its get / set are installed under `key` by
                    // `Cons::Accessor` (`AccessorInstall`; an unknown function
                    // as the opaque accessor group), so a read of the key sees
                    // what the getter returns, and a data value the key held
                    // before stays in the field, a superset. So, as under D1:
                    // HARD without the unknown write of every field
                    // (`seed_hard_fields`), which put every primitive into the
                    // any-key field and through it into every named one.
                    match self.toks[t as usize] {
                        //
                        // Rule D2: a DATA descriptor under a named key the
                        // template neither holds at birth nor has on its
                        // prototype (ECMA-262 20.1.2.4 -> 7.3.8 -> 10.1.6.3
                        // step 2: `current` undefined) creates that key
                        // alone, with the descriptor's value (stored by
                        // `define_by_data`) and attributes, on a class
                        // instance or a literal: a key added after birth
                        // (`adds_keys`: no exact key list, no fixed layout),
                        // no other own key created, changed or removed, no
                        // accessor installed. Reads and stores of the key
                        // itself see an accessor atom (`add_accessor_atom`),
                        // never a plain slot (`defined_keys`, key-scoped);
                        // the key does not enter `accessor_keys`, which
                        // would refuse every key. A
                        // non-extensible target makes the define throw
                        // (10.1.6.3 step 2.a) and creates nothing.
                        TokKind::Obj(tm, _) => {
                            let tpl = &self.tmpls[tm as usize];
                            let birth = tpl.birth_keys.contains(&key);
                            // Rule D4: an ACCESSOR descriptor under such a
                            // key of a class instance creates that key alone
                            // too (10.1.6.3 step 2.c), a numeric one
                            // (ToPropertyKey, 7.1.19) included. The key is
                            // in `accessor_keys` (`Cons::Accessor`): a layout
                            // that holds it is left (`layout_exit`).
                            let new_key = !birth
                                && matches!(
                                    tpl.kind,
                                    TmplKind::Lit { .. } | TmplKind::Class { .. }
                                )
                                && !tpl.proto_members.contains(&key);
                            if new_key {
                                // D2 and D3 can bypass E5. R-EXPORTS-KEY
                                // excludes a define anywhere on the template.
                                if self.exports_tmpls.contains(&tm)
                                    && self.exports_blocked.insert(tm)
                                {
                                    self.flush_present_reads(tm);
                                }
                                *self.adds_keys.entry(tm).or_default() += 1;
                                // The definition creates `key` where it
                                // meets it absent. A key the layout holds
                                // (one a program store writes) it may meet
                                // present: `layout_exit`.
                                let ks = self.late_defined.entry(tm).or_default();
                                if !ks.contains(&key) {
                                    ks.push(key);
                                }
                                // An own key shadows the member an ancestor
                                // class may give the instance.
                                self.virt_revoke(t, Some(key));
                                if data {
                                    let ks = self.defined_keys.entry(tm).or_default();
                                    if !ks.contains(&key) {
                                        ks.push(key);
                                    }
                                }
                            } else {
                                // Rules D1 / D3: the define writes `key`
                                // alone (no unknown write of any field).
                                self.mark_hard_as(t, Hard::E5DefineProperty, reason, false);
                            }
                        }
                        // A prototype holds no instance's slots: a key it has
                        // no method under is a key of the chain that is no
                        // plain data slot (its getter, or its value under the
                        // descriptor's attributes), as a class getter is: the
                        // instances' layouts and lookups treat it as an
                        // accessor key (derive), not the whole object as HARD.
                        TokKind::Proto(tm)
                            if !self.tmpls[tm as usize].proto_members.contains(&key) =>
                        {
                            self.virt_revoke(t, Some(key));
                            let ks = self.accessor_keys.entry(t).or_default();
                            if !ks.contains(&key) {
                                ks.push(key);
                                self.note_proto_key_defined(t, key);
                            }
                        }
                        // Defining NAMED `key` on a realm prototype
                        // (`builtins::realm_proto_value`) writes that key of
                        // that one object and no other (rule D1): the
                        // lookups passing it see the write under its
                        // identity (`intrinsic_miss_on`); its get/set are
                        // installed by `Cons::Accessor`. A data descriptor's
                        // value is the store `define_by_data` emits beside
                        // this definition (`note_native_data_write` of what
                        // it stored): no value the solver does not name.
                        _ if builtins::realm_proto_of(self, t).is_some() => {
                            if !data {
                                let k = Some(Key::Named(key));
                                builtins::note_native_data_write(
                                    self,
                                    t,
                                    k,
                                    "E5 Object.defineProperty",
                                    builtins::WriteValue::Opaque,
                                );
                            }
                            self.virt_revoke(t, Some(key));
                            self.reshape(Some(key));
                        }
                        // PROCON7: a DATA descriptor under a NAMED key of a
                        // builtin prototype taken as a value (a `NativeProto`
                        // token the realm does not declare whole, e.g.
                        // `Date.prototype`) creates or replaces that one own
                        // property (ECMA-262 20.1.2.4 -> 7.3.8 -> 10.1.6.3
                        // ValidateAndApplyPropertyDescriptor) with the
                        // descriptor's [[Value]], or keeps the value it held
                        // when the descriptor has none (step 5 / 10.1.6.3
                        // 2.c.i: `undefined` for a new key). That value is
                        // the store `define_by_data` emits beside this
                        // definition, which records it as the key's written
                        // value (`note_native_data_write`, through the
                        // collapsed `ObjectProto` as well); the lookups keep
                        // the intrinsic's own value beside it. No other key
                        // is written and no accessor is installed (rule D1),
                        // so no any-key write of the prototype (`mark_hard`).
                        TokKind::NativeProto(..)
                            if data && !crate::solve::numeric_key(&self.atoms[key as usize]) =>
                        {
                            self.enum_lost_widen(t);
                            self.virt_revoke(t, Some(key));
                            self.reshape(Some(key));
                        }
                        // Defining `key` on an unknown object writes that key
                        // of whatever it is, a builtin prototype included,
                        // and no other key.
                        _ if t == TOP => {
                            let k = Some(Key::Named(key));
                            self.note_fnproto_write(TOP, k, Hard::E5DefineProperty.code());
                            // The definition installs exactly what its
                            // descriptor says (ECMA-262 6.2.6.5, 10.1.6.3):
                            // its value as data here, its get/set functions
                            // by the producer's `Cons::Accessor` (an unknown
                            // one as an unknown accessor: `AccessorInstall`).
                            builtins::note_native_data_write(
                                self,
                                TOP,
                                k,
                                "E5 Object.defineProperty",
                                builtins::WriteValue::Opaque,
                            );
                            self.reshape(Some(key));
                            // DECISIONS 234: in every unit, as an accessor
                            // through ⊤ under the key (a superset: what a
                            // descriptor installs, a getter included).
                            self.top_reshape(Some(key));
                            let k = self.atoms[key as usize].clone();
                            self.note_shared(SharedWrite::Accessor(Shared::Top, k.clone()));
                            self.note_shared(SharedWrite::Removed(Some(k)));
                        }
                        // A NAMED key on `Object.prototype` defines that key
                        // there and no other (node: `Object.defineProperty(
                        // Object.prototype, "k", d)`): an accessor key of
                        // every chain through it, as on a class prototype.
                        // DECISIONS 242(1) (an accessor under any key) is a
                        // computed key: `Cons::Hard` E5 (`mark_hard`).
                        TokKind::ObjectProto => {
                            // A data descriptor's value is the store
                            // `define_by_data` emits beside this definition
                            // (PROCON7, as on a native prototype above).
                            if !data {
                                let k = Some(Key::Named(key));
                                builtins::note_native_write(self, t, k, "E5 Object.defineProperty");
                            }
                            self.virt_revoke(t, Some(key));
                            self.reshape(Some(key));
                            if let Some(s) = self.shared_of(t) {
                                let name = self.atoms[key as usize].clone();
                                self.note_shared(SharedWrite::Accessor(s, name));
                            }
                            let ks = self.accessor_keys.entry(t).or_default();
                            if !ks.contains(&key) {
                                ks.push(key);
                            }
                        }
                        // A NAMED key on the global object (9.1.1.4: an
                        // ordinary object whose own properties are the
                        // global bindings) creates or replaces that one own
                        // property (20.1.2.4 -> 10.1.6.3) and writes no other
                        // key: a data descriptor's value is the named store
                        // `define_by_data` emits (the binding's global field,
                        // `global_field`), an accessor's get / set are
                        // installed under that key by `Cons::Accessor`. No
                        // any-key write of the global object.
                        _ if builtins::global_object(self, t) && !self.unit_mode => {
                            self.virt_revoke(t, Some(key));
                        }
                        // A NAMED key on a builtin namespace object
                        // (`console`, `Math`: an ordinary object of the
                        // realm) creates or replaces that one own property
                        // (20.1.2.4 -> 7.3.8 -> 10.1.6.3) and writes no other
                        // key (rule D1; React's `disableLogs`:
                        // `Object.defineProperties(console, { log: props })`).
                        // A data descriptor's value is the named store
                        // `define_by_data` emits beside this definition,
                        // which records it as the key's written value
                        // (`note_native_data_write`); an accessor's get / set
                        // are installed under the key by `Cons::Accessor`,
                        // recorded here as that one key written by a value
                        // the solver does not name. A define the realm
                        // refuses (a non-configurable key: TypeError) writes
                        // nothing: the recorded write is a superset.
                        // Rule D3 on a builtin prototype the realm does not
                        // declare whole (an ACCESSOR descriptor under a
                        // NAMED key; a data one is PROCON7 above): that one
                        // key, as on a namespace (`Error.captureStackTrace(
                        // Array.prototype)` installs its `stack` getter).
                        TokKind::Builtin(_) | TokKind::NativeProto(..)
                            if !self.unit_mode
                                && !crate::solve::numeric_key(&self.atoms[key as usize]) =>
                        {
                            if !data {
                                builtins::note_native_write(
                                    self,
                                    t,
                                    Some(Key::Named(key)),
                                    "E5 Object.defineProperty",
                                );
                            }
                            self.enum_lost_widen(t);
                            self.virt_revoke(t, Some(key));
                            self.reshape(Some(key));
                        }
                        // A descriptor under this NAMED key writes that key
                        // alone (rules D1, D3): HARD, no unknown write of any
                        // field (`mark_hard_as`).
                        _ => self.mark_hard_as(t, Hard::E5DefineProperty, reason, false),
                    }
                }
            }
            Cons::DefineAll {
                o,
                descs,
                value,
                site,
                reason,
                got,
                this,
            } => {
                // A string's own values are its characters.
                if prim & prim::STR != 0 {
                    self.add_prim(descs, prim::STR);
                    self.define_any_on(o, descs, value, site, reason);
                }
                for &t in toks {
                    self.define_all(t, o, descs, value, site, reason, [got, this]);
                }
            }
            Cons::DefineDesc {
                o,
                key,
                site,
                reason,
            } => {
                for &d in toks {
                    self.define_desc(d, o, key, site, reason);
                }
            }
            Cons::AddsKeys => {
                for &t in toks {
                    let t = self
                        .contract_recv
                        .get(&t)
                        .and_then(|v| v.first())
                        .copied()
                        .unwrap_or(t);
                    if let Some(tm) = self.tmpl_of(t) {
                        *self.adds_keys.entry(tm).or_default() += 1;
                    }
                }
            }
            Cons::Implicit {
                reason,
                proto: asked,
                region,
            } => {
                for &t in toks {
                    // R-BYTES-OPERAND: `Any` on every value that is no
                    // typed array, Buffer or DataView.
                    let proto = self.bytes_operand_on(t, asked);
                    // The uncaught report of a native Error (perry-runtime
                    // exception.rs `print_uncaught`: `ptr_is_native_error`,
                    // then `uncaught_native_error_report`) reads the stored
                    // name, message and stack and returns: no property
                    // lookup, no ToPrimitive, no program code. Every other
                    // value and every other ToPrimitive keeps the request.
                    if proto == Protocol::ToPrimitive
                        && n == self.host_report
                        && self.native_error_tok(t)
                    {
                        continue;
                    }
                    // JSON.stringify reads `toJSON` and the values itself
                    // (json/stringify.rs: native_get, native_call_value_this):
                    // the request is no route; each call it makes is bound
                    // by `Model::implicit` and keeps its callee's.
                    if !matches!(proto, Protocol::Json | Protocol::JsonValue) {
                        crate::family_reach::dispatch_route(self, |m| {
                            format!("the runtime's {proto:?} protocol on {}", m.tok_name(t))
                        });
                    }
                    match self.toks[t as usize] {
                        // A function handed to a reflecting runtime helper:
                        // it may be called back with anything.
                        TokKind::Func(_, _)
                            if matches!(proto, Protocol::Any | Protocol::Callback) =>
                        {
                            self.escape(t, reason)
                        }
                        // A bound function: the call runs its target's
                        // [[Call]] (`Cons::BoundCall` on the target node);
                        // its other keys are the touch of the bound value.
                        TokKind::Bound(b)
                            if matches!(proto, Protocol::Any | Protocol::Callback) =>
                        {
                            let target = self.bound[b as usize].0;
                            self.bound_call(target, t, reason);
                            self.implicit(t, reason, proto, region);
                        }
                        // `instanceof` a bound function runs its target's.
                        TokKind::Bound(_) if proto == Protocol::HasInstance => {
                            self.escape(t, reason)
                        }
                        _ => self.implicit(t, reason, proto, region),
                    }
                }
            }
            Cons::BoundCall { reason, bound } => {
                for &t in toks {
                    match self.toks[t as usize] {
                        // 10.2.1 step 2: a class constructor called
                        // without `new` throws before its body runs.
                        TokKind::ClassObj(tm)
                            if matches!(self.tmpls[tm as usize].kind, TmplKind::Class { .. }) => {}
                        // 10.4.1.1: a bound target forwards the call.
                        TokKind::Bound(b) => {
                            let target = self.bound[b as usize].0;
                            self.bound_call(target, bound, reason);
                        }
                        _ => self.escape(bound, reason),
                    }
                }
            }
            // Rule JSON-TOJSON: `t`'s `toJSON` may be not callable, so JSON
            // reads the own values of `t` itself.
            Cons::JsonOwn {
                t, reason, region, ..
            } => {
                let own = prim != 0
                    || toks
                        .into_iter()
                        .any(|f| !builtins::surely_callable(self, *f));
                if own && !self.json_own_sabotage {
                    self.implicit(t, reason, Protocol::JsonValue, region);
                }
            }
            Cons::HasInstance { reason, arg } => {
                for &t in toks {
                    self.has_instance(t, reason, arg);
                }
            }
            // Rule PXASSIGN: on a Proxy target the copy's [[Set]] of some
            // key is the Proxy's (10.5.9, `store_into`), once a value of an
            // unnamed key is there.
            Cons::UnnamedSet { target, site, .. }
                if matches!(self.toks[target as usize], TokKind::Proxy(_)) =>
            {
                if !toks.is_empty() || prim != 0 {
                    self.store_into(target, Key::any(), n, site);
                }
            }
            Cons::UnnamedSet {
                target,
                site,
                index,
            } => {
                // A store walk of any key already runs every setter on its
                // chain with an unknown value: the program's, or the escape
                // walk of unknown code (kind 6, `shared_act`).
                let walked = [1, 6].iter().any(|&k| {
                    self.walk_nodes
                        .contains_key(&(target, target, Key::any(), k))
                });
                let held = !toks.is_empty() || prim != 0;
                if held {
                    // The walk runs the setters; the own property the Set
                    // makes where none refuses it is the copy's write.
                    self.note_copied_key(target, site, index);
                }
                if !walked && held {
                    self.accessor_walk(target, target, Key::any(), ChainAct::Store(n, self.thrown));
                    self.note_unnamed_set(target);
                }
            }
            Cons::CreateProto { reason } => {
                for &t in toks {
                    // E10: every template whose prototype this is can now
                    // have instances born without its constructor.
                    if let TokKind::Proto(tm) = self.toks[t as usize] {
                        let inst = self.tok(TokKind::Obj(tm, NO_CTX));
                        self.mark_hard(inst, Hard::E10ObjectCreate, reason);
                    }
                }
            }
            _ => unreachable!(),
        }
    }
    /// `bound` may be called with anything by the runtime: its target node
    /// decides (`Cons::BoundCall`), once per bound value.
    pub(crate) fn bound_call(&mut self, target: NodeId, bound: Tok, reason: u32) {
        let seen = self.nodes[target as usize]
            .cons
            .iter()
            .any(|c| matches!(c, Cons::BoundCall { bound: b, .. } if *b == bound));
        if !seen {
            self.cons(target, Cons::BoundCall { reason, bound });
        }
    }
}

impl Model {
    /// R-DEL-HOLE on laid-out literals: a named `delete o.k` on an object of
    /// a literal template removes that one own property (OrdinaryDelete,
    /// ECMA-262 10.1.10) and nothing else. The facts lay such a template out
    /// as a family, and a family object keeps every layout key at its fixed
    /// slot for life (the runtime's FAM-SLOT invariant,
    /// `layout_desc::keeps_fixed_slots`: the positional delete lanes decline
    /// it, and `overflow::delete` writes the hole into the key's own slot).
    /// So it is no HARD mark on the template while the layout holds the key.
    /// It records `(template, key)` (`Model::deleted_keys`: derive makes the
    /// key's row present-unknown) and the delete itself (`Model::deleted_at`:
    /// `settle_deleted_keys` gives it the HARD mark once the worklist is
    /// empty and the layout does not hold the key), makes the
    /// template's keys unsure for the solve's own presence reads
    /// (`keys_unsure`), gives the key's field `undefined`, makes the object's
    /// enumerable reads ordinary reads (B-del) and its instances' keys
    /// losable (`note_inst`). Anything else (a receiver marker, a shared or
    /// contract receiver, a unit-mode run, an index key, a non-literal) is
    /// the HARD mark as before.
    pub(super) fn laid_out_delete(&mut self, t: Tok, key: Atom, reason: u32) -> bool {
        let Some(tm) = self.tmpl_of(t) else {
            return false;
        };
        if !matches!(self.toks[t as usize], TokKind::Obj(..))
            || self.unit_mode
            || self.is_marker(t)
            || self.contract_recv.contains_key(&t)
            || self.shared_of(t).is_some()
            || self.is_internal_atom(key)
            || crate::solve::numeric_key(&self.atoms[key as usize])
        {
            return false;
        }
        let tpl = &self.tmpls[tm as usize];
        if tpl.per_evaluation
            || !matches!(
                tpl.kind,
                TmplKind::Lit { .. }
                    | TmplKind::Class {
                        literal_shape: true,
                        ..
                    }
            )
        {
            return false;
        }
        self.deleted_keys.entry(tm).or_default().insert(key);
        self.deleted_at.insert((t, key, reason));
        let mut ts = vec![t];
        ts.extend(self.wide_sites(t));
        for s in ts {
            crate::builtins::note_native_data_write(
                self,
                s,
                Some(Key::Named(key)),
                "E7 delete",
                crate::builtins::WriteValue::Absent,
            );
            self.virt_revoke(s, Some(key));
            self.enum_lose(s);
            self.note_inst(s, true);
            let f = self.field(s, key);
            self.add_prim(f, prim::UNDEF);
        }
        if self.keys_unsure.insert(tm) {
            self.flush_present_reads(tm);
        }
        true
    }

    /// Once the worklist is empty: a named delete `laid_out_delete` took
    /// whose key the template's layout does not hold (no birth key and no
    /// late key, `derive::late_candidates`: a key no named store adds after
    /// birth, or a template whose late keys an accessor or a data definition
    /// took away) is the HARD mark E7 after all (`mark_named_delete`, as for
    /// any other object): the object's keys are positional once a key
    /// outside the fixed slots is removed. The mark is in `Model::hard`, so
    /// every rule that reads it (the store rules, absence, the template's
    /// prefix stability) sees it. Which keys the layout holds is known only
    /// here: a late key needs its first named store, and a definition
    /// removes all of them. A mark is never taken back; a delete whose key
    /// the layout holds stays filed for the next settle. True when one was
    /// marked.
    ///
    /// The mark is conservative, not needed for the slot facts: the key of
    /// such a delete has no fixed slot, so on a family object it lives in the
    /// overflow, and removing it moves no layout slot (FAM-SLOT). A finer
    /// rule (a delete of a key the template never holds changes nothing) has
    /// no measured use, so the mark stays, and no negative control can show
    /// a wrong fact without it.
    pub(crate) fn settle_deleted_keys(&mut self) -> bool {
        if self.deleted_at.is_empty() {
            return false;
        }
        let mut layouts: crate::pts::FxHashMap<TmplId, Vec<Atom>> = Default::default();
        let mut outside = Vec::new();
        for &(t, key, reason) in &self.deleted_at {
            let Some(tm) = self.tmpl_of(t) else {
                continue;
            };
            let late = layouts.entry(tm).or_insert_with(|| {
                let tpl = &self.tmpls[tm as usize];
                crate::derive::late_candidates(self, tm, tpl, &self.tmpl_toks(tm))
            });
            if !self.tmpls[tm as usize].birth_keys.contains(&key) && !late.contains(&key) {
                outside.push((t, key, reason));
            }
        }
        for &(t, key, reason) in &outside {
            self.deleted_at.remove(&(t, key, reason));
            self.mark_named_delete(t, key, reason);
        }
        !outside.is_empty()
    }

    /// ENUM3: `key` of `t` is defined by a descriptor whose `enumerable` is
    /// what `en` holds (`NO_NODE`: not known). ECMA-262 10.1.6.3
    /// ValidateAndApplyPropertyDescriptor gives the property that
    /// [[Enumerable]], whatever it was before and whatever `value`, `get` and
    /// `set` hold: an own key of `t` a for-in over `t`, or over an object
    /// whose chain passes `t`, yields from then on (14.7.5.9). The one rule
    /// for every holder and descriptor; the order in which its accessors are
    /// installed (`Cons::AccessorInstall`) decides nothing here.
    fn define_enum_key(&mut self, t: Tok, key: Atom, en: NodeId) {
        let sabotage = self.enumdefine_sabotage || self.forininst_sabotage;
        if t == TOP || self.is_marker(t) || sabotage {
            return;
        }
        match self.may_be_enumerable(en) {
            true => self.mark_enum_defined(t, key),
            false => {
                self.enum_defs.insert((t, key, en));
            }
        }
    }

    /// `t` has an enumerable own property `key`. The numeric class
    /// (`NUM_KEY`) is a key no name lists: `enum_key_watch` holds a value.
    fn mark_enum_defined(&mut self, t: Tok, key: Atom) {
        if self.atoms[key as usize] == NUM_KEY {
            let w = self.enum_key_watch(t);
            return self.add_prim(w, prim::UNDEF);
        }
        let n = self.field_r(t, key);
        self.enum_key_mark(n, t, key);
    }

    /// Once the worklist is empty: a definition whose `enumerable` may be
    /// true by now makes its key enumerable (`define_enum_key`). True when
    /// one did.
    pub(crate) fn settle_enum_defs(&mut self) -> bool {
        let mut now: Vec<_> = self
            .enum_defs
            .iter()
            .copied()
            .filter(|&(_, _, en)| self.may_be_enumerable(en))
            .collect();
        now.sort_unstable();
        for &(t, key, en) in &now {
            self.enum_defs.remove(&(t, key, en));
            self.mark_enum_defined(t, key);
        }
        !now.is_empty()
    }
}
