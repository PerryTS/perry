//! Reads of host objects the runtime makes, answered from its realm declaration.

use super::*;

/// HOSTVAL what-if (env PERRY_HOSTVAL=1): a member of a host object the
/// runtime makes reads the value the runtime's realm declaration gives it
/// (realm-v1.json, generated from the `realm_decl!` sites of the runtime
/// source: `process` at perry-runtime object/native_module.rs:860). A data
/// member is a primitive of its declared kind, another declared namespace
/// object (`process.stdout`), or a declared native function; a write of the
/// key (`opaque_written`) makes the read opaque. On a namespace the model has
/// no shape for (`process.stdout`, `Temporal.Now`), a key its declaration
/// chain lacks reads `undefined` (10.1.8.1) and a computed key reads every
/// declared key it may spell. An accessor without declared effects and a
/// runtime-computed value (`target(process.arch)`) stay unknown.
pub(super) fn hostval_load(
    m: &mut Model,
    t: Tok,
    owner: &str,
    key: Key,
    name: Option<&str>,
    dst: NodeId,
) -> bool {
    if m.unit_mode {
        return false;
    }
    let Some(e) = members::realm_entry(owner) else {
        return false;
    };
    let shapeless = m.native_shape(t).is_none();
    match key {
        Key::Named(a) => hostval_member(m, t, e, a, name.expect("named"), shapeless, dst),
        Key::Any(_) if shapeless => {
            let mut keys = Vec::new();
            let mut at = Some(e);
            while let Some(d) = at {
                for o in d.own {
                    if !o.symbol && !Model::proto_link(o.key) && m.key_may_name_str(key, o.key) {
                        keys.push(o.key);
                    }
                }
                at = d.proto.and_then(members::realm_entry);
            }
            for k in keys {
                let a = m.atom(k);
                tok_load(m, t, Key::Named(a), dst);
            }
            let star = m.atom(crate::STAR_KEY);
            if opaque_written(m, t, star, NativeMiss::Load(dst)) {
                opaque_member(m, dst);
            }
            m.add_prim(dst, prim::UNDEF);
            true
        }
        Key::Any(_) => false,
    }
}

pub(super) fn hostval_member(
    m: &mut Model,
    t: Tok,
    e: &'static perry_hir::realm_manifest::RealmEntry,
    a: Atom,
    n: &str,
    absent_ok: bool,
    dst: NodeId,
) -> bool {
    use perry_hir::realm_manifest::{RealmKind as K, RealmOwnValue as V};
    let (o, holder) = match members::realm_chain_find(e, n) {
        members::RealmFind::Absent if absent_ok => (None, None),
        members::RealmFind::Absent => return false,
        members::RealmFind::Own(o, at) => (Some(o), Some(at)),
    };
    // `__proto__` reached on the chain at `Object.prototype` is its
    // accessor (ECMA-262 B.2.2.1.1), whose getter returns the receiver's
    // [[Prototype]]: the prototype the realm declares for this object
    // (`RealmEntry::proto`), `null` where it declares none.
    if n == "__proto__"
        && holder.is_some_and(|h| h.name == "Object.prototype")
        && matches!(o.map(|o| &o.value), Some(V::Accessor { .. }))
    {
        if opaque_written(m, t, a, NativeMiss::Load(dst)) {
            opaque_member(m, dst);
        } else {
            realm_proto_value(m, e.proto, dst);
        }
        return true;
    }
    // An accessor the object holds or inherits whose getter the realm
    // declares with its effects (`process.allowedNodeEnvironmentFlags
    // .size`: `Set.prototype.size.<get>`, `returns(prim(num))`): the
    // declared result on this object.
    if let Some(perry_hir::realm_manifest::RealmOwn {
        value: V::Accessor { get: Some(g), .. },
        ..
    }) = o
    {
        let declared = g
            .strip_suffix(".<get>")
            .and_then(|g| g.rsplit_once('.'))
            .and_then(|(proto, k)| super::effects::declared_getter(proto, k));
        if let Some(getter) = declared {
            if opaque_written(m, t, a, NativeMiss::Load(dst)) {
                opaque_member(m, dst);
            } else {
                super::effects::getter_load(m, getter, t, a, dst);
            }
            return true;
        }
    }
    let model: Option<Tok> = match o {
        None => None,
        Some(o) if realm_prim(o).is_some() => None,
        Some(o) => match o.value {
            V::Reference(r) => match members::realm_entry(r).map(|d| (d.kind, d.name)) {
                Some((K::Namespace, name)) => {
                    Some(m.tok(TokKind::Builtin(BuiltinNs::Module(name))))
                }
                Some((K::Function | K::Method | K::Constructor, name)) => {
                    Some(m.tok(TokKind::BuiltinFn(Native::Member {
                        identity: name,
                        holder: None,
                    })))
                }
                _ => return false,
            },
            _ => return false,
        },
    };
    if opaque_written(m, t, a, NativeMiss::Load(dst)) {
        opaque_member(m, dst);
        return true;
    }
    pn151_note("hostval", n);
    match (o, model) {
        (None, _) => m.add_prim(dst, prim::UNDEF),
        (Some(_), Some(tok)) => match m.toks[tok as usize] {
            TokKind::Builtin(ns @ BuiltinNs::Module(_)) => module_object_value(m, ns, dst),
            _ => m.add_tok(dst, tok),
        },
        (Some(o), None) => m.add_prim(dst, realm_prim(o).expect("prim")),
    }
    true
}

