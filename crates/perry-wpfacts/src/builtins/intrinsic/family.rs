//! Native families: the builtin receivers a NativeMember verdict is over,
//! and the members the realm describes for each.

use crate::builtins::*;

/// A family of builtin receivers a NativeMember verdict is over
/// (`derive::native_member`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NativeFamily {
    /// Primitive Strings.
    Str,
    /// Array exotic objects (`derive::exact_array`).
    Array,
    /// Collections of one kind (`Map`, `Set`, `WeakMap`, `WeakSet`).
    Collection(&'static str),
    /// RegExp objects. Their chain's members here are the methods the
    /// solve's RegExp call model describes (`regexp_described`): the one
    /// predicate both read.
    RegExp,
    /// Buffers. Only the methods the realm declares OWN on
    /// `Buffer.prototype` (`buffer_own_method`: the numeric readers,
    /// `equals`): the runtime's Buffer name dispatch runs them while that
    /// prototype's own shadow bit is clear, which a write onto it sets.
    Buffer,
    /// Primitive Numbers: a member is `%Number.prototype%`'s (ECMA-262
    /// 7.3.2 GetV: ToObject, then [[Get]] on the wrapper, which owns no
    /// string key).
    Num,
    /// Native Promise objects (`TmplKind::BObj { what: "Promise" }`, made
    /// by the realm: their [[Prototype]] is `%Promise.prototype%`).
    Promise,
    /// Primitive Booleans: a member is `%Boolean.prototype%`'s (7.3.2 GetV;
    /// a Boolean wrapper owns no property, 20.3.4). Only the absent-key
    /// claim (`derive::family_absent`) is over it; no NativeMember.
    Bool,
    /// Primitive BigInts: a member is `%BigInt.prototype%`'s (7.3.2 GetV;
    /// ToObject's BigInt wrapper owns no property, 21.2.4). As for
    /// Booleans, only the absent-key claim is over it.
    BigInt,
    /// Typed arrays (integer-indexed exotic objects, ECMA-262 10.4.5) the
    /// realm made (`TmplKind::BObj { what: "TypedArray" }`; their kind is
    /// not kept, so their [[Prototype]] is one of the kinds' prototypes,
    /// each of whose [[Prototype]] is `%TypedArray%.prototype`, 23.2.7).
    /// R9BIRTH7: reads only (`typed_array_read_member`); a call keeps its
    /// other reason.
    TypedArray,
    /// DataView objects the realm made (`TmplKind::BObj { what: "DataView" }`,
    /// [[Prototype]] `%DataView.prototype%`, 25.3.4). Calls of its numeric
    /// accessors only (`dataview_access`: `get*`/`set*`): codegen inlines a
    /// proven site (`lower_call/dataview_intrinsic.rs`); an unproven one
    /// keeps the runtime's direct entry, which tests the prototype itself.
    DataView,
    /// An object the runtime births as a declaration's `fresh(P)` result
    /// (`TmplKind::BObj { what: P }`, P a realm prototype such as
    /// `Storage.prototype`): its [[Prototype]] is P, and a member of it is
    /// one P declares own (`realm_entry(P).own`). Its own keys are the
    /// stores the solve saw (`derive::native_own_free`).
    Declared(&'static str),
}

impl NativeFamily {
    /// OrdinarySetWithOwnDescriptor refuses to create an own property
    /// over inherited non-writable data or an accessor without a setter
    /// (10.1.9.2). The caller checks that the intrinsic chain is intact.
    pub(crate) fn refuses_own_set(self, name: &str) -> bool {
        let start = super::locked_chain::native_chain_start(self.chain_holder());
        let Some(members::RealmFind::Own(p, _)) = start.map(|e| members::realm_chain_find(e, name))
        else {
            return false;
        };
        match p.value {
            perry_hir::realm_manifest::RealmOwnValue::Accessor { set, .. } => set.is_none(),
            _ => !p.writable,
        }
    }

    /// The own prototype a lookup on a value of the family passes before
    /// `Object.prototype`, by the kind name `native_chain` takes (as
    /// `chain_holder` names it for a receiver token).
    pub(crate) fn chain_holder(self) -> &'static str {
        match self {
            NativeFamily::Str => "String",
            NativeFamily::Array => "Array",
            NativeFamily::Collection(w) | NativeFamily::Declared(w) => w,
            NativeFamily::RegExp => "RegExp",
            NativeFamily::Buffer => "Buffer",
            NativeFamily::Num => "Number",
            NativeFamily::Promise => "Promise",
            NativeFamily::Bool => "Boolean",
            NativeFamily::BigInt => "BigInt",
            NativeFamily::TypedArray => "TypedArray",
            NativeFamily::DataView => "DataView",
        }
    }
}

/// A realm prototype `what` whose declared fresh objects form a
/// `NativeFamily::Declared` (whole-program only: a unit does not see the
/// other units' stores onto it).
pub(crate) fn declared_family(m: &Model, what: &str) -> bool {
    !m.unit_mode && what.ends_with(".prototype") && members::realm_entry(what).is_some()
}

/// An object the runtime births as a declaration's `fresh(P)` result for a
/// `NativeFamily::Declared` prototype P: an ordinary object for its own
/// String keys (perry-runtime keeps them as ordinary own properties; a Web
/// Storage item is mirrored as one, web_storage.rs `sync_named_property`),
/// so a shaped key writes only the names it admits (`shape_splits`).
pub(crate) fn declared_box(m: &Model, t: Tok) -> bool {
    matches!(m.toks[t as usize], TokKind::Obj(tm, _)
        if matches!(m.tmpls[tm as usize].kind, TmplKind::BObj { what, .. } if declared_family(m, what)))
}

