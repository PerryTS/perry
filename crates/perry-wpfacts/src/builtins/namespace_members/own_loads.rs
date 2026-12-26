//! Own loads of namespaces: a namespace member read the realm declares, its
//! getters and global functions.

use crate::builtins::*;

/// Whether the generated global object declares a callable under this key.
pub(crate) fn global_function(m: &Model, name: &str) -> bool {
    m.namespace_property(BuiltinNs::GlobalThis, name)
        .is_some_and(|p| p.native.is_some())
}

/// [[Set]] of `key` on the declared holder `t` meets the realm's accessor
/// with a getter and no setter (`navigator` on the global object, Node 26:
/// `get navigator`, no `set`): no setter runs and nothing is written; strict
/// code throws a TypeError, the runtime error every `catch` already receives
/// (`Model::thrown`).
pub(crate) fn getter_only(m: &Model, t: Tok, key: &str) -> bool {
    m.native_property(t, key)
        .is_some_and(|p| p.get.is_some() && p.set.is_none())
}

pub(crate) fn namespace_receiver_getter(m: &Model, t: Tok, key: &str) -> bool {
    m.native_property(t, key).is_some_and(|p| p.getter_this)
}

/// A pure native accessor is read with the original receiver, even when
/// an inherited lookup found it on another namespace holder.
pub(in crate::builtins) fn namespace_getter_load(
    m: &mut Model,
    origin: Tok,
    holder: Tok,
    _ns: BuiltinNs,
    a: Atom,
    dst: NodeId,
) -> bool {
    if m.unit_mode || !namespace_receiver_getter(m, holder, &m.atoms[a as usize]) {
        return false;
    }
    if opaque_written(m, holder, a, NativeMiss::Load(dst)) {
        opaque_member(m, dst);
    } else {
        m.add_tok(dst, origin);
    }
    true
}

/// The `prototype` of host function `holder`, which no declaration describes:
/// an ordinary object whose `constructor` is the function, or no property at
/// all.
pub(in crate::builtins) fn host_prototype(m: &mut Model, holder: Tok, a: Atom, dst: NodeId) {
    if opaque_written(m, holder, a, NativeMiss::Load(dst)) {
        opaque_member(m, dst);
        return;
    }
    m.add_prim(dst, prim::UNDEF);
    let object = m.host_prototype.unwrap_or_else(|| {
        let object = anon_tmpl(m, "host function prototype");
        m.host_prototype = Some(object);
        object
    });
    let key = m.atom("constructor");
    let constructor = m.field(object, key);
    m.add_tok(constructor, holder);
    m.add_tok(dst, object);
}

