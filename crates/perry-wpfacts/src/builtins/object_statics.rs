//! VALUE-CALL-MODELS: the steps of `Object.create` (ECMA-262 20.1.2.2),
//! `defineProperties` (20.1.2.3), `defineProperty` (20.1.2.4),
//! `fromEntries` (20.1.2.7), `getOwnPropertyDescriptor(s)` (20.1.2.9,
//! 20.1.2.10), `groupBy` (20.1.2.13) and `setPrototypeOf` (20.1.2.23,
//! 28.1.13) on argument NODES. The direct call (`gen_rest`) and a call of the
//! builtin as a VALUE (`ns_method_inner`) both use them: a value call runs
//! the same steps, it is not unknown code. A value call's key and descriptor
//! are nodes, so it takes the direct call's form for a computed key and a
//! descriptor that is not a literal written in place. A missing argument is
//! `undefined`; a step that throws on it (ToObject, ToPropertyDescriptor,
//! GetIterator of undefined) adds no value.

use super::collections::{cb_call, iterate};
use super::*;

/// E10: `p` is the [[Prototype]] of the object `t` (OrdinaryObjectCreate).
pub(crate) fn create_proto(m: &mut Model, p: NodeId, t: Tok, reason: u32) {
    m.cons(p, Cons::CreateProto { reason });
    let pn = m.proto_node(t);
    m.edge(p, pn);
}

/// E6: `pn` becomes the [[Prototype]] of what `on` holds.
pub(crate) fn set_prototype_of(m: &mut Model, on: NodeId, pn: NodeId, reason: u32) {
    m.cons(
        on,
        Cons::Hard {
            kind: Hard::E6SetPrototypeOf,
            reason,
        },
    );
    m.cons(on, Cons::ProtoFrom { src: pn });
}

/// What ToPropertyDescriptor (ECMA-262 6.2.6.5) does to `desc` for each
/// field (`DESCRIPTOR_KEYS`): HasProperty(Obj, field) (on a Proxy its `has`
/// trap, 10.5.7; on an ordinary object the chain, `Cons::HasProp`), then,
/// when present, a [[Get]] of it (a getter or a `get` trap runs). Returns
/// the nodes of `value`, `get` and `set`. `node` makes a load's destination.
pub(crate) fn descriptor_reads(
    m: &mut Model,
    desc: NodeId,
    node: impl FnMut(&mut Model) -> NodeId,
) -> [NodeId; 3] {
    let [value, get, set, _] = descriptor_fields(m, desc, node);
    [value, get, set]
}

/// `descriptor_reads`, and the node of `enumerable`.
pub(crate) fn descriptor_fields(
    m: &mut Model,
    desc: NodeId,
    mut node: impl FnMut(&mut Model) -> NodeId,
) -> [NodeId; 4] {
    let mut used = [desc; 4];
    for name in DESCRIPTOR_KEYS {
        let a = m.atom(name);
        let v = node(m);
        m.cons(
            desc,
            Cons::HasProp {
                key: Key::Named(a),
                idx: NO_NODE,
                dst: NO_NODE,
            },
        );
        m.cons(
            desc,
            Cons::Load {
                key: Key::Named(a),
                dst: v,
                region: m.thrown,
            },
        );
        match name {
            "value" => used[0] = v,
            "get" => used[1] = v,
            "set" => used[2] = v,
            "enumerable" => used[3] = v,
            _ => {}
        }
    }
    used
}

/// Rule CREATE-EXACT: the chain of an `Object.create(p)` object starts at
/// what `p` holds only (OrdinaryObjectCreate(p), ECMA-262 20.1.2.2, 10.1.12),
/// so `Object.create(null)` has no `Object.prototype` member
/// (`Model::proto_node`). `PERRY_FACTS_CREATE_EXACT=0`: off.
pub(crate) fn create_exact_rule() -> bool {
    crate::provenance::env("PERRY_FACTS_CREATE_EXACT").as_deref() != Some("0")
}

