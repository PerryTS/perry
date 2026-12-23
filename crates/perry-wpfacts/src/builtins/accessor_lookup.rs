//! Annex B descriptor queries return accessor function values, without [[Get]].
use super::*;

/// The getters and setters of the realm's own accessor properties, one
/// value: each is an ordinary built-in function object that is no
/// constructor and has no realm declaration, so it is no other builtin.
/// Its fields are its own; a call of it runs `realm_accessor_call`.
const REALM_ACCESSOR: &str = "%RealmAccessor%";

/// `identity` names the realm's own accessor functions (`REALM_ACCESSOR`).
pub(crate) fn is_realm_accessor(identity: &str) -> bool {
    identity == REALM_ACCESSOR
}

/// A call of a realm accessor with receiver `r` (`None`: `this` is
/// `undefined`). Each one is a built-in function whose steps the realm
/// fixes: a getter reads internal slots of `this` (`Map`/`Set` size,
/// 24.1.3.10 / 24.2.3.9; `ArrayBuffer` byteLength 25.1.6.2; the TypedArray
/// and DataView views 23.2.3 / 25.3.4; the RegExp flag getters 22.2.6;
/// `Symbol.prototype.description` 20.4.3.2), does `this.[[GetPrototypeOf]]()`
/// (`__proto__` 20.1.3.8.1), [[Get]]s the flag keys of `this`
/// (`RegExp.prototype.flags` 22.2.6.4) or returns `this` (the @@species
/// getters, 24.1.2.2); a setter takes its one argument: `__proto__` does
/// `this.[[SetPrototypeOf]](proto)` (20.1.3.8.2), the host's lazy globals
/// define it as a data property of `this`, the legacy RegExp statics do
/// ToString of it (Annex B). A receiver of the wrong brand throws a
/// TypeError (an Error the realm makes). No step hands `this` or an argument
/// to code the realm does not name, so neither escapes: `this` is read by
/// [[Get]] under any key (whose program getters run on it), its prototype is
/// read and, with an argument, replaced (the `Object.setPrototypeOf`
/// predicate: E6 and the prototype edge), and the argument may become a data
/// property of it. No getter returns a value it reads from `this`: the
/// result is an internal-slot primitive, `this` (@@species), its prototype
/// (`__proto__`), a string (`flags`), or a host value no receiver decides
/// (the lazy global getters return a host module object): ⊤.
pub(crate) fn realm_accessor_call(m: &mut Model, r: Option<Tok>, call: CallId) {
    let n = realm_accessor_run(m, call, r.is_some(), r);
    if let (Some(n), Some(r)) = (n, r) {
        realm_accessor_recv(m, n, r, call);
    }
}

