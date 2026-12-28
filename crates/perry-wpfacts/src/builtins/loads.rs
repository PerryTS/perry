//! Loads of builtin objects: what reading a key of a family, namespace, primitive or token yields.

use super::*;

mod hostval_tail;
pub use self::hostval_tail::*;

/// The family's `constructor`.
pub(super) fn family_ctor(m: &mut Model, fam: Family, dst: NodeId) {
    let nss: &[BuiltinNs] = match fam {
        Family::Object => &[BuiltinNs::Object],
        Family::Function => &[BuiltinNs::Function],
        Family::Array => &[BuiltinNs::Array],
        Family::Str => &[BuiltinNs::String],
        Family::Num => &[BuiltinNs::Number],
        Family::BigInt => &[BuiltinNs::BigInt],
        Family::Bool => &[BuiltinNs::Boolean],
        Family::Sym => &[BuiltinNs::Symbol],
        Family::Collection => &[
            BuiltinNs::Map,
            BuiltinNs::Set,
            BuiltinNs::WeakMap,
            BuiltinNs::WeakSet,
        ],
        Family::Promise => &[BuiltinNs::Promise],
        // An error object's template does not keep its kind.
        Family::Error => {
            for ns in [BuiltinNs::Error, BuiltinNs::AggregateError]
                .into_iter()
                .chain(NATIVE_ERRORS.map(BuiltinNs::NativeError))
            {
                let b = m.tok(TokKind::Builtin(ns));
                m.add_tok(dst, b);
            }
            return;
        }
        Family::Box => &[BuiltinNs::Object, BuiltinNs::Array],
        Family::Wrapper => &[
            BuiltinNs::Object,
            BuiltinNs::String,
            BuiltinNs::Number,
            BuiltinNs::BigInt,
            BuiltinNs::Boolean,
            BuiltinNs::Symbol,
        ],
        // %Iterator% and the constructors of undescribed families: opaque.
        Family::Iterator | Family::Opaque => {
            let bf = builtin_fn(m, "constructor of an undescribed family");
            m.add_tok(dst, bf);
            return;
        }
    };
    for &ns in nss {
        let b = m.tok(TokKind::Builtin(ns));
        m.add_tok(dst, b);
    }
}

/// The realm prototype the [[Prototype]] chain of the function object `t` (a
/// program function or a class) is born on: the one its body's kind names
/// (`fn_kind_proto`; ECMA-262 10.2.3 OrdinaryFunctionCreate, 15.7.14 step 8);
/// for a generator's step closure, which stands for the generator object
/// (`FuncInfo::gen_step`), the generator object's (27.5.1, 27.6.1).
fn function_chain_start(
    m: &Model,
    t: Tok,
) -> Option<&'static perry_hir::realm_manifest::RealmEntry> {
    let name = match m.toks[t as usize] {
        TokKind::Func(f, _) if m.funcs[f as usize].gen_step() => {
            if m.funcs[f as usize].gen_async {
                "%AsyncGeneratorPrototype%"
            } else {
                "%GeneratorPrototype%"
            }
        }
        TokKind::Func(f, _) => super::fn_kind_proto(m, f).unwrap_or("Function.prototype"),
        _ => "Function.prototype",
    };
    members::realm_entry(name)
}

/// The read of named key `a` on the function object `t` past its own keys and
/// the program's links of its chain (ECMA-262 10.1.8.1 OrdinaryGet): what the
/// realm declares under the key on the chain `t` is born on
/// (`function_chain_start`), `undefined` where every declared link lacks it,
/// an undescribed member where a link does not state its keys. A member of
/// `Object.prototype` is the chain walk's own step (`TokKind::ObjectProto`):
/// here the key is absent. A key a store into ⊤ may have written onto the
/// chain reads what was stored too, unless the read is final (DEC 250).
fn function_chain_load(m: &mut Model, t: Tok, a: Atom, dst: NodeId) {
    use perry_hir::realm_manifest::RealmOwnValue as V;
    let name = m.atoms[a as usize].clone();
    let found = function_chain_start(m, t).map(|s| (s, members::realm_chain_find(s, &name)));
    match found {
        Some((_, members::RealmFind::Absent)) => m.add_prim(dst, prim::UNDEF),
        Some((_, f)) if members::held_by_object_proto(&f) => m.add_prim(dst, prim::UNDEF),
        // A unit's facts name no native of the realm.
        Some((_, members::RealmFind::Own(p, _)))
            if m.unit_mode && matches!(p.value, V::Reference(_)) =>
        {
            anyfall("function chain member", &"Function", &name);
            let bf = builtin_fn(m, "function chain member");
            m.add_tok(dst, bf);
        }
        Some((start, members::RealmFind::Own(..))) => {
            if !realm_chain_load_from(m, t, start, a, &name, dst) {
                anyfall("function chain member", &"Function", &name);
                undescribed_member(m, dst);
            }
        }
        Some((_, members::RealmFind::Unstated)) | None => {
            anyfall("function chain member", &"Function", &name);
            undescribed_member(m, dst);
        }
    }
    if !locked_chain_read(m, t, a) && !intrinsic_miss(m, a, NativeMiss::Load(dst)) {
        opaque_member(m, dst);
    }
}

/// `dst` ⊇ what builtin object `t` of family `fam` reads under named key `a`
/// from its intrinsic chain: the described member, or the opaque member
/// once the key may have been written (own data fields come from the field
/// storage, `load_from`; an absent key reads nothing more).
pub(super) fn family_load(
    m: &mut Model,
    t: Tok,
    fam: Family,
    what: Option<&'static str>,
    a: Atom,
    dst: NodeId,
) {
    let name = m.atoms[a as usize].clone();
    // An internal slot (`effects::internal_atom`) is no property: no chain
    // has it. Its storage is an own field of the object, read by
    // `load_from` under its name only (`Model::field`: no computed key, spread
    // or reflection reaches it); only the chain read stops.
    if m.is_internal_atom(a) {
        return;
    }
    if fam == Family::Iterator && super::collections::async_from_sync_member(m, t, &name, dst) {
        return;
    }
    if fam == Family::Opaque && member_native(m, fam, what, &name).is_none() {
        if buffer_member_absent(m, what, &name)
            || inherited_member_absent(what, &name)
            || view_member_absent(what, &name)
        {
            m.add_prim(dst, prim::UNDEF);
        } else if let Some(s) = regexp_literal_source(m, t, &name) {
            let s = m.run_born(s);
            m.add_s(dst, &[], prim::STR, s);
        } else if let Some(e) = declared_accessor(m, fam, what, &name) {
            // An accessor whose getter the runtime declares (`RegExp
            // .prototype.flags`): the getter's declared result on `t`, as
            // the declared getter of a declaration-made prototype reads.
            super::effects::getter_load(m, e, t, a, dst);
        } else if let Some(k) = realm_born_data(what, &name) {
            // A data property of a primitive kind the realm declares on the
            // chain of a realm-born object (`Error.prototype`'s and each
            // NativeError prototype's `name` and `message`, Strings:
            // ECMA-262 20.5.3.2, 20.5.3.3, 20.5.6.3.2, 20.5.6.3.3): that
            // kind, never a builtin function. A store into the chain is
            // `intrinsic_miss`'s below.
            m.add_prim(dst, k);
        } else if realm_chain_load(m, t, what, a, &name, dst) {
            // The member as the realm declares it on the object's chain.
        } else if realm_accessor(m, fam, what, &name) {
            undeclared_getter_result(m, dst);
        } else {
            anyfall("undescribed member", &(fam, what), &name);
            undescribed_member(m, dst);
        }
        // A realm-born object's chain: each prototype on it under its own
        // identity (a program write onto `EventTarget.prototype` taken as
        // a value, `realm_proto_value`), then the collapsed one.
        // A builtin kind whose prototype the realm declares (`URL`: the
        // object `URL.prototype` evaluates to, `realm_proto_value`) reads
        // it the same way.
        let unwritten = match what.filter(|w| super::realm_proto_named(w).is_some()) {
            Some(w) => super::intrinsic_miss_on(m, Some(w), a, NativeMiss::Load(dst)),
            None => intrinsic_miss(m, a, NativeMiss::Load(dst)),
        };
        if !unwritten {
            opaque_member(m, dst);
        }
        return;
    }
    // A method only `Uint8Array.prototype` holds (`toHex`, `toBase64`,
    // `setFromHex`, `setFromBase64`; `member_native`): a typed array's
    // template does not keep its kind, and on any other kind the chain
    // finds no such key (10.1.8.1 step 3.b: `undefined`).
    if what == Some("TypedArray")
        && matches!(
            view_chain(what).map(|p| members::realm_chain_find(p, &name)),
            Some(members::RealmFind::Own(_, at)) if at.name == "Uint8Array.prototype"
        )
    {
        m.add_prim(dst, prim::UNDEF);
    }
    family_member(m, Some(t), fam, what, a, dst);
    // Described or not, a key a store into ⊤ may have written onto the
    // chain reads what was stored, unless the read is final (DEC 250).
    if !super::intrinsic_unwritten_for(m, Some(t), fam, what, a, NativeMiss::Load(dst)) {
        opaque_member(m, dst);
    }
}

/// Rule M8, ECMA-262 22.2.6.13.1: `get RegExp.prototype.source` of a regex
/// literal's object whose pattern is its own EscapeRegExpPattern
/// (`regex_tail::source_is_pattern`) is that one String
/// ([[OriginalSource]] is set once, by RegExpInitialize).
fn regexp_literal_source(m: &mut Model, t: Tok, name: &str) -> Option<StrSet> {
    if name != "source" {
        return None;
    }
    let TokKind::Obj(tm, _) = m.toks[t as usize] else {
        return None;
    };
    let p = m.regexp_source_of.get(&tm)?.clone();
    let a = m.str_const_atom(&p)?;
    Some(m.str_set(&[a]))
}

/// `dst` ⊇ the described member `a` of family `fam`'s intrinsic chain (of a
/// value of kind `what`), as the realm defines it: the native, the data
/// kinds, the constructor, the prototype. What a store wrote there is the
/// caller's (`family_load` per key, `family_any` once for any key). An
/// accessor's getter runs on receiver `t` (its declaration, `getter_load`);
/// with no receiver (`chain_any_node`: one node for every value of the
/// family) an accessor reads the undeclared getter's result.
pub(super) fn family_member(
    m: &mut Model,
    t: Option<Tok>,
    fam: Family,
    what: Option<&'static str>,
    a: Atom,
    dst: NodeId,
) {
    let name = m.atoms[a as usize].clone();
    // A box's chain is the one its creator gave it (`box_chain`): an
    // ordinary object (a `JSON.parse` object, a descriptor) finds
    // `Object.prototype`'s members, never `Array.prototype`'s (`join`).
    let fam = match (fam, what.map(members::box_chain)) {
        (Family::Box, Some(members::BoxChain::Object)) => Family::Object,
        _ => fam,
    };
    match members::member(fam, &name) {
        // The collection table describes several prototypes. OrdinaryGet
        // reaches null for a sibling's key (e.g. Set.get). Own fields and
        // program writes to the prototype are supplied by the caller.
        Some(_)
            if fam == Family::Collection
                && realm_chain_start(what).is_some_and(|start| {
                    matches!(
                        members::realm_chain_find(start, &name),
                        members::RealmFind::Absent
                    )
                }) =>
        {
            m.add_prim(dst, prim::UNDEF)
        }
        // An accessor of the realm (a getter the model lists as a method):
        // the getter's result, never the getter or a method.
        Some(Mem::Fn) if realm_accessor(m, fam, what, &name) => {
            match (t, declared_accessor(m, fam, what, &name)) {
                (Some(t), Some(e)) => super::effects::getter_load(m, e, t, a, dst),
                _ => undeclared_getter_result(m, dst),
            }
        }
        Some(Mem::Fn) => {
            let bf = match member_native(m, fam, what, &name) {
                Some(n) => {
                    if m.explain {
                        *m.bf_mints.entry("described member (named)").or_insert(0) += 1;
                    }
                    m.tok(TokKind::BuiltinFn(n))
                }
                None => {
                    // A primitive's or a wrapper's chain is the realm's
                    // (`wrapper_member`).
                    if let Some(protos) = members::wrapper_protos(fam, what) {
                        wrapper_member(m, t, protos, &name, dst);
                        return;
                    }
                    anyfall("described member", &(fam, what), &name);
                    builtin_fn(m, "described member")
                }
            };
            m.add_tok(dst, bf);
        }
        Some(Mem::Prim(p)) => m.add_prim(dst, p),
        Some(Mem::NullRecord(name)) => realm_null_record(m, name, dst),
        // An error object's template does not keep its kind (`error_tok`,
        // the runtime's errors): its `constructor` is any Error-family one.
        Some(Mem::Ctor) => {
            if let Some(n) = (!m.unit_mode && fam != Family::Error)
                .then(|| member_native(m, fam, what, &name))
                .flatten()
            {
                let f = m.tok(TokKind::BuiltinFn(n));
                m.add_tok(dst, f);
            } else {
                family_ctor(m, fam, dst);
            }
        }
        Some(Mem::Proto) => family_proto_value(m, fam, what, dst),
        None => {}
    }
}

/// %ThrowTypeError% (ECMA-262 10.2.4.1), the getter and setter of a strict
/// function's `arguments.callee`: the realm's one function, by its
/// declaration (it never returns).
pub(crate) fn throw_type_error(m: &mut Model) -> Tok {
    let e = members::realm_entry("%ThrowTypeError%").expect("the realm declares it");
    m.tok(TokKind::BuiltinFn(Native::Member {
        identity: e.name,
        holder: None,
    }))
}

/// The own `@@iterator` of the `arguments` object `t` (ECMA-262 10.4.4.6
/// step 7, 10.4.4.7 step 20): a data property holding %Array.prototype
/// .values%, the realm's function whatever the program wrote onto
/// `Array.prototype`.
pub(crate) fn arguments_iterator(m: &mut Model, t: Tok) {
    if m.args_iterator_sabotage {
        return;
    }
    let key = m.atom(super::collections::WK_ITERATOR);
    let own = m.field(t, key);
    let values = arguments_values(m);
    m.add_tok(own, values);
}

/// %Array.prototype.values% (ECMA-262 23.1.3.35), the function value the
/// realm declares.
pub(crate) fn arguments_values(m: &mut Model) -> Tok {
    m.tok(ARGUMENTS_VALUES)
}

/// The token of `arguments_values`.
pub(crate) const ARGUMENTS_VALUES: TokKind = TokKind::BuiltinFn(Native::Member {
    identity: "Array.prototype.values",
    holder: None,
});

/// `dst` ⊇ the intrinsic prototype of family `fam` (`what`: its kind) as a
/// value (`x.__proto__` of a receiver of the family), rule OPROTO: exactly
/// that prototype object. `ObjectProto` for the Object family (it is
/// %Object.prototype% and nothing else), `null` for a null-prototype box,
/// another builtin's prototype by its own token (`builtin_proto_tok`), and
/// a prototype the model does not describe by a native prototype token of
/// its own (`TokKind::NativeProto` under its kind's name), which reads what
/// the realm declares for it or, undeclared, an opaque member. A write
/// through a described token is still booked on the shared sink
/// (`Model::native_proto_alias`).
pub(super) fn family_proto_value(m: &mut Model, fam: Family, what: Option<&str>, dst: NodeId) {
    // A host singleton's [[Prototype]] is the parent its declaration names.
    if let Some(parent) = what.and_then(|w| crate::host::effects::singleton_parent(m, w)) {
        match parent {
            Some(p) => {
                let t = realm_proto_tok(m, p);
                m.add_tok(dst, t);
            }
            None => m.add_prim(dst, prim::NULL),
        }
        return;
    }
    let op = m.tok(TokKind::ObjectProto);
    match fam {
        Family::Object => return m.add_tok(dst, op),
        Family::Box => match what.map(members::box_chain) {
            Some(members::BoxChain::Object) => return m.add_tok(dst, op),
            Some(members::BoxChain::Null) => return m.add_prim(dst, prim::NULL),
            _ => {}
        },
        // Rule WRAP-PROTO: `Object(value)` (20.1.1.1) is an ordinary object
        // (of no value, `undefined` or `null`: OrdinaryObjectCreate of
        // %Object.prototype%) or, by ToObject (7.1.18), a wrapper of the
        // value's kind, whose [[Prototype]] is that kind's prototype
        // (`members::wrapper_protos`): those prototypes, each its own token.
        Family::Wrapper if wrap_proto_on() => {
            if let Some(protos) = members::wrapper_protos(fam, what) {
                for p in protos {
                    let t = wrapper_proto_tok(m, p);
                    m.add_tok(dst, t);
                }
                return;
            }
        }
        _ => {}
    }
    let p = match family_ns(fam, what).and_then(|ns| builtin_proto_tok(m, ns)) {
        Some(p) => p,
        // One object, one token: a realm prototype under its
        // constructor's name (`realm_proto_value`).
        None => native_proto(
            m,
            what.map_or("%UnknownPrototype%", |w| {
                w.strip_suffix(".prototype").unwrap_or(w)
            }),
        ),
    };
    m.add_tok(dst, p);
}

