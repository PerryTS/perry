use super::*;

impl Model {
    /// [[GetOwnProperty]] of Proxy `p` (10.5.5; `None`: of every own key),
    /// the parts of its result into `fields` (`Cons::OwnDescriptor`).
    fn proxy_descriptor_read(&mut self, p: u32, key: Option<Key>, fields: [NodeId; 3]) {
        if self.proxy_made(p, ProxyOp::Descriptor(key, fields)) {
            return;
        }
        let desc = match key {
            Some(key) => {
                let op = ProxyOp::DescriptorResult(key);
                if let Some(&d) = self.proxies[p as usize].ops.get(&op) {
                    d
                } else {
                    let d = self.proxy_own_prop(p, key, NO_NODE);
                    self.proxies[p as usize].ops.insert(op, d);
                    d
                }
            }
            None => {
                let r = self.reason("Object.getOwnPropertyDescriptors of a Proxy");
                self.proxy_own_props(p, r);
                self.proxies[p as usize].ops[&ProxyOp::OwnDesc]
            }
        };
        for (name, dst) in ["value", "get", "set"].into_iter().zip(fields) {
            let a = self.atom(name);
            self.cons(
                desc,
                Cons::Load {
                    key: Key::Named(a),
                    dst,
                    region: self.read_region(),
                },
            );
        }
        let target = self.proxy_forward(p, "getOwnPropertyDescriptor", None);
        self.cons(target, Cons::OwnDescriptor { key, fields });
    }

    /// Rule PXNEWT: GetPrototypeFromConstructor(p, intrinsicDefaultProto)
    /// (10.1.14) for Proxy newTarget `p`: the Objects p.[[Get]]("prototype")
    /// returns (its `get` trap and the forward); a non-Object gives the
    /// realm's intrinsic default (step 4: `%Object.prototype%` for a class
    /// or function, `ObjectProto`; `proxy_nt_inst` adds a builtin parent's).
    /// The node of those prototypes; once per Proxy.
    pub(crate) fn proxy_nt_proto(&mut self, p: u32) -> NodeId {
        if let Some(&n) = self.proxies[p as usize].ops.get(&ProxyOp::NtProto) {
            return n;
        }
        let out = self.node_l("proxy-new-target-proto");
        self.proxies[p as usize].ops.insert(ProxyOp::NtProto, out);
        let pa = self.atom("prototype");
        let pr = self.proxy_get(p, Key::Named(pa), NO_NODE);
        self.cons(pr, Cons::Objects { dst: out });
        let prim_pr = self.node_l("proxy-new-target-proto-not-object");
        self.cons(
            pr,
            Cons::TypeIs {
                mask: prim::ALL,
                dst: prim_pr,
            },
        );
        let realm = self.node_l("proxy-new-target-realm-default-proto");
        let op = self.tok(TokKind::ObjectProto);
        self.add_tok(realm, op);
        self.cons(
            prim_pr,
            Cons::TopIfAny {
                dst: out,
                from: realm,
                reason: None,
            },
        );
        out
    }

    /// Rule PXNEWT: the birth context of object `t` whose token context is
    /// `c`. An object `proxy_nt_inst` made has a context of its own (the
    /// forward it minted, so it is no other birth of that construct), and
    /// is born in the birth context of the call that forward was made for:
    /// the maker walk (`made_ctx`) reads that, so a recursion through the
    /// Proxy reaches the birth site it started at. Every other object is
    /// born in its token context.
    pub(crate) fn proxy_nt_born(&mut self, t: Tok, c: CallId) -> CallId {
        if !self.proxy_nt_toks.contains(&t) || c as usize >= self.calls.len() {
            return c;
        }
        let root = self.calls[c as usize].fwd_of.unwrap_or(c);
        self.birth_ctx(root)
    }

    /// Rule PXNEWT: OrdinaryCreateFromConstructor(newTarget) of
    /// `Reflect.construct( target, args, p )` (or a Proxy's forward) with
    /// Proxy newTarget `p` and a class or function `target`: an object of
    /// target's layout per (birth context, Proxy, target), a birth of its
    /// own, whose prototype is `proxy_nt_proto(p)` alone (`proxy_nt_toks`).
    /// The birth context is the one every other birth of the construct has
    /// (`birth_ctx`), taken at the call a forward was made for (`fwd_of`:
    /// the forward itself is a call the solve minted, so it names no
    /// program site). Never the minted call: a forward is new per
    /// [[Construct]] the solve runs, so an object keyed by it is new per
    /// level of a recursion (a subclass whose `super()` reaches the Proxy
    /// again through a bound parent: its constructor runs once per object),
    /// and the solve has no fixpoint. A recursion reaches the birth context
    /// it started in (`made_ctx`), and with it this object.
    /// `None`: another unit's layout (one token for all its instances),
    /// which cannot carry a prototype of its own.
    pub(crate) fn proxy_nt_inst(&mut self, call: CallId, p: u32, target: Tok) -> Option<Tok> {
        let root = self.calls[call as usize].fwd_of.unwrap_or(call);
        let born = self.birth_ctx(root);
        if let Some(&i) = self.proxy_nt_inst.get(&(born, p, target)) {
            return Some(i);
        }
        let tm = match self.toks[target as usize] {
            TokKind::ClassObj(tm) => tm,
            TokKind::Func(f, _) => self.fn_inst_template(f),
            _ => return None,
        };
        if self.foreign.contains_key(&tm) {
            return None;
        }
        let birth = self.node_l("proxy-new-target-birth");
        let ctx = self.proxy_fwd_call(call, ThisArg::Undef, birth);
        let inst = self.site_tok(tm, ctx);
        self.proxy_nt_toks.insert(inst);
        self.proxy_nt_inst.insert((born, p, target), inst);
        let pr = self.proxy_nt_proto(p);
        let protos = self.proto_node(inst);
        self.edge(pr, protos);
        // Rule OPROTO: the intrinsic default of 10.1.14 step 4 is the one of
        // the constructor that allocates the object: %Object.prototype%
        // (`proxy_nt_proto`) for a base class or function, the builtin's own
        // prototype for a class over a builtin parent, and a prototype the
        // model does not name for a class over a parent value.
        let mut root = tm;
        while let Some(q) = self.tmpls[root as usize].parent {
            root = q;
        }
        if let Some((_, name)) = self.tmpls[root as usize].native_parent.clone() {
            let np = crate::builtins::native_proto(self, &name);
            self.add_tok(protos, np);
        } else if self.tmpls[root as usize].parent_value.is_some() {
            let np = crate::builtins::native_proto(self, "%UnknownPrototype%");
            self.add_tok(protos, np);
        }
        Some(inst)
    }

    /// Rule PXCALL: the `ProxyCallee` rule of called Proxy `of` on the
    /// target of Proxy `p` (`of` itself, or a Proxy its target holds: a
    /// Proxy is callable when its target is). Once per pair.
    pub(super) fn proxy_callee_rule(&mut self, of: u32, p: u32) {
        if !self.proxy_made(p, ProxyOp::Callee(of)) {
            let t = self.proxies[p as usize].target;
            self.cons(t, Cons::ProxyCallee { p: of });
        }
    }

    /// Rule PXCALL: Proxy `p`'s target may be callable. The Proxy's
    /// [[Call]] is the `apply` trap or the forward (10.5.12), its
    /// [[Construct]] the `construct` trap or the forward (10.5.13): each
    /// waiting call runs (`proxy_call_run`).
    pub(crate) fn proxy_callable(&mut self, p: u32) {
        if self.proxies[p as usize].callable {
            return;
        }
        self.proxies[p as usize].callable = true;
        let waiting = std::mem::take(&mut self.proxies[p as usize].on_callable);
        for (n, c) in waiting {
            match c {
                Cons::Accessor { .. } | Cons::DefineAnyKey { .. } => self.proxy_apply(n, &c, p),
                _ => self.proxy_call_run(c, p),
            }
        }
    }