/// Rule R-GETTER-VALUE: the key a getter of the realm serves, from its realm
/// identity (`<holder>.<key>.<get>`). A getter whose declaration does not
/// name `this` ran it before (`declared_proto_getter`: its result is the
/// same for every receiver); a declaration that names `this`
/// (`returns(islot(this, ViewedArrayBuffer))`) states the result, not the
/// read's marks, so it runs as the load does (`native_getter_call`).
/// `None`: no getter.
pub(crate) fn value_getter_key(identity: &'static str) -> Option<&'static str> {
    let (_, key) = identity.strip_suffix(".<get>")?.rsplit_once('.')?;
    Some(key)
}

/// Rule R-GETTER-VALUE: the getter of the realm's own accessor `key` (realm
/// identity `identity`), obtained as a value (a property descriptor's `get`,
/// `__lookupGetter__`) and called with receiver `r` (`None`: `this` is
/// `undefined`) through `call`, `apply`, `Reflect.apply` or a bound copy. Its
/// steps are the ones a [[Get]] of `key` runs when it reaches the accessor:
/// they read internal slots of `this` (ECMA-262 23.2.3 the TypedArray
/// `buffer`, `length`, `byteLength`, `byteOffset`; 25.1.6.2 `ArrayBuffer`
/// byteLength; 24.1.3.10 `Map` size; 22.2.6 the RegExp getters; the host's
/// platform-object getters), so `%TypedArray%.prototype.buffer`'s getter
/// hands out the view's [[ViewedArrayBuffer]], which a `transfer` detaches.
/// A receiver of another brand throws a TypeError, unless the getter answers
/// from `this` alone (`RegExp.prototype.flags`, `@@toStringTag`, @@species).
/// So:
/// - a receiver whose read of `key` reaches this very getter (the realm
///   holder of its kind declares it: `realm_getter`) gets the realm's read of
///   `key` on it (`tok_load`) and the [[Get]] of `key` from it (`Cons::Load`,
///   the read `r.key` does), with that read's effects (a view's `buffer`
///   exposes the buffer, B1, and yields the [[ViewedArrayBuffer]] its
///   construction stored). The union is a superset where the receiver
///   shadows `key` (an own `buffer` needs a definition: E5, HARD);
/// - any other receiver, or none, runs the getter's declaration when it
///   names `this` (`declared_receiver_method`: a receiver without the slots
///   it reads gets nothing, the realm throws), else the steps of a realm
///   accessor on it (`realm_accessor_call`): `this` read under any key, its
///   prototype, itself, an unknown result.
pub(crate) fn native_getter_call(
    m: &mut Model,
    identity: &'static str,
    key: &'static str,
    r: Option<Tok>,
    call: CallId,
) {
    if let Some(r) = r
        && getter_reaches(m, r, identity, key)
    {
        let a = m.atom(&key.replace("@@", WK_PREFIX));
        let ret = m.calls[call as usize].ret;
        tok_load(m, r, Key::Named(a), ret);
        let this = m.node_l("getter-value-this");
        m.add_tok(this, r);
        m.cons(
            this,
            Cons::Load {
                key: Key::Named(a),
                dst: ret,
                region: m.thrown,
            },
        );
        return;
    }
    // A getter whose declaration names `this` runs it on the receiver: a
    // receiver without its slots throws there (the realm's TypeError).
    if let Some(e) = super::effects::declared_receiver_method(identity) {
        match r {
            Some(r) => super::effects::run_native(m, e, r, call),
            None => super::effects::run_function(m, e, call),
        }
        return;
    }
    realm_accessor_call(m, r, call);
}

/// Rule R-GETTER-VALUE for a read that finds the realm's accessor `a` from
/// builtin holder `holder` (its own or inherited realm declaration) with
/// Receiver `r` (`Reflect.get(holder, a, r)`, `super.a`): the getter runs on
/// `r`. A receiver whose own read of `a` reaches the same getter gets that
/// read (`tok_load` and the [[Get]] from it, as `native_getter_call`); any
/// other receiver an unknown result (a receiver of another brand throws).
pub(crate) fn realm_getter_on(m: &mut Model, holder: Tok, r: Tok, a: Atom, dst: NodeId) {
    let name = m.atoms[a as usize].replace(WK_PREFIX, "@@");
    let Some(identity) = holder_getter(m, holder, &name) else {
        return;
    };
    let Some(key) = value_getter_key(identity) else {
        return;
    };
    if r != TOP && getter_reaches(m, r, identity, key) {
        tok_load(m, r, Key::Named(a), dst);
        let this = m.node_l("getter-receiver-this");
        m.add_tok(this, r);
        m.cons(
            this,
            Cons::Load {
                key: Key::Named(a),
                dst,
                region: m.thrown,
            },
        );
        return;
    }
    m.add_prim(dst, prim::ALL);
    m.add_top(dst, |_| {
        "result of a realm getter on another receiver".into()
    });
}

/// The getter of accessor `name` the realm declares on builtin holder
/// `holder` itself: its own shape, else for `X.prototype`
/// (`TokKind::NativeProto`, which carries no shape) the declaration of
/// `X.prototype` (`%TypedArray%.prototype`'s `buffer`, the holder
/// `Reflect.get(proto, k, r)` and `super.k` start at or walk to).
fn holder_getter(m: &Model, holder: Tok, name: &str) -> Option<&'static str> {
    if let Some(p) = m.native_property(holder, name) {
        return p.get;
    }
    let TokKind::NativeProto(proto, _) = &m.toks[holder as usize] else {
        return None;
    };
    let h = m.declarations.named(&format!("{proto}.prototype"), m)?;
    m.declarations.property(h, name, m)?.get
}