/// `PERRY_FACTS_WRAPPROTO=0`: rule WRAP-PROTO off (`family_proto_value`).
fn wrap_proto_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_WRAPPROTO").as_deref() != Ok("0"))
}

/// The token of realm prototype `p` a primitive wrapper may have
/// (`members::wrapper_protos`): `ObjectProto` for `Object.prototype`, a
/// primitive's builtin prototype by its own token (`builtin_proto_tok`).
fn wrapper_proto_tok(m: &mut Model, p: &str) -> Tok {
    let ns = p.strip_suffix(".prototype").and_then(super::ns_by_name);
    match ns
        .filter(|ns| *ns != BuiltinNs::Object)
        .and_then(|ns| builtin_proto_tok(m, ns))
    {
        Some(t) => t,
        None => m.tok(TokKind::ObjectProto),
    }
}

/// Rule OPROTO (M1): the token of family `fam`'s intrinsic prototype
/// (`what`: its kind) when the model reads it exactly: a described
/// builtin's (`builtin_proto_tok`) or a realm-born one (every link of its
/// chain declared, `realm_proto_named`). `None` for the Object family
/// (`ObjectProto` is that prototype) and for a prototype the model does
/// not describe, whose chain keeps the family read (`seed_family`).
pub(crate) fn family_proto_tok(m: &mut Model, fam: Family, what: Option<&str>) -> Option<Tok> {
    // A host singleton's: the parent its declaration names (a null parent
    // seeds no token, `Model::seed_chain`).
    if let Some(parent) = what.and_then(|w| crate::host::effects::singleton_parent(m, w)) {
        return parent.map(|p| realm_proto_tok(m, p));
    }
    match fam {
        Family::Object => return None,
        Family::Box if !matches!(what.map(members::box_chain), Some(members::BoxChain::Array)) => {
            return None;
        }
        _ => {}
    }
    if let Some(p) = family_ns(fam, what).and_then(|ns| builtin_proto_tok(m, ns)) {
        return Some(p);
    }
    let w = what?;
    super::realm_proto_named(w)?;
    Some(native_proto(m, w.strip_suffix(".prototype").unwrap_or(w)))
}

/// The builtin whose prototype is family `fam`'s (`what`: its kind).
fn family_ns(fam: Family, what: Option<&str>) -> Option<BuiltinNs> {
    match fam {
        Family::Object => None,
        Family::Box => match what.map(members::box_chain) {
            Some(members::BoxChain::Array) => Some(BuiltinNs::Array),
            _ => None,
        },
        Family::Function => Some(BuiltinNs::Function),
        Family::Array => Some(BuiltinNs::Array),
        Family::Str => Some(BuiltinNs::String),
        Family::Num => Some(BuiltinNs::Number),
        Family::BigInt => Some(BuiltinNs::BigInt),
        Family::Bool => Some(BuiltinNs::Boolean),
        Family::Sym => Some(BuiltinNs::Symbol),
        Family::Promise => Some(BuiltinNs::Promise),
        Family::Error => Some(what.and_then(ns_by_name).unwrap_or(BuiltinNs::Error)),
        _ => match what {
            Some("TypedArray" | "Buffer") => Some(BuiltinNs::TypedArray),
            Some(w) => ns_by_name(w),
            None => None,
        },
    }
}

/// `dst` ⊇ member `name` of a primitive or a primitive wrapper whose
/// prototype is one of `protos` (`members::wrapper_protos`), as the realm
/// chain of each finds it (10.1.8.1 OrdinaryGet): the holder's named
/// native, or `undefined` where no object of that chain holds the key.
/// The runtime realm declares those prototypes' own keys exactly, the
/// well-known symbol keys included: only `Symbol.prototype` holds
/// `@@toPrimitive` (ECMA-262 20.4.3.5).
///
/// Rule WRAP-GETTER: an accessor of that chain (`Symbol.prototype.description`,
/// ECMA-262 20.4.3.2) reads what its getter returns on receiver `t`
/// (10.1.8.1 OrdinaryGet step 7: Call(getter, Receiver)), as its declaration
/// says (`effects::getter_load`); an accessor with no getter reads
/// `undefined` (step 6). Never a function value of the chain.
/// `PERRY_FACTS_WRAP_GETTER=0`: rule off.
fn wrapper_member(m: &mut Model, t: Option<Tok>, protos: &[&str], name: &str, dst: NodeId) {
    use perry_hir::realm_manifest::RealmOwnValue as V;
    for p in protos {
        let found = members::realm_entry(p).map(|e| members::realm_chain_find(e, name));
        let identity = match found {
            Some(members::RealmFind::Absent) => {
                m.add_prim(dst, prim::UNDEF);
                continue;
            }
            Some(members::RealmFind::Own(o, _)) if realm_prim(o).is_some() => {
                m.add_prim(dst, realm_prim(o).unwrap());
                continue;
            }
            Some(members::RealmFind::Own(o, _))
                if wrap_getter_on() && matches!(o.value, V::Accessor { .. }) =>
            {
                let V::Accessor { get, .. } = o.value else {
                    unreachable!()
                };
                let Some(get) = get else {
                    m.add_prim(dst, prim::UNDEF);
                    continue;
                };
                let decl = get
                    .strip_suffix(".<get>")
                    .and_then(|owner| super::effects::declared_at(owner, "<get>"));
                match (t, decl) {
                    (Some(t), Some(e)) => {
                        let a = m.atom(name);
                        super::effects::getter_load(m, e, t, a, dst);
                    }
                    _ => undeclared_getter_result(m, dst),
                }
                continue;
            }
            Some(members::RealmFind::Own(_, at)) => m
                .declarations
                .named(at.name, m)
                .and_then(|h| m.declarations.property(h, name, m))
                .and_then(|p| p.native),
            Some(members::RealmFind::Unstated) | None => None,
        };
        let f = match identity {
            Some(identity) => m.tok(TokKind::BuiltinFn(Native::Member {
                identity,
                holder: None,
            })),
            None => {
                anyfall("described member", &p, &name);
                builtin_fn(m, "described member")
            }
        };
        m.add_tok(dst, f);
    }
}

/// Rule WRAP-GETTER (`wrapper_member`); `PERRY_FACTS_WRAP_GETTER=0`: off.
fn wrap_getter_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_WRAP_GETTER").as_deref() != Ok("0"))
}

/// Is `name` absent from the intrinsic chain of a `DataView`, `ArrayBuffer`
/// or `SharedArrayBuffer` (its own prototype, then `Object.prototype`)? The
/// realm declares those prototypes' string keys exactly and none of them an
/// `@@iterator`; another symbol key is left undescribed.
/// `PERRY_FACTS_OWNLESS=0`: rule OWNLESS-CHAIN off (`inherited_member_absent`).
fn ownless_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_OWNLESS").as_deref() != Ok("0"))
}

/// Whether the chain of a RegExp, URL or URLSearchParams object lacks key
/// `name`: the object's prototype (`RegExp.prototype`, `URL.prototype`,
/// `URLSearchParams.prototype`) does not own it (`regexp_inherited`,
/// `url_inherited`; a well-known symbol counts as own) and no prototype of
/// its realm chain to `null` declares it. ECMA-262 10.1.8.1 OrdinaryGet: a
/// key on no object of the chain reads `undefined` (own data fields are the
/// object's field storage, `load_from`; a key a store wrote onto the chain
/// is `intrinsic_miss`'s). A URL or URLSearchParams object owns no property
/// (WHATWG URL 6.1, 6.2; perry's record slots are private keys no program
/// operation names), so a member its prototype lacks (three.js reading a
/// texture's `image` off a receiver set that holds a URL) is
/// `Object.prototype`'s or absent, never an opaque builtin function.
/// A Date is an ordinary object with the [[DateValue]] slot and no own
/// property (21.4.5), so the same holds for a member `Date.prototype` does
/// not own (`date_inherited`; workbench reads a URI's `scheme` off a
/// receiver set that holds a Date).
///
/// Rule OWNLESS-CHAIN: likewise an object of a kind the realm's constructor
/// makes with no own property at all, only internal slots
/// (`realm_born_without_own_props`: a WeakRef, ECMA-262 26.1.1.1, 26.1.4,
/// whose target is `[[target]]`; a FinalizationRegistry, 26.2.1.1, 26.2.4; a
/// Date, 21.4.2.1): its chain starts at the constructor's prototype
/// (`members::ownless_inherited`), so a key that prototype's realm chain
/// lacks (on-exit-leak-free's `ref.fn` on a WeakRef) is the program's own
/// field or `undefined`, never an opaque builtin function.
/// `PERRY_FACTS_OWNLESS=0`: off.
fn inherited_member_absent(what: Option<&str>, name: &str) -> bool {
    let inherited = match what {
        Some("RegExp") => members::regexp_inherited(name),
        Some(w @ ("URL" | "URLSearchParams")) => members::url_inherited(w, name),
        Some("Date") => members::date_inherited(name),
        Some(w) if ownless_on() && realm_born_without_own_props(w) => {
            members::ownless_inherited(w, name)
        }
        _ => None,
    };
    inherited.is_some_and(|p| {
        matches!(
            members::realm_chain_find(p, name),
            members::RealmFind::Absent
        )
    })
}

/// The primitive kind of `name` on the chain of a realm-born object
/// (`members::realm_born`) when the realm declares it a data property of
/// a primitive kind there (10.1.8.1 OrdinaryGet: the first object of the
/// chain that owns the key gives its value); `None` otherwise.
fn realm_born_data(what: Option<&str>, name: &str) -> Option<u16> {
    // A typed array's or a Buffer's chain (`view_chain`) too:
    // `BYTES_PER_ELEMENT` (23.2.7.2), a Number.
    let born = realm_chain_start(what)?;
    let members::RealmFind::Own(p, _) = members::realm_chain_find(born, name) else {
        return None;
    };
    realm_prim(p)
}

/// `dst` ⊇ member `name` (atom `a`) of builtin object `t` of kind `what`
/// as the realm declares its [[Prototype]] chain (ECMA-262 10.1.8.1
/// OrdinaryGet): the first object of the chain that owns the key gives a
/// data property's primitive kind or runs its declared getter
/// (`effects::getter_load`; `%TypedArray%.prototype[@@toStringTag]`,
/// 23.2.3.38: String or undefined); a key no object of the chain owns
/// reads `undefined`. The chain is a realm-born object's own
/// (`members::realm_born`: it owns exactly what the realm declares), a
/// typed array's or a Buffer's (`view_chain`: an instance owns its
/// indices only), or, under a well-known symbol key, that of an instance
/// of a realm constructor whose prototype is realm-born (an `ArrayBuffer`,
/// a `RegExp`, an error): such an instance's own data the realm does not
/// declare (an error's `stack`, a RegExp's `lastIndex`) is string-keyed.
/// `false`: no such chain, or `realm_chain_load_from` has no answer.
fn realm_chain_load(
    m: &mut Model,
    t: Tok,
    what: Option<&'static str>,
    a: Atom,
    name: &str,
    dst: NodeId,
) -> bool {
    let Some(w) = what else {
        return false;
    };
    let start = members::realm_born(w)
        .or_else(|| view_chain(what).filter(|_| !members::is_index_name(name)))
        .or_else(|| {
            name.starts_with(super::WK_PREFIX)
                .then(|| members::realm_born(&format!("{w}.prototype")))
                .flatten()
        });
    match start {
        Some(start) => realm_chain_load_from(m, t, start, a, name, dst),
        None => false,
    }
}

/// `dst` ⊇ member `name` (atom `a`) read on `t` along the declared chain
/// that begins at `start` (`realm_chain_load`). A member the realm declares
/// without saying what it reads (an accessor without effects, a value the
/// runtime computes) is any value of the host. `false`: a reference to a
/// declaration with no value token.
fn realm_chain_load_from(
    m: &mut Model,
    t: Tok,
    start: &'static perry_hir::realm_manifest::RealmEntry,
    a: Atom,
    name: &str,
    dst: NodeId,
) -> bool {
    use perry_hir::realm_manifest::RealmOwnValue as V;
    match members::realm_chain_find(start, name) {
        members::RealmFind::Absent => m.add_prim(dst, prim::UNDEF),
        members::RealmFind::Unstated => undeclared_getter_result(m, dst),
        members::RealmFind::Own(p, holder) => {
            if let Some(k) = realm_prim(p) {
                m.add_prim(dst, k);
            } else if let V::Accessor { get: Some(g), .. } = p.value {
                match members::realm_entry(g).filter(|e| !e.effects.is_empty()) {
                    Some(e) => super::effects::getter_load(m, e, t, a, dst),
                    // Its getter may return any value of the host, an
                    // object too.
                    None => undeclared_getter_result(m, dst),
                }
            } else if matches!(p.value, V::Accessor { get: None, .. }) {
                // 10.1.8.1 OrdinaryGet step 6.
                m.add_prim(dst, prim::UNDEF);
            } else if matches!(p.value, V::Function) {
                undescribed_member(m, dst);
            } else if matches!(p.value, V::Any | V::Other) {
                // A value the runtime computes: any value of the host.
                undeclared_getter_result(m, dst);
            } else if let V::Reference(r) = p.value {
                // An inherited data property holds the function declared on its
                // actual holder, including aliases. Ordinary receiver and
                // prototype stores still reach the load through its field edges.
                if let Some(identity) = m
                    .declarations
                    .named(holder.name, m)
                    .and_then(|h| m.declarations.property(h, name, m))
                    .and_then(|property| property.native)
                {
                    let f = m.tok(TokKind::BuiltinFn(Native::Member {
                        identity,
                        holder: None,
                    }));
                    m.add_tok(dst, f);
                    return true;
                }
                // A reference to an intrinsic the realm declares
                // (`%AsyncGeneratorFunctionPrototype%.prototype` is
                // `%AsyncGeneratorPrototype%`, ECMA-262 27.4.3.2): its token.
                if declared_data_value(m, p, None, dst) {
                    return true;
                }
                // Provider object references use the provider's birth token.
                return crate::host::effects::reference_value(m, r, dst);
            } else {
                return false;
            }
        }
    }
    true
}

/// A realm data record is the same ordinary object on every read. Use
/// the nullrecord model for its fields, writes and absent prototype, and
/// the realm birth identity so writes through any alias reach every read.
fn realm_null_record(m: &mut Model, name: &'static str, dst: NodeId) {
    if let Some((_, tokens)) = m.host_births.iter().find(|(birth, _)| *birth == name) {
        m.add_tok(dst, tokens[0]);
        return;
    }
    let entry = members::realm_entry(name).expect("declared null-prototype record");
    let t = anon_tmpl(m, "nullrecord");
    m.host_births.push((name, vec![t]));
    for p in entry.own {
        let a = m.atom(p.key);
        let field = m.field(t, a);
        m.add_prim(field, realm_prim(p).expect("primitive record field"));
    }
    m.add_tok(dst, t);
}

/// The primitive kind of the realm's own data property `p`; `None` for
/// any other value.
fn realm_prim(p: &perry_hir::realm_manifest::RealmOwn) -> Option<u16> {
    realm_value_prim(p.value)
}

/// The primitive kind of the realm value `v`; `None` for any other value.
fn realm_value_prim(v: perry_hir::realm_manifest::RealmOwnValue) -> Option<u16> {
    use perry_hir::realm_manifest::RealmOwnValue as V;
    Some(match v {
        V::Undefined => prim::UNDEF,
        V::Null => prim::NULL,
        V::Boolean => prim::BOOL,
        V::Number => prim::NUM,
        V::String => prim::STR,
        V::Symbol => prim::SYMBOL,
        V::Primitive => prim::ALL,
        _ => return None,
    })
}

/// The realm prototypes a builtin object of family `fam` and kind `what`
/// has its [[Prototype]] chain from when the realm declares every link of
/// it: a primitive wrapper's (`members::wrapper_protos`), a typed array's
/// or a Buffer's (`view_chain`), a realm-born object's
/// (`members::realm_born`) or that of an object of a realm constructor
/// `what` whose prototype is realm-born (`ArrayBuffer`, `RegExp`). `None`:
/// the realm does not describe the chain.
fn realm_chain_starts(
    fam: Family,
    what: &str,
) -> Option<Vec<&'static perry_hir::realm_manifest::RealmEntry>> {
    if let Some(protos) = members::wrapper_protos(fam, Some(what)) {
        return protos.iter().map(|p| members::realm_entry(p)).collect();
    }
    Some(vec![realm_chain_start(Some(what))?])
}