/// The realm's name of a member the Worker global holds beside the main
/// realm's global members (`%WorkerGlobal%.<name>`, perry-stdlib
/// worker_threads/worker_surface.rs `install_web_worker_globals`).
pub const WORKER_GLOBAL_PREFIX: &str = "%WorkerGlobal%.";

/// The Worker surface is emitted as individual realm entries at the
/// install_web_worker_globals birth. Reflecting an own key reads its
/// declared value, including the alias back to the Worker global.
pub(super) fn worker_descriptor_data(m: &mut Model, key: Key, dst: NodeId) {
    if let Key::Named(a) = key {
        let name = m.atoms[a as usize].clone();
        worker_global_member(m, &name, dst);
        return;
    }
    let realm = crate::native_effects::realm();
    let first = realm.partition_point(|entry| entry.name < WORKER_GLOBAL_PREFIX);
    for entry in &realm[first..] {
        let Some(name) = entry.name.strip_prefix(WORKER_GLOBAL_PREFIX) else {
            break;
        };
        if m.key_may_name_str(key, name) {
            worker_global_member(m, name, dst);
        }
    }
}

/// S8 in a module a Worker may run: what the Worker global's own member
/// `n` holds, beside [[Get]] on the main realm's global object (the caller's
/// load). The realm declares each member the runtime installs on the
/// Worker's global object, by its full name: a native (`postMessage`,
/// `addEventListener`, `removeEventListener`, `close`: that function
/// value, `Native::Member` of its realm name), `self` (an alias of the
/// global object itself) and the handlers' first value (`onmessage`:
/// `null`). A name it does not declare adds nothing: the Worker global is
/// the main realm's global object there. A write under the key by code
/// the model does not see (now, or later in the solve: the replay) is the
/// opaque member instead; a program store is read by the caller's load.
pub fn worker_global_member(m: &mut Model, n: &str, dst: NodeId) {
    use perry_hir::realm_manifest::RealmKind as K;
    let Some(e) = members::realm_entry(&format!("{WORKER_GLOBAL_PREFIX}{n}")) else {
        return;
    };
    let g = m.tok(TokKind::Builtin(BuiltinNs::GlobalThis));
    let a = m.atom(n);
    if opaque_written(m, g, a, NativeMiss::Load(dst)) {
        opaque_member(m, dst);
        return;
    }
    match (e.kind, e.value) {
        (K::Function | K::Method, _) => {
            let t = m.tok(TokKind::BuiltinFn(Native::Member {
                identity: e.name,
                holder: None,
            }));
            m.add_tok(dst, t);
        }
        (K::Alias, _) if e.births == ["%Global%"] => m.add_tok(dst, g),
        (K::Constant, Some(v)) => match realm_value_prim(v) {
            Some(p) => m.add_prim(dst, p),
            None => unreachable!("REALMVAL: {} holds no primitive ({v:?})", e.name),
        },
        _ => unreachable!(
            "REALMVAL: Worker global member {} has no modelled value",
            e.name
        ),
    }
}

/// The value of a realm object's [[Prototype]] named `proto` (a realm
/// entry name: `Object.prototype`, `EventEmitter.prototype`): that
/// builtin's prototype object as the model holds it (the tokens of
/// `family_proto_value`), `null` for none.
fn realm_proto_value(m: &mut Model, proto: Option<&str>, dst: NodeId) {
    let Some(p) = proto else {
        m.add_prim(dst, prim::NULL);
        return;
    };
    let tok = realm_proto_tok(m, p);
    m.add_tok(dst, tok);
}

/// Rule OPROTO: the token of the intrinsic prototype a realm entry name
/// (`Object.prototype`, `Array.prototype`, `EventEmitter.prototype`)
/// denotes: `ObjectProto` for %Object.prototype% only, a described
/// builtin's `builtin_proto_tok`, else the native prototype token of its
/// constructor's name (one object, one token).
pub(crate) fn realm_proto_tok(m: &mut Model, p: &str) -> Tok {
    let base = p.strip_suffix(".prototype").unwrap_or(p);
    match base {
        "Object" => m.tok(TokKind::ObjectProto),
        _ => match ns_by_name(base).and_then(|ns| builtin_proto_tok(m, ns)) {
            Some(t) => t,
            None => native_proto(m, base),
        },
    }
}

/// HOSTVAL on the global object: an own member the `%Global%` declaration
/// gives a modelled value (`hostval_member`), and `__proto__` (the
/// `Object.prototype.__proto__` getter, ECMA-262 B.2.2.1.1), which on the
/// global object reads its [[Prototype]]: `Object.prototype` (realm dump
/// `$global.prototype`, realm-dumps/full.jsonl), unless written.
pub(super) fn hostval_global(m: &mut Model, t: Tok, key: Key, n: &str, dst: NodeId) -> bool {
    if m.unit_mode {
        return false;
    }
    let Key::Named(a) = key else { return false };
    if n == "__proto__" {
        if opaque_written(m, t, a, NativeMiss::Load(dst)) {
            opaque_member(m, dst);
        } else {
            family_proto_value(m, Family::Object, None, dst);
        }
        return true;
    }
    let Some(e) = members::realm_entry("%Global%") else {
        return false;
    };
    hostval_member(m, t, e, a, n, false, dst)
}