/// Whether a [[Get]] of `key` on builtin object `r` runs the realm getter
/// `identity`: the realm holder of `r`'s kind declares that getter.
fn getter_reaches(m: &Model, r: Tok, identity: &str, key: &str) -> bool {
    let TokKind::Obj(tm, _) = m.toks[r as usize] else {
        return false;
    };
    let TmplKind::BObj { what, .. } = m.tmpls[tm as usize].kind else {
        return false;
    };
    super::intrinsic::member_native::realm_getter(m, members::bobj_family(what), Some(what), key)
        == Some(identity)
}

/// Receiver `r` of a realm accessor's run at `call` whose `this` node is
/// `n` (`realm_accessor_run`): `this` is read, its prototype read and
/// replaced, and @@species returns it.
pub(crate) fn realm_accessor_recv(m: &mut Model, n: NodeId, r: Tok, call: CallId) {
    let ret = m.calls[call as usize].ret;
    m.add_tok(n, r);
    m.add_tok(ret, r);
}

/// The steps of a realm accessor's call (`realm_accessor_call`), with its
/// `this` node when the call has a receiver (`this`). No step branches on
/// which receiver: every receiver of the call can share one `this` node
/// (rule FB-ONE-RUN, `Model::fb_one_run`, which passes no `recv`).
pub(crate) fn realm_accessor_run(
    m: &mut Model,
    call: CallId,
    this: bool,
    recv: Option<Tok>,
) -> Option<NodeId> {
    let c = m.calls[call as usize].clone();
    m.add_prim(c.ret, prim::ALL);
    m.add_top(c.ret, |_| "result of a realm accessor: a host value".into());
    let has_arg = !c.args.is_empty() || !c.spread.is_empty();
    let v = m.node_l("realm-accessor-arg");
    if let Some(&a) = c.arg(0) {
        m.edge(a, v);
    }
    for &s in &c.spread {
        let key = m.elem_key();
        m.cons(
            s,
            Cons::Load {
                key,
                dst: v,
                region: m.thrown,
            },
        );
    }
    if has_arg {
        let reason = m.reason("ToString of a realm setter argument");
        m.cons(
            v,
            Cons::Implicit {
                reason,
                proto: Protocol::ToPrimitive,
                region: m.thrown,
            },
        );
    }
    if !this {
        return None;
    }
    let n = m.node_l("realm-accessor-this");
    // `RegExp.prototype.flags` [[Get]]s the flag keys of `this` (program
    // getters run on it) and only applies ToBoolean to them (22.2.6.4): the
    // values reach no result.
    // The read meets a `__proto__` getter again (any key may name it), whose
    // call reads again: the repeat names the same `this` node and receiver,
    // and its result reaches nothing.
    // A call whose `this` is a token (no node) is keyed by that token.
    let this_node = match c.this {
        ThisArg::Node(t) => Some(t),
        _ => None,
    };
    let recv = recv.or(match c.this {
        ThisArg::Tok(t) => Some(t),
        _ => None,
    });
    if m.realm_accessor_done.insert((None, this_node, recv)) {
        let got = m.node_l("realm-accessor-get");
        m.cons(
            n,
            Cons::Load {
                key: Key::any(),
                dst: got,
                region: m.thrown,
            },
        );
    }
    m.cons(n, Cons::ProtoOf { dst: c.ret });
    m.add_prim(c.ret, prim::NULL);
    if has_arg {
        // The data-property store below meets this setter again (any key may
        // name `__proto__`), passing its source as the argument. A lone
        // argument is stored as the node it is, so the second round names the
        // same (argument, `this` node, receiver) and ends here instead of
        // minting a call and a store without end.
        let src = match (c.arg(0), c.spread.is_empty()) {
            (Some(&a), true) => {
                if !m.realm_accessor_done.insert((Some(a), this_node, recv)) {
                    return Some(n);
                }
                a
            }
            _ => v,
        };
        let reason = m.reason("E6 __proto__ setter");
        m.cons(
            n,
            Cons::Hard {
                kind: Hard::E6SetPrototypeOf,
                reason,
            },
        );
        m.cons(n, Cons::ProtoFrom { src });
        let site = m.anon_post_site("realm accessor setter (data property)");
        m.cons(
            n,
            Cons::Store {
                key: Key::any(),
                src,
                site,
                region: m.thrown,
            },
        );
    }
    Some(n)
}