/// `dst` ⊇ what computed key `key` reads on builtin object `t` whose realm
/// chain starts at one of `starts` (`realm_chain_starts`; ECMA-262
/// 10.1.8.1 OrdinaryGet): its own values (`load_from`; the caller's
/// primitives and `undefined`), the member under every key some object of
/// the chain declares and `key` may spell, as its named read finds it
/// (`wrapper_member`, `tok_load`), and what a store into ⊤ wrote onto
/// the chain unless the chain is final (`family_any`'s tail, DEC 250).
/// Never a builtin function the realm does not name. A computed key of
/// unknown string never names the `__proto__` accessor (DECISIONS 217).
fn realm_chain_any(
    m: &mut Model,
    t: Tok,
    fam: Family,
    what: &'static str,
    starts: &[&'static perry_hir::realm_manifest::RealmEntry],
    key: Key,
    dst: NodeId,
) {
    let wrapper = members::wrapper_protos(fam, Some(what)).is_some();
    // Rule R-FAM: under a key with no finite name set the realm methods of
    // the chain are one summary value (`family_any`'s); each name's own
    // write check stays (a written name reads what was stored).
    let summary = !m.rfam_off && !wrapper && m.finite_key_names(key).is_none();
    let mut summarized: Vec<Native> = Vec::new();
    for s in starts {
        for n in members::realm_chain_keys(s) {
            if Model::proto_link(&n) || !m.key_may_name_str(key, &n) {
                continue;
            }
            if let Some(native) = summary.then(|| realm_chain_method(m, s, &n)).flatten() {
                let a = m.atom(&n);
                if super::opaque_written(m, t, a, NativeMiss::Load(dst)) {
                    opaque_member(m, dst);
                }
                if !summarized.contains(&native) {
                    summarized.push(native);
                }
                continue;
            }
            if wrapper {
                wrapper_member(m, Some(t), &[s.name], &n, dst);
            } else {
                // 13.3.2.1, 7.3.2: `o[k]` is the [[Get]] `o.name` is: the
                // member as its named read finds it (`tok_load`): an
                // accessor's declared result (a typed array's `length`,
                // `buffer`, `@@toStringTag`; a buffer's `byteLength`,
                // `maxByteLength`, `resizable`, `detached`, `growable`; a
                // DataView's `buffer`, `byteLength`, `byteOffset`), the
                // constructor, the native, a data property's kind. A named
                // read with no arm of its own is `family_load`.
                let a = m.atom(&n);
                tok_load(m, t, Key::Named(a), dst);
            }
        }
    }
    if !summarized.is_empty() {
        if m.explain {
            *m.bf_mints.entry("family summary (R-FAM)").or_insert(0) += 1;
        }
        let f = super::proto_chain::family_any::family_summary(m, summarized);
        m.add_tok(dst, f);
    }
    let star = m.atom(crate::STAR_KEY);
    if !super::locked_chain_read(m, t, star) {
        super::any_written(m, dst);
    }
}

/// Rule R-FAM: the realm method a named read of `name` finds first on the
/// declared chain from `start`: a data property whose value is a realm
/// function or method (not an accessor, not data), whose value token is
/// that native itself (`canonical_native`).
fn realm_chain_method(
    m: &Model,
    start: &'static perry_hir::realm_manifest::RealmEntry,
    name: &str,
) -> Option<Native> {
    use perry_hir::realm_manifest::{RealmKind as K, RealmOwnValue as V};
    let members::RealmFind::Own(p, _) = members::realm_chain_find(start, name) else {
        return None;
    };
    let V::Reference(r) = p.value else {
        return None;
    };
    let e = members::realm_entry(r)?;
    if !matches!(e.kind, K::Function | K::Method) {
        return None;
    }
    let n = Native::Member {
        identity: e.name,
        holder: None,
    };
    match canonical_native(TokKind::BuiltinFn(n), !m.unit_mode) {
        TokKind::BuiltinFn(Native::Member { .. }) => Some(n),
        _ => None,
    }
}

/// The realm prototype the [[Prototype]] chain of a builtin object of kind
/// `what` starts at when the realm declares every link of it: a typed
/// array's or a Buffer's (`view_chain`), a realm-born object's
/// (`members::realm_born`), or that of an object of a realm constructor
/// `what` whose prototype is realm-born (`ArrayBuffer`, `DataView`,
/// `SharedArrayBuffer`, `RegExp`). `None`: the realm does not describe it.
pub(super) fn realm_chain_start(
    what: Option<&str>,
) -> Option<&'static perry_hir::realm_manifest::RealmEntry> {
    let w = what?;
    view_chain(what)
        .or_else(|| members::realm_born(w))
        .or_else(|| members::realm_born(&format!("{w}.prototype")))
}

/// 10.1.8.1 OrdinaryGet on a typed array or a Buffer: a key no object of
/// its chain holds reads `undefined`. The realm lists every own property
/// of `Buffer.prototype`, of each typed-array kind's prototype and of
/// `%TypedArray%.prototype` and `Object.prototype`, the well-known symbol
/// keys included: `%TypedArray%.prototype` holds `@@iterator` and
/// `@@toStringTag` (23.2.3.37, 23.2.3.38), no object of the chain holds
/// `@@toPrimitive` (7.1.1 ToPrimitive then calls `valueOf`/`toString`);
/// a typed array's
/// template does not keep its kind, and `Uint8Array.prototype` holds a
/// superset of the other kinds' own keys (`constructor`,
/// `BYTES_PER_ELEMENT`), so its chain stands for every kind's. A key a
/// store wrote onto the chain is `intrinsic_miss`'s.
pub(super) fn view_member_absent(what: Option<&str>, name: &str) -> bool {
    view_chain(what).is_some_and(|p| {
        matches!(
            members::realm_chain_find(p, name),
            members::RealmFind::Absent
        )
    })
}

/// The realm prototype a typed array's or a Buffer's chain starts at
/// (`view_member_absent`): `None` for any other kind.
pub(super) fn view_chain(
    what: Option<&str>,
) -> Option<&'static perry_hir::realm_manifest::RealmEntry> {
    members::realm_entry(match what {
        Some("TypedArray") => "Uint8Array.prototype",
        Some("Buffer") => "Buffer.prototype",
        _ => return None,
    })
}

pub(super) fn buffer_member_absent(m: &Model, what: Option<&str>, name: &str) -> bool {
    let Some(w @ ("DataView" | "ArrayBuffer" | "SharedArrayBuffer")) = what else {
        return false;
    };
    if name.starts_with("@@") && name != "@@__perry_wk_iterator" {
        return false;
    }
    let declared = |m: &Model, holder: Option<usize>| {
        holder.is_some_and(|h| m.declarations.property(h, name, m).is_some())
    };
    !declared(m, m.declarations.named(&format!("{w}.prototype"), m))
        && !declared(m, m.declarations.family(Family::Object, m))
}

/// Is `name` a key no object of a typed array's chain declares
/// (`Uint8Array.prototype`, which holds a superset of the other kinds' own
/// keys: its base64/hex methods; `%TypedArray%.prototype`,
/// `Object.prototype`)? Its [[Get]] on a typed array is `undefined`, so a call
/// of it throws a TypeError before any argument is used (ECMA-262 13.3.6.2
/// EvaluateCall, 7.3.14 Call). A well-known symbol key is never absent here.
pub(super) fn typed_array_member_absent(m: &Model, name: &str) -> bool {
    if name.starts_with("@@") {
        return false;
    }
    let declared = |m: &Model, holder: Option<usize>| {
        holder.is_some_and(|h| m.declarations.property(h, name, m).is_some())
    };
    !declared(m, m.declarations.named("Uint8Array.prototype", m))
        && !declared(m, m.declarations.named("%TypedArray%.prototype", m))
        && !declared(m, m.declarations.family(Family::Object, m))
}

/// Rule R-SEAL-NAME (TASEAL1): no object on typed array `t`'s chain
/// declares `name`. `%TypedArray%.prototype` and `Object.prototype`
/// (`typed_array_member_absent`), and each prototype `t`'s kind may have
/// (`typed_array_protos`: the kind's own, its `constructor`; a Buffer's
/// `Buffer.prototype` and `Uint8Array.prototype`). The kind's own
/// `BYTES_PER_ELEMENT` (23.2.7.2) is a data property the realm table does not
/// list.
pub(crate) fn typed_array_chain_absent(m: &Model, t: Tok, name: &str) -> bool {
    name != "BYTES_PER_ELEMENT"
        && typed_array_member_absent(m, name)
        && crate::ta_protos::typed_array_protos(m, t)
            .into_iter()
            .all(|p| {
                m.declarations
                    .named(&format!("{p}.prototype"), m)
                    .is_none_or(|h| m.declarations.property(h, name, m).is_none())
            })
}

/// The family (and site kind) of the intrinsic prototype builtin namespace
/// `ns` holds under `prototype` (the inverse of `family_ctor`), and the
/// global binding that names `ns`; `None`: no described prototype, or not
/// a constructor.
pub(super) fn proto_family(ns: BuiltinNs) -> Option<(Family, Option<&'static str>, &'static str)> {
    Some(match ns {
        BuiltinNs::Object => (Family::Object, None, "Object"),
        BuiltinNs::Function => (Family::Function, None, "Function"),
        BuiltinNs::Array => (Family::Array, None, "Array"),
        BuiltinNs::String => (Family::Str, None, "String"),
        BuiltinNs::Number => (Family::Num, None, "Number"),
        BuiltinNs::BigInt => (Family::BigInt, None, "BigInt"),
        BuiltinNs::Boolean => (Family::Bool, None, "Boolean"),
        BuiltinNs::Symbol => (Family::Sym, None, "Symbol"),
        BuiltinNs::Promise => (Family::Promise, Some("Promise"), "Promise"),
        BuiltinNs::Map => (Family::Collection, Some("Map"), "Map"),
        BuiltinNs::Set => (Family::Collection, Some("Set"), "Set"),
        BuiltinNs::WeakMap => (Family::Collection, Some("WeakMap"), "WeakMap"),
        BuiltinNs::WeakSet => (Family::Collection, Some("WeakSet"), "WeakSet"),
        BuiltinNs::Iterator => (Family::Iterator, None, "Iterator"),
        BuiltinNs::Error => (Family::Error, None, "Error"),
        BuiltinNs::NativeError(n) => (Family::Error, Some(n), n),
        BuiltinNs::AggregateError => (Family::Error, Some("AggregateError"), "AggregateError"),
        BuiltinNs::Date => (Family::Opaque, Some("Date"), "Date"),
        BuiltinNs::RegExp => (Family::Opaque, Some("RegExp"), "RegExp"),
        // A concrete typed array's own prototype holds `constructor`,
        // `BYTES_PER_ELEMENT` (and `Uint8Array`'s base64/hex methods); the
        // rest of its members are `%TypedArray%.prototype`'s.
        BuiltinNs::TypedArray => (Family::Opaque, Some("TypedArray"), "%TypedArray%"),
        BuiltinNs::TypedArrayKind(n) => (Family::Opaque, Some("TypedArray"), n),
        BuiltinNs::DataView => (Family::Opaque, Some("DataView"), "DataView"),
        BuiltinNs::ArrayBuffer => (Family::Opaque, Some("ArrayBuffer"), "ArrayBuffer"),
        BuiltinNs::SharedArrayBuffer => (
            Family::Opaque,
            Some("SharedArrayBuffer"),
            "SharedArrayBuffer",
        ),
        _ => return None,
    })
}

/// A named member read directly from a constructor's intrinsic prototype.
/// The generated realm locates its function identity. Unlocked member and
/// global-binding writes retain the ordinary written-key replay.
pub(crate) fn proto_own_native(
    m: &mut Model,
    ns: BuiltinNs,
    a: Atom,
    dst: NodeId,
) -> Option<Native> {
    let (fam, what, global) = proto_family(ns)?;
    crate::family_reach::prototype(m, global, a);
    let name = m.atoms[a as usize].clone();
    if !matches!(members::member(fam, &name), Some(Mem::Fn))
        && (m.unit_mode || !matches!(members::member(fam, &name), Some(Mem::Ctor)))
    {
        return None;
    }
    let native = member_native(m, fam, what, &name)?;
    let g = m.tok(TokKind::Builtin(BuiltinNs::GlobalThis));
    let ga = m.atom(global);
    if native_written(m, g, ga) {
        return None;
    }
    m.native_missing.push((g, ga, NativeMiss::Load(dst)));
    if !intrinsic_unwritten(m, fam, what, a, NativeMiss::Load(dst)) {
        opaque_member(m, dst);
    }
    Some(native)
}

/// `dst` ⊇ what builtin namespace `ns` (token `t`) reads under named key
/// `a`: its described static, else its chain's member (`Function.prototype`
/// or `Object.prototype`), else nothing (absent: `undefined`). A key the
/// program may have written onto the namespace itself, or onto a builtin
/// prototype of its chain, reads the opaque member.
/// The node module object the realm declares under node module token `t`'s
/// data property `key` (`node:inspector.default` for `default`).
fn module_object(m: &Model, t: Tok, key: &str) -> Option<BuiltinNs> {
    m.native_property(t, key)
        .and_then(|p| p.object)
        .and_then(super::node_module)
}

/// The value of a realm reference to node module object `ns` (a member a
/// declaration gives as `ref(...)` of a namespace: `node:module._cache`,
/// `node:inspector.default`): that object. `Module._cache` /
/// `Module._extensions` (the node:module namespace's and the Module
/// function's own members alike) are the objects `require.cache` /
/// `require.extensions` are (runtime `module_cjs_cache_value`,
/// `module_cjs_extensions_value`, which the CommonJS support module's
/// install replaces): what the program's require reaches there.
pub(crate) fn module_object_value(m: &mut Model, ns: BuiltinNs, dst: NodeId) {
    if let BuiltinNs::Module(display) = ns {
        if m.declarations
            .named(display, m)
            .is_some_and(|i| m.declarations.shape(i).string_array)
        {
            let array = m.declared_string_array(display);
            m.edge(array, dst);
            return;
        }
    }
    match ns {
        BuiltinNs::Module("node:module._cache") => {
            let _ = require_parts(m);
            let cache = m.cjs_cache;
            m.edge(cache, dst);
        }
        BuiltinNs::Module("node:module._extensions") => {
            let _ = require_parts(m);
            let ext = m.cjs_ext;
            m.edge(ext, dst);
            // The realm's own object, with its declared handlers, where no
            // CommonJS module installs the program's.
            let o = m.tok(TokKind::Builtin(ns));
            m.add_tok(dst, o);
        }
        _ => {
            let o = m.tok(TokKind::Builtin(ns));
            m.add_tok(dst, o);
        }
    }
}

/// The realm declaration of a host object or builtin function token whose
/// own properties the model does not list as fields (a node module object,
/// a function the realm declares with enumerable own members: the Module
/// function's statics).
pub(crate) fn declared_entry(
    m: &Model,
    t: Tok,
) -> Option<&'static perry_hir::realm_manifest::RealmEntry> {
    if m.unit_mode {
        return None;
    }
    match m.toks[t as usize] {
        TokKind::Builtin(BuiltinNs::Module(name)) => members::realm_entry(name),
        TokKind::BuiltinFn(Native::Member { identity, .. }) => members::realm_entry(identity),
        _ => None,
    }
}

/// dst ⊇ the node module objects `t`'s declaration gives as own members
/// (`declared_entry`; `module_object_value`: `Object.values(Module)` holds
/// the program's `require.cache`, `Module._cache`). The other own values of
/// such an object stay what `own_values_of` gives them.
pub(crate) fn declared_own_module_objects(m: &mut Model, t: Tok, dst: NodeId) {
    for (_, ns, _) in declared_own_module_members(m, t) {
        module_object_value(m, ns, dst);
    }
}

/// dst ⊇ the values of the enumerable own properties the realm declares on
/// host object `t` (`own_props::realm_declares_own_props`: `console`'s
/// methods, attributes 7, each a data property), each what a read of that
/// key gives (`ns_load`: the declared native, or what the program wrote
/// there). A copy of own enumerable properties (`Object.values`,
/// `{...console}`, ECMA-262 7.3.25) and an own property's descriptor
/// (20.1.2.8 -> 10.1.5.1 OrdinaryGetOwnProperty) read them; the program's
/// own fields come from the field graph (`Model::own_values_of`).
pub(crate) fn declared_own_values(m: &mut Model, t: Tok, dst: NodeId) {
    let TokKind::Builtin(ns) = m.toks[t as usize] else {
        return;
    };
    let Some(own) = members::realm_declared_own(ns) else {
        return;
    };
    for p in own.iter().filter(|p| p.enumerable) {
        let key = match (p.symbol, p.key.strip_prefix("@@")) {
            (true, Some(wk)) => format!("{}{wk}", super::WK_PREFIX),
            (true, None) => continue,
            (false, _) => p.key.to_string(),
        };
        let a = m.atom(&key);
        ns_load(m, t, ns, a, dst);
    }
}