/// Rule CREATE-PROPS: `Object.create(O, Properties)` with `Properties`
/// defines them as `Object.defineProperties(obj, Properties)` does (ECMA-262
/// 20.1.2.2 step 3, ObjectDefineProperties 20.1.2.3.1): a literal map of
/// exactly known keys defines each key by its descriptor, a named
/// definition, not one under a computed key. `PERRY_FACTS_CREATEPROPS=0`:
/// off (every property under a computed key, as before).
/// Rule U8-OWN: a computed-key DefineOwnProperty / CreateDataProperty
/// records its key and value as an own computed key of the object
/// (`Cons::OwnComputedKey`), and spread / props copies carry them
/// (`Model::own_copy_into`). `PERRY_FACTS_U8OWN=0`: off (sabotage arm).
pub(crate) fn u8own_rule() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_U8OWN").as_deref() != Ok("0"))
}

pub(crate) fn create_props_rule() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_CREATEPROPS").as_deref() != Ok("0"))
}

/// `defineProperties(on, pn)`: each own value of the map is a descriptor
/// (`descs`, read as `reads`), defined under a computed key.
pub(crate) fn define_all(
    m: &mut Model,
    on: NodeId,
    pn: NodeId,
    descs: NodeId,
    reads: [NodeId; 3],
    site: SiteId,
    reason: u32,
) {
    let [value, dget, dset] = reads;
    let star = m.atom(crate::STAR_KEY);
    for (f, setter) in [(dget, false), (dset, true)] {
        m.cons(
            f,
            Cons::Accessor {
                holder: on,
                key: star,
                setter,
            },
        );
    }
    // Rule U8-OWN: what a Get of a key the map defines returns.
    let got = m.node_l("defineProperties own value");
    m.own(got);
    m.edge(value, got);
    // An accessor descriptor's getter runs when a copy of `on` Gets the key,
    // with `this` = the copied object (`Cons::OwnComputedKey`).
    let this = m.node_l("defineProperties own getter this");
    m.own(this);
    if u8own_rule() {
        let callee = m.node_l("defineProperties own getter callee");
        m.own(callee);
        m.getter_ret(dget, this, got, callee);
    }
    m.cons(
        pn,
        Cons::DefineAll {
            o: on,
            descs,
            value,
            site,
            reason,
            got,
            this,
        },
    );
}

/// FromPropertyDescriptor returns the own data value or the accessor
/// functions. A singular query observes its evaluated key as it grows.
pub(crate) fn own_descriptor(m: &mut Model, o: NodeId, key: NodeId, fields: [NodeId; 3], t: Tok) {
    for (name, writer) in ["value", "get", "set"].into_iter().zip(fields) {
        let a = m.atom(name);
        let f = m.field(t, a);
        m.add_prim(f, prim::UNDEF);
        m.edge(writer, f);
    }
    if key == NO_NODE {
        m.cons(o, Cons::OwnDescriptor { key: None, fields });
    } else {
        m.cons(key, Cons::DescriptorKey { object: o, fields });
    }
    for name in ["writable", "enumerable", "configurable"] {
        let a = m.atom(name);
        let f = m.field(t, a);
        m.add_prim(f, prim::BOOL);
    }
}

/// `fromEntries` (20.1.2.7, 24.1.1.2 AddEntriesFromIterable): each entry
/// `it` is read as Get(entry, "0") (the key, ToPropertyKey) and Get(entry,
/// "1") (`inner`, the value); CreateDataPropertyOrThrow (7.3.5) makes the
/// value an own enumerable property of the object `t` under that key. The
/// values are what `t` holds under its keys (its any-key field, the box
/// model of `t`); a key is no value of `t`.
pub(crate) fn from_entries(m: &mut Model, it: NodeId, inner: NodeId, t: Tok) {
    let one = Key::Named(m.atom("1"));
    m.cons(
        it,
        Cons::Load {
            key: one,
            dst: inner,
            region: m.thrown,
        },
    );
    let fa = m.field_any(t);
    m.edge(inner, fa);
    // U8: the entry key Get(entry, "0") is an own key of `t` (it may be
    // "__proto__"): an `Object.assign` of `t` Sets it (`Cons::OwnComputedKey`).
    let zero = Key::Named(m.atom("0"));
    let k = m.node_l("fromEntries key");
    m.cons(
        it,
        Cons::Load {
            key: zero,
            dst: k,
            region: m.thrown,
        },
    );
    // 20.1.2.7 (CreateDataPropertyOrThrow of ToPropertyKey(k), 7.1.19): an
    // object key's `@@toPrimitive`, `toString` or `valueOf` runs.
    super::collections::to_prim(m, k, "fromEntries key ToPropertyKey");
    let o = m.node_l("fromEntries object");
    m.add_tok(o, t);
    m.cons(
        o,
        Cons::OwnComputedKey {
            key: k,
            val: inner,
            this: NO_NODE,
        },
    );
}