/// Does the intrinsic chain of every value of `fam` define `name` before
/// the program writes anything (`members`): a function for a call (`call`),
/// a function or a data member for a read? A read of `constructor` is one
/// where the family's description holds it (R9READ6), never on a
/// `Declared` family; `__proto__` is none.
pub(crate) fn native_described(m: &Model, fam: NativeFamily, name: &str, call: bool) -> bool {
    let mem = match fam {
        // A method call only: a read of the member is the runtime's bound
        // closure, no value the description names.
        NativeFamily::Buffer => return call && buffer_own_method(m, name),
        NativeFamily::Str => members::intrinsic_member(Family::Str, name),
        NativeFamily::Array => members::intrinsic_member(Family::Array, name),
        NativeFamily::Collection(what) => members::collection_member(what, name),
        NativeFamily::RegExp if string_methods::regexp_described(name) => Some(Mem::Fn),
        NativeFamily::RegExp => regexp_slot_getter(name).map(Mem::Prim),
        NativeFamily::Num => members::intrinsic_member(Family::Num, name),
        NativeFamily::Promise => members::intrinsic_member(Family::Promise, name),
        NativeFamily::Bool => members::intrinsic_member(Family::Bool, name),
        NativeFamily::BigInt => members::intrinsic_member(Family::BigInt, name),
        NativeFamily::TypedArray => return !call && typed_array_read_member(name),
        NativeFamily::DataView => {
            return call
                && crate::builtins::collections::dataview_access(name).is_some()
        }
        // A member P declares own: a method (a call or a read of it), or an
        // accessor with a getter for a read. `constructor` is no member.
        NativeFamily::Declared(p) => {
            return name != "constructor"
                && members::realm_entry(p).is_some_and(|e| {
                    e.own.iter().any(|o| {
                        !o.symbol
                            && o.key == name
                            && match o.value {
                                perry_hir::realm_manifest::RealmOwnValue::Reference(_) => true,
                                perry_hir::realm_manifest::RealmOwnValue::Accessor {
                                    get, ..
                                } => !call && get.is_some(),
                                _ => false,
                            }
                    })
                })
        }
    };
    match mem {
        Some(Mem::Fn) => true,
        // R9READ6: a read of a family prototype's `constructor` is the family's
        // intrinsic constructor (a data property, e.g. 23.1.3.4).
        Some(Mem::Prim(_) | Mem::Ctor) => !call,
        _ => false,
    }
}

/// R9BIRTH7: a key whose [[Get]] on every typed array names one builtin
/// member whatever its kind: `BYTES_PER_ELEMENT`, a non-writable,
/// non-configurable data property of every kind's prototype (23.2.7.2),
/// or a key the realm declares on `%TypedArray%.prototype` (its accessors
/// `length`, `byteLength`, `byteOffset`, `buffer`, 23.2.3; its methods)
/// that no kind's prototype holds (each holds only `constructor` and
/// `BYTES_PER_ELEMENT`; `Uint8Array.prototype` also its base64/hex
/// methods). And `constructor`, each kind's own constructor (R9READ8).
fn typed_array_read_member(name: &str) -> bool {
    if name == "BYTES_PER_ELEMENT" {
        return true;
    }
    // R9READ8: each kind's prototype owns `constructor`, a data property
    // whose value is that kind's constructor (23.2.6.2 / 23.2.7.2): with no
    // own `constructor` on the receiver and no write onto a builtin
    // prototype (the caller's checks) the read is one of the kinds'
    // intrinsic constructors, a closed set of builtin function values.
    if name == "constructor" {
        return true;
    }
    if name.starts_with(WK_PREFIX) {
        return false;
    }
    let on = |e: &str| {
        members::realm_entry(e)
            .is_some_and(|e| e.own.iter().any(|p| members::realm_key_is(p, name)))
    };
    on("%TypedArray%.prototype") && !on("Uint8Array.prototype")
}

/// A read-only accessor of `%RegExp.prototype%` whose getter reads only
/// internal slots of its receiver (ECMA-262 22.2.6: `source` reads
/// [[OriginalSource]], each flag getter [[OriginalFlags]] through
/// RegExpHasFlag): no [[Get]] on the receiver, so no program value decides
/// it. Not `flags` (22.2.6.4 reads the flag keys through [[Get]], which an
/// own definition on the receiver changes), not `lastIndex` (an own
/// writable data property of each RegExp object).
fn regexp_slot_getter(name: &str) -> Option<u16> {
    use crate::model::prim;
    match name {
        "source" => Some(prim::STR),
        "global" | "ignoreCase" | "multiline" | "dotAll" | "unicode" | "unicodeSets" | "sticky"
        | "hasIndices" => Some(prim::BOOL),
        _ => None,
    }
}

/// A method the realm declares an OWN data member of `Buffer.prototype`
/// (its native, no accessor). A method past it is %TypedArray%'s, which
/// another prototype's writes decide: no Buffer NativeMember.
fn buffer_own_method(m: &Model, name: &str) -> bool {
    m.declarations
        .named("Buffer.prototype", m)
        .and_then(|h| m.declarations.property(h, name, m))
        .is_some_and(|p| p.native.is_some() && p.get.is_none() && p.set.is_none())
}