/// A declared own field of any identified function, observed with the
/// original receiver. The anonymous value uses this same observation via
/// native_may_be; an undescribed namespace adds no fabricated default.
pub(crate) fn native_own_load(
    m: &mut Model,
    origin: Tok,
    holder: Tok,
    key: Key,
    dst: NodeId,
) -> bool {
    if m.unit_mode {
        return false;
    }
    let Key::Named(a) = key else {
        return false;
    };
    let name = m.atoms[a as usize].clone();
    match m.toks[holder as usize].clone() {
        TokKind::Builtin(ns) => {
            if namespace_getter_load(m, origin, holder, ns, a, dst) {
                return true;
            }
            if m.native_property(holder, &name)
                .is_some_and(|p| p.native.is_some())
            {
                loads::ns_load(m, holder, ns, a, dst);
                return true;
            }
        }
        TokKind::BuiltinFn(Native::Member { identity, .. })
            if name == "prototype" && realm_ctor_prototype(identity).is_some() =>
        {
            // ECMA-262 10.2.5 MakeConstructor: a realm constructor's own
            // `prototype` is the realm prototype it declares
            // (`EventTarget.prototype`), a value of its own whose lookups
            // read that declaration's chain (`loads::tok_load`).
            let born = realm_ctor_prototype(identity).expect("guarded");
            if opaque_written(m, holder, a, NativeMiss::Load(dst)) {
                opaque_member(m, dst);
            } else {
                let p = realm_proto_value(m, born);
                m.add_tok(dst, p);
            }
            return true;
        }
        // A host function may be an ordinary function with a `prototype` object
        // of its own (`setTimeout`, `path.join`). Its declaration gives that
        // object no value, and its key list does not prove the key absent.
        TokKind::BuiltinFn(native) if name == "prototype" => {
            if matches!(native, Native::Any) {
                // A function no read identifies: its value is unknown, beside
                // what the realm's functions declare.
                m.add_prim(dst, prim::ALL);
                return false;
            }
            host_prototype(m, holder, a, dst);
            return true;
        }
        TokKind::BuiltinFn(Native::Member { identity, .. })
            if declared_own_module_object(identity, &name).is_some() =>
        {
            // A member the function's declaration gives as a reference to
            // a node module object (`Module._cache`, the Module function's
            // static, module_cjs.rs `attach_module_cjs_constructor_statics`).
            let ns = declared_own_module_object(identity, &name).expect("guarded");
            if opaque_written(m, holder, a, NativeMiss::Load(dst)) {
                opaque_member(m, dst);
            } else {
                loads::module_object_value(m, ns, dst);
            }
            return true;
        }
        TokKind::BuiltinFn(Native::Member { identity, .. }) => {
            if let Some(getter) = declared_own_getter(identity, &name) {
                if opaque_written(m, holder, a, NativeMiss::Load(dst)) {
                    opaque_member(m, dst);
                } else {
                    effects::getter_load(m, getter, origin, a, dst);
                }
                return true;
            }
            let property = m.native_property(holder, &name);
            // A member the declaration gives as a reference to a realm
            // function (`Module.registerHooks = ref("node:module.registerHooks")`,
            // the Module function's static: the default export of
            // `node:module`) is that function.
            let value = property
                .and_then(|p| p.native)
                .or_else(|| declared_own_function(identity, &name));
            if value.is_none()
                && (!property.is_some_and(|p| p.own_namespace)
                    || members::member(Family::Function, &name).is_some())
            {
                return false;
            }
            if opaque_written(m, holder, a, NativeMiss::Load(dst)) {
                opaque_member(m, dst);
            } else {
                if let Some(identity) = value {
                    let value = m.tok(TokKind::BuiltinFn(Native::Member {
                        identity,
                        holder: None,
                    }));
                    m.add_tok(dst, value);
                } else {
                    opaque_member(m, dst);
                }
            }
            return true;
        }
        _ => {}
    }
    false
}

fn declared_own_getter(
    identity: &str,
    name: &str,
) -> Option<&'static perry_hir::realm_manifest::RealmEntry> {
    use perry_hir::realm_manifest::RealmOwnValue;
    let entry = members::realm_entry(identity)?;
    let own = entry.own.iter().find(|p| members::realm_key_is(p, name))?;
    let RealmOwnValue::Accessor {
        get: Some(getter), ..
    } = own.value
    else {
        return None;
    };
    let (owner, key) = getter.rsplit_once('.')?;
    effects::declared_at(owner, key)
}

/// The realm function the declaration `identity` gives its own member
/// `key` as (`ref("node:module.registerHooks")`).
fn declared_own_function(identity: &str, key: &str) -> Option<&'static str> {
    use perry_hir::realm_manifest::{RealmKind as K, RealmOwnValue as V};
    let e = members::realm_entry(identity)?;
    let o = e.own.iter().find(|o| !o.symbol && o.key == key)?;
    let V::Reference(r) = o.value else {
        return None;
    };
    let d = members::realm_entry(r)?;
    matches!(d.kind, K::Function | K::Method | K::Constructor).then_some(d.name)
}

/// The node module object the realm declaration `identity` gives its own
/// member `key` as (`ref("node:module._cache")`).
fn declared_own_module_object(identity: &str, key: &str) -> Option<BuiltinNs> {
    use perry_hir::realm_manifest::RealmOwnValue as V;
    let e = members::realm_entry(identity)?;
    let o = e.own.iter().find(|o| !o.symbol && o.key == key)?;
    match o.value {
        V::Reference(r) => crate::builtins::node_module(r),
        _ => None,
    }
}