/// `groupBy`: the key `k` the callback returned (ToPropertyKey) and the
/// group arrays `group` are the values of the result `t`.
pub(crate) fn group_by(m: &mut Model, k: NodeId, group: NodeId, t: Tok) {
    let why = m.reason("groupBy key");
    m.cons(
        k,
        Cons::Implicit {
            reason: why,
            proto: Protocol::ToPrimitive,
            region: m.thrown,
        },
    );
    let fa = m.field_any(t);
    m.edge(group, fa);
    m.edge(k, fa);
}

#[track_caller]
pub(super) fn node(m: &mut Model, call: CallId, what: &'static str) -> NodeId {
    let n = m.node_l(what);
    m.set_native_frame(n, m.call_run(call));
    n
}

#[track_caller]
fn arg(m: &mut Model, call: CallId, i: usize) -> Option<NodeId> {
    m.builtin_arg_at(call, i)
}

/// `arg`, or undefined for a call without that argument.
#[track_caller]
pub(super) fn arg_or_undef(m: &mut Model, call: CallId, i: usize) -> NodeId {
    if let Some(a) = arg(m, call, i) {
        return a;
    }
    let n = node(m, call, "undefined-arg");
    m.add_prim(n, prim::UNDEF);
    n
}

/// The `Object.create` object born at `call`'s source site.
fn site_obj_create(m: &mut Model, call: CallId) -> Tok {
    let site = m.calls[call as usize].site;
    let key = (site, "Object.create", false, None);
    let tm = match m.site_tmpls.get(&key) {
        Some(&t) => m.tmpl_of(t).expect("site template"),
        None => {
            let tm = m.tmpls.len() as TmplId;
            m.tmpls.push(Template {
                kind: TmplKind::ObjCreate {
                    module: u32::MAX,
                    site: site as SiteId,
                },
                display: format!("Object.create@call{site}"),
                birth_keys: vec![],
                definite: vec![],
                declared: Vec::new(),
                reserved: Vec::new(),
                inert_definite: Vec::new(),
                inert_reads: Vec::new(),
                parent: None,
                ctor: None,
                native_parent: None,
                accessor_keys: vec![],
                has_computed_members: true,
                named_writes: false,
                field_init: None,
                proto_members: vec![],
                parent_value: None,
                parent_links: Vec::new(),
                null_proto: false,
                chain_miss: false,
                chain_miss_open: false,
                species: None,
                per_evaluation: false,
                static_methods: Vec::new(),
            });
            let t = m.tok(TokKind::Obj(tm, NO_CTX));
            m.site_tmpls.insert(key, t);
            tm
        }
    };
    let ctx = m.birth_ctx(call);
    m.site_tok(tm, ctx)
}

/// `defineProperty(o, key, desc)` with a computed key and a descriptor that
/// is not a literal written in place (`Gen::define_property` with no key,
/// not an accessor literal): E5 on the target, the descriptor's value a
/// post-construction write under any key, its get / set accessors of the
/// target under any key.
fn define_computed(m: &mut Model, call: CallId, o: NodeId, desc: NodeId, r: u32) {
    let star = m.atom(crate::STAR_KEY);
    m.define_on.insert((o, star, true));
    m.cons(
        o,
        Cons::Hard {
            kind: Hard::E5DefineProperty,
            reason: r,
        },
    );
    let [v, dget, dset] = descriptor_reads(m, desc, |m| node(m, call, "b-desc"));
    let site = m.anon_post_site("defineProperty (value call)");
    m.cons(
        o,
        Cons::Store {
            key: Key::any(),
            src: v,
            site,
            region: m.thrown,
        },
    );
    for (f, setter) in [(dget, false), (dset, true)] {
        m.cons(
            f,
            Cons::Accessor {
                holder: o,
                key: star,
                setter,
            },
        );
    }
}