/// OrdinaryGetOwnProperty inspects only the holder. Its parent's family
/// and the completeness of the inherited chain do not affect its own keys.
/// A native prototype token is its realm declaration under the name the
/// realm gives it: `<name>.prototype`, the declaration a summarized parent
/// is merged with (`merged_realm_proto`), an intrinsic's own name
/// (`%GeneratorPrototype%`), or, for the prototype object of a builtin
/// family itself (`family_prototype_entry`: `Iterator.prototype`), the
/// declaration every member read of that family resolves in.
pub(crate) fn descriptor_prototype(
    m: &Model,
    t: Tok,
) -> Option<&'static perry_hir::realm_manifest::RealmEntry> {
    use perry_hir::realm_manifest::RealmKind;
    if m.unit_mode {
        return None;
    }
    let entry = match &m.toks[t as usize] {
        TokKind::ObjectProto => members::realm_entry("Object.prototype"),
        TokKind::NativeProto(name, ns) => members::realm_entry(&format!("{name}.prototype"))
            .or_else(|| super::merged_realm_proto(name))
            .or_else(|| members::realm_entry(name))
            .filter(|e| e.kind == RealmKind::Prototype)
            .or_else(|| family_prototype_entry(m, name, *ns)),
        _ => None,
    };
    entry.filter(|e| e.kind == RealmKind::Prototype)
}

/// The realm declaration of the prototype object of builtin family `ns`
/// itself, when `name` is that builtin's global (`proto_family`: no kind
/// under the family, so the token is the family's one prototype) and the
/// realm declares it under an intrinsic name: the declaration the family's
/// member reads resolve in (`member_native::realm_holder`;
/// `Iterator.prototype` is the intrinsic `%Iterator.prototype%`, which the
/// realm declares as `%IteratorPrototype%`).
fn family_prototype_entry(
    m: &Model,
    name: &str,
    ns: Option<BuiltinNs>,
) -> Option<&'static perry_hir::realm_manifest::RealmEntry> {
    let (family, None, global) = proto_family(ns?)? else {
        return None;
    };
    if global != name {
        return None;
    }
    let shape = super::intrinsic::member_native::realm_holder(m, family, None)?;
    members::realm_entry(m.declarations.shape(shape).name)
}

pub(super) fn descriptor_key_matches(
    m: &mut Model,
    key: Key,
    p: &perry_hir::realm_manifest::RealmOwn,
) -> bool {
    if !p.symbol {
        return m.key_may_name_str(key, p.key);
    }
    if let Some(index) = p.unique_symbol {
        let a = m.runtime_symbol_atom(index);
        return m.key_may_name(key, a);
    }
    if let Some(name) = p.key.strip_prefix("@for:") {
        return m.key_may_name_str(key, &format!("{}{name}", crate::model::SF_PREFIX));
    }
    p.key
        .strip_prefix("@@")
        .is_some_and(|s| m.key_may_name_str(key, &format!("{WK_PREFIX}{s}")))
}

/// Project the holder's own data slots, including the program's later
/// replacements. An accessor has no [[Value]] and reading its descriptor
/// never invokes it. An unrepresented value keeps the ordinary unknown arm.
pub(crate) fn prototype_descriptor_data(m: &mut Model, t: Tok, key: Key, dst: NodeId) -> bool {
    use perry_hir::realm_manifest::RealmOwnValue as V;
    let Some(entry) = descriptor_prototype(m, t) else {
        return false;
    };
    let holder = match m.toks[t as usize] {
        TokKind::NativeProto(_, Some(ns)) => proto_family(ns).map(|(family, _, _)| family),
        _ => None,
    };
    let mut complete = true;
    for p in entry.own {
        if !descriptor_key_matches(m, key, p) || matches!(p.value, V::Accessor { .. }) {
            continue;
        }
        complete &= declared_data_value(m, p, holder, dst);
    }
    super::native_protocol::observe_descriptor_writes(m, t, key, dst, DescriptorPart::Value);
    complete
}

/// `dst` gets the value the realm declares for data property `p`: a
/// primitive of its kind, a declared prototype or native function. `false`
/// for a value the declaration does not represent.
///
/// Rule R-DESC-OBJ: the [[Value]] of an own data property is the value a
/// [[Get]] of it on its holder gives (ECMA-262 10.1.5.1
/// OrdinaryGetOwnProperty step 5, 10.1.8.1 OrdinaryGet step 3). So where
/// a read of `p` on a prototype of family `holder` gives the realm's
/// null-prototype record (`Mem::NullRecord`, `realm_null_record`:
/// `Array.prototype[@@unscopables]`, 23.1.3.41, an ordinary object with a
/// null [[Prototype]] and Boolean data properties), the descriptor read
/// (20.1.2.8, 20.1.2.9) gives that same object: its keys and value kinds
/// are the realm declaration's, and a store through either read is a
/// store on the one token.
fn declared_data_value(
    m: &mut Model,
    p: &perry_hir::realm_manifest::RealmOwn,
    holder: Option<Family>,
    dst: NodeId,
) -> bool {
    use perry_hir::realm_manifest::{RealmKind as K, RealmOwnValue as V};
    if let Some(bits) = realm_prim(p) {
        m.add_prim(dst, bits);
        return true;
    }
    let V::Reference(name) = p.value else {
        return false;
    };
    let Some(value) = members::realm_entry(name) else {
        return false;
    };
    let token = match value.kind {
        K::Prototype => realm_proto_tok(m, value.name),
        K::Function | K::Method | K::Constructor => m.tok(TokKind::BuiltinFn(Native::Member {
            identity: value.name,
            holder: None,
        })),
        K::Namespace if !m.desc_obj_sabotage && read_gives_record(holder, p, value) => {
            realm_null_record(m, value.name, dst);
            return true;
        }
        _ => return false,
    };
    m.add_tok(dst, token);
    true
}

/// Does a read of the realm's own property `p` on a prototype of family
/// `holder` give the null-prototype record the realm declares as `value`
/// (`members::member`, the model of that read), every own property of the
/// declaration a primitive data property under a String key?
fn read_gives_record(
    holder: Option<Family>,
    p: &perry_hir::realm_manifest::RealmOwn,
    value: &perry_hir::realm_manifest::RealmEntry,
) -> bool {
    let Some(family) = holder else {
        return false;
    };
    let name = match (p.symbol, p.key.strip_prefix("@@")) {
        (true, Some(wk)) => format!("{WK_PREFIX}{wk}"),
        (true, None) => return false,
        (false, _) => p.key.to_string(),
    };
    members::member(family, &name) == Some(Mem::NullRecord(value.name))
        && value.proto.is_none()
        && value
            .own
            .iter()
            .all(|q| !q.symbol && realm_prim(q).is_some())
}

/// The realm declaration of native prototype token `t` when the realm
/// declares it under its exact intrinsic name (`%GeneratorPrototype%`) with
/// every link of its chain (`members::realm_born`).
pub(crate) fn exact_realm_proto(
    m: &Model,
    t: Tok,
) -> Option<&'static perry_hir::realm_manifest::RealmEntry> {
    match &m.toks[t as usize] {
        TokKind::NativeProto(n, None) if n.starts_with('%') => members::realm_born(n),
        _ => None,
    }
}

/// OrdinaryGet (ECMA-262 10.1.8.1) of computed key `key` on realm
/// prototype `t` (declaration `born`): the key may name each property the
/// realm declares on the prototype's chain, and each such key reads as its
/// named read does (`tok_read`: the first declaration of the key on the
/// chain; a summarized parent passes the keys it does not hold; a declared
/// getter runs per receiver, `accessor_hit`). A registered or unregistered
/// symbol key, which no atom spelling reaches through the named read, reads
/// its first declared data value. Any other key is absent from the declared
/// chain: `undefined` there, or what a write onto the prototype stored.
fn realm_proto_computed(
    m: &mut Model,
    t: Tok,
    born: &'static perry_hir::realm_manifest::RealmEntry,
    key: Key,
    dst: NodeId,
) {
    use perry_hir::realm_manifest::RealmOwnValue as V;
    m.add_prim(dst, prim::UNDEF);
    let mut named: Vec<Atom> = Vec::new();
    let mut symbols: Vec<&'static str> = Vec::new();
    let mut at = Some(born);
    while let Some(e) = at {
        for p in e.own.iter() {
            if !descriptor_key_matches(m, key, p) {
                continue;
            }
            let spelled = match (p.symbol, p.key.strip_prefix("@@")) {
                (false, _) => Some(p.key.to_string()),
                (true, Some(wk)) => Some(format!("{WK_PREFIX}{wk}")),
                (true, None) => None,
            };
            match spelled {
                Some(n) => {
                    let a = m.atom(&n);
                    if !named.contains(&a) {
                        named.push(a);
                        tok_read(m, t, Key::Named(a), dst);
                    }
                }
                None if !symbols.contains(&p.key) => {
                    symbols.push(p.key);
                    if matches!(p.value, V::Accessor { .. })
                        || !declared_data_value(m, p, None, dst)
                    {
                        opaque_member(m, dst);
                    }
                }
                None => {}
            }
        }
        at = e.proto.and_then(members::realm_entry);
    }
    let star = m.atom(crate::STAR_KEY);
    if !super::intrinsic_miss_on(m, Some(born.name), star, NativeMiss::Load(dst)) {
        opaque_member(m, dst);
    }
}

/// Data properties present at birth, including non-enumerable properties.
/// A declared accessor has no [[Value]]. Writes are joined by the field
/// graph and the native-write subscriptions used for declared data.
pub(crate) fn descriptor_birth_values(m: &mut Model, t: Tok, key: Key, dst: NodeId) {
    use perry_hir::realm_manifest::RealmOwnValue as V;
    let global = super::global_object(m, t);
    if global && !m.unit_mode {
        super::native_protocol::global_descriptor_data(m, t, key, dst);
        // The global token represents the global of every reachable realm.
        // A Worker installs additional own data properties on that object.
        if m.worker_side.iter().any(|&side| side) {
            worker_descriptor_data(m, key, dst);
        }
    } else if global {
        super::native_protocol::global_any_read_key(m, key, dst);
    }
    let entry = match &m.toks[t as usize] {
        _ if global => members::realm_entry("%Global%"),
        TokKind::ObjectProto => members::realm_entry("Object.prototype"),
        TokKind::NativeProto(n, _) => members::realm_entry(&format!("{n}.prototype")),
        TokKind::BuiltinFn(Native::Member { identity, .. }) => members::realm_entry(identity),
        TokKind::Builtin(BuiltinNs::Module(name)) => members::realm_entry(name),
        TokKind::Builtin(_) => m.native_shape(t).and_then(|s| members::realm_entry(s.name)),
        _ => None,
    };
    if let Some(entry) = entry {
        for p in entry.own {
            let name = match (p.symbol, p.key.strip_prefix("@@")) {
                (true, Some(symbol)) => format!("{WK_PREFIX}{symbol}"),
                _ => p.key.to_owned(),
            };
            if !m.key_may_name_str(key, &name) || matches!(p.value, V::Accessor { .. }) {
                continue;
            }
            let a = m.atom(&name);
            if let Some(bits) = realm_prim(p) {
                m.add_prim(dst, bits);
                if opaque_written(m, t, a, NativeMiss::Load(dst)) {
                    opaque_member(m, dst);
                }
            } else {
                tok_load(m, t, Key::Named(a), dst);
                if matches!(m.toks[t as usize], TokKind::ObjectProto) {
                    super::intrinsic_proto_own(m, Key::Named(a), dst);
                }
            }
        }
    }
}

/// The own members of `t`'s declaration (`declared_entry`) that reference a
/// node module object: key, that object, and whether the key is enumerable.
pub(crate) fn declared_own_module_members(
    m: &Model,
    t: Tok,
) -> Vec<(&'static str, BuiltinNs, bool)> {
    use perry_hir::realm_manifest::RealmOwnValue as V;
    let Some(e) = declared_entry(m, t) else {
        return Vec::new();
    };
    e.own
        .iter()
        .filter(|o| !o.symbol)
        .filter_map(|o| match o.value {
            V::Reference(r) => super::node_module(r).map(|ns| (o.key, ns, o.enumerable)),
            _ => None,
        })
        .collect()
}

/// The declared getter (`declared_getter`) of the accessor host object token
/// `t` holds or inherits under `key` (the realm's `accessor` rows: ordinary
/// lookup on the object's chain).
fn module_getter(
    m: &Model,
    t: Tok,
    key: &str,
) -> Option<&'static perry_hir::realm_manifest::RealmEntry> {
    let getter = m.native_property(t, key)?.get?;
    let (proto, k) = getter.strip_suffix(".<get>")?.rsplit_once('.')?;
    super::effects::declared_getter(proto, k)
}

/// The declared getter (`effects::declared_getter`) a load of named key `a`
/// on builtin object `t` of kind `what` runs, never the getter function:
/// - on the prototype of an object a declaration made (`what` is that
///   prototype: `AbortController.prototype.signal`);
/// - otherwise on the realm holder of `what` (`realm_holder`: `RegExp` ->
///   `RegExp.prototype`), when the read of `a` on `t`'s chain is final
///   (`locked_chain_read`: the runtime refuses to redefine the member, so
///   the declared getter is the one that runs) and
///   `PERRY_FACTS_DECLARED_GETTER_RESULTS` is not `0`
///   (`effects::declared_getter_results`). A holder whose member the
///   program may redefine reads through `family_load`.
fn bobj_declared_getter(
    m: &Model,
    t: Tok,
    what: &'static str,
    a: Atom,
) -> Option<&'static perry_hir::realm_manifest::RealmEntry> {
    let n = &m.atoms[a as usize];
    if what.ends_with(".prototype") {
        return super::effects::declared_getter(what, n);
    }
    if !super::effects::declared_getter_results() {
        return None;
    }
    let holder = super::realm_holder(m, members::bobj_family(what), Some(what))?;
    let e = super::effects::declared_getter(m.declarations.shape(holder).name, n)?;
    super::locked_chain_read(m, t, a).then_some(e)
}

/// Rule R-ISET: the native function `ns_load` reads under static `name` of
/// namespace `t` when that read is exactly one `BuiltinFn` value of the
/// realm: no receiver getter (`namespace_getter_load`), no stdio layout
/// union, a declared native (`namespace_native`) whose value token is that
/// native itself (`canonical_native`). `None` for every other static (data,
/// a constructor, an accessor), which stays exact.
fn ns_static_native(m: &Model, t: Tok, ns: BuiltinNs, name: &str) -> Option<Native> {
    if m.unit_mode
        || ns == BuiltinNs::GlobalThis
        || members::stdio_layouts(ns, name).is_some()
        || namespace_receiver_getter(m, t, name)
    {
        return None;
    }
    let n = namespace_native(m, t, ns, name)?;
    match canonical_native(TokKind::BuiltinFn(n), true) {
        TokKind::BuiltinFn(Native::Member { .. }) => Some(n),
        _ => None,
    }
}