/// B.2.2.4/5 with a primitive `this` (ECMA-262 7.1.18 ToObject): the
/// wrapper's own properties are data properties (a String's indices and
/// `length`, 10.4.3) or none, so no own descriptor answers with an
/// accessor; the walk starts at the prototype of the primitive's kind,
/// whose chain the realm declares (`members::wrapper_protos`).
pub(crate) fn annexb_lookup_prim(m: &mut Model, p: u16, call: CallId, setter: bool) {
    for (bit, name) in [
        (prim::STR, "String"),
        (prim::NUM, "Number"),
        (prim::BOOL, "Boolean"),
        (prim::SYMBOL, "Symbol"),
        (prim::BIGINT, "BigInt"),
    ] {
        if p & bit != 0 {
            let t = native_proto(m, name);
            annexb_lookup(m, Some(t), call, setter);
        }
    }
}

/// The same transfer serves intrinsic dispatch and the direct runtime lowering.
/// `None` is a primitive wrapper: its native descriptors are not represented by
/// program accessor records, so its result remains conservative.
pub(crate) fn annexb_lookup(m: &mut Model, origin: Option<Tok>, call: CallId, setter: bool) {
    let c = m.calls[call as usize].clone();
    let reason = m.reason("ToPropertyKey");
    for &key in c.args.iter().take(1) {
        m.cons(
            key,
            Cons::Implicit {
                reason,
                proto: Protocol::ToPrimitive,
                region: m.thrown,
            },
        );
    }
    for &spread in &c.spread {
        let keys = m.spread_elems_of(spread);
        m.cons(
            keys,
            Cons::Implicit {
                reason,
                proto: Protocol::ToPrimitive,
                region: m.thrown,
            },
        );
    }
    m.add_prim(c.ret, prim::UNDEF);
    let key = if c.spread.is_empty() {
        match m.call_lit.get(&call).copied() {
            Some(a) => Key::Named(a),
            None if c.args.is_empty() => Key::Named(m.atom("undefined")),
            None => Key::any(),
        }
    } else {
        Key::any()
    };
    let Some(origin) = origin else {
        m.add_top(c.ret, |_| {
            "accessor descriptor on a primitive wrapper".into()
        });
        return;
    };
    if origin == TOP || (m.is_marker(origin) && !m.virt_protos.contains_key(&origin)) {
        m.implicit(origin, reason, Protocol::Callback, m.thrown);
        m.add_top(c.ret, |_| {
            "accessor descriptor on an unknown receiver".into()
        });
        return;
    }
    // B.2.2.4/5 on a Proxy: its getOwnPropertyDescriptor and getPrototypeOf
    // traps are the loop's [[GetOwnProperty]] and [[GetPrototypeOf]].
    if let TokKind::Proxy(p) = m.toks[origin as usize] {
        m.proxy_annexb_lookup(p, key, call, c.ret, setter);
        return;
    }
    // B.2.2.4/5: an own accessor of a holder on the chain answers its
    // [[Get]]/[[Set]], a data property or the end of the chain `undefined`.
    // The realm's own accessors answer only from the intrinsic holders the
    // walk passes (`lookup_native_descriptor`): those on `origin`'s chain.
    let act = ChainAct::Lookup { dst: c.ret, setter };
    m.accessor_walk(origin, origin, key, act);
    m.builtin_field_use(origin, key, act);
}