    /// The one rule that sees a Proxy token: operation `c` on Proxy `p`.
    /// [[Set]] (10.5.9) of `key` with the Proxy as the Receiver
    /// (`proxy_set`).
    pub(crate) fn proxy_store(
        &mut self,
        p: u32,
        key: Key,
        src: NodeId,
        site: SiteId,
        region: NodeId,
    ) {
        let recv = self.tok(TokKind::Proxy(p));
        self.proxy_set(p, key, src, site, region, recv);
        // Rule PXDEFINE: the forward's OrdinarySet ends at the
        // Receiver, this Proxy (10.1.9.2 OrdinarySetWithOwnDescriptor
        // step 2.c: Receiver.[[GetOwnProperty]](P), 10.5.5; steps
        // 2.d / 2.e: Receiver.[[DefineOwnProperty]](P, desc), 10.5.6).
        // A setter on the target's chain ends it there instead: the
        // model keeps both.
        if !self.proxy_made(p, ProxyOp::OwnProp(key, NO_NODE)) {
            self.proxy_own_prop(p, key, NO_NODE);
        }
        // Rule R-PX-ARM: that definition is made by the target's [[Set]],
        // which only the forward arm of this [[Set]] runs.
        let stored = self.proxy_forward_value(p, "set", src);
        self.proxy_define(p, key, stored, region);
    }