/// `defineProperty(o, k, desc)` called as a value (lowering keeps a dynamic
/// call where `Object` may have been replaced; this call is the intrinsic
/// one): the direct call's steps (ECMA-262 20.1.2.4), decided as the key
/// grows (`Cons::DefineAnyKey` with `desc`, `Model::define_computed_key`).
/// A key of finitely many String constants defines each of them by name,
/// as `Expr::ObjectDefineProperty` with a constant key does
/// (`Cons::DefineDesc`); any other key takes the computed-key path
/// (`define_any_old`), as `define_computed` did.
fn define_value_call(m: &mut Model, call: CallId, o: NodeId, k: NodeId, desc: NodeId, r: u32) {
    let [value, get, set] = descriptor_reads(m, desc, |m| node(m, call, "b-desc"));
    let site = m.anon_post_site("defineProperty (value call)");
    let c = m.define_rule(crate::model::DefineAny {
        o,
        key: k,
        value,
        get,
        set,
        site,
        reason: r,
        accessor: false,
        annexb: false,
        desc,
        en: NO_NODE,
    });
    for n in [o, k, get, set] {
        m.cons(n, c);
    }
    // Rule U8-OWN: DefinePropertyOrThrow (20.1.2.4, Reflect 28.1.3) makes
    // an own key `k` of `o`; a Get of it returns the descriptor's value or
    // what its getter returns (10.1.8.1).
    if u8own_rule() {
        let got = node(m, call, "b-desc-get-value");
        let this = node(m, call, "b-desc-get-this");
        m.edge(value, got);
        let callee = node(m, call, "b-desc-get-callee");
        m.getter_ret(get, this, got, callee);
        m.cons(
            o,
            Cons::OwnComputedKey {
                key: k,
                val: got,
                this,
            },
        );
    }
}