/// Native member descriptions do not distinguish data from accessor descriptors.
/// A described member can therefore return an unknown function; its value and
/// unrelated member functions are never read or invoked by a descriptor query.
pub(crate) fn lookup_own_native_descriptor(
    m: &mut Model,
    holder: Tok,
    key: Key,
    dst: NodeId,
    setter: bool,
) {
    use perry_hir::realm_manifest::RealmOwnValue;
    if super::global_object(m, holder) && crate::host::current().is_some() {
        m.add_top(dst, |_| "own accessor of a provider global".into());
        return;
    }
    if let Some(entry) = loads::descriptor_prototype(m, holder) {
        for p in entry.own {
            let RealmOwnValue::Accessor { get, set } = p.value else {
                continue;
            };
            if loads::descriptor_key_matches(m, key, p) {
                if let Some(identity) = if setter { set } else { get } {
                    let f = m.tok(TokKind::BuiltinFn(Native::Member {
                        identity,
                        holder: None,
                    }));
                    m.add_tok(dst, f);
                }
            }
        }
        let part = if setter {
            DescriptorPart::Setter
        } else {
            DescriptorPart::Getter
        };
        return super::native_protocol::observe_descriptor_writes(m, holder, key, dst, part);
    }
    let own = match m.toks[holder as usize] {
        _ if super::global_object(m, holder) => members::realm_entry("%Global%").map(|e| e.own),
        TokKind::Builtin(ns) => members::realm_declared_own(ns),
        TokKind::BuiltinFn(Native::Member { identity, .. }) => {
            members::realm_entry(identity).map(|e| e.own)
        }
        _ => None,
    };
    let Some(own) = own else {
        return lookup_native_descriptor(m, holder, holder, key, dst, setter);
    };
    for p in own {
        if let RealmOwnValue::Accessor { get, set } = p.value {
            let name = match (p.symbol, p.key.strip_prefix("@@")) {
                (true, Some(wk)) => format!("{WK_PREFIX}{wk}"),
                _ => p.key.to_owned(),
            };
            if m.key_may_name_str(key, &name) && (if setter { set } else { get }).is_some() {
                realm_accessor_into(m, dst);
                break;
            }
        }
    }
    lookup_accessor_writes(m, holder, key, dst, setter);
}

fn lookup_accessor_writes(m: &mut Model, holder: Tok, key: Key, dst: NodeId, setter: bool) {
    let (a, miss, unknown) = match key {
        Key::Named(a) => {
            let unknown = native_accessor_written(m, holder, a);
            if !unknown {
                native_accessor_known(m, holder, a, dst, setter);
            }
            (a, NativeMiss::Lookup(dst, setter), unknown)
        }
        Key::Any(shape) => {
            let star = m.atom(crate::STAR_KEY);
            let unknown =
                super::native_protocol::shaped_accessor_writes(m, holder, star, shape, dst, setter);
            (star, NativeMiss::ShapedLookup(dst, setter, shape), unknown)
        }
    };
    if unknown {
        m.add_top(dst, |_| {
            "accessor descriptor of a written intrinsic key".into()
        });
    } else {
        m.native_missing.push((holder, a, miss));
    }
}