pub(super) fn ns_load(m: &mut Model, t: Tok, ns: BuiltinNs, a: Atom, dst: NodeId) {
    m.census_native_read(t, a, NativeMiss::Load(dst));
    let name = m.atoms[a as usize].clone();
    if namespace_getter_load(m, t, t, ns, a, dst) {
        return;
    }
    // A global accessor whose getter the runtime declares
    // (`localStorage.<get>`: one Storage object per kind, born on its first
    // read): the declared result of that getter on the global object,
    // unless the program wrote the key.
    if ns == BuiltinNs::GlobalThis
        && !m.unit_mode
        && !opaque_written(m, t, a, NativeMiss::Load(dst))
    {
        if let Some(e) =
            super::effects::declared_at(&name, "<get>").filter(|e| !e.effects.is_empty())
        {
            super::effects::getter_load(m, e, t, a, dst);
            return;
        }
    }
    // STDOUT-CHAIN: a key the two layouts of `process.stdout` /
    // `process.stderr` do not hold alike reads each layout's value.
    // A function both layouts hold alike that the stream's own shape does
    // not name (`process.stdin.on`: the realm's birth declares it) reads the
    // realm's declaration too, never the generic built-in function.
    if let Some(layouts) = members::stdio_layouts(ns, &name) {
        let one = members::ns_member(ns, &name);
        if one.is_none()
            || (matches!(one, Some(Some(Mem::Fn)))
                && (m.unit_mode || namespace_native(m, t, ns, &name).is_none()))
        {
            return stdio_union_load(m, t, layouts, a, &name, dst);
        }
    }
    if !m.unit_mode {
        if let Some(n) = namespace_native(m, t, ns, &name) {
            if opaque_written(m, t, a, NativeMiss::Load(dst)) {
                return opaque_member(m, dst);
            }
            let f = m.tok(TokKind::BuiltinFn(n));
            m.add_tok(dst, f);
            return;
        }
    }
    let Some(mem) = members::ns_member(ns, &name) else {
        // The `[util.inspect.custom]` hook's key: no realm object carries
        // the hook (perry-runtime formatting.rs `inspect_custom_hook`: an
        // own Symbol entry or the class vtable slot HIR names
        // `INSPECT_CUSTOM_METHOD`), so it is absent on an undescribed
        // namespace too; only a write can put it there.
        if name == crate::model::INSPECT_CUSTOM_METHOD {
            m.add_prim(dst, prim::UNDEF);
        } else {
            anyfall("undescribed namespace member", &ns, &name);
            undescribed_member(m, dst);
        }
        if opaque_written(m, t, a, NativeMiss::Load(dst)) {
            return opaque_member(m, dst);
        }
        return;
    };
    // A write of the key onto the namespace, now or later in the solve.
    if opaque_written(m, t, a, NativeMiss::Load(dst)) {
        return opaque_member(m, dst);
    }
    match mem {
        // A static the realm declares the object of and that object does not
        // own (`namespace_native` found no native; `Math.sumPrecise`: the
        // runtime installs none): [[Get]] goes on to its [[Prototype]] chain,
        // else `undefined` (ECMA-262 10.1.8.1 OrdinaryGet), never a builtin
        // function the realm does not name.
        Some(Mem::Fn) if !m.unit_mode && m.native_shape(t).is_some() => {
            family_member(m, Some(t), members::ns_chain(ns), None, a, dst);
            m.add_prim(dst, prim::UNDEF);
            if !members::realm_confirms_absent(ns, &name, false) {
                crate::unstated_value(m, dst, &format!("{ns:?}.{name}"));
            }
            if !locked_chain_read(m, t, a) && !intrinsic_miss(m, a, NativeMiss::Load(dst)) {
                opaque_member(m, dst);
            }
        }
        Some(Mem::Fn) => {
            let bf = builtin_fn(m, "builtin namespace static");
            m.add_tok(dst, bf);
        }
        Some(Mem::Prim(p)) => m.add_prim(dst, p),
        Some(Mem::NullRecord(name)) => realm_null_record(m, name, dst),
        // `@@species` is the constructor itself; `constructor` is the
        // chain's (`Function` for a constructor, `Object` for a namespace).
        Some(Mem::Ctor) if name == "@@__perry_wk_species" => m.add_tok(dst, t),
        Some(Mem::Ctor) => family_ctor(m, members::ns_chain(ns), dst),
        Some(Mem::Proto) if name == "prototype" => builtin_proto_value(m, Some(ns), dst),
        // `F.__proto__`: the namespace's [[Prototype]], `Function.prototype`
        // for a constructor, `Object.prototype` for a namespace object.
        Some(Mem::Proto) => family_proto_value(m, members::ns_chain(ns), None, dst),
        // R-UNSTATED: the description's absence answers `undefined` alone
        // only when the realm declaration of the namespace, which the
        // runtime's self-check compares with the live object, says absent
        // too; any other absence is unknown.
        None => {
            m.add_prim(dst, prim::UNDEF);
            if !members::realm_confirms_absent(ns, &name, true) {
                crate::unstated_value(m, dst, &format!("{ns:?}.{name}"));
            }
        }
    }
    // Absent on the namespace and on its chain: a key the program writes
    // onto a builtin prototype is a member of the chain then. A stdio
    // stream's chain is also its TTY layout's (`members::stdio_layouts`).
    let holders: Vec<Option<&str>> = match members::stdio_layouts(ns, &name) {
        Some(l) => l.holders.to_vec(),
        None => vec![None],
    };
    if mem.is_none() && !locked_chain_read(m, t, a) {
        let mut handled = true;
        for holder in holders {
            handled &= super::intrinsic_miss_on(m, holder, a, NativeMiss::Load(dst));
        }
        if !handled {
            opaque_member(m, dst);
        }
    }
}

/// STDOUT-CHAIN: [[Get]] of key `a` on a stdio stream
/// where its two layouts (`members::stdio_layouts`) differ: each layout's
/// value. A layout without the key gives `undefined` (ECMA-262 10.1.8.1);
/// a key the realm declares on it or its chain reads that declaration
/// (`hostval_member`); an own primitive of the TTY layout reads its kind.
/// A write of the key onto the stream, or onto a prototype of the chain,
/// makes the read opaque.
fn stdio_union_load(
    m: &mut Model,
    t: Tok,
    layouts: members::StdioLayouts,
    a: Atom,
    name: &str,
    dst: NodeId,
) {
    if opaque_written(m, t, a, NativeMiss::Load(dst)) {
        return opaque_member(m, dst);
    }
    for i in 0..2 {
        let (start, holder, has) = (layouts.starts[i], layouts.holders[i], layouts.has[i]);
        match has {
            members::StdioHas::Absent => m.add_prim(dst, prim::UNDEF),
            members::StdioHas::TtyOwn(Mem::Prim(p)) => m.add_prim(dst, p),
            members::StdioHas::TtyOwn(_) => {
                let f = builtin_fn(m, "TTY stdio stream own method");
                m.add_tok(dst, f);
            }
            // The declaration that holds the key: the TTY layout owns the
            // plain birth's keys (`members::stdio_layouts`), so its
            // declaration is the plain stream's, not one on the TTY chain.
            members::StdioHas::Realm(_, at) => {
                if !hostval_member(m, t, at, a, name, false, dst) {
                    anyfall("undeclared stdio stream member value", &start, &name);
                    undescribed_member(m, dst);
                }
            }
            members::StdioHas::Undescribed => {
                anyfall("undeclared stdio stream prototype", &start, &name);
                undescribed_member(m, dst);
            }
        }
        if !matches!(has, members::StdioHas::TtyOwn(_))
            && !super::intrinsic_miss_on(m, holder, a, NativeMiss::Load(dst))
        {
            opaque_member(m, dst);
        }
    }
}

// -------------------------------------------------------------- loads

pub fn prim_load(m: &mut Model, prim: u16, key: Key, dst: NodeId) {
    if m.internal_read_atom(key, dst).is_some() {
        return;
    }
    crate::family_reach::primitive(m, prim, key);
    if prim & (prim::NULL | prim::UNDEF) == prim {
        return; // TypeError
    }
    // A primitive is no builtin `IterResult`: its protocol value is `value`.
    let key = if m.is_yield_key(key) {
        Key::Named(m.atom("value"))
    } else {
        key
    };
    let a = match key {
        // The elements of a string: its characters.
        k if m.is_elem_key(k) || m.is_iter_key(k) => {
            return m.add_prim(dst, prim::STR | prim::UNDEF);
        }
        // A computed key: a character of a string, or a member of the
        // chain of each kind under a name the key may spell.
        Key::Any(_) => {
            if prim & prim::STR != 0 {
                m.add_prim(dst, prim::STR | prim::UNDEF);
            }
            for fam in members::prim_families(prim) {
                family_any(m, None, fam, None, key, dst);
            }
            return;
        }
        Key::Named(a) => a,
    };
    let name = m.atoms[a as usize].clone();
    if members::is_index_name(&name) {
        return m.add_prim(dst, prim::STR | prim::UNDEF);
    }
    // A kind whose chain lacks the member reads `undefined`.
    if !members::prim_families(prim).all(|f| members::member(f, &name).is_some()) {
        m.add_prim(dst, prim::UNDEF);
    }
    match members::prim_member(prim, &name) {
        Some(Mem::Fn) => {
            for fam in members::prim_families(prim) {
                // Per kind (ECMA-262 7.3.2 GetV, 10.1.8.1): a kind whose
                // wrapper chain has no member of that name read `undefined`
                // above; one whose member is a data property reads its kind.
                match members::member(fam, &name) {
                    None => continue,
                    Some(Mem::Prim(p)) => {
                        m.add_prim(dst, p);
                        continue;
                    }
                    Some(_) => {}
                }
                let bf = match member_native(m, fam, None, &name) {
                    Some(n) => m.tok(TokKind::BuiltinFn(n)),
                    None => {
                        anyfall("primitive member", &fam, &name);
                        builtin_fn(m, "primitive member")
                    }
                };
                m.add_tok(dst, bf);
            }
        }
        // Rule R-LEN: of the primitives only a String has a `length`, its
        // `u32` code unit count (`StringHeader.utf16_len`).
        Some(Mem::Prim(prim::NUM)) if name == "length" && prim & prim::STR != 0 => {
            m.len_u32_into(dst)
        }
        Some(Mem::Prim(p)) => m.add_prim(dst, p),
        Some(Mem::NullRecord(name)) => realm_null_record(m, name, dst),
        Some(Mem::Ctor) => {
            for fam in members::prim_families(prim) {
                family_ctor(m, fam, dst);
            }
        }
        Some(Mem::Proto) => {
            for fam in members::prim_families(prim) {
                family_proto_value(m, fam, None, dst);
            }
        }
        None => {}
    }
    // Described or not: a key written onto the chain reads what was stored,
    // unless the read is final on every kind of the mask (DEC 250), as for
    // a call (`prim_method`).
    let locked = members::prim_families(prim).all(|f| members::locked_read(f, None, &name));
    if !locked && !intrinsic_miss(m, a, NativeMiss::Load(dst)) {
        opaque_member(m, dst);
    }
}

/// Global `n`, whose value the realm declares (`birth`: namespace `Error`,
/// `Math`; the object Node's `get navigator` returns), read off the
/// global object `t` (`globalThis.Error`, or the bare name off
/// the HIR sentinel, the same object): what the program stored under the
/// key (the global's field, as for a program-owned global), and the
/// realm's value. A key some other writer may have written
/// (`global_value_written`: unmodeled code, an accessor, a write under any
/// key) also reads ⊤, and what the program stored there reaches unmodeled
/// code; a later such write replays the read (`NativeMiss::Global`) to the
/// same result.
fn declared_global_load(m: &mut Model, t: Tok, birth: Tok, n: &str, dst: NodeId) {
    declared_global_value(m, t, n, dst);
    m.add_tok(dst, birth);
}

/// Global `n`, an accessor of the global object whose getter the runtime
/// declares (`localStorage.<get>`: `returns(fresh(Storage.prototype))`):
/// a read of the bare name or of `globalThis.n` calls that getter on the
/// global object, the one getter call per key (`effects::getter_load`), so
/// every read sees the one object it births; plus what the program stored
/// under the key, as for `declared_global_load`.
fn declared_global_getter(
    m: &Model,
    n: &str,
) -> Option<&'static perry_hir::realm_manifest::RealmEntry> {
    if m.unit_mode {
        return None;
    }
    super::effects::declared_at(n, "<get>").filter(|e| !e.effects.is_empty())
}

fn declared_global_getter_load(
    m: &mut Model,
    t: Tok,
    e: &'static perry_hir::realm_manifest::RealmEntry,
    n: &str,
    dst: NodeId,
) {
    declared_global_value(m, t, n, dst);
    let g = m.tok(TokKind::Builtin(BuiltinNs::GlobalThis));
    let a = m.atom(n);
    super::effects::getter_load(m, e, g, a, dst);
}

/// GLOBS1: a computed read `globalThis[k]` whose key has a known shape
/// (`"on" + type`). The global object is an ordinary object (ECMA-262 9.3,
/// 19): [[Get]] (10.1.8.1) reads its own property under ToPropertyKey(k)
/// (7.1.19) or, absent, `Object.prototype`'s. Its own keys are the realm's
/// declared layout (perry-runtime global_this/populate.rs, the `%Global%`
/// declaration) and what the program stores. So the read is the union of
/// the named read of every declared global the shape can spell (the same
/// arm as `globalThis.n`: a getter runs as it does there), of every
/// program global it can spell, now or named later (`global_field` replays
/// the read), of the stores under unknown String keys (`global_any_read`),
/// of `Object.prototype` under the key, and `undefined`. A key a write by
/// unmodeled code may have made (any key: `STAR_KEY`) reads ⊤, now or on
/// that write's replay (`NativeMiss::Global`).
///
/// GALL: under a key of no shape (`Key::any()`: an unknown String, an
/// index, an element read) the read is the same set for every site: the
/// union of every own value of the global object and of `Object.prototype`
/// under any key. That union is one node of the global object (its
/// any-key read, as an ordinary object's is its `all_fields` node), filled
/// once by the rule below and kept complete by the same replays (a global
/// named later: `global_shaped_replay`; a write by unmodeled code:
/// `NativeMiss::Global`); each such read is an edge from it. Per site, the
/// union took one named read of every declared and program global per
/// receiver token: work (sites x globals) and a successor of every
/// global's field and G2 store field per site (next.js: 97k work per
/// element read of a ⊤ receiver, 76% of the widened solve).
fn global_shaped_read(m: &mut Model, t: Tok, key: Key, dst: NodeId) {
    if matches!(key, Key::Any(0)) {
        let all = match m.global_all {
            Some(n) => n,
            None => {
                let n = m.node_l("global-all");
                m.global_all = Some(n);
                global_key_read(m, t, key, n);
                n
            }
        };
        m.edge(all, dst);
        return;
    }
    global_key_read(m, t, key, dst);
}

/// `global_shaped_read`'s rule for one destination.
fn global_key_read(m: &mut Model, t: Tok, key: Key, dst: NodeId) {
    let mut names: Vec<String> = Vec::new();
    if let Some(s) = m.declarations.named("%Global%", m) {
        for p in &m.declarations.shape(s).properties {
            let n = match p.key.strip_prefix("@@") {
                Some(wk) => format!("{WK_PREFIX}{wk}"),
                None => p.key.to_string(),
            };
            if m.key_may_name_str(key, &n) {
                names.push(n);
            }
        }
    }
    let mut done: Vec<Atom> = Vec::new();
    for n in names {
        let a = m.atom(&n);
        done.push(a);
        tok_load(m, t, Key::Named(a), dst);
    }
    let star = m.atom(crate::STAR_KEY);
    let fields: Vec<Atom> = m.global_fields.iter().map(|(a, _)| *a).collect();
    for a in fields {
        if a != star && !done.contains(&a) && m.key_may_name(key, a) {
            tok_load(m, t, Key::Named(a), dst);
        }
    }
    m.global_shaped_reads.push((t, key, dst));
    super::native_protocol::global_any_read_key(m, key, dst);
    if super::native_protocol::global_value_stored(m, t, star) {
        m.add_top(dst, |_| {
            "globalThis[shaped key] written by unmodeled code".into()
        });
        m.add_prim(dst, prim::ALL);
    } else {
        super::native_protocol::global_maybe_deleted(m, t, star, dst);
        let f = m.node_l("global-shaped-read");
        m.native_missing.push((t, star, NativeMiss::Global(dst, f)));
    }
    let op = m.tok(TokKind::ObjectProto);
    tok_load(m, op, key, dst);
    m.add_prim(dst, prim::UNDEF);
}

/// GLOBS1: a program global named after a shaped read of the global object
/// (`global_shaped_read`) that the shape can spell: that read takes its
/// named read too.
pub(super) fn global_shaped_replay(m: &mut Model, a: Atom) {
    if m.global_shaped_reads.is_empty() || m.atoms[a as usize] == crate::STAR_KEY {
        return;
    }
    let name = m.atoms[a as usize].clone();
    let hits: Vec<(Tok, NodeId)> = m
        .global_shaped_reads
        .iter()
        .filter(|(_, k, _)| m.key_may_name_str(*k, &name))
        .map(|(t, _, d)| (*t, *d))
        .collect();
    for (t, dst) in hits {
        tok_load(m, t, Key::Named(a), dst);
    }
}

fn declared_global_value(m: &mut Model, t: Tok, n: &str, dst: NodeId) {
    if super::native_protocol::global_any_names(m, n) {
        super::native_protocol::global_any_read(m, n, dst);
    }
    if n == "navigator" {
        super::native_protocol::global_def_nav_read(m, dst);
    }
    if !m.unit_mode {
        let a = m.atom(n);
        let g = m.tok(TokKind::Builtin(BuiltinNs::GlobalThis));
        let f = global_field(m, g, a);
        m.edge(f, dst);
        if super::native_protocol::global_value_stored(m, t, a) {
            m.add_top(dst, |_| format!("globalThis.{n} written by unmodeled code"));
            m.add_prim(dst, prim::ALL);
            let r = m.reason(&format!("globalThis.{n} reaches unmodeled code"));
            m.sink_node(f, r);
        } else {
            super::native_protocol::global_maybe_deleted(m, t, a, dst);
            m.native_missing.push((t, a, NativeMiss::Global(dst, f)));
        }
    }
}

/// The value the realm declares for global `n` other than a namespace
/// (`ns_by_name`) or a function (`global_function`): `navigator`, a
/// getter-only accessor (Node 26: `get navigator`, no setter,
/// configurable), whose getter returns the realm's one navigator object.
/// Whole-program only: a unit does not see the other units' writes.
fn realm_global_object(m: &Model, n: &str) -> bool {
    n == "navigator" && !m.unit_mode
}