    pub(crate) fn proxy_apply(&mut self, n: NodeId, c: &Cons, p: u32) {
        match *c {
            // Holds the global object only, never a Proxy.
            Cons::InterpRuns { .. } => {}
            // Holds a run's rest arrays only (R-SPREAD-REST), never a Proxy.
            Cons::RestSpread { .. } => {}
            // FB-WALK-SITE: a Proxy is a value too; the walk feeds its sites.
            Cons::WalkLive => self.walk_live(n),
            Cons::Load { key, dst, .. } | Cons::ExportsLoad { key, dst, .. } if self.internal_read_atom(key, dst).is_some() => {
                let t = self.tok(TokKind::Proxy(p));
                self.load_from(t, t, key, dst);
            }
            Cons::Load { key, dst, .. } | Cons::ExportsLoad { key, dst, .. } => self.proxy_get_into(p, key, NO_NODE, dst),
            // Not a Map: what an element read of the Proxy reads.
            Cons::MapEntryAt { dst, .. } => {
                let ek = self.elem_key();
                self.proxy_get_into(p, ek, NO_NODE, dst)
            }
            Cons::IdxLoad { idx, dst, .. } => self.proxy_get_into(p, Key::any(), idx, dst),
            // The read after an own-property test of the same key
            // (`gen/own_guard.rs`): a Proxy is no program object with own
            // fields; the read is p.[[Get]]( k ) (10.5.8), the IdxLoad arm.
            // The test itself is its own rule (`OwnTest`, the
            // getOwnPropertyDescriptor trap of `hasOwn`).
            Cons::IdxOwnLoad { idx, dst, .. } => self.proxy_get_into(p, Key::any(), idx, dst),
            // `p.m( ... )` / `p[k]( ... )`: [[Get]], then Call( f, p, args ).
            Cons::MCall { key, call } => {
                let f = self.proxy_get(p, key, NO_NODE);
                let t = self.tok(TokKind::Proxy(p));
                self.cons(f, Cons::CallThis { call, this: t });
            }
            Cons::IdxMCall { idx, call, .. } => {
                let f = self.proxy_get(p, Key::any(), idx);
                let t = self.tok(TokKind::Proxy(p));
                self.cons(f, Cons::CallThis { call, this: t });
            }
            // A native's receiver rule (`Model::native_call` per receiver
            // token) for a native whose model holds for a Proxy `this`
            // (`Model::proxy_this_model`: `Function.prototype.{call, apply,
            // toString}`): the Proxy is that receiver.
            //
            // Rule PXNT: `Object.prototype`'s methods (`ObjectProtoMethod`,
            // `object_proto_method_call`) on a Proxy `this` are each method
            // on it: ToObject( this ) is the Proxy (7.1.18), and every
            // internal method they run on it has its PX arm:
            // `hasOwnProperty` / `propertyIsEnumerable` its [[GetOwnProperty]]
            // (20.1.3.2 / 20.1.3.4: `OwnProp`, the getOwnPropertyDescriptor
            // trap), `toString` Get( @@toStringTag ) (20.1.3.6: `Load`, the
            // get trap; IsArray of a Proxy reads its target, no trap),
            // `valueOf` the Proxy itself (20.1.3.7), `__defineGetter__` /
            // `__defineSetter__` its [[DefineOwnProperty]] and
            // `__lookupGetter__` / `__lookupSetter__` its [[GetOwnProperty]] /
            // [[GetPrototypeOf]] loop (B.2.2.2-5: `annexb_define`,
            // `annexb_lookup`, the PXANNEXB arms below).
            //
            // Rule PXNT-ARRAY: an `Array.prototype` method on a Proxy `this`
            // (ECMA-262 23.1.3: each is generic, ToObject( this ) is the
            // Proxy, 7.1.18) runs its algorithm on the Proxy: every step that
            // touches `this` is one of its internal methods, each with its PX
            // arm on the node that holds it (`array_method_on`,
            // `array_like_model`): LengthOfArrayLike is p.[[Get]]( "length",
            // p ) (7.3.19, 10.5.8: the get trap, then ToLength of its
            // answer), an element read p.[[Get]]( ! ToString( 𝔽( k ) ), p ),
            // an element write p.[[Set]]( ! ToString( 𝔽( k ) ), v, p )
            // (10.5.9) and the `length` write beside it, `kPresent`
            // p.[[HasProperty]] (10.5.7), DeletePropertyOrThrow p.[[Delete]]
            // (10.5.10), ArraySpeciesCreate p.[[Get]]( "constructor" )
            // (10.4.2.4: IsArray of a Proxy is its target's, 7.2.2),
            // `toString` Invoke( p, "join" ) (23.1.3.36), `concat` p.[[Get]](
            // @@isConcatSpreadable ) (23.1.3.2.1). The key each trap gets is
            // the algorithm's own: "length" or an index String (PX-KEY-NUM),
            // never another name. The same run as the method called on the
            // Proxy directly (`native_call`). Negative control
            // `PERRY_FACTS_SABOTAGE=px_native_this`: the escape again.
            Cons::NativeThis { call, f }
                if matches!(
                    self.toks[f as usize],
                    TokKind::Builtin(BuiltinNs::ObjectProtoMethod) | TokKind::BuiltinFn(Native::StackGetter(_) | Native::StackFrameMethod(_))
                ) || builtins::native_model(self, f).is_some_and(|(fam, what, name)| {
                    Self::proxy_this_model(fam, name)
                        || (fam == builtins::Family::Array && what.is_none() && !self.px_native_this_sabotage)
                }) =>
            {
                let t = self.tok(TokKind::Proxy(p));
                self.native_this(call, f, Tokens::Slice(&[t]), 0);
            }
            // Rule PXANNEXB: `p.__defineGetter__( k, f )` /
            // `__defineSetter__` (B.2.2.2 / B.2.2.3): DefinePropertyOrThrow(
            // p, k, { [[Get]] / [[Set]]: f, [[Enumerable]], [[Configurable]] } )
            // (7.3.8), the Proxy's [[DefineOwnProperty]] (10.5.6): the
            // defineProperty trap passed FromPropertyDescriptor( desc ), the
            // target's [[GetOwnProperty]], and the forward to the target
            // (`annexb_define` installs `f` on the Proxy holder:
            // `Cons::AccessorInstall`, `proxy_define_accessor`).
            Cons::CaptureStack { call } => {
                let t = self.tok(TokKind::Proxy(p));
                builtins::capture_stack_on(self, call, t);
            }
            Cons::AnnexBDefine { call, setter } => {
                let t = self.tok(TokKind::Proxy(p));
                self.with_native(call, |m, call| builtins::annexb_define(m, t, call, setter));
            }
            // Rule PXANNEXB: `p.__lookupGetter__( k )` / `__lookupSetter__`
            // (B.2.2.4 / B.2.2.5): the loop's p.[[GetOwnProperty]]( k ) and
            // p.[[GetPrototypeOf]]() are the getOwnPropertyDescriptor and
            // getPrototypeOf traps and their forwards
            // (`proxy_annexb_lookup`).
            Cons::AnnexBLookup { call, setter } => {
                let t = self.tok(TokKind::Proxy(p));
                self.with_native(call, |m, call| {
                    builtins::annexb_lookup(m, Some(t), call, setter)
                });
            }
            // Rule PXDEFP: the value of a definition (a define site).
            Cons::Store {
                key,
                src,
                site,
                region,
            } if self.define_site(site) => self.proxy_define_value(p, key, src, site, region),
            // Rule PXDEFP: the definition's key class, the target's.
            Cons::DefineKey {
                key, data, reason, ..
            } => {
                if !self.proxy_made(p, ProxyOp::DefineKey(key, data)) {
                    let t = self.proxy_forward(p, "defineProperty", None);
                    // Made once per (key, kind), whatever the descriptor.
                    self.cons(
                        t,
                        Cons::DefineKey {
                            key,
                            data,
                            reason,
                            en: NO_NODE,
                        },
                    );
                }
            }
            // Rule PXDEFP: an accessor the definition installs.
            Cons::AccessorInstall {
                key,
                f,
                setter,
                from,
            } => self.proxy_define_accessor(p, key, f, setter, from),
            // Rule PXDEFP: a definition under a computed key (E5 on an
            // ordinary object): the `defineProperty` trap under any key, and
            // the forward, the target's E5. Its value and accessors are the
            // definition's own rules (the arms above).
            Cons::Hard {
                kind: Hard::E5DefineProperty,
                reason,
            } => {
                let thrown = self.thrown;
                self.proxy_define(p, Key::any(), NO_NODE, thrown);
                let v = self.proxies[p as usize].ops[&ProxyOp::DefineTrap(Key::any())];
                self.add_prim(v, prim::UNDEF);
                if !self.proxy_made(p, ProxyOp::HardFwd(Hard::E5DefineProperty)) {
                    let t = self.proxy_forward(p, "defineProperty", None);
                    self.cons(
                        t,
                        Cons::Hard {
                            kind: Hard::E5DefineProperty,
                            reason,
                        },
                    );
                }
            }
            // Rule PXPROTO: [[SetPrototypeOf]] (10.5.2) with V = what `src`
            // holds (`Object.setPrototypeOf`, `Reflect.setPrototypeOf`,
            // the `__proto__` setter): trap `setPrototypeOf( t, V )`; the
            // forward t.[[SetPrototypeOf]](V), the same rule on the target.
            // The operation's E6 mark forwards with it (below).
            Cons::ProtoFrom { src } => {
                if !self.proxy_made(p, ProxyOp::SetProto(src)) {
                    let t = self.proxies[p as usize].target;
                    let ret = self.node_l("proxy-setprototypeof-ret");
                    self.proxy_trap(p, "setPrototypeOf", None, vec![t, src], ret);
                    // Steps 9-ff: IsExtensible(target), then
                    // target.[[GetPrototypeOf]]() compared with V.
                    self.proxy_inv(p, None, true);
                    let r = self.reason("Proxy invariant check: target.[[GetPrototypeOf]]");
                    self.cons(
                        t,
                        Cons::Meta {
                            op: MetaOp::ProtoOf,
                            reason: r,
                        },
                    );
                    let fwd = self.proxy_forward(p, "setPrototypeOf", None);
                    self.cons(fwd, Cons::ProtoFrom { src });
                }
            }
            Cons::Hard {
                kind: Hard::E6SetPrototypeOf,
                reason,
            } => {
                if !self.proxy_made(p, ProxyOp::HardFwd(Hard::E6SetPrototypeOf)) {
                    let t = self.proxy_forward(p, "setPrototypeOf", None);
                    self.cons(
                        t,
                        Cons::Hard {
                            kind: Hard::E6SetPrototypeOf,
                            reason,
                        },
                    );
                }
            }
            // Rule PXDEL: a delete under a computed key (E7 on an ordinary
            // object): the forward, the target's E7. Its [[Delete]] (10.5.10)
            // trap call is the `Cons::DeleteIdx` beside it, which carries the
            // key value.
            Cons::Hard {
                kind: Hard::E7Delete,
                reason,
            } => {
                if !self.proxy_made(p, ProxyOp::HardFwd(Hard::E7Delete)) {
                    let t = self.proxy_forward(p, "deleteProperty", None);
                    self.cons(
                        t,
                        Cons::Hard {
                            kind: Hard::E7Delete,
                            reason,
                        },
                    );
                }
            }
            // ENUM-DEL: a for-in over a Proxy yields what its `ownKeys` and
            // `getOwnPropertyDescriptor` traps give (10.5.11, 10.5.5): any
            // key, the delete under any key above (PXDEL).
            // DEL-SYM-WALK: a Symbol-keyed delete of a Proxy is its
            // [[Delete]] trap (10.5.10, the `Cons::DeleteIdx` beside it):
            // the forward is the target's delete under any key (PXDEL).
            Cons::DeleteEnum { reason } | Cons::DeleteSym { reason } => self.proxy_apply(
                n,
                &Cons::Hard {
                    kind: Hard::E7Delete,
                    reason,
                },
                p,
            ),
            // Rule PXINV: [[Delete]] (10.5.10) under the key value `idx`:
            // trap `deleteProperty( t, key )` with the program's key, the
            // checks target.[[GetOwnProperty]](key) and IsExtensible(target),
            // and the forward of the key to the target.
            Cons::DeleteIdx { idx, reason } => {
                if !self.proxy_made(p, ProxyOp::DelIdx(idx)) {
                    let t = self.proxies[p as usize].target;
                    let ret = self.node_l("proxy-delete-ret");
                    // The trap's key is ToPropertyKey of the value (13.5.1.2
                    // via 13.3.3; 7.1.19): a String or a Symbol is itself,
                    // any other value (a Number, an object whose
                    // ToPrimitive runs) some String or Symbol, never the
                    // Number the program wrote (rule R-NUM-KEY; a Number's
                    // text, rule PX-KEY-NUM: `proxy_key_arg`).
                    let k = self.proxy_key_arg(Key::any(), idx);
                    self.proxy_trap(p, "deleteProperty", Some(Key::any()), vec![t, k], ret);
                    self.proxy_inv(p, Some((Key::any(), idx)), true);
                    let fwd = self.proxy_forward(p, "deleteProperty", None);
                    self.cons(fwd, Cons::DeleteIdx { idx, reason });
                }
            }
            // Rule PXINV: the internal methods an invariant check or a test
            // (`Object.isExtensible`) runs on the Proxy.
            Cons::Meta { op, reason } => match op {
                MetaOp::IsExtensible => self.proxy_is_extensible(p),
                MetaOp::ProtoOf => {
                    self.proxy_proto_trap(p);
                }
                MetaOp::OwnKeys => self.proxy_keys_trap(p, reason),
                MetaOp::Descriptor { key, fields } => self.proxy_descriptor_read(p, key, fields),
            },
            // [[GetPrototypeOf]] (10.5.1): `Object.getPrototypeOf`,
            // `Reflect.getPrototypeOf`, the prototype a `super` home reads.
            Cons::ProtoOf { dst } => {
                let pn = self.proxy_proto_trap(p);
                self.edge(pn, dst);
            }
            // Rule PXINT: an integrity level (`proxy_integrity`).
            Cons::Hard {
                kind: kind @ (Hard::E8Freeze | Hard::E8Seal | Hard::E8PreventExtensions),
                reason,
            } => self.proxy_integrity(p, kind, reason),
            // [[Set]] (10.5.9) with the Proxy as the Receiver (`proxy_set`).
            Cons::Store {
                key,
                src,
                site,
                region,
            } => self.proxy_store(p, key, src, site, region),
            Cons::DefineOwn { key, value, region } => self.proxy_define(p, key, value, region),
            // Rule PXASSIGN: `Object.assign( px, s )`: the copy's Sets of
            // `s`'s keys on the Proxy (`spread_into`, `store_into`). Other
            // copies (a literal's spread, a rest object) copy into a fresh
            // object, never into a Proxy.
            // JSON-RT: a Proxy's serialization runs its traps: content the
            // model does not hold (`json_rt_apply`).
            Cons::JsonCopy { dst, site, arr, at } => {
                let t = self.tok(TokKind::Proxy(p));
                self.json_rt_apply(dst, site, arr, at, crate::delta::Tokens::Slice(&[t]), 0);
            }
            Cons::SpreadFrom { src, site, from } => {
                let t = self.tok(TokKind::Proxy(p));
                self.spread_into(src, t, site, from);
            }
            // Rule PXRECV: the Proxy is the target of a Proxy whose forward
            // passes the original Receiver `recv`.
            Cons::FwdLoad {
                key,
                idx,
                dst,
                recv,
                ..
            } => {
                let g = self.proxy_get_r(p, key, idx, recv);
                if g != dst {
                    self.edge(g, dst);
                }
            }
            Cons::FwdStore {
                key,
                src,
                site,
                region,
                recv,
            } => self.proxy_set(p, key, src, site, region, recv),
            // [[HasProperty]] (10.5.7): trap `has( t, key )`.
            Cons::HasProp { key, idx, dst } => {
                // Rule R-IN: the trap's result, ToBoolean'd (10.5.7 step
                // 9), or the target's answer: either.
                if dst != NO_NODE {
                    self.add_prim(dst, prim::BOOL);
                }
                if self.proxy_made(p, ProxyOp::Has(key, idx)) {
                    return;
                }
                let t = self.proxies[p as usize].target;
                let k = self.proxy_key_arg(key, idx);
                let ret = self.node_l("proxy-has-ret");
                self.proxy_trap(p, "has", Some(key), vec![t, k], ret);
                self.proxy_inv(p, Some((key, idx)), true);
                let fwd = self.proxy_forward(p, "has", None);
                self.cons(
                    fwd,
                    Cons::HasProp {
                        key,
                        idx,
                        dst: NO_NODE,
                    },
                );
            }
            // [[GetOwnProperty]] (10.5.5): trap `getOwnPropertyDescriptor( t,
            // key )`. ToPropertyDescriptor reads the returned object's fields
            // by HasProperty / Get (6.2.6.5, `proxy_own_prop`).
            Cons::OwnProp { key, idx } => {
                if self.proxy_made(p, ProxyOp::OwnProp(key, idx)) {
                    return;
                }
                self.proxy_own_prop(p, key, idx);
            }
            // [[Delete]] (10.5.10): trap `deleteProperty( t, key )`.
            Cons::DeleteKey { key, reason } => {
                let t = self.proxies[p as usize].target;
                if !self.proxy_made(p, ProxyOp::DelTrap(key)) {
                    let k = self.proxy_key_arg(Key::Named(key), NO_NODE);
                    let ret = self.node_l("proxy-delete-ret");
                    self.proxy_trap(p, "deleteProperty", Some(Key::Named(key)), vec![t, k], ret);
                    self.proxy_inv(p, Some((Key::Named(key), NO_NODE)), true);
                }
                if !self.proxy_made(p, ProxyOp::DelFwd(key, reason)) {
                    let fwd = self.proxy_forward(p, "deleteProperty", None);
                    self.cons(fwd, Cons::DeleteKey { key, reason });
                }
            }
            // Rule PXCHAIN: the Proxy as a link of a prototype chain. Every
            // operation that reaches it there is its own internal method
            // with the original receiver (10.1.8.1 step 3, 10.1.7.1 step 3,
            // 10.1.9.2 step 2.b, B.2.2.4): `HasProp` (above, on the
            // receiver's closure), `proxy_chain_get`, `proxy_chain_walk`,
            // `proxy_chain_set`; the forward continues the walk at the target.
            Cons::ChainUnion {
                key,
                dst,
                of,
                builtin,
            } => self.proxy_chain_get(p, key, dst, of, builtin),
            Cons::Chain { origin, key, act } => self.proxy_chain_walk(p, origin, key, act),
            Cons::PlainKey { origin, act } => self.proxy_chain_plain(p, origin, act),
            Cons::ChainSet { origin, key, of } => {
                let (src, region) = self.chain_set_made(origin, of, key);
                self.proxy_chain_set(p, origin, key, src, region);
            }
            Cons::ChainRecv { origin } => {
                let r = self.proxy_chain_recv(p);
                self.add_tok(r, origin);
            }
            Cons::HolderStep { key, pass, stop } => {
                if !self.proxy_made(p, ProxyOp::Holders(key, pass)) {
                    let t = self.proxies[p as usize].target;
                    self.cons(t, Cons::HolderStep { key, pass, stop });
                }
            }
            // The closure holds the Proxy (the chain operations above find
            // it there) and what its forwards walk: the target and its own
            // closure.
            Cons::ProtoClosure { dst } => {
                let pt = self.tok(TokKind::Proxy(p));
                self.add_tok(dst, pt);
                if !self.proxy_made(p, ProxyOp::Closure(dst)) {
                    let t = self.proxies[p as usize].target;
                    self.cons(t, Cons::ProtoClosure { dst });
                }
            }
            // Rules on a prototype closure that read the builtin prototypes
            // (`ProtoMethods`), the accessors of its holders (`AnyAccessors`)
            // or ⊤ (`StoreTopProto`): a Proxy is none of them and has no own
            // accessor; its target and the target's chain are in the closure
            // (`Closure`) and answer there.
            Cons::ProtoMethods { .. } | Cons::AnyAccessors { .. } | Cons::StoreTopProto { .. } => {}
            // An observation; a throw region: the trap calls run in the
            // shared cell every catch reads (`proxy_trap`).
            Cons::Identity { .. } | Cons::Detached | Cons::Raise { .. } | Cons::HandRaise { .. } => {}
            // Rule PXCALL: a call or `new` of the Proxy (`proxy_call`).
            Cons::Call { .. }
            | Cons::CallThis { .. }
            | Cons::New { .. }
            | Cons::NewProgram { .. }
            | Cons::ReflectNew { .. }
            | Cons::ReflectNewTarget { .. }
            // Rule PXCALLR: the relays of a method call that found the
            // Proxy through a receiver (`bind_via`): the `this` it binds
            // (`ThisTo`, the thisArg of the [[Call]]), its arguments and
            // result (`CallArgs`, the call's relay node) and its run per
            // (call, receiver) for a builtin namespace value
            // (`BuiltinCallee`). Each is a part of the Proxy's [[Call]]:
            // the same decision as the call (`proxy_call`).
            | Cons::ThisTo { .. }
            | Cons::CallArgs { .. }
            | Cons::BuiltinCallee => self.proxy_call(n, *c, p),
            // Rule PXCALL: Proxy `p` in the target of called Proxy `of`:
            // `of` is callable when `p` is, so the rule moves to `p`'s target.
            Cons::ProxyCallee { p: of } => self.proxy_callee_rule(of, p),
            // A test of the value itself: `=== null`, `=== lit`, `!== null`
            // (IsStrictlyEqual 7.2.16, no internal method), ToBoolean (7.1.2:
            // an object is truthy), the `??` and `&&` operands, typeof
            // (13.5.3: "object" or "function", never a primitive type) and
            // ToObject of an object (7.1.18). None runs a trap: the Proxy is
            // an object token there like any other, and the ordinary rule
            // decides.
            Cons::GreaterThan { .. } | Cons::IntegerEqual { .. } | Cons::PrimEqual { .. } | Cons::PrimNoneOf { .. } | Cons::TypeofValue { .. } | Cons::SameObject { .. } | Cons::ProxyArmTarget { .. }
            | Cons::DeclaredArm { .. }
            | Cons::Guard { .. }
            | Cons::Defined { .. }
            | Cons::NotNullish { .. }
            | Cons::NotUndefined { .. }
            | Cons::NotNull { .. }
 | Cons::RecordEntry { .. }
 | Cons::ArrayRecordEntry { .. }
 | Cons::SpreadOther { .. }
 | Cons::SpreadPosSrc { .. }
 | Cons::EventsPart { .. }
 | Cons::SpreadForeign { .. }
            | Cons::TypeIs { .. }
            | Cons::Falsy { .. }
            | Cons::Objects { .. }
            | Cons::TypeofObject { .. }
            | Cons::Brand { .. }
            // Rule G1/G2 (`x && x.key`, `x.key === b`): the test reads
            // `x.key` = p.[[Get]](key) (10.5.8, `proxy_get`: the get trap
            // and the forward), then ToBoolean (7.1.2) or IsStrictlyEqual
            // (7.2.16) of the result, which run no trap. The ordinary rule
            // is exactly that: a Load of `key` on a node holding the Proxy
            // token (it reaches the Load arm above) and the Guard on it.
            | Cons::FieldTruthy { .. }
            // The interval of an arithmetic or string operand (`range`):
            // an object operand's is ⊤; its ToPrimitive is its own rule
            // (`Cons::Implicit`, below).
            | Cons::Range { .. }
            // The type of a `+` or arithmetic result: an object operand
            // gives any primitive its ToPrimitive may return, as for any
            // object; ToPrimitive itself is `Cons::Implicit`.
            | Cons::Plus { .. }
            | Cons::Arith { .. }
            // Rule CONSOLE-PCT: specifiers are parsed only in a String
            // first argument (`may_hold_percent` reads the node's strings);
            // a Proxy is an object, never one, and runs no trap there.
            | Cons::ConsoleFormat { .. }
            // Rule PXCASE (K7 on a Proxy): `name.toLowerCase()` on a node that
            // holds Strings and the Proxy. The case map is the result rule of
            // the String receivers (22.1.3.28 / .29); for the Proxy the call
            // is p.[[Get]]("toLowerCase") (the Load arm: the get trap) and a
            // call of what it returns. The rule runs no internal method of
            // the Proxy, and an object receiver gives any String in the
            // ordinary rule (`case_map_strs`), as for any other object.
            | Cons::CaseMap { .. }
            // Rule R-HTML-WRAP: likewise the result of the String receivers;
            // the ToString of an attribute value is its own `Cons::Implicit`.
            | Cons::TextOp { .. }
            // The KEY of a computed store `o[proxy] = v` (the rule sits on
            // the key node): ToPropertyKey (7.1.19) is ToPrimitive with hint
            // String, its own rule (`Cons::Implicit` on every computed key,
            // `proxy_to_primitive`: the [[Get]]s of `@@toPrimitive`,
            // `valueOf`, `toString`). The store then uses that primitive; the
            // ordinary rule reads no internal method of an object key (the
            // any-key store, or the ToPrimitive result key: `implicit`).
            | Cons::StoreIndexed { .. }
            // Rule PXKEY: the rules a computed read puts on its KEY node
            // (`o[proxy]`, `o[proxy](...)`): the past-the-end `undefined`
            // (`ElemUndef`, also on the length node, which holds Numbers
            // only), the read under the key's names (`IdxKey`,
            // `IdxKeyCall`) and the own read (`IdxOwnKey`). Each reads the
            // key's value only: ToPropertyKey is ToPrimitive, the key's own
            // rule (`Cons::Implicit`, `proxy_to_primitive`), and the
            // receiver's [[Get]] runs no internal method of the key. The
            // ordinary rule treats an object key as one that may spell any
            // name and is no index, exactly as for any other object.
            | Cons::ElemUndef { .. }
            | Cons::IdxKey { .. }
            | Cons::IdxKeyCall { .. }
            | Cons::IdxOwnKey { .. } => {
                let t = self.tok(TokKind::Proxy(p));
                self.apply_inner(n, c, Tokens::Slice(&[t]), 0);
            }
            // Rule PXVAL: rules that read the Proxy as a value and run no
            // internal method of it. `LenIndex`, `LenPermuted`, `CopyLen`, `IndexHole`,
            // `IndexHoleIn` and `IndexKept` are rules of an Array exotic
            // object (10.4.2), which a Proxy is not (`is_arr`): the index
            // store into it is its [[Set]] (10.5.9), the Store arm.
            // `ArrayLenArg`: `Array(p)` holds the Proxy as its one element
            // (23.1.1.1 step 4: an argument that is no Number).
            // `NotObjectProto` (7.2.16 IsStrictlyEqual), `ObjTagProbe` (a
            // value a [[Get]] returned: an object there widens ToString, as
            // any object does), `TopIfAny`, `TopIfTop` and `ForInMeet` test
            // the value only. `ThisInst`: the run binds `this` = the Proxy;
            // the body's reads of `this` reach the Load arm (the get trap).
            Cons::LenIndex { .. }
            | Cons::RestLen { .. }
            | Cons::LenPermuted { .. }
            | Cons::CopyLen { .. }
            | Cons::IndexHole
            | Cons::IndexHoleIn { .. }
            | Cons::IndexKept
            | Cons::ArrayLenArg { .. }
            | Cons::CallableValues { .. }
            | Cons::StackOverride { .. }
            | Cons::NotObjectProto { .. }
            | Cons::NotInstance { .. }
            | Cons::MemberOf { .. }
            | Cons::ObjTagProbe { .. }
            | Cons::TopIfAny { .. }
            | Cons::TopIfTop { .. }
            | Cons::ForInMeet { .. }
            | Cons::ThisInst { .. }
            // `ProtoValues` on a prototype node that holds the Proxy: the
            // Proxy itself is that [[Prototype]] value (what a
            // [[GetPrototypeOf]] of the object holding it returns, a
            // `super` home object's included); no internal method of the
            // Proxy runs.
            | Cons::ProtoValues { .. }
            // `Object.create( p )` (20.1.2.2, OrdinaryObjectCreate 10.1.12):
            // `p` becomes the new object's [[Prototype]]; no internal method
            // of `p` runs. The operations that later reach it on the chain
            // run its traps (`proxy_chain_get`, `proxy_chain_has`, ...).
            | Cons::CreateProto { .. }
            // A prototype given to `Object.setPrototypeOf`, `__proto__` or
            // `extends` (`proto_objects`, `ProtoGiven`, `ParentGiven`): a
            // value test; the [[SetPrototypeOf]] of the receiver runs no
            // internal method of the new prototype (10.1.2.1).
            | Cons::ProtoObjects { .. }
            | Cons::ProtoGiven { .. }
            | Cons::ParentGiven { .. }
            // Rule PXDEFP: a definition under a computed key
            // (`define_computed_key`) decides per receiver; a Proxy there
            // takes the computed-key path, whose E5, value and accessors are
            // its arms above. `DefineKeyed` on a key node that holds the
            // Proxy: an object key is no constant (ToPropertyKey is its own
            // rule), the computed-key definition.
            | Cons::DefineKeyed { .. }
            | Cons::DeleteKeyed { .. }
            // ENUM-DEL: a Proxy in the watch of a global object's unknown-key
            // writes is a value there (`Cons::DeleteEnumWhen`); no internal
            // method of the Proxy runs.
            | Cons::DeleteEnumWhen { .. }
            // Rule PXSUPER: the Proxy as the home object's prototype of a
            // `super.key` (its [[GetPrototypeOf]] result: the lookup starts
            // at it, `super_lookup`), or as the `this` of one (the
            // Receiver: the lookup itself is on the home prototype).
            | Cons::SuperFrom { .. }
            // Rule PXRECV: the Proxy as the Receiver of a computed
            // `Reflect.get` (28.1.5): only the forward to the target gets
            // it (`Cons::FwdLoad`), no internal method of it runs here.
            | Cons::ReflectRecv { .. }
            | Cons::Super { .. } => {
                let t = self.tok(TokKind::Proxy(p));
                self.apply_inner(n, c, Tokens::Slice(&[t]), 0);
            }
            // Rule PXSTR: the constant folds of String and RegExp methods
            // (`StrIndex` KEY2a, `StrSubstring` KEY2b, `StrReplace` M6,
            // `ClassReplace` M9, `Captures` RT) read the operand's String
            // constants only; an object operand gives any Number or String,
            // as every object does. The operand's ToString and
            // ToIntegerOrInfinity (7.1.17, 7.1.5: ToPrimitive 7.1.1) are its
            // own rule (`coerce_operands` / `to_prim`: `Cons::Implicit`
            // ToPrimitive, `proxy_to_primitive`), and so are replace's
            // GetMethod(searchValue, @@replace) (22.1.3.19 step 2,
            // `sym_call`: the Load arm, the get trap) and a callable
            // replaceValue (step 6, `replace_value`).
            Cons::StrIndex { .. }
            | Cons::StrSubstring { .. }
            | Cons::StrAt { .. }
            | Cons::StrReplace { .. }
            | Cons::StrSplit { .. }
            | Cons::ClassReplace { .. }
            | Cons::Captures { .. }
            // A run's argument and result relays (DECISIONS 44 (b)): the
            // Proxy is a value that flows to the call's result; only the
            // markers there map families.
            | Cons::ArgInto { .. }
            | Cons::RetInto { .. }
            // Rule PXASSIGN: the Proxy as a value of a copied unnamed key
            // (`fa_s` of a copy source): the Set of it on the target is the
            // ordinary rule; no internal method of the Proxy runs.
            | Cons::JsonOwn { .. }
            | Cons::UnnamedSet { .. } => {
                let t = self.tok(TokKind::Proxy(p));
                self.apply_inner(n, c, Tokens::Slice(&[t]), 0);
            }
            // ToPrimitive (7.1.1), and ToPropertyKey's (7.1.19, hint String).
            Cons::Implicit {
                reason,
                proto: Protocol::ToPrimitive,
                region,
            } => self.shared_scope(|m| m.proxy_to_primitive(p, reason, region)),
            // The formatter showing the Proxy (`proxy_inspect_shown`).
            Cons::Implicit {
                reason,
                proto: Protocol::InspectShown(at),
                region,
            } => self.shared_scope(|m| m.proxy_inspect_shown(p, at, reason, region)),
            // SerializeJSONProperty (`proxy_json`) and the formatter on a
            // console argument (`proxy_inspect`).
            Cons::Implicit {
                reason,
                proto: proto @ (Protocol::Json | Protocol::JsonValue),
                region,
            } => self.shared_scope(|m| m.proxy_json(p, reason, proto, region)),
            Cons::Implicit {
                reason,
                proto: Protocol::Inspect(at),
                region,
            } => self.shared_scope(|m| m.proxy_inspect(p, at, reason, region)),
            // The own keys (`proxy_own_keys`).
            Cons::Implicit {
                reason,
                proto: Protocol::OwnKeys,
                ..
            } => self.proxy_own_keys(p, reason),
            // A for-in body over the Proxy (14.7.5.9
            // EnumerateObjectProperties): its keys are whatever the traps
            // return, so the body runs once with every String key
            // (`for_in_every_key`); its `p[k]` reads are [[Get]]s (the Load
            // arm), the enumeration itself `proxy_own_keys`.
            Cons::ForInKeys { ft, call, list } => {
                self.for_in_every_key(call, ft, list == crate::model::KeyList::OwnNames)
            }
            // Rule PXENUM: for-in over an object whose chain holds the Proxy
            // (14.7.5.9 EnumerateObjectProperties): the walk reaching it
            // runs its [[OwnPropertyKeys]], [[GetOwnProperty]] and
            // [[GetPrototypeOf]] (`proxy_own_keys`: the ownKeys,
            // getOwnPropertyDescriptor and getPrototypeOf traps and the walk
            // on), and the body's `of[k]` read reaching it is OrdinaryGet's
            // step 3, p.[[Get]](k, of) (`proxy_chain_get`: the get trap with
            // receiver `of`, the forward the target's own and chain).
            Cons::EnumChain { key, dst, of, .. } => {
                let r = self.reason("for-in: a Proxy on the chain of the enumerated object");
                self.proxy_own_keys(p, r);
                let recv = self.proxy_chain_recv(p);
                self.add_tok(recv, of);
                self.proxy_chain_get(p, key, dst, of, false);
            }
            // Rule PK on a Proxy (Object.getOwnPropertyNames): its own
            // keys are what its ownKeys trap (or the target's own) returns
            // (10.5.11 [[OwnPropertyKeys]]), kept to Strings (20.1.2.10):
            // any String. The traps run in the operand's own
            // `Implicit OwnKeys` (`proxy_own_keys`).
            Cons::OwnNames { dst } => {
                self.add_prim(dst, prim::STR);
            }
            // Rule PXNEWT: a Proxy as the newTarget of Reflect.construct
            // gives no class layout a foreign birth: the object made is
            // its own birth of the target's layout (`proxy_nt_inst`),
            // its prototype Get( newTarget, "prototype" ) (10.1.14).
            Cons::NewTargetHard { .. } => {}
            // Rule PXPROTO2: GetIterator (7.4.3), IteratorNext / Close /
            // Complete / Value (7.4.x) and their async twins, Node's
            // `Buffer.from(object)`, InstanceofOperator's `@@hasInstance`
            // (13.10.2) and the error message's inspection of the Proxy:
            // each key the protocol looks up or reads is a [[Get]] of the
            // Proxy (10.5.8: the get trap and the forward), a method found
            // called with `this` = the Proxy (`implicit`). A formatter
            // showing a Proxy target that is itself a Proxy enumerates it
            // (`proxy_own_keys`: the ownKeys and getOwnPropertyDescriptor
            // traps) and reads its values ([[Get]] under any key).
            Cons::Implicit {
                reason,
                proto:
                    pr @ (Protocol::Iterate
                    | Protocol::IterNext
                    | Protocol::IterResult
                    | Protocol::AsyncIterate
                    | Protocol::AsyncIterNext
                    | Protocol::AsyncIterResult
                    | Protocol::BufferFrom
                    | Protocol::HasInstance
                    | Protocol::ShallowInspect
                    | Protocol::InspectTarget(_)),
                region,
            } => {
                if matches!(pr, Protocol::InspectTarget(_)) {
                    self.proxy_own_keys(p, reason);
                }
                let t = self.tok(TokKind::Proxy(p));
                self.implicit(t, reason, pr, region);
            }
            // The `next` of an iterated value read as its own iterator (the
            // ordinary object's rule, `Cons::IterNext`): p.[[Get]]("next")
            // (10.5.8, the get trap and the forward).
            Cons::IterNext { dst } => {
                let a = self.atom("next");
                let f = self.proxy_get(p, Key::Named(a), NO_NODE);
                self.edge(f, dst);
            }
            // StructuredSerialize (HTML 2.7.3) of a Proxy: an exotic object
            // with internal slots of its own throws a DataCloneError before
            // any internal method of it runs: no trap.
            Cons::Implicit {
                proto: Protocol::Clone,
                ..
            } => {}
            // InstanceofOperator( V, p ) (13.10.2): `@@hasInstance` and, for
            // OrdinaryHasInstance, `prototype` are [[Get]]s of the Proxy
            // (`implicit`); the method is called with `V`.
            Cons::HasInstance { reason, arg } => {
                let t = self.tok(TokKind::Proxy(p));
                self.has_instance(t, reason, arg);
            }
            // The hard kinds that reach a Proxy as an operand: as the target
            // of `Proxy.revocable` / a Proxy made by name (E9: its own
            // TopSink beside, the unknown code's), a `with` object (E15:
            // HasBinding's HasProperty and `@@unscopables` [[Get]] and the
            // binding's [[Get]] / [[Set]] are rules of their own on the
            // object, `Gen` WithGet / WithSet) and a transfer-list item (B3:
            // no transferable platform object, a DataCloneError before any
            // internal method runs). A Proxy has no layout to mark.
            Cons::Hard {
                kind: Hard::E9Proxy | Hard::E15With | Hard::B3Transfer,
                ..
            } => {}
            // Rule PXESC: a ⊤ sink and a store the runtime keeps (unknown
            // code holds what reaches them: `escape`), and a reflecting
            // runtime helper (`Protocol::Any`: it may run anything on its
            // operand, as it may call a function handed to it) give the Proxy
            // to unknown code: its escape (`proxy_escape`).
            Cons::TopSink { .. } | Cons::RuntimeStore { .. } => {
                let t = self.tok(TokKind::Proxy(p));
                self.apply_inner(n, c, Tokens::Slice(&[t]), 0);
            }
            Cons::Implicit {
                reason,
                proto: Protocol::Any | Protocol::Callback | Protocol::BytesOperand,
                ..
            } => {
                let t = self.tok(TokKind::Proxy(p));
                self.escape(t, reason);
            }
            // Hard kinds no rule emits on a value node (`mark_hard` sets them
            // on a layout): E10 (OrdinaryObjectCreate sets [[Prototype]], no
            // internal method of the prototype runs), E11 (Reflect.construct
            // is `Cons::ReflectNew`), E21 (the `extends` value's `prototype`
            // [[Get]] is `Cons::NativeParent`'s) and the buffer kinds B1, B2,
            // B4 (a Proxy has no [[ArrayBufferData]]: a TypeError before any
            // internal method). A Proxy has no layout to mark.
            Cons::Hard {
                kind:
                    Hard::E10ObjectCreate
                    | Hard::E11ReflectConstruct
                    | Hard::E21NativeParent
                    | Hard::B1Exposed
                    | Hard::B2BufferResize
                    | Hard::B4Resizable,
                ..
            } => {}
            // Rule PXOWN: EnumerableOwnProperties( p, value ) (7.3.23:
            // Object.values / Object.entries): p.[[OwnPropertyKeys]]()
            // (10.5.11, the `ownKeys` trap), p.[[GetOwnProperty]]( k ) of
            // each String key (10.5.5, `getOwnPropertyDescriptor`), and
            // Get( p, k ) of each enumerable one (10.5.8, the `get` trap with
            // Receiver p, the forward the target's [[Get]]): into `dst`.
            Cons::OwnValues { dst, .. } => {
                let r = self.reason("EnumerableOwnProperties of a Proxy");
                self.proxy_own_props(p, r);
                self.proxy_get_into(p, Key::any(), NO_NODE, dst);
            }
            // Rule PXOWN: EnumerableOwnProperties( p, key ) (Object.entries'
            // keys): the same two traps; a key is a String of the `ownKeys`
            // list (CreateListFromArrayLike, read in `proxy_keys_trap`), any
            // String.
            Cons::OwnKeys { dst } => {
                let r = self.reason("EnumerableOwnProperties of a Proxy");
                self.proxy_own_props(p, r);
                self.add_prim(dst, prim::STR);
            }
            Cons::OwnDescriptor { key, fields } => self.proxy_descriptor_read(p, key, fields),
            // The merged descriptor reads the Proxy (`OwnDescriptor` above).
            Cons::OwnDescs { .. } => {
                let t = self.tok(TokKind::Proxy(p));
                self.apply_inner(n, c, Tokens::Slice(&[t]), 0);
            }
            // Rule PXOWN: CopyDataProperties( target, p, excluded ) (7.3.25:
            // `{ ...p }`, object rest; Object.assign 20.1.2.1 the same reads):
            // p.[[OwnPropertyKeys]]() (`ownKeys`), p.[[GetOwnProperty]]( k )
            // of each key (`getOwnPropertyDescriptor`) and Get( p, k ) of each
            // enumerable one (`get`, Receiver p), stored under k, a String or
            // a Symbol, on each target: a computed-key store at the copy's
            // site (a definition for a spread, a [[Set]] for Object.assign).
            // No key is surely copied.
            Cons::Spread { into, site } => {
                let r = self.reason("CopyDataProperties from a Proxy");
                self.proxy_own_props(p, r);
                if let Some(&tm) = self.lit_spread_site.get(&site) {
                    self.spread_source(tm, site, Vec::new());
                }
                if !self.proxy_made(p, ProxyOp::Copy(into, site)) {
                    let g = self.proxy_get(p, Key::any(), NO_NODE);
                    let region = self.thrown;
                    self.cons(
                        into,
                        Cons::Store {
                            key: Key::any(),
                            src: g,
                            site,
                            region,
                        },
                    );
                }
            }
            // Rule PXOWN: ObjectDefineProperties( O, p ) (20.1.2.3.1) with the
            // Proxy as the descriptors map: p.[[OwnPropertyKeys]]() (`ownKeys`),
            // p.[[GetOwnProperty]]( k ) of each key (`getOwnPropertyDescriptor`)
            // and Get( p, k ) of each enumerable one (`get`, Receiver p): the
            // descriptor objects (`descs`, which generation reads as
            // ToPropertyDescriptor does), each defined on O under k, a
            // computed key (`define_any_on`: E5 on O, the value stored under
            // any key).
            Cons::DefineAll {
                o,
                descs,
                value,
                site,
                reason,
                ..
            } => {
                self.proxy_own_props(p, reason);
                let g = self.proxy_get(p, Key::any(), NO_NODE);
                self.edge(g, descs);
                self.define_any_on(o, descs, value, site, reason);
            }
            // Rule PXOWN: Array.from( p ) (23.1.2.1): GetMethod( p, @@iterator )
            // (step 4, the `get` trap; the iteration itself is the iteration
            // rule's); a nullish method reads p as an array-like (step 5):
            // LengthOfArrayLike (Get( p, "length" ), ToLength) and Get( p, k )
            // of each index (the `get` trap, Receiver p), into `dst`.
            Cons::FromArrayLike { dst } => {
                if !self.proxy_made(p, ProxyOp::FromLike(dst)) {
                    let wk = self.atom(builtins::WK_ITERATOR);
                    let it = self.proxy_get(p, Key::Named(wk), NO_NODE);
                    let src = self.node_l("proxy-from-source");
                    let t = self.tok(TokKind::Proxy(p));
                    self.add_tok(src, t);
                    let like = self.node_l("proxy-from-array-like");
                    self.cons(
                        it,
                        Cons::Guard {
                            test: guard::NULLISH,
                            from: src,
                            dst: like,
                        },
                    );
                    let la = self.atom("length");
                    let len = self.node_l("proxy-from-length");
                    self.cons(
                        like,
                        Cons::Load {
                            key: Key::Named(la),
                            dst: len,
                            region: self.read_region(),
                        },
                    );
                    let r = self.reason("ToLength of an Array.from array-like length");
                    let region = self.thrown;
                    self.cons(
                        len,
                        Cons::Implicit {
                            reason: r,
                            proto: Protocol::ToPrimitive,
                            region,
                        },
                    );
                    let ek = self.elem_key();
                    self.cons(like, Cons::Load { key: ek, dst, region: self.read_region() });
                }
            }
            // Rule PXBIRTH: a literal's birth in a summarized body (13.2.5.5
            // / 13.2.4.1 CreateDataPropertyOrThrow on the new literal; the
            // reviver's CreateDataProperty on a parse-made object) writes its
            // own template's tokens only (`apply`): a Proxy the holder node
            // also holds is a foreign value of it. No internal method of the
            // Proxy runs: no [[DefineOwnProperty]] (10.5.6), no trap, no
            // forward, whatever the handler is.
            Cons::BirthField { .. } => {}
            // Rule PXENUMV: ENUM3's `EnumKeyAny` (`enum_key_watch`) watches
            // the values the enumerated object holds under keys no name
            // lists, for presence only (`apply`): once one is there, the
            // copy stores under some String key. A Proxy among them is a
            // value of the object. EnumerateObjectProperties (14.7.5.9) and
            // [[OwnPropertyKeys]] run on the enumerated object, never on its
            // property values: no internal method of the Proxy runs, no
            // trap, nothing escapes. A Proxy subject keeps its own rules.
            Cons::EnumKeyAny { o, src, site } => self.enum_key_any(o, src, site),
            // Rule PXTRAP: the rules whose operation runs an internal method
            // of the Proxy, each modelled by the PX trap arms (the trap read
            // off the handler and called with the spec arguments, and the
            // forward to the target), as for the rules above.
            //
            // Fulfil: Promise Resolve Functions (27.2.1.3.2 step 9)
            // Get( resolution, "then" ) is p.[[Get]]( "then", p ) (10.5.8). A
            // result no call takes fulfils the promise with the Proxy itself
            // (steps 11-12); a callable one is the adoption's own rule on the
            // value (`builtins::adopt`: `MCall` of `then`, the get trap and
            // the [[Call]] of its result with `this` = the Proxy).
            Cons::Fulfil { dst } => {
                let a = self.atom("then");
                let g = self.proxy_get(p, Key::Named(a), NO_NODE);
                let t = self.tok(TokKind::Proxy(p));
                let one = self.node_l("fulfil-token");
                self.add_tok(one, t);
                self.cons(
                    g,
                    Cons::Guard {
                        test: guard::NOT_CALLABLE,
                        from: one,
                        dst,
                    },
                );
            }
            // IterSelf: rule PX-ITER-SELF. GetIterator never steps a Proxy
            // as its own iterator. ECMA-262 7.4.3 / 7.4.2 make the record's
            // [[Iterator]] the result of Call( GetMethod( p, @@iterator ), p )
            // and read `next` off that result (7.4.2 step 3), never off the
            // Proxy; a missing or non-callable method throws a TypeError. The
            // runtime does the same (`js_get_iterator` sends a Proxy past the
            // array arm to `get_iterator_from_method` and throws when it finds
            // no method). The method's [[Get]] (the get trap and the forward)
            // and its call with `this` = p are the iteration's own model
            // (`iterate_with`), so this arm adds nothing. The array arm of a
            // record never sees a Proxy either (`array_arm_may_see`).
            Cons::IterSelf { dst } => {
                if self.px_iter_self_sabotage {
                    let t = self.tok(TokKind::Proxy(p));
                    self.add_tok(dst, t);
                }
            }
            // ProtoKey: `E.prototype.key` with E the Proxy is
            // Get( Get( E, "prototype" ), key ): p.[[Get]]( "prototype", p )
            // (10.5.8), whose values the relay reads `key` on.
            Cons::ProtoKey { key, dst } => {
                let r = self.proto_key_relay(key, dst);
                let pa = self.atom("prototype");
                self.proxy_get_into(p, Key::Named(pa), NO_NODE, r);
            }
            // DefineDesc: the Proxy is a descriptor of `defineProperties` /
            // `Object.create` (`proxy_define_desc`).
            Cons::DefineDesc {
                o,
                key,
                site,
                reason,
            } => self.proxy_define_desc(p, o, key, site, reason),
            // EnumLoad: `S[k]` in the body of `for (k in S)` with S the Proxy
            // is p.[[Get]]( k, p ) (10.5.8); the enumerable-read narrowing of
            // an ordinary subject (`enum_read_key`) is no Proxy's: its keys
            // and reads are the traps'.
            Cons::EnumLoad { key, dst } => self.proxy_get_into(p, key, NO_NODE, dst),
            // VisitHolders / VisitStop: a named-key lookup of `origin`
            // (`holder_walk`) whose chain holds the Proxy: OrdinaryGet /
            // OrdinarySet (10.1.8.1 step 3, 10.1.9.2 step 2.b) call
            // p.[[Get]]( key, origin ) / p.[[Set]]( key, V, origin ) there,
            // a call calls the value got with `this` = `origin`, a lookup
            // (B.2.2.4/5) runs the getOwnPropertyDescriptor and
            // getPrototypeOf traps: the `super` arms (`proxy_super`), whose
            // Receiver is `origin`. A Proxy has no own accessor of its own.
            Cons::VisitHolders { origin, key, act } | Cons::VisitStop { origin, key, act } => {
                self.proxy_super(p, origin, key, act)
            }
            // Accessor: the Proxy as the getter / setter of a definition.
            // Installing runs no internal method of it; a [[Get]] / [[Set]]
            // that finds it calls it (10.1.8.1 step 7, 10.1.9.2 step 7:
            // Call( getter, Receiver ), Call( setter, Receiver, « V » )): the
            // accessor group's call of a non-program function value
            // (`sub_bind`: `call_tok`, the Proxy's [[Call]], `proxy_call`:
            // the apply trap or the forward once its target is callable).
            Cons::Accessor { .. } | Cons::DefineAnyKey { .. } => {
                let function_operand = match *c {
                    Cons::DefineAnyKey { get, set, .. } => n == get || n == set,
                    _ => true,
                };
                if function_operand && !self.proxies[p as usize].callable {
                    let waiting = &mut self.proxies[p as usize].on_callable;
                    if !waiting.contains(&(n, *c)) {
                        waiting.push((n, *c));
                    }
                    self.proxy_callee_rule(p, p);
                }
                // A computed definition can already install its data or a
                // different function alternative while this Proxy waits.
                let t = self.tok(TokKind::Proxy(p));
                self.apply_inner(n, c, Tokens::Slice(&[t]), 0);
            }
            // ForInAcc (F-A path watch): a body read of the Proxy runs
            // p.[[Get]] (10.5.8): its `get` trap, the invariant check's
            // target.[[GetOwnProperty]] and, without a trap, the forward
            // target.[[Get]]( key, p ); a body store p.[[Set]] (10.5.9): its
            // `set` trap, the same check and the forward target.[[Set]]( key,
            // V, p ), whose OrdinarySet ends in p.[[GetOwnProperty]] and
            // p.[[DefineOwnProperty]] (10.1.9.2 steps 2.c-e: the
            // getOwnPropertyDescriptor and defineProperty traps). The probe
            // takes each trap value the handler holds (program code that may
            // change the path) and the accessors of the target (the same
            // rule on it: an ordinary target's, a Proxy target's traps).
            Cons::ForInAcc { key, setter, probe } => {
                let h = self.proxies[p as usize].handler;
                let traps: &[&str] = if setter {
                    &["set", "getOwnPropertyDescriptor", "defineProperty"]
                } else {
                    &["get", "getOwnPropertyDescriptor"]
                };
                for name in traps {
                    let a = self.atom(name);
                    self.cons(
                        h,
                        Cons::Load {
                            key: Key::Named(a),
                            dst: probe,
                            region: self.read_region(),
                        },
                    );
                }
                let t = self.proxies[p as usize].target;
                self.cons(t, Cons::ForInAcc { key, setter, probe });
            }
            // EnumKeyStore (ENUM3): `o[k] = src` in `for (k in S)` with S (or a
            // link of its chain, `from`) the Proxy. EnumerateObjectProperties
            // (14.7.5.9) runs its [[OwnPropertyKeys]], [[GetOwnProperty]] of
            // each key and [[GetPrototypeOf]] (the ownKeys /
            // getOwnPropertyDescriptor / getPrototypeOf traps and the walk on,
            // `proxy_own_keys`); the keys it yields are the ownKeys trap's
            // Strings: the store under any String key (`enum_key_any`).
            Cons::EnumKeyStore { o, src, site, from, .. } => {
                let (from, copy) = (from.get(), c.same_copy());
                let r = self.reason("for-in: the enumerated object is a Proxy");
                self.proxy_own_keys(p, r);
                // R-FNPROTO-NOENUM (b): in `for (k in X) X[k] = v` the
                // Proxy enumerated is the Proxy stored into
                // (`enum_pair_store`).
                let o = match from.is_none()
                    && copy.is_none()
                    && self.enum_self_sites.contains(&site)
                    && !self.enum_pair_of.contains_key(&o)
                {
                    true => {
                        let t = self.tok(TokKind::Proxy(p));
                        self.enum_pair_recv(t)
                    }
                    false => o,
                };
                match copy {
                    // FORIN-SAMEKEY: what `S[k]` reads off this Proxy (its
                    // get trap), not the read's every value.
                    Some(c) => {
                        let v = self.node_l("forin-copy-proxy-get");
                        self.proxy_get_into(p, Key::Any(c.key.shape), c.idx, v);
                        self.enum_key_any(o, v, site);
                    }
                    None => self.enum_key_any(o, src, site),
                }
            }
            // StoreKeyed / AccessorKeyed: the Proxy as the key of a for-in
            // body store or definition. ToPropertyKey( p ) (7.1.19) is
            // ToPrimitive( p, string ): its @@toPrimitive / toString /
            // valueOf get traps and calls are the key node's own
            // `Implicit ToPrimitive` rule (`Gen::to_property_key`,
            // `proxy_to_primitive`); its result is a String or Symbol the
            // program's code chose: the store / install under any key, as
            // for an object key of a computed store (`StoreIndexed`).
            Cons::StoreKeyed {
                o, src, site, region, ..
            } => {
                if self.keyed_once(n, src, 4).is_some() {
                    self.cons(
                        o,
                        Cons::Store {
                            key: Key::any(),
                            src,
                            site,
                            region,
                        },
                    );
                }
            }
            Cons::AccessorKeyed { holder, f, setter } => {
                if self.keyed_once(n, f, 5 + setter as u8).is_some() {
                    let key = self.atom(crate::STAR_KEY);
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
            // Rule PXCLASS: the rules with no PX arm of their own, each named
            // (a new rule must take a place in this match and answer
            // `Cons::proxy_operand`). `Value`: no internal method of the
            // Proxy runs, the ordinary rule decides. Rule PXESC (`Trap` with
            // no model yet, `Contract`): the operation may run any internal
            // method of the Proxy: its escape, the rule named in the reason
            // (`proxy_escape`: each trap with unknown operands, the target's
            // own escape), and the rule's result is unknown.
            Cons::AddsKeys { .. }
            | Cons::BoundCall { .. }
            | Cons::CallerValue { .. }
            | Cons::DescriptorKey { .. }
            | Cons::ClassBindingGet { .. }
            | Cons::ClassBindingSet { .. }
            | Cons::CjsPublish { .. }
            | Cons::ContractThis { .. }
            | Cons::ForInBody { .. }
            | Cons::HandOver { .. }
            | Cons::Miss { .. }
            | Cons::NativeParent { .. }
            | Cons::NativeThis { .. }
            | Cons::NewNamed { .. }
            | Cons::NotBuffer { .. }
            | Cons::NotRegExp { .. }
            | Cons::OverrideThis { .. }
            | Cons::OwnComputedKey { .. }
            | Cons::OwnGate { .. }
            | Cons::OwnOnly { .. }
            | Cons::OwnTest { .. }
            | Cons::OwnProtoKey { .. }
            | Cons::RegExpPattern { .. }
            | Cons::RequireSpec { .. }
            | Cons::ImportSpec { .. }
            | Cons::ShareBuffer { .. }
            | Cons::ConvBufferWatch { .. }
            | Cons::StoreOut { .. }
            | Cons::SuperCtor { .. }
            | Cons::SuperCtorParent { .. }
            | Cons::ThisFrom { .. }
            // R-MAP-GET-KEY: a Proxy key is compared by identity
            // (SameValueZero); no internal method of it runs.
            | Cons::MapKeyed { .. }
            | Cons::ViewedBuffer { .. } => {
                let t = self.tok(TokKind::Proxy(p));
                match c.proxy_operand() {
                    ProxyOperand::Value => self.apply_inner(n, c, Tokens::Slice(&[t]), 0),
                    ProxyOperand::Trap | ProxyOperand::Contract => {
                        let r = self.reason(&format!("Proxy operand of rule {} (no Proxy model)", c.kind_name()));
                        self.escape(t, r);
                        crate::family_reach::top_origin(self, None, std::panic::Location::caller());
                        self.apply_inner(n, c, Tokens::Slice(&[TOP]), 0);
                    }
                }
            }
        }
    }
}