/// A call of one of the eight statics as a value: true when modelled. A
/// call with a spread argument keeps the unknown-code model (its argument
/// positions are not nodes of the call).
pub(super) fn value_call(m: &mut Model, ns: BuiltinNs, name: &str, call: CallId) -> bool {
    let ret = m.calls[call as usize].ret;
    match (ns, name) {
        (BuiltinNs::Object, "create") => {
            let p = arg_or_undef(m, call, 0);
            let r = m.reason("E10 Object.create");
            let t = site_obj_create(m, call);
            create_proto(m, p, t, r);
            // 20.1.2.2 steps 2-3: the properties are defined on the object
            // this call creates (ObjectDefineProperties(obj, Properties)),
            // not on the call's result node, which holds the results of
            // every other callee of the call too.
            let obj = node(m, call, "b-create");
            m.add_tok(obj, t);
            m.edge(obj, ret);
            if let Some(props) = arg(m, call, 1).filter(|_| create_props_rule()) {
                // Rule CREATE-PROPS (step 3): `defineProperties(obj, props)`.
                let descs = node(m, call, "own-descriptors");
                let reads = descriptor_reads(m, descs, |m| node(m, call, "b-desc"));
                let site = m.anon_post_site("defineProperty (value call)");
                define_all(m, obj, props, descs, reads, site, r);
            } else if let Some(props) = arg(m, call, 1) {
                let descs = node(m, call, "b-load");
                m.cons(
                    props,
                    Cons::Load {
                        key: Key::any(),
                        dst: descs,
                        region: m.thrown,
                    },
                );
                define_computed(m, call, obj, descs, r);
            }
        }
        (BuiltinNs::Object | BuiltinNs::Reflect, "setPrototypeOf") => {
            let Some(o) = arg(m, call, 0) else {
                return true;
            };
            let p = arg_or_undef(m, call, 1);
            let r = m.reason("E6 Object.setPrototypeOf");
            set_prototype_of(m, o, p, r);
            if ns == BuiltinNs::Reflect {
                m.add_prim(ret, prim::BOOL);
            } else {
                m.edge(o, ret);
            }
        }
        // 28.1.3 `Reflect.defineProperty`: the same steps; a Boolean.
        (BuiltinNs::Object | BuiltinNs::Reflect, "defineProperty") => {
            let (Some(o), Some(d)) = (arg(m, call, 0), arg(m, call, 2)) else {
                return true;
            };
            let k = arg_or_undef(m, call, 1);
            let r = m.reason("E5 Object.defineProperty");
            m.cons(
                k,
                Cons::Implicit {
                    reason: r,
                    proto: Protocol::ToPrimitive,
                    region: m.thrown,
                },
            );
            define_value_call(m, call, o, k, d, r);
            if ns == BuiltinNs::Reflect {
                m.add_prim(ret, prim::BOOL);
            } else {
                m.edge(o, ret);
            }
        }
        (BuiltinNs::Object, "defineProperties") => {
            let (Some(o), Some(pn)) = (arg(m, call, 0), arg(m, call, 1)) else {
                return true;
            };
            let r = m.reason("E5 Object.defineProperties");
            let descs = node(m, call, "own-descriptors");
            let reads = descriptor_reads(m, descs, |m| node(m, call, "b-desc"));
            let site = m.anon_post_site("defineProperty (value call)");
            define_all(m, o, pn, descs, reads, site, r);
            m.edge(o, ret);
        }
        (BuiltinNs::Object | BuiltinNs::Reflect, "getOwnPropertyDescriptor") => {
            let Some(o) = arg(m, call, 0) else {
                return true;
            };
            let k = arg_or_undef(m, call, 1);
            let r = m.reason("ToPropertyKey");
            m.cons(
                k,
                Cons::Implicit {
                    reason: r,
                    proto: Protocol::ToPrimitive,
                    region: m.thrown,
                },
            );
            let t = site_tmpl(m, call, "descriptor");
            let writers = std::array::from_fn(|_| node(m, call, "b-load"));
            own_descriptor(m, o, k, writers, t);
            ret_tok(m, call, t);
            // 20.1.2.8 step 4: an absent property gives `undefined`.
            ret_prim(m, call, prim::UNDEF);
        }
        (BuiltinNs::Object, "getOwnPropertyDescriptors") => {
            let Some(o) = arg(m, call, 0) else {
                return true;
            };
            let td = site_tmpl(m, call, "descriptor");
            let writers = std::array::from_fn(|_| node(m, call, "b-load"));
            let rest = node(m, call, "descriptors-rest");
            own_descriptor(m, rest, NO_NODE, writers, td);
            let t = site_tmpl(m, call, "descriptors");
            let fa = m.field_any(t);
            m.add_tok(fa, td);
            let map = node(m, call, "descriptors-map");
            m.add_tok(map, t);
            let dst = node(m, call, "descriptors");
            m.cons(o, Cons::OwnDescs { map, rest, dst });
            m.edge(dst, ret);
        }
        (BuiltinNs::Object, "fromEntries") => {
            let Some(x) = arg(m, call, 0) else {
                return true;
            };
            let it = iterate(m, call, x);
            let inner = node(m, call, "b-load");
            let t = site_tmpl(m, call, "fromEntries");
            from_entries(m, it, inner, t);
            ret_tok(m, call, t);
        }
        (BuiltinNs::Object, "groupBy") => {
            let Some(x) = arg(m, call, 0) else {
                return true;
            };
            let f = arg_or_undef(m, call, 1);
            let it = iterate(m, call, x);
            let num = node(m, call, "b-index");
            m.add_prim(num, prim::NUM);
            let k = cb_call(m, call, f, ThisArg::Undef, vec![it, num], ArgList::Complete);
            let arr = site_tmpl(m, call, "Array");
            let afa = m.field_any(arr);
            m.edge(it, afa);
            let group = node(m, call, "b-group");
            m.add_tok(group, arr);
            let t = site_tmpl(m, call, "groups");
            group_by(m, k, group, t);
            ret_tok(m, call, t);
        }
        _ => return false,
    }
    true
}