/// The realm's own value of global `n` when it is a builtin namespace
/// object (`process`, `Math`, `Reflect`, ...): the one token every read of
/// `n` / `globalThis.n` births (`tok_read`'s `ns_by_name` arms), unless the
/// key is program-owned or a host provider declares it.
pub(crate) fn global_namespace_birth(m: &Model, n: &str) -> Option<BuiltinNs> {
    if global_user_key(m, n)
        || (!m.unit_mode && !global_own_declared(n))
        || crate::host::current().is_some_and(|h| h.global_key(n))
    {
        return None;
    }
    ns_by_name(n)
}

/// REALMVAL: `n` is an own member of the global object's realm declaration
/// (`%Global%`, the generated table: fetch_globals.rs `realm_decl!`); any
/// other name is a program key or inherited from `Object.prototype`.
fn global_own_declared(n: &str) -> bool {
    members::realm_entry("%Global%").is_some_and(|e| e.own.iter().any(|p| !p.symbol && p.key == n))
}

/// Rule R-B1-CONV: view `t`'s viewed buffer reached a converted read. The
/// operator runs ToPrimitive on it (7.1.1): GetMethod(@@toPrimitive), then
/// OrdinaryToPrimitive's `valueOf` and `toString` (7.1.1.1), each with
/// `this` = the buffer. %ArrayBuffer.prototype% defines none of them, and
/// the realm's %Object.prototype.valueOf% / `toString` (20.1.3.7, 20.1.3.6)
/// neither keep, transfer, detach nor wrap it, so the buffer is observed
/// exactly when the lookup finds anything else (`Cons::ConvBufferWatch`):
/// then `t` is B1, as on a plain `.buffer` read. Once per view; monotone:
/// a method or getter installed later marks it then.
fn conv_buffer_watch(m: &mut Model, t: Tok) {
    let vb = super::viewed_buffer(m, t);
    if !m.idx_done.insert((vb, t, vb, IDX_CONV_BUFFER_WATCH)) {
        return;
    }
    let r = m.node_l("conv-buffer");
    let w = m.node_l("conv-buffer-protocol");
    for k in [WK_TO_PRIMITIVE, "valueOf", "toString"] {
        let key = Key::Named(m.atom(k));
        let region = m.thrown;
        m.cons(
            r,
            Cons::Load {
                key,
                dst: w,
                region,
            },
        );
    }
    m.cons(
        w,
        Cons::ConvBufferWatch {
            ta: t,
            look: NO_NODE,
        },
    );
    m.cons(r, Cons::ConvBufferWatch { ta: t, look: w });
    m.edge(vb, r);
}

pub fn tok_load(m: &mut Model, t: Tok, key: Key, dst: NodeId) {
    crate::family_reach::tok(m, t, key);
    if let Some(n) = namespace_any_read(m, t, key) {
        m.edge(n, dst);
        return;
    }
    tok_read(m, t, key, dst);
}

/// MALL: a builtin namespace object's read under a computed key (a node
/// module object, `process`, `Math`, `Reflect`, `Intl`, ...: an unknown
/// String, an element read of a value that may be the namespace) is one set
/// for every site: the union of its declared members the key may spell, its
/// chain's, what a write there made, and what the program stored under
/// unknown keys of the global object (G2: a module export equal to a global
/// a native reads by name). The receiver is the namespace itself, so the set
/// depends on the namespace and the key only. It is one node of the
/// namespace per key (as `chain_any_node` is a chain's), filled once by the
/// rule (`tok_read`) and kept complete by the same replays (a write of a
/// member: `native_missing`; a global stored later under an unknown key:
/// `global_any_reads`); each such read is an edge from it. Per site, the
/// union took a named read of every declared member of the namespace and
/// its chain per receiver token (next.js: ~550 work per element read of a
/// value that may be a node module object, 78% of the widened load work).
/// The global object keeps its own rule (GALL, `global_shaped_read`).
fn namespace_any_read(m: &mut Model, t: Tok, key: Key) -> Option<NodeId> {
    let Key::Any(_) = key else {
        return None;
    };
    match m.toks[t as usize] {
        TokKind::Builtin(BuiltinNs::GlobalThis | BuiltinNs::Other) => return None,
        TokKind::Builtin(_) => {}
        _ => return None,
    }
    if let Some(&n) = m.namespace_any_reads.get(&(t, key)) {
        return Some(n);
    }
    let n = m.node_l("namespace-any-read");
    m.namespace_any_reads.insert((t, key), n);
    tok_read(m, t, key, n);
    Some(n)
}