pub(crate) fn lookup_native_descriptor(
    m: &mut Model,
    origin: Tok,
    holder: Tok,
    key: Key,
    dst: NodeId,
    setter: bool,
) {
    let holder = super::chain_link(m, origin, holder);
    let Key::Named(a) = key else {
        native_accessor_any(m, origin, holder, key, dst, setter);
        return;
    };
    let name = m.atoms[a as usize].clone();
    let family = match m.toks[holder as usize] {
        TokKind::ObjectProto => Some(seed_family(m, origin).unwrap_or(Family::Object)),
        // The one object that holds the own fields of every builtin function
        // (`Shared::BuiltinFn`): its answer is the join over them. A builtin
        // function's own properties are the data properties `length`,
        // `name` and `prototype` (10.3 CreateBuiltinFunction) and the
        // accessors the realm declares on it (`get [Symbol.species]`, the
        // host constructors' statics: `members::realm_fn_own_accessor`);
        // its chain is `Function.prototype`'s (`Family::Function`: the
        // `caller`/`arguments` accessors, then `Object.prototype`).
        TokKind::BuiltinFn(Native::Any) => {
            if members::realm_fn_own_accessor(Some(&name)) {
                realm_accessor_into(m, dst);
            }
            Some(Family::Function)
        }
        TokKind::BuiltinFn(_) => Some(Family::Function),
        TokKind::Builtin(ns) => {
            if members::ns_member(ns, &name) != Some(None) || native_accessor_written(m, holder, a)
            {
                // An accessor of the namespace's realm entry: what calling it
                // reaches is under that entry's root (R-TOP-HOLDS).
                let bound = crate::family_reach::tok_bound(m, holder);
                m.add_top_bounded(dst, bound, |_| {
                    "unrepresented native accessor descriptor".into()
                });
            } else {
                native_accessor_known(m, holder, a, dst, setter);
                m.native_missing
                    .push((holder, a, NativeMiss::Lookup(dst, setter)));
            }
            None
        }
        TokKind::NativeProto(_, ns) => ns
            .and_then(loads::proto_family)
            .map(|(f, _, _)| f)
            .or(Some(Family::Opaque)),
        _ => return,
    };
    if let Some(family) = family {
        // A described family declares its members' kinds: a function member
        // and object-valued members (including `constructor`) are data
        // properties (B.2.2.4: the query answers
        // `undefined`); `__proto__` (20.1.3.8) and a primitive member may be
        // one of the realm's own accessors. A family without a member table
        // (Box, Wrapper, Opaque) may hold any accessor.
        let unknown = match members::member(family, &name) {
            None => false,
            // A family without a member table whose prototype the realm
            // declares (`realm_proto_shape`): that declaration names the
            // prototype's own accessors; past it, `Object.prototype`'s.
            Some(_) if !members::described(family) => {
                match realm_proto_shape(m, origin, holder, family) {
                    None => true,
                    Some(s) => match m.declarations.property(s, &name, m) {
                        Some(p) if p.get.is_some() || p.set.is_some() => {
                            realm_accessor_into(m, dst);
                            false
                        }
                        Some(_) => false,
                        None => {
                            if matches!(
                                members::member(Family::Object, &name),
                                Some(members::Mem::Proto | members::Mem::Prim(_))
                            ) {
                                realm_accessor_into(m, dst);
                            }
                            false
                        }
                    },
                }
            }
            Some(members::Mem::Proto | members::Mem::Prim(_)) => {
                realm_accessor_into(m, dst);
                false
            }
            Some(members::Mem::Fn | members::Mem::Ctor | members::Mem::NullRecord(_)) => false,
        };
        if unknown || !intrinsic_unwritten(m, family, None, a, NativeMiss::Lookup(dst, setter)) {
            m.add_top(dst, |_| "unrepresented native accessor descriptor".into());
        }
    }
}

/// The realm shape of the prototype that `holder`, on the chain of `origin`,
/// stands for when its family (`family`) has no member table: a builtin
/// prototype of a described kind (`loads::proto_family`), or the collapsed
/// `ObjectProto` on the chain of a builtin object of kind `what`
/// (`seed_family`). `None`: the realm declares no such prototype.
fn realm_proto_shape(m: &Model, origin: Tok, holder: Tok, family: Family) -> Option<usize> {
    let what = match m.toks[holder as usize] {
        TokKind::ObjectProto => match m.toks[origin as usize] {
            TokKind::Obj(tm, _) => match m.tmpls[tm as usize].kind {
                TmplKind::BObj { what, .. } => Some(what),
                _ => None,
            },
            _ => None,
        },
        TokKind::NativeProto(_, ns) => ns.and_then(loads::proto_family).and_then(|(_, w, _)| w),
        _ => None,
    }?;
    super::intrinsic::member_native::realm_holder(m, family, Some(what))
}