/// `tok_load`'s rule for one destination.
fn tok_read(m: &mut Model, t: Tok, key: Key, dst: NodeId) {
    // R-TA-VIEW (`Model::ta_buffer_seen`): a read that may name the buffer
    // or the offset of a view observes its memory.
    if let TokKind::Obj(tm, _) = m.toks[t as usize] {
        if matches!(
            m.tmpls[tm as usize].kind,
            TmplKind::BObj {
                what: "TypedArray" | "Buffer" | "DataView",
                ..
            }
        ) {
            // R-DV-READONLY (b): a DataView of a watch read under a key
            // other than its read-only members opens the watch.
            crate::dv_watch::key_read(m, t, key);
            // A named `byteOffset` (Buffer: `offset`) read is a Number from
            // an internal slot (23.2.3.4, 25.3.4.2; Node's `offset`): it keeps
            // no memory. `buffer` and Node's `parent` give the ArrayBuffer.
            if !m.ta_buffer_seen.contains(&tm)
                && ["buffer", "parent"]
                    .iter()
                    .any(|n| m.key_may_name_str(key, n))
                && !(m.key_may_name_str(key, "buffer")
                    && crate::dv_watch::buffer_read(m, tm, key, dst))
            {
                m.ta_buffer_seen.insert(tm);
            }
        }
    }
    // An internal slot (`effects::internal_atom`) is no property of a realm
    // object: no declaration has it, so its realm read is nothing; the slot is
    // an own field, read by `load_from` (as `family_load`).
    if let Key::Named(a) = key {
        if m.is_internal_atom(a) {
            return;
        }
    }
    // A computed key may name a host function's `prototype`.
    if matches!(key, Key::Any(_)) {
        namespace_members::own_loads::host_prototype_any(m, t, key, dst);
    }
    if let TokKind::Builtin(ns @ BuiltinNs::Module(module)) = m.toks[t as usize] {
        super::esm_exports::synced_read(m, t, ns, key, dst);
        let module = module.strip_prefix("node:").unwrap_or(module);
        for &(from, property, ctor_module, ctor_member, slot) in
            perry_realm_table::NAMESPACE_FORWARDS
        {
            if from == module && m.key_may_name_str(key, property) {
                let ns = node_module_ns(ctor_module).expect("forwarded constructor's module");
                let identity = m
                    .namespace_property(ns, ctor_member)
                    .and_then(|p| p.native)
                    .expect("forwarded constructor's realm identity");
                let ctor = m.tok(TokKind::BuiltinFn(Native::Member {
                    identity,
                    holder: None,
                }));
                let a = m.atom(slot);
                let value = m.member_value(ctor, Key::Named(a));
                m.edge(value, dst);
            }
        }
    }
    // G2: a node module's export equal to a global a native reads by name
    // (`require("url").URL`: perry-runtime static_exports.rs:209 and the
    // others `NATIVE_READ_GLOBALS` lists) is the live global.
    if matches!(m.toks[t as usize], TokKind::Builtin(BuiltinNs::Module(_)))
        && match key {
            Key::Named(a) => {
                super::native_protocol::NATIVE_READ_GLOBALS.contains(&m.atoms[a as usize].as_str())
            }
            Key::Any(_) => true,
        }
    {
        super::native_protocol::global_any_read_key(m, key, dst);
    }
    let name = match key {
        Key::Named(a) => Some(m.atoms[a as usize].clone()),
        Key::Any(_) => None,
    };
    // PN150: the `[util.inspect.custom]` hook key on a node module object
    // or `process` reads as INSPECT-REALM reads it on an undescribed
    // namespace: absent (perry-runtime formatting.rs inspect_custom_hook: an
    // own Symbol entry, which only a program store makes, or the vtable slot
    // of a program class, which HIR lowering alone registers; no realm object
    // has either), what the program stored once written.
    if !m.unit_mode
        && name.as_deref() == Some(crate::model::INSPECT_CUSTOM_METHOD)
        && matches!(
            m.toks[t as usize],
            TokKind::Builtin(BuiltinNs::Module(_) | BuiltinNs::Process)
        )
    {
        let Key::Named(a) = key else { unreachable!() };
        if opaque_written(m, t, a, NativeMiss::Load(dst)) {
            return opaque_member(m, dst);
        }
        m.add_prim(dst, prim::UNDEF);
        return;
    }
    // HOSTSURF §2.1: a global a provider declares (or `replaces`) is the
    // provider's member of the global object; perry's by-name model of
    // the name does not apply.
    let global = matches!(
        m.toks[t as usize],
        TokKind::Builtin(BuiltinNs::Other | BuiltinNs::GlobalThis)
    );
    if let (true, Some(n)) = (global, name.as_deref()) {
        if crate::host::effects::global_load(m, n, dst) {
            return;
        }
    }
    match m.toks[t as usize].clone() {
        TokKind::Builtin(BuiltinNs::Other) => match name.as_deref() {
            Some(n) => {
                if let Some(ns) = ns_by_name(n) {
                    let birth = m.tok(TokKind::Builtin(ns));
                    declared_global_load(m, t, birth, n, dst);
                } else if realm_global_object(m, n) {
                    let birth = super::native_protocol::navigator_object(m);
                    declared_global_load(m, t, birth, n, dst);
                } else if let Some(e) = declared_global_getter(m, n) {
                    declared_global_getter_load(m, t, e, n, dst);
                } else if !m.unit_mode && global_function(m, n) {
                    let g = m.tok(TokKind::Builtin(BuiltinNs::GlobalThis));
                    let key = Key::Named(m.atom(n));
                    m.load_from(g, g, key, dst);
                } else if matches!(n, "undefined" | "NaN" | "Infinity") {
                    m.add_prim(dst, prim::NUM | prim::UNDEF);
                } else if !m.unit_mode {
                    // S8: a name the realm declares neither on the global
                    // object nor on its chain: the read is [[Get]](globalThis,
                    // n) (ECMA-262 9.1.1.4.6 GetBindingValue of the global
                    // environment's object record; absent: the runtime's
                    // ReferenceError, 9.1.1.2.6), as the unresolved name's is
                    // (rule G). In a module a Worker may run, generation adds
                    // the Worker global's native (`gen_expr`, PropertyGet).
                    // REALMVAL: any other name too (a realm member the arms
                    // above do not route, a Console method name): the global
                    // object's [[Get]] reads its declared value.
                    let g = m.tok(TokKind::Builtin(BuiltinNs::GlobalThis));
                    tok_load(m, g, key, dst);
                } else {
                    m.add_top(dst, |_| format!("global {n}"));
                    m.add_prim(dst, prim::ALL);
                }
            }
            // REALMVAL: a computed name on the sentinel is [[Get]] of the
            // global object under it (`global_shaped_read`).
            None if !m.unit_mode => {
                let g = m.tok(TokKind::Builtin(BuiltinNs::GlobalThis));
                tok_load(m, g, key, dst);
            }
            None => {
                m.add_top(dst, |_| "global[computed]".into());
                m.add_prim(dst, prim::ALL);
            }
        },
        TokKind::Builtin(BuiltinNs::GlobalThis) => {
            match name.as_deref() {
                Some(n) if global_user_key(m, n) || (!m.unit_mode && !global_own_declared(n)) => {
                    let Key::Named(a) = key else { unreachable!() };
                    if super::native_protocol::global_any_names(m, n) {
                        super::native_protocol::global_any_read(m, n, dst);
                    }
                    let f = global_field(m, t, a);
                    if super::native_protocol::global_value_stored(m, t, a) {
                        if m.explain {
                            let op = m.tok_index.get(&TokKind::ObjectProto).copied();
                            let hits: Vec<String> = m
                                .native_writes
                                .iter()
                                .filter(|((w, k), _)| {
                                    (*w == TOP || *w == t || Some(*w) == op)
                                        && (k.is_none() || *k == Some(a))
                                })
                                .map(|((w, k), r)| {
                                    format!(
                                        "{}/{:?}: {}",
                                        m.tok_name(*w),
                                        k.map(|x| m.atoms[x as usize].clone()),
                                        m.reasons[r.reason as usize]
                                    )
                                })
                                .collect();
                            eprintln!(
                                "perry: wpfacts explain: globalThis.{n} written (in_top {}): {hits:?}",
                                m.global_in_top
                            );
                        }
                        m.add_top(dst, |_| format!("globalThis.{n} written by unmodeled code"));
                        m.add_prim(dst, prim::ALL);
                    } else {
                        m.native_missing.push((t, a, NativeMiss::Global(dst, f)));
                    }
                    m.edge(f, dst);
                    m.add_prim(dst, prim::UNDEF);
                    // The global object's [[Prototype]] is `Object.prototype`:
                    // an own miss reads what was stored there under the key.
                    let op = m.tok(TokKind::ObjectProto);
                    tok_load(m, op, key, dst);
                }
                Some(n) if global_namespace_birth(m, n).is_some() => {
                    let birth = m.tok(TokKind::Builtin(global_namespace_birth(m, n).unwrap()));
                    declared_global_load(m, t, birth, n, dst);
                }
                Some(n) if realm_global_object(m, n) => {
                    let birth = super::native_protocol::navigator_object(m);
                    declared_global_load(m, t, birth, n, dst);
                }
                Some(n) if declared_global_getter(m, n).is_some() => {
                    let e = declared_global_getter(m, n).unwrap();
                    declared_global_getter_load(m, t, e, n, dst);
                }
                Some(n) if !m.unit_mode && global_function(m, n) => {
                    let Key::Named(a) = key else { unreachable!() };
                    super::native_protocol::global_any_read(m, n, dst);
                    // What the program stored over it (`program_global_fn`).
                    if super::native_protocol::program_global_fn(m, n) {
                        let f = global_field(m, t, a);
                        m.edge(f, dst);
                    }
                    ns_load(m, t, BuiltinNs::GlobalThis, a, dst);
                }
                // REALMVAL: a computed key, shaped or not, reads the union of
                // the declared members and program keys it may spell.
                None if !m.unit_mode => {
                    global_shaped_read(m, t, key, dst);
                }
                // PN151 what-if (env PERRY_PN151_GLOBVAL=1): the global
                // object's own value properties (ECMA-262 19.1). NaN and
                // Infinity are numbers, undefined is undefined; all three are
                // {writable:false, configurable:false} (perry-runtime
                // global_this/populate.rs:827), so no store changes them.
                // globalThis/global name the global object itself, plus what
                // was stored there (declared_global_load).
                Some("NaN" | "Infinity") if !m.unit_mode => m.add_prim(dst, prim::NUM),
                Some("undefined") if !m.unit_mode => m.add_prim(dst, prim::UNDEF),
                Some(n @ ("globalThis" | "global")) if !m.unit_mode => {
                    declared_global_load(m, t, t, n, dst)
                }
                Some(n) if hostval_global(m, t, key, n, dst) => {}
                // REALMVAL: every member %Global% owns has a value side
                // (RealmManifest::validate) that an arm above reads.
                Some(n) if !m.unit_mode => unmodelled_member(m, "%Global%", n, dst),
                _ => {
                    // A host global, or under a computed key any global: the
                    // Function constructor only under a key that may be
                    // "Function" (E14, DECISIONS 235). The program stores
                    // into the global object only through `__` keys or as
                    // an escape.
                    if name.is_none() {
                        let f = m.tok(TokKind::Builtin(BuiltinNs::Function));
                        m.add_tok(dst, f);
                    }
                    m.add_top(dst, |_| {
                        format!("globalThis.{}", name.as_deref().unwrap_or("[computed]"))
                    });
                    m.add_prim(dst, prim::ALL);
                }
            }
        }
        TokKind::Builtin(BuiltinNs::ReadlineStdinHandle) => {
            if m.key_may_name_str(key, "constructor") {
                let stub = super::native_protocol::unresolved_namespace(m);
                m.add_tok(dst, stub);
            }
            // The registered property dispatchers are function pointers.
            // Their successful results and own accessor results are boxed JS values.
            m.add_top(dst, |_| "registered native handle property result".into());
            m.add_prim(dst, prim::ALL);
        }
        TokKind::Builtin(BuiltinNs::Require) => match name.as_deref() {
            Some("cache") | Some("extensions") => {
                require_parts(m);
                let p = if name.as_deref() == Some("cache") {
                    m.cjs_cache
                } else {
                    m.cjs_ext
                };
                m.edge(p, dst);
            }
            Some("main") => {
                let u = m.cjs_union;
                m.edge(u, dst);
                m.add_prim(dst, prim::UNDEF | prim::NULL);
            }
            // The loader's resolver: the closure `make_require` installs,
            // declared at its body (`%RequireResolve%`, with its own
            // `paths`). A call of it runs that declaration, whatever `this`.
            Some("resolve") => {
                let identity = super::effects::native_value("%RequireResolve%")
                    .expect("perry-runtime declares require.resolve at its body")
                    .name;
                let f = m.tok(TokKind::BuiltinFn(Native::Member {
                    identity,
                    holder: None,
                }));
                m.add_tok(dst, f);
            }
            _ if hostval_load(m, t, "require", key, name.as_deref(), dst) => {}
            _ if require_coercion_member(m, t, key, dst) => {}
            _ if pn151_ruleb_load(m, t, key, name.as_deref(), dst) => {}
            // REALMVAL: every member the `require` declaration gives has a
            // value side (RealmManifest::validate) that an arm above reads.
            _ if require_function_member(m, t, key, name.as_deref(), dst) => {}
            _ if !m.unit_mode => {
                unmodelled_member(m, "require", name.as_deref().unwrap_or("[computed]"), dst)
            }
            _ => {
                let bf = builtin_fn(m, "require.<x>");
                m.add_tok(dst, bf);
                m.add_top(dst, |_| {
                    format!("require.{}", name.as_deref().unwrap_or("[computed]"))
                });
                m.add_prim(dst, prim::ALL);
            }
        },
        TokKind::Builtin(BuiltinNs::Process) => {
            // IPC bootstrap may supply a native closure. Keep the ordinary
            // lookup below too: a process without a channel lacks the key.
            if !m.unit_mode && !m.process_ipc_sabotage {
                process_ipc_load(m, key, dst);
            }
            // `process.mainModule` is the CommonJS main record the support
            // module installed (or `undefined`); a computed key may name it.
            if m.key_may_name_str(key, "mainModule") {
                let main = m.cjs_main;
                m.edge(main, dst);
            }
            // The namespace object of `node:process` is this token too
            // (`node_module_ns`): its `default` export is the process object
            // itself, which has no such key (`undefined`, below).
            if !m.unit_mode && m.key_may_name_str(key, "default") {
                m.add_tok(dst, t);
            }
            // A key the realm declares as a host array of strings (`argv`,
            // `execArgv`) holds the one array the runtime made (or what the
            // program stored there); a computed key may name it.
            let mut array_key = false;
            for i in 0..m.process_arrays.len() {
                let (k, a, _) = m.process_arrays[i];
                let k = m.atoms[k as usize].clone();
                if m.key_may_name_str(key, &k) {
                    m.edge(a, dst);
                }
                array_key |= name.as_deref() == Some(k.as_str());
            }
            match name.as_deref() {
                Some("mainModule") => {}
                _ if array_key => {}
                // A key the realm declares holding one primitive type
                // (`execPath = runtime(process.execPath, string)`): the
                // runtime's value has that type; a write of the
                // key (a program store, `Object.defineProperty`, unknown code),
                // now or later in the solve, makes the read opaque.
                Some(n)
                    if !m.unit_mode && m.native_property(t, n).and_then(|p| p.prim).is_some() =>
                {
                    let p = m
                        .native_property(t, n)
                        .and_then(|p| p.prim)
                        .expect("guarded");
                    let Key::Named(a) = key else { unreachable!() };
                    if opaque_written(m, t, a, NativeMiss::Load(dst)) {
                        return opaque_member(m, dst);
                    }
                    m.add_prim(dst, p);
                }
                // A key the realm declares as a native function reads it.
                Some(n)
                    if !m.unit_mode && namespace_native(m, t, BuiltinNs::Process, n).is_some() =>
                {
                    let Key::Named(a) = key else { unreachable!() };
                    ns_load(m, t, BuiltinNs::Process, a, dst);
                }
                _ if hostval_load(m, t, "process", key, name.as_deref(), dst) => {}
                _ if pn151_ruleb_load(m, t, key, name.as_deref(), dst) => {}
                // REALMVAL: as `require` above, for the process declaration.
                _ if !m.unit_mode => {
                    unmodelled_member(m, "process", name.as_deref().unwrap_or("[computed]"), dst)
                }
                _ => {
                    m.add_top(dst, |_| {
                        format!("process.{}", name.as_deref().unwrap_or("[computed]"))
                    });
                    m.add_prim(dst, prim::ALL);
                }
            }
        }
        // A node module object: a key its realm declaration names as a
        // native function reads it, a key it declares holding another node
        // module object (`require("inspector")`'s `default`,
        // `node:inspector.default`) reads that object (or, either way, what
        // the program stored there); any other key is not described: ⊤,
        // named.
        TokKind::Builtin(BuiltinNs::Module(module)) => match name.as_deref() {
            Some(n)
                if !m.unit_mode
                    && namespace_native(m, t, BuiltinNs::Module(module), n).is_some() =>
            {
                let Key::Named(a) = key else { unreachable!() };
                ns_load(m, t, BuiltinNs::Module(module), a, dst);
            }
            Some(n) if !m.unit_mode && module_object(m, t, n).is_some() => {
                let Key::Named(a) = key else { unreachable!() };
                let ns = module_object(m, t, n).expect("guarded");
                if opaque_written(m, t, a, NativeMiss::Load(dst)) {
                    return opaque_member(m, dst);
                }
                module_object_value(m, ns, dst);
            }
            // An accessor the object holds or inherits (`performance
            // .timeOrigin`, on `Performance.prototype`) with a declared
            // getter: its declared result on this object.
            Some(n) if !m.unit_mode && module_getter(m, t, n).is_some() => {
                let Key::Named(a) = key else { unreachable!() };
                let e = module_getter(m, t, n).expect("guarded");
                if opaque_written(m, t, a, NativeMiss::Load(dst)) {
                    return opaque_member(m, dst);
                }
                super::effects::getter_load(m, e, t, a, dst);
            }
            // A key the realm declares as a host array of strings held by
            // reference (`tls.rootCertificates`): the one array the runtime
            // made, or what the program stored there.
            Some(n)
                if !m.unit_mode
                    && m.namespace_string_array(BuiltinNs::Module(module), n)
                        .is_some() =>
            {
                let Key::Named(a) = key else { unreachable!() };
                if opaque_written(m, t, a, NativeMiss::Load(dst)) {
                    return opaque_member(m, dst);
                }
                let arr = m
                    .namespace_string_array(BuiltinNs::Module(module), n)
                    .expect("guarded");
                m.edge(arr, dst);
            }
            // Declared as a namespace, `assert.strict` is a host function.
            Some("prototype") if !m.unit_mode && module == "node:assert.strict" => {
                let Key::Named(a) = key else { unreachable!() };
                namespace_members::own_loads::host_prototype(m, t, a, dst, (true, true));
            }
            _ if hostval_load(m, t, module, key, name.as_deref(), dst) => {}
            _ if pn151_ruleb_load(m, t, key, name.as_deref(), dst) => {}
            // REALMVAL: as `require` above, for the module's namespace
            // declaration.
            _ if !m.unit_mode => {
                unmodelled_member(m, module, name.as_deref().unwrap_or("[computed]"), dst)
            }
            _ => {
                m.add_top(dst, |_| {
                    format!(
                        "native module ref {module}.{}",
                        name.as_deref().unwrap_or("[computed]")
                    )
                });
                m.add_prim(dst, prim::ALL);
            }
        },
        // A method has no `prototype`.
        TokKind::Builtin(BuiltinNs::ObjectProtoMethod | BuiltinNs::ObjectProtoOwn(_))
            if name.as_deref() == Some("prototype") =>
        {
            m.add_prim(dst, prim::UNDEF)
        }
        // `Object.prototype`'s methods are builtin functions (10.3, no
        // `prototype`): under a computed key, their own data (`name`,
        // `length`) and the members of `Function.prototype`'s chain the key
        // may spell, as for a builtin function value.
        TokKind::Builtin(BuiltinNs::ObjectProtoMethod | BuiltinNs::ObjectProtoOwn(_))
            if name.is_none() =>
        {
            m.add_prim(dst, prim::ALL);
            family_any(m, Some(t), Family::Function, None, key, dst);
        }
        TokKind::Builtin(ns) => match name.as_deref() {
            Some("@@__perry_wk_species")
                if matches!(
                    ns,
                    BuiltinNs::TypedArray
                        | BuiltinNs::TypedArrayKind(_)
                        | BuiltinNs::ArrayBuffer
                        | BuiltinNs::SharedArrayBuffer
                ) =>
            {
                m.add_tok(dst, t);
                let Key::Named(a) = key else { unreachable!() };
                if !intrinsic_miss(m, a, NativeMiss::Load(dst)) {
                    opaque_member(m, dst);
                }
            }
            Some("prototype") => builtin_proto_value(m, Some(ns), dst),
            // Its `constructor` is its chain's (`Function` for a
            // constructor, E14; `Object` for a namespace object).
            Some(n)
                if members::ns_member(ns, n).is_some()
                    || members::is_host(ns)
                    || (!m.unit_mode
                        && (namespace_native(m, t, ns, n).is_some()
                            || namespace_receiver_getter(m, t, n))) =>
            {
                let Key::Named(a) = key else { unreachable!() };
                ns_load(m, t, ns, a, dst);
            }
            // A computed key on a described namespace: each own static (and
            // its parent constructors') under a name the key may spell, as
            // its named read finds it, then its chain's members. Not
            // `prototype` (`Model::proto_link`, DECISIONS 217).
            None if members::ns_static_names(ns).is_some() => {
                // Rule R-ISET (R-FAM's shape on a namespace): under a key with
                // no finite name set the static functions are one summary
                // value (`Native::Family`), not one token each; each name's
                // own write check stays, as its named read has it.
                let summary = !m.rfam_off && !m.iset_off && m.finite_key_names(key).is_none();
                let mut summarized: Vec<Native> = Vec::new();
                for n in members::ns_static_names(ns).unwrap() {
                    if !Model::proto_link(&n) && m.key_may_name_str(key, &n) {
                        let a = m.atom(&n);
                        if let Some(native) =
                            summary.then(|| ns_static_native(m, t, ns, &n)).flatten()
                        {
                            m.census_native_read(t, a, NativeMiss::Load(dst));
                            if opaque_written(m, t, a, NativeMiss::Load(dst)) {
                                opaque_member(m, dst);
                            } else if !summarized.contains(&native) {
                                summarized.push(native);
                            }
                            continue;
                        }
                        ns_load(m, t, ns, a, dst);
                    }
                }
                if !summarized.is_empty() {
                    if m.explain {
                        *m.bf_mints.entry("namespace summary (R-ISET)").or_insert(0) += 1;
                    }
                    let f = super::proto_chain::family_any::family_summary(m, summarized);
                    m.add_tok(dst, f);
                }
                let star = m.atom(crate::STAR_KEY);
                if opaque_written(m, t, star, NativeMiss::Load(dst)) {
                    opaque_member(m, dst);
                } else {
                }
                family_any(m, Some(t), members::ns_chain(ns), None, key, dst);
            }
            // A computed key on a stdio stream: what its named read finds
            // under each key a layout of the stream holds
            // (`members::stdio_any_keys`), or `undefined`; a write of any key
            // onto it makes the read opaque. Each value is a member of the
            // stream or of a layout's chain (R-TOP-HOLDS: bounded by the
            // object's closure), never the generic built-in function.
            None if members::stdio_any_keys(ns).is_some() => {
                for n in members::stdio_any_keys(ns).unwrap() {
                    if m.key_may_name_str(key, &n) {
                        let a = m.atom(&n);
                        tok_read(m, t, Key::Named(a), dst);
                    }
                }
                m.add_prim(dst, prim::UNDEF);
                let star = m.atom(crate::STAR_KEY);
                if opaque_written(m, t, star, NativeMiss::Load(dst)) {
                    opaque_member(m, dst);
                }
            }
            _ => {
                let bf = builtin_fn(m, "builtin namespace static");
                m.add_tok(dst, bf);
                m.add_prim(dst, prim::ALL);
                // A computed key may name the chain's `constructor`.
                if name.is_none() && m.key_may_name_str(key, "constructor") {
                    family_ctor(m, members::ns_chain(ns), dst);
                }
            }
        },
        TokKind::Func(f, _) => match name.as_deref() {
            // An async, generator or async-generator function inherits its
            // kind's `constructor` (27.7.3.1, 27.3.3.1, 27.4.3.1).
            Some("constructor") if super::fn_kind_proto(m, f).is_none() => {
                let fc = m.tok(TokKind::Builtin(BuiltinNs::Function));
                m.add_tok(dst, fc);
            }
            // DECISIONS 210: another unit's constructor function: its
            // prototype is its owner's layout's once the owner published it
            // (a store there is this unit's census report); before that an
            // unknown value, never a prototype of this unit's own.
            Some("prototype") if m.foreign_ctor.contains_key(&f) => match m.foreign_ctor[&f] {
                Some((_, tm)) => {
                    let p = m.tok(TokKind::Proto(tm));
                    let a = m.atom("prototype");
                    let fl = m.field_r(t, a);
                    m.add_tok(fl, p);
                }
                None => {
                    // Beyond the contract: the owner's chain would take
                    // what is stored through it unseen. Reported, so the
                    // owner escapes the function (its chain is ⊤ there).
                    m.fn_touched.insert(t);
                    m.add_top(dst, |_| {
                        "prototype of another unit's constructor function (layout not published)"
                            .into()
                    });
                    m.add_prim(dst, prim::ALL);
                }
            },
            Some("prototype") => {
                m.fn_birth_prototype(t, f);
            }
            Some("name") => m.add_prim(dst, prim::STR),
            Some("length") => m.add_prim(dst, prim::NUM),
            // A generator object's inherited member (`gen_members`).
            Some(n) if gen_members::load(m, t, n, dst) => {}
            // Every other key: the chain the function is born on, as the
            // realm declares it.
            Some(_) => {
                let Key::Named(a) = key else { unreachable!() };
                function_chain_load(m, t, a, dst);
            }
            None => {
                m.add_prim(dst, prim::UNDEF);
                // R-FN-CTOR: a computed key of a known shape that may name
                // `prototype` (a key `Object.getOwnPropertyNames` lists)
                // reads the object F was made with, a field like any other.
                // An unknown String names none (premise P-PROTOKEY).
                if !matches!(key, Key::Any(0))
                    && m.makes_constructor(f)
                    && m.key_may_name_str(key, "prototype")
                {
                    m.fn_birth_prototype(t, f);
                }
            }
        },
        TokKind::ClassObj(_) => match name.as_deref() {
            Some("constructor") => {
                let fc = m.tok(TokKind::Builtin(BuiltinNs::Function));
                m.add_tok(dst, fc);
            }
            Some("name") => m.add_prim(dst, prim::STR),
            Some("length") => m.add_prim(dst, prim::NUM),
            // A class constructor is a function object (ECMA-262 15.7.14):
            // the [[Get]] of a key neither it nor a parent class holds ends
            // at `%Function.prototype%`.
            Some(_) => {
                let Key::Named(a) = key else { unreachable!() };
                function_chain_load(m, t, a, dst);
            }
            None => m.add_prim(dst, prim::UNDEF),
        },
        TokKind::Obj(tm, _) => match m.tmpls[tm as usize].kind.clone() {
            TmplKind::Arr { .. } => match (key, name.as_deref()) {
                (_, Some("length")) => m.add_prim(dst, prim::NUM),
                // A computed key: an element (`load_from`'s edge), `length`,
                // or a member of the chain under a name the key may spell.
                (_, None) => {
                    m.add_prim(dst, prim::UNDEF | prim::NUM);
                    family_any(m, Some(t), Family::Array, None, key, dst);
                }
                // An index names an element. Rule LIT-POS: an array with
                // the index slot (`named_index_slot`) holds there what the
                // index holds; a merged slot holds every element.
                (_, Some(n)) if members::is_index_name(n) => {
                    let slot = match key {
                        Key::Named(a) => m.named_index_slot(t, a),
                        Key::Any(_) => None,
                    };
                    let src = match slot {
                        Some(s) => s,
                        None => m.all_fields(t),
                    };
                    m.edge(src, dst);
                    m.add_prim(dst, prim::UNDEF);
                }
                (Key::Named(a), Some(_)) => family_load(m, t, Family::Array, None, a, dst),
                (Key::Any(_), Some(_)) => unreachable!(),
            },
            TmplKind::BObj { what, .. } => {
                let fam = members::bobj_family(what);
                match (key, name.as_deref()) {
                    // A typed array's template does not keep its kind: its
                    // `constructor` is any concrete typed-array constructor.
                    // A buffer's or a DataView's is its own.
                    (_, Some("constructor"))
                        if matches!(
                            what,
                            "TypedArray" | "DataView" | "ArrayBuffer" | "SharedArrayBuffer"
                        ) =>
                    {
                        if what == "TypedArray" {
                            for n in TYPED_ARRAYS {
                                let ctor = m.tok(TokKind::Builtin(BuiltinNs::TypedArrayKind(n)));
                                m.add_tok(dst, ctor);
                            }
                        } else if let Some(ns) = ns_by_name(what) {
                            let ctor = m.tok(TokKind::Builtin(ns));
                            m.add_tok(dst, ctor);
                        }
                        let Key::Named(a) = key else { unreachable!() };
                        if !super::intrinsic_miss_for(
                            m,
                            Some(t),
                            Some(what),
                            a,
                            NativeMiss::Load(dst),
                        ) {
                            opaque_member(m, dst);
                        }
                    }
                    (_, Some("buffer"))
                        if matches!(what, "TypedArray" | "Buffer" | "DataView")
                            && m.conv_reads.contains(&dst) =>
                    {
                        // Rule R-B1-CONV: the buffer meets only a numeric
                        // operator's ToPrimitive; the watch marks B1 if
                        // that runs code that may observe it.
                        let f = super::viewed_buffer(m, t);
                        m.edge(f, dst);
                        conv_buffer_watch(m, t);
                    }
                    (_, Some("buffer")) if matches!(what, "TypedArray" | "Buffer" | "DataView") => {
                        // B1: the backing buffer is observed (it can be
                        // transferred, detached or wrapped by another view).
                        let r = m.reason("B1 .buffer read");
                        if crate::derive::why_indexed() && !m.hard.contains_key(&t) {
                            let f = m.node_fn[dst as usize];
                            eprintln!(
                                "WHY_INDEXED B1 {} .buffer read into node {dst} label={} fn={}",
                                m.tok_name(t),
                                m.labels[dst as usize],
                                if f == crate::model::NO_FN {
                                    "-".to_string()
                                } else {
                                    m.funcs[f as usize].name.clone()
                                }
                            );
                        }
                        m.mark_hard(t, Hard::B1Exposed, r);
                        // 23.2.3.2 / 25.3.4.1: [[ViewedArrayBuffer]], an
                        // ArrayBuffer, never the view (a Buffer is a
                        // Uint8Array).
                        let f = super::viewed_buffer(m, t);
                        m.edge(f, dst);
                    }
                    // Node's `Buffer.prototype.parent` / `.offset` getters
                    // (lib/buffer.js; the runtime's `get_field_by_name_tail.rs`):
                    // on a Buffer, its `buffer` and its `byteOffset`.
                    (Key::Named(a), Some(n @ ("parent" | "offset"))) if what == "Buffer" => {
                        let r = m.reason("B1 .buffer read");
                        if crate::derive::why_indexed() && !m.hard.contains_key(&t) {
                            let f = m.node_fn[dst as usize];
                            eprintln!(
                                "WHY_INDEXED B1 {} .buffer read into node {dst} label={} fn={}",
                                m.tok_name(t),
                                m.labels[dst as usize],
                                if f == crate::model::NO_FN {
                                    "-".to_string()
                                } else {
                                    m.funcs[f as usize].name.clone()
                                }
                            );
                        }
                        // Rule R-B1-CONV: a converted read's `parent` is the
                        // buffer under the watch, its `offset` a Number.
                        let conv = m.conv_reads.contains(&dst);
                        if !conv {
                            m.mark_hard(t, Hard::B1Exposed, r);
                        }
                        if n == "parent" {
                            let f = super::viewed_buffer(m, t);
                            m.edge(f, dst);
                            if conv {
                                conv_buffer_watch(m, t);
                            }
                        } else {
                            m.add_prim(dst, prim::NUM);
                        }
                        if !intrinsic_miss(m, a, NativeMiss::Load(dst)) {
                            opaque_member(m, dst);
                        }
                    }
                    // 23.2.3.38 get %TypedArray%.prototype[@@toStringTag]:
                    // a typed array's [[TypedArrayName]], a String.
                    (Key::Named(a), Some(n))
                        if matches!(what, "TypedArray" | "Buffer")
                            && n.strip_prefix(super::WK_PREFIX) == Some("toStringTag") =>
                    {
                        m.add_prim(dst, prim::STR);
                        if !intrinsic_miss(m, a, NativeMiss::Load(dst)) {
                            opaque_member(m, dst);
                        }
                    }
                    (_, Some("byteOffset"))
                        if matches!(what, "TypedArray" | "Buffer" | "DataView") =>
                    {
                        // Rule R-B1-CONV: a converted read's Number observes
                        // nothing.
                        if !m.conv_reads.contains(&dst) {
                            let r = m.reason("B1 .byteOffset read");
                            m.mark_hard(t, Hard::B1Exposed, r);
                        }
                        m.add_prim(dst, prim::NUM)
                    }
                    (_, Some(n @ ("size" | "length" | "byteLength" | "byteOffset")))
                        if fam == Family::Opaque && !buffer_member_absent(m, Some(what), n) =>
                    {
                        m.add_prim(dst, prim::NUM);
                        let Key::Named(a) = key else { unreachable!() };
                        if !intrinsic_miss(m, a, NativeMiss::Load(dst)) {
                            opaque_member(m, dst);
                        }
                    }
                    // `require.cache` / `require.extensions` are plain
                    // objects: their fields hold what was stored (by compiled
                    // code, or ⊤ from the loader, `call_builtin_ns`); an
                    // absent key reads `undefined`.
                    _ if what == "require.cache" || what == "require.extensions" => {
                        m.add_prim(dst, prim::UNDEF)
                    }
                    // A computed key on an ordinary object a builtin makes
                    // (`box_chain` Object: a `JSON.parse` object, a
                    // descriptor, an `Object.fromEntries` result): its own
                    // values, or what `Object.prototype` holds: `constructor`
                    // (`Object`), its methods and what a store into ⊤ wrote
                    // (`family_any`). A computed key of unknown string never
                    // names the `__proto__` accessor (DECISIONS 217,
                    // `Model::proto_link`): the prototype is a value only by
                    // the named read (`Model::load_from`, `proto_value`). A
                    // prototype the program gave it is read on the chain
                    // (`Model::load_from`, ordinary box).
                    (_, None) if ordinary_box(m, t) => {
                        // A host object of strings holds Strings only; an
                        // absent key is `undefined` or the chain's.
                        m.add_prim(
                            dst,
                            match what {
                                "stringrecord" => prim::STR | prim::UNDEF,
                                _ => prim::ALL,
                            },
                        );
                        family_any(m, Some(t), Family::Object, None, key, dst);
                    }
                    // A computed key on a null-prototype object a builtin makes
                    // (`members::box_chain` Null: a match's `groups`,
                    // RegExpBuiltinExec step 34 OrdinaryObjectCreate(null);
                    // the runtime's `perex_results.rs` `null_groups`): its own
                    // values (`load_from`'s edge), and for a key it does not
                    // own `undefined` (ECMA-262 10.1.8.1 OrdinaryGet step 3.b),
                    // never a builtin member. A prototype the program gave it
                    // is read on the chain (`Model::load_from`).
                    (_, None)
                        if fam == Family::Box
                            && members::box_chain(what) == members::BoxChain::Null =>
                    {
                        m.add_prim(dst, prim::ALL);
                    }
                    // A computed key: the container's own values (primitives,
                    // or an iterator result's `value`/`done`: all it has), and
                    // a member of its chain under a name the key may spell: an
                    // array a builtin makes reads the array chain; a family
                    // with no member table an undescribed builtin function.
                    (_, None) => {
                        if members::bobj_family(what) == Family::Iterator || what == "IterResult" {
                            m.add_prim(dst, prim::UNDEF);
                        } else if view_chain(Some(what)).is_some() {
                            // 10.4.5.4 [[Get]]: a numeric key reads
                            // TypedArrayGetElement (10.4.5.15: the element
                            // kind or `undefined`); any other key the own
                            // properties the program stored (`load_from`'s
                            // edge) and the chain (`realm_chain_any`).
                            let p = m.typed_array_elem_prim(t);
                            m.add_prim(dst, p | prim::UNDEF);
                        } else {
                            m.add_prim(dst, prim::ALL);
                        }
                        if array_chain(m, t) {
                            family_any(m, Some(t), Family::Array, None, key, dst);
                        } else if members::chain_names(fam).is_some() {
                            family_any(m, Some(t), fam, Some(what), key, dst);
                        } else if let Some(starts) = realm_chain_starts(fam, what) {
                            realm_chain_any(m, t, fam, what, &starts, key, dst);
                        } else {
                            let bf = builtin_fn(m, "builtin object computed key");
                            m.add_tok(dst, bf);
                        }
                    }
                    // A getter the realm declares on the prototype of an
                    // object a declaration made (`AbortController.prototype
                    // .signal`) or on a locked realm holder (a RegExp's
                    // `flags`: `bobj_declared_getter`): its declared result,
                    // never the getter function; a write of the key onto the
                    // chain (now, or later: the replay) reads what was
                    // stored.
                    (Key::Named(a), Some(_)) if bobj_declared_getter(m, t, what, a).is_some() => {
                        let e = bobj_declared_getter(m, t, what, a).expect("declared");
                        // Rule M8 on the getter that runs: `get RegExp
                        // .prototype.source` (22.2.6.13) returns
                        // EscapeRegExpPattern of the receiver's
                        // [[OriginalSource]], so on a literal whose pattern
                        // is its own escape that one String, the declared
                        // getter's String on any other receiver.
                        let name = m.atoms[a as usize].clone();
                        if let Some(s) = regexp_literal_source(m, t, &name) {
                            let s = m.run_born(s);
                            m.add_s(dst, &[], prim::STR, s);
                        } else {
                            super::effects::getter_load(m, e, t, a, dst);
                        }
                        if !intrinsic_miss(m, a, NativeMiss::Load(dst)) {
                            opaque_member(m, dst);
                        }
                    }
                    (Key::Named(a), Some(_)) => {
                        // A container of primitives (split/match results,

                        // keys …) holds them under every key.
                        if what == "primbox" || what == "arraybox" {
                            m.add_prim(dst, prim::ALL);
                        }
                        // One that holds containers (`os.cpus()[0].times`,
                        // a template object's `raw`) holds them under a
                        // named key as under a computed one.
                        if what == "primbox" {
                            let held = m.field_any(t);
                            m.edge(held, dst);
                        }
                        // A host object of strings (`process.env`): an own
                        // value is a String, an absent key reads the chain
                        // (%Object.prototype%, `family_load`) or `undefined`.
                        if what == "stringrecord" {
                            m.add_prim(dst, prim::STR | prim::UNDEF);
                        }
                        family_load(m, t, fam, Some(what), a, dst);
                    }
                    (Key::Any(_), Some(_)) => unreachable!(),
                }
            }
            _ => {}
        },
        TokKind::ObjectProto if name.as_deref() == Some("constructor") || name.is_none() => {
            // `Object.prototype.constructor` is `Object` (ECMA-262
            // 20.1.3.1). A value that is another builtin's prototype also
            // holds that builtin's own token (`builtin_proto_value`,
            // `family_proto_value`, `prim_load`'s `__proto__`), whose read
            // gives its constructor (`Function.prototype`'s is `Function`,
            // E14); on a chain the object's kind says which one it is
            // (`chain_load`). A computed key whose shape excludes
            // `constructor` reads neither.
            if m.key_may_name_str(key, "constructor") {
                let b = m.tok(TokKind::Builtin(BuiltinNs::Object));
                m.add_tok(dst, b);
            }
            m.add_prim(dst, prim::UNDEF);
            if name.is_none() {
                // A computed key reads each of `Object.prototype`'s methods
                // its shape can spell (`t["__define" + s]`), as `family_any`
                // reads them under a key that may name any member.
                if members::object_proto_methods().any(|n| m.key_may_name_str(key, n)) {
                    let f = m.tok(TokKind::Builtin(BuiltinNs::ObjectProtoMethod));
                    m.add_tok(dst, f);
                }
                if m.key_may_name_str(key, "constructor") {
                    let ctor = m.atom("constructor");
                    if !intrinsic_miss(m, ctor, NativeMiss::Load(dst)) {
                        opaque_member(m, dst);
                    }
                }
            }
        }
        // A program object's lookup that reaches `Object.prototype`: a key
        // a store into ⊤ may have written there reads what was stored.
        TokKind::ObjectProto => {
            m.add_prim(dst, prim::UNDEF);
            let Key::Named(a) = key else { unreachable!() };
            object_proto_method_value(m, a, dst);
            if !intrinsic_miss(m, a, NativeMiss::Load(dst)) {
                opaque_member(m, dst);
            }
        }
        TokKind::ModNs(_) | TokKind::Proto(_) => m.add_prim(dst, prim::UNDEF),
        // A key the native prototype does not define: the chain goes on.
        TokKind::NativeProto(..) if native_skips(m, t, key, NativeMiss::Load(dst)) => {}
        // A realm constructor's prototype taken as a value
        // (`realm_proto_value`): what the realm declares on its chain, as an
        // object that declaration made reads it. A declared getter is no
        // shared value: it runs per receiver (`realm_proto_getter`).
        TokKind::NativeProto(..) if super::realm_proto_of(m, t).is_some() => {
            let born = super::realm_proto_of(m, t).unwrap();
            match key {
                Key::Named(a) if super::realm_proto_getter(m, t, a).is_some() => {}
                Key::Named(a) => family_load(m, t, Family::Opaque, Some(born.name), a, dst),
                Key::Any(_) => realm_proto_computed(m, t, born, key, dst),
            }
        }
        // A builtin's prototype object taken as a value (`builtin_proto_tok`):
        // its described members, as a receiver of its family reads them.
        TokKind::NativeProto(_, ns) if ns.and_then(proto_family).is_some() => {
            let (fam, what, _) = ns.and_then(proto_family).unwrap();
            match key {
                Key::Named(a) => family_load(m, t, fam, what, a, dst),
                Key::Any(_) => family_any(m, Some(t), fam, what, key, dst),
            }
        }
        // An intrinsic prototype the realm declares under its exact name
        // (`%AsyncGeneratorFunctionPrototype%`, `%GeneratorPrototype%`),
        // taken as a value: each key reads what that declaration gives it
        // (its `prototype` is `%AsyncGeneratorPrototype%`, an object, never
        // a builtin function). A write onto it stays booked as on any
        // native prototype, so the chains that pass it see it too.
        TokKind::NativeProto(..) if exact_realm_proto(m, t).is_some() => {
            let born = exact_realm_proto(m, t).unwrap();
            match key {
                Key::Named(a) => family_load(m, t, Family::Opaque, Some(born.name), a, dst),
                Key::Any(_) => realm_proto_computed(m, t, born, key, dst),
            }
        }
        // A builtin function value (or a bound function): the members of
        // `Function.prototype`; a computed key may name any of them.
        TokKind::BuiltinFn(_) | TokKind::Bound(_) if matches!(key, Key::Named(_)) => {
            if native_own_load(m, t, t, key, dst) {
                return;
            }
            let Key::Named(a) = key else { unreachable!() };
            family_load(m, t, Family::Function, None, a, dst);
        }
        // A builtin function value under a computed key: its own data
        // (`name`, `length`, what the program stored: `load_from`), or a
        // member of `Function.prototype`'s chain under a name the key may
        // spell.
        TokKind::BuiltinFn(_) | TokKind::Bound(_) => {
            m.add_prim(dst, prim::ALL);
            family_any(m, Some(t), Family::Function, None, key, dst);
            // A node module object its declaration gives as an own member
            // under a name the key may spell (the Module function's static
            // `_cache`: the program's require cache).
            for (k, ns, _) in declared_own_module_members(m, t) {
                if m.key_may_name_str(key, k) {
                    module_object_value(m, ns, dst);
                }
            }
        }
        TokKind::NativeProto(..) => {
            let bf = builtin_fn(m, "native proto / builtin fn computed key");
            m.add_tok(dst, bf);
            m.add_prim(dst, prim::ALL);
            // Rule OPROTO: a prototype the model does not describe answers
            // its own reads (no other token stands for it): any member, and
            // what a write onto a builtin prototype stored under the key.
            match key {
                Key::Named(a) => {
                    if !intrinsic_miss(m, a, NativeMiss::Load(dst)) {
                        opaque_member(m, dst);
                    }
                }
                Key::Any(_) => any_written(m, dst),
            }
            // A function's `constructor` is the Function constructor (E14);
            // a native prototype's is its native class (the builtin
            // function above).
            if m.key_may_name_str(key, "constructor")
                && !matches!(m.toks[t as usize], TokKind::NativeProto(..))
            {
                let fc = m.tok(TokKind::Builtin(BuiltinNs::Function));
                m.add_tok(dst, fc);
            }
        }
        TokKind::Top => {}
        // A read of `key` off the Proxy itself: its [[Get]] (10.5.8, the
        // `get` trap and the forward), with the Proxy as the receiver.
        TokKind::Proxy(p) => m.proxy_get_into(p, key, NO_NODE, dst),
    }
}