/// The realm's own accessor functions (`REALM_ACCESSOR`), into `dst`.
fn realm_accessor_into(m: &mut Model, dst: NodeId) {
    let f = m.tok(TokKind::BuiltinFn(Native::Member {
        identity: REALM_ACCESSOR,
        holder: None,
    }));
    m.add_tok(dst, f);
}

/// A descriptor query under a key that may name any property, on an
/// intrinsic holder of the chain: program accessors installed on a modeled
/// holder come from the walk itself (`accessor_hit`); the realm's own
/// accessors are the realm's (`annexb_lookup`), not the holder's. Only a
/// write the model does not place on the holder (through ⊤, or onto it under
/// any key) may have installed a program function: that write answers ⊤,
/// now or when it arrives (`NativeMiss::Lookup`).
fn native_accessor_any(
    m: &mut Model,
    origin: Tok,
    holder: Tok,
    key: Key,
    dst: NodeId,
    setter: bool,
) {
    // The realm's own accessors on this holder: those its declaration may
    // hold under a key of unknown string. `__proto__`, the own accessor of
    // `Object.prototype` (20.1.3.8, B.2.2.1), whose get and set are realm
    // accessors, is named only by a key that spells it as one of its known
    // strings: a computed key of unknown string never names the `__proto__`
    // accessor (DECISIONS 217, `Model::proto_link`); a
    // primitive member may be an accessor (`Map.prototype.size`); a family
    // without a member table or a namespace may hold any.
    // The shared field object of the builtin functions (`Shared::BuiltinFn`)
    // answers as every builtin function does: `Family::Function` has
    // primitive members, so the realm accessors join below, and they are
    // the values of the accessors the realm declares on builtin functions
    // (`members::realm_fn_own_accessor`).
    let family = match m.toks[holder as usize] {
        TokKind::ObjectProto => Some(seed_family(m, origin).unwrap_or(Family::Object)),
        TokKind::BuiltinFn(_) => Some(Family::Function),
        TokKind::NativeProto(ref n, ..) => Some(
            ns_by_name(n)
                .and_then(loads::proto_family)
                .map(|(f, _, _)| f)
                .unwrap_or(Family::Opaque),
        ),
        TokKind::Builtin(_) => None,
        _ => return,
    };
    let object_proto = matches!(m.toks[holder as usize], TokKind::ObjectProto);
    // One builtin function the realm declares (`console.log`), or a host
    // object it declares with every own property (`console` itself): its own
    // accessors are those its declaration lists, not the members of its
    // chain, which an own lookup never reaches.
    let declared = match m.toks[holder as usize] {
        TokKind::BuiltinFn(Native::Member { identity, .. }) => {
            members::realm_entry_own_accessor(identity)
        }
        TokKind::Builtin(ns) => members::realm_declared_own_accessor(ns),
        _ => None,
    };
    let realm = match declared {
        Some(own) => own,
        None => {
            (object_proto && m.key_names_known_str(key, "__proto__"))
                || family.is_none_or(|f| members::any_member(f).1 != 0)
        }
    };
    if realm {
        realm_accessor_into(m, dst);
    }
    let star = m.atom(crate::STAR_KEY);
    if native_accessor_written(m, holder, star) {
        m.add_top(dst, |_| {
            "accessor descriptor of a written intrinsic key".into()
        });
        return;
    }
    native_accessor_known(m, holder, star, dst, setter);
    m.native_missing
        .push((holder, star, NativeMiss::Lookup(dst, setter)));
}
