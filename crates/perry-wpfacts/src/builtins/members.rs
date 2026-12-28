//! The members of the intrinsic prototypes (ECMA-262, Annex B included):
//! what a builtin object or a primitive reads under a named key before the
//! program writes anything. A name no intrinsic of the family's chain
//! defines is absent (`undefined`; a TypeError when called); a function
//! member is an opaque builtin function value; a data member has its kind.
//! The chain of every family ends in `Object.prototype`.
//!
//! The description decides the lookup only while the key may not have been
//! written onto a builtin prototype (`builtins::intrinsic_written`): a
//! program-written key reads the opaque member, as a native prototype's does
//! (`native_skips`).

use crate::model::*;
use perry_abi::lock::LockHolder;
use perry_hir::realm_manifest::{
    RealmEffect, RealmEntry, RealmKind, RealmOperand, RealmOwn, RealmOwnValue, RealmSlotRoot,
};

/// A member of an intrinsic prototype.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mem {
    /// A builtin function value.
    Fn,
    /// A data property or accessor whose value is a primitive of these kinds.
    Prim(u16),
    /// A shared null-prototype record with declared primitive data fields.
    NullRecord(&'static str),
    /// The family's constructor (`constructor`).
    Ctor,
    /// `__proto__`: the prototype object itself.
    Proto,
}

/// A family of builtin objects: which intrinsic prototype chain it has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Family {
    /// A plain object (`Object.prototype` only).
    Object,
    Function,
    Array,
    Str,
    Num,
    Bool,
    Sym,
    BigInt,
    /// Map, Set, WeakMap, WeakSet (one template kind, `Collection`).
    Collection,
    /// A builtin iterator (array/Map/Set/string/regexp iterators, iterator
    /// helpers, generators' `return`/`throw` included).
    Iterator,
    Promise,
    Error,
    /// A container the model fills with primitives or JSON values: the
    /// array (and iterator) protocol over it, as `bobj_method` routes it.
    Box,
    /// `Object(v)`: a wrapper object of any primitive, or `v` itself.
    Wrapper,
    /// A family the model does not describe (Date, RegExp, typed arrays,
    /// URL, timers …): every name is a member, as before.
    Opaque,
}

const OBJECT: &[(&str, Mem)] = &[
    ("constructor", Mem::Ctor),
    ("hasOwnProperty", Mem::Fn),
    ("isPrototypeOf", Mem::Fn),
    ("propertyIsEnumerable", Mem::Fn),
    ("toLocaleString", Mem::Fn),
    ("toString", Mem::Fn),
    ("valueOf", Mem::Fn),
    ("__proto__", Mem::Proto),
    ("__defineGetter__", Mem::Fn),
    ("__defineSetter__", Mem::Fn),
    ("__lookupGetter__", Mem::Fn),
    ("__lookupSetter__", Mem::Fn),
];

const FUNCTION: &[(&str, Mem)] = &[
    ("apply", Mem::Fn),
    ("bind", Mem::Fn),
    ("call", Mem::Fn),
    ("constructor", Mem::Ctor),
    ("length", Mem::Prim(prim::NUM)),
    ("name", Mem::Prim(prim::STR)),
    ("toString", Mem::Fn),
    (WK_HAS_INSTANCE, Mem::Fn),
    // %Function.prototype%'s `arguments` and `caller` accessors, whose
    // getter and setter always throw (ECMA-262 10.2.4
    // AddRestrictedFunctionProperties): a getter the model lists as a
    // method (`loads::family_member` runs its declaration).
    ("arguments", Mem::Fn),
    ("caller", Mem::Fn),
];

const ARRAY: &[(&str, Mem)] = &[
    ("at", Mem::Fn),
    ("concat", Mem::Fn),
    ("constructor", Mem::Ctor),
    ("copyWithin", Mem::Fn),
    ("entries", Mem::Fn),
    ("every", Mem::Fn),
    ("fill", Mem::Fn),
    ("filter", Mem::Fn),
    ("find", Mem::Fn),
    ("findIndex", Mem::Fn),
    ("findLast", Mem::Fn),
    ("findLastIndex", Mem::Fn),
    ("flat", Mem::Fn),
    ("flatMap", Mem::Fn),
    ("forEach", Mem::Fn),
    ("includes", Mem::Fn),
    ("indexOf", Mem::Fn),
    ("join", Mem::Fn),
    ("keys", Mem::Fn),
    ("lastIndexOf", Mem::Fn),
    ("length", Mem::Prim(prim::NUM)),
    ("map", Mem::Fn),
    ("pop", Mem::Fn),
    ("push", Mem::Fn),
    ("reduce", Mem::Fn),
    ("reduceRight", Mem::Fn),
    ("reverse", Mem::Fn),
    ("shift", Mem::Fn),
    ("slice", Mem::Fn),
    ("some", Mem::Fn),
    ("sort", Mem::Fn),
    ("splice", Mem::Fn),
    ("toLocaleString", Mem::Fn),
    ("toReversed", Mem::Fn),
    ("toSorted", Mem::Fn),
    ("toSpliced", Mem::Fn),
    ("toString", Mem::Fn),
    ("unshift", Mem::Fn),
    ("values", Mem::Fn),
    ("with", Mem::Fn),
    (super::WK_ITERATOR, Mem::Fn),
    (
        "@@__perry_wk_unscopables",
        Mem::NullRecord("Array.prototype[\"@@unscopables\"]"),
    ),
];

const STRING: &[(&str, Mem)] = &[
    ("at", Mem::Fn),
    ("charAt", Mem::Fn),
    ("charCodeAt", Mem::Fn),
    ("codePointAt", Mem::Fn),
    ("concat", Mem::Fn),
    ("constructor", Mem::Ctor),
    ("endsWith", Mem::Fn),
    ("includes", Mem::Fn),
    ("indexOf", Mem::Fn),
    ("isWellFormed", Mem::Fn),
    ("lastIndexOf", Mem::Fn),
    ("length", Mem::Prim(prim::NUM)),
    ("localeCompare", Mem::Fn),
    ("match", Mem::Fn),
    ("matchAll", Mem::Fn),
    ("normalize", Mem::Fn),
    ("padEnd", Mem::Fn),
    ("padStart", Mem::Fn),
    ("repeat", Mem::Fn),
    ("replace", Mem::Fn),
    ("replaceAll", Mem::Fn),
    ("search", Mem::Fn),
    ("slice", Mem::Fn),
    ("split", Mem::Fn),
    ("startsWith", Mem::Fn),
    ("substring", Mem::Fn),
    ("toLocaleLowerCase", Mem::Fn),
    ("toLocaleUpperCase", Mem::Fn),
    ("toLowerCase", Mem::Fn),
    ("toString", Mem::Fn),
    ("toUpperCase", Mem::Fn),
    ("toWellFormed", Mem::Fn),
    ("trim", Mem::Fn),
    ("trimEnd", Mem::Fn),
    ("trimStart", Mem::Fn),
    ("valueOf", Mem::Fn),
    (super::WK_ITERATOR, Mem::Fn),
    // Annex B.
    ("substr", Mem::Fn),
    ("anchor", Mem::Fn),
    ("big", Mem::Fn),
    ("blink", Mem::Fn),
    ("bold", Mem::Fn),
    ("fixed", Mem::Fn),
    ("fontcolor", Mem::Fn),
    ("fontsize", Mem::Fn),
    ("italics", Mem::Fn),
    ("link", Mem::Fn),
    ("small", Mem::Fn),
    ("strike", Mem::Fn),
    ("sub", Mem::Fn),
    ("sup", Mem::Fn),
    ("trimLeft", Mem::Fn),
    ("trimRight", Mem::Fn),
];

const NUMBER: &[(&str, Mem)] = &[
    ("constructor", Mem::Ctor),
    ("toExponential", Mem::Fn),
    ("toFixed", Mem::Fn),
    ("toLocaleString", Mem::Fn),
    ("toPrecision", Mem::Fn),
    ("toString", Mem::Fn),
    ("valueOf", Mem::Fn),
];

const BOOLEAN: &[(&str, Mem)] = &[
    ("constructor", Mem::Ctor),
    ("toString", Mem::Fn),
    ("valueOf", Mem::Fn),
];

const SYMBOL: &[(&str, Mem)] = &[
    ("constructor", Mem::Ctor),
    ("description", Mem::Prim(prim::STR | prim::UNDEF)),
    ("toString", Mem::Fn),
    ("valueOf", Mem::Fn),
    (WK_TO_PRIMITIVE, Mem::Fn),
    ("@@__perry_wk_toStringTag", Mem::Prim(prim::STR)),
];

const BIGINT: &[(&str, Mem)] = &[
    ("constructor", Mem::Ctor),
    ("toLocaleString", Mem::Fn),
    ("toString", Mem::Fn),
    ("valueOf", Mem::Fn),
    ("@@__perry_wk_toStringTag", Mem::Prim(prim::STR)),
];

/// Map, Set, WeakMap and WeakSet together (`Collection` is one kind).
const COLLECTION: &[(&str, Mem)] = &[
    ("add", Mem::Fn),
    ("clear", Mem::Fn),
    ("constructor", Mem::Ctor),
    ("delete", Mem::Fn),
    ("difference", Mem::Fn),
    ("entries", Mem::Fn),
    ("forEach", Mem::Fn),
    ("get", Mem::Fn),
    ("getOrInsert", Mem::Fn),
    ("getOrInsertComputed", Mem::Fn),
    ("has", Mem::Fn),
    ("intersection", Mem::Fn),
    ("isDisjointFrom", Mem::Fn),
    ("isSubsetOf", Mem::Fn),
    ("isSupersetOf", Mem::Fn),
    ("keys", Mem::Fn),
    ("set", Mem::Fn),
    ("size", Mem::Prim(prim::NUM)),
    ("symmetricDifference", Mem::Fn),
    ("union", Mem::Fn),
    ("values", Mem::Fn),
    (super::WK_ITERATOR, Mem::Fn),
    ("@@__perry_wk_toStringTag", Mem::Prim(prim::STR)),
];

/// %IteratorPrototype%, the iterator helpers, and the concrete builtin
/// iterators' `next` (generators add `return`/`throw`).
const ITERATOR: &[(&str, Mem)] = &[
    ("constructor", Mem::Ctor),
    ("drop", Mem::Fn),
    ("every", Mem::Fn),
    ("filter", Mem::Fn),
    ("find", Mem::Fn),
    ("flatMap", Mem::Fn),
    ("forEach", Mem::Fn),
    ("includes", Mem::Fn),
    ("join", Mem::Fn),
    ("map", Mem::Fn),
    ("next", Mem::Fn),
    ("reduce", Mem::Fn),
    ("return", Mem::Fn),
    ("some", Mem::Fn),
    ("take", Mem::Fn),
    ("throw", Mem::Fn),
    ("toArray", Mem::Fn),
    (super::WK_ITERATOR, Mem::Fn),
    ("@@__perry_wk_dispose", Mem::Fn),
    ("@@__perry_wk_toStringTag", Mem::Prim(prim::STR)),
];

const PROMISE: &[(&str, Mem)] = &[
    ("catch", Mem::Fn),
    ("constructor", Mem::Ctor),
    ("finally", Mem::Fn),
    ("then", Mem::Fn),
    ("@@__perry_wk_toStringTag", Mem::Prim(prim::STR)),
];

const ERROR: &[(&str, Mem)] = &[
    ("constructor", Mem::Ctor),
    ("message", Mem::Prim(prim::STR)),
    ("name", Mem::Prim(prim::STR)),
    ("toString", Mem::Fn),
];

fn find(set: &[(&str, Mem)], name: &str) -> Option<Mem> {
    set.iter().find(|(n, _)| *n == name).map(|&(_, m)| m)
}

/// The member `name` of the family's own intrinsic prototype (before
/// `Object.prototype`).
pub(super) fn own(fam: Family, name: &str) -> Option<Mem> {
    match fam {
        Family::Object => None,
        Family::Function => find(FUNCTION, name),
        Family::Array => find(ARRAY, name),
        Family::Str => find(STRING, name),
        Family::Num => find(NUMBER, name),
        Family::Bool => find(BOOLEAN, name),
        Family::Sym => find(SYMBOL, name),
        Family::BigInt => find(BIGINT, name),
        Family::Collection => find(COLLECTION, name),
        Family::Iterator => find(ITERATOR, name),
        Family::Promise => find(PROMISE, name),
        Family::Error => find(ERROR, name),
        Family::Box => find(ARRAY, name).or_else(|| find(ITERATOR, name)),
        Family::Wrapper => [STRING, NUMBER, BOOLEAN, SYMBOL, BIGINT]
            .iter()
            .find_map(|s| find(s, name)),
        Family::Opaque => Some(Mem::Fn),
    }
}

/// The member `name` on the family's chain: its own intrinsic prototype,
/// then `Object.prototype`. `None`: no intrinsic of the chain defines it.
/// The methods `Object.prototype` holds (`OBJECT`'s functions): what a
/// computed key may read there when its shape can spell one of them.
pub(super) fn object_proto_methods() -> impl Iterator<Item = &'static str> {
    OBJECT
        .iter()
        .filter(|(_, mem)| matches!(mem, Mem::Fn))
        .map(|(key, _)| *key)
}

/// `Object.prototype` holds `name` as one of its builtin methods: an own
/// data property whose value is a builtin function (not `__proto__`'s
/// accessor, not `constructor`).
pub(crate) fn object_proto_method(name: &str) -> bool {
    find(OBJECT, name) == Some(Mem::Fn)
}

/// `Object.prototype` holds `name` as an intrinsic member.
pub(crate) fn object_proto_has(name: &str) -> bool {
    find(OBJECT, name).is_some()
}

pub(super) fn member(fam: Family, name: &str) -> Option<Mem> {
    own(fam, name).or_else(|| find(OBJECT, name))
}

/// The realm prototypes a value of family `fam` (kind `what`) may have
/// when it is a primitive or a primitive wrapper (`loads::wrapper_member`):
/// its kind's prototype; `Object(value)` (20.1.1.1) of a primitive of any
/// kind is a wrapper of that kind (7.1.18 ToObject), and of `undefined` or
/// `null` an ordinary object. `None`: any other value.
pub(super) fn wrapper_protos(fam: Family, what: Option<&str>) -> Option<&'static [&'static str]> {
    const PRIMS: [&str; 5] = [
        "String.prototype",
        "Number.prototype",
        "Boolean.prototype",
        "Symbol.prototype",
        "BigInt.prototype",
    ];
    Some(match (fam, what) {
        (Family::Str, None) | (Family::Wrapper, Some("BoxedString")) => &PRIMS[0..1],
        (Family::Num, None) | (Family::Wrapper, Some("BoxedNumber")) => &PRIMS[1..2],
        (Family::Bool, None) | (Family::Wrapper, Some("BoxedBoolean")) => &PRIMS[2..3],
        (Family::Sym, None) | (Family::Wrapper, Some("BoxedSymbol")) => &PRIMS[3..4],
        (Family::BigInt, None) | (Family::Wrapper, Some("BoxedBigInt")) => &PRIMS[4..5],
        (Family::Wrapper, Some("Object(prim)")) => &PRIMS,
        // `Object()` of no value or of `undefined` / `null`
        // (`object_ctor_result`): an ordinary object.
        (Family::Wrapper, Some("Object()")) => &["Object.prototype"],
        _ => return None,
    })
}

/// `name` is a member of some described builtin family (`length`, `size`,
/// `name`, `then`, ...): a key every program reads off builtins too (I32 at
/// rest, PR C: such a key is never a field lane, `rest_fields`).
pub(crate) fn builtin_member_name(name: &str) -> bool {
    [
        Family::Object,
        Family::Function,
        Family::Array,
        Family::Str,
        Family::Num,
        Family::Bool,
        Family::Sym,
        Family::BigInt,
        Family::Collection,
        Family::Iterator,
        Family::Promise,
        Family::Error,
    ]
    .into_iter()
    .any(|f| member(f, name).is_some())
}

/// The families of a primitive mask (`null`/`undefined` have none).
pub(crate) fn prim_families(p: u16) -> impl Iterator<Item = Family> {
    [
        (prim::STR, Family::Str),
        (prim::NUM, Family::Num),
        (prim::BOOL, Family::Bool),
        (prim::SYMBOL, Family::Sym),
        (prim::BIGINT, Family::BigInt),
    ]
    .into_iter()
    .filter(move |(b, _)| p & b != 0)
    .map(|(_, f)| f)
}

/// The member `name` on the chain of any kind in `p`: a function on one
/// kind's chain decides (a call of it may run), else a data member's kinds.
pub(super) fn prim_member(p: u16, name: &str) -> Option<Mem> {
    let mut out = None;
    for fam in prim_families(p) {
        match (member(fam, name), out) {
            (Some(Mem::Fn), _) => return Some(Mem::Fn),
            (Some(m), None) => out = Some(m),
            (Some(Mem::Prim(a)), Some(Mem::Prim(b))) => out = Some(Mem::Prim(a | b)),
            _ => {}
        }
    }
    out
}

/// The keys of each collection kind's own prototype (ECMA-262 24.1-24.4,
/// the Set methods of ES2025): `COLLECTION` is their union, which the
/// solve's lookups take (a template knows its kind, a lookup through
/// `ObjectProto` does not).
const MAP_KEYS: &[&str] = &[
    "clear",
    "constructor",
    "delete",
    "entries",
    "forEach",
    "get",
    "getOrInsert",
    "getOrInsertComputed",
    "has",
    "keys",
    "set",
    "size",
    "values",
    super::WK_ITERATOR,
    "@@__perry_wk_toStringTag",
];
const SET_KEYS: &[&str] = &[
    "add",
    "clear",
    "constructor",
    "delete",
    "difference",
    "entries",
    "forEach",
    "has",
    "intersection",
    "isDisjointFrom",
    "isSubsetOf",
    "isSupersetOf",
    "keys",
    "size",
    "symmetricDifference",
    "union",
    "values",
    super::WK_ITERATOR,
    "@@__perry_wk_toStringTag",
];
const WEAKMAP_KEYS: &[&str] = &[
    "constructor",
    "delete",
    "get",
    "getOrInsert",
    "getOrInsertComputed",
    "has",
    "set",
    "@@__perry_wk_toStringTag",
];
const WEAKSET_KEYS: &[&str] = &[
    "add",
    "constructor",
    "delete",
    "has",
    "@@__perry_wk_toStringTag",
];

/// The member `name` on the chain of a collection of kind `what` (`Map`,
/// `Set`, `WeakMap`, `WeakSet`): its own prototype's, then
/// `Object.prototype`'s. `None`: absent, or no collection kind.
pub(super) fn collection_member(what: &str, name: &str) -> Option<Mem> {
    let keys = match what {
        "Map" => MAP_KEYS,
        "Set" => SET_KEYS,
        "WeakMap" => WEAKMAP_KEYS,
        "WeakSet" => WEAKSET_KEYS,
        _ => return None,
    };
    if keys.contains(&name) {
        return find(COLLECTION, name);
    }
    // Another kind's member is absent here; `Object.prototype` is on every chain.
    match find(COLLECTION, name) {
        Some(_) => None,
        None => find(OBJECT, name),
    }
}

/// [`locked_read`]'s `what` for a `Function`-family value whose chain is
/// `Function.prototype` only: a parentless class constructor (a class is
/// never an async or generator function), or a function the prototype-kind
/// predicate (`perry_hir::fn_proto::FnProtoKind::Function`) says is born
/// with `%Function.prototype%` (a plain function, arrow, method, accessor).
pub(super) const FN_PROTO_ONLY: &str = "Function.prototype chain";

/// DEC 250: is a read of `name` on the intrinsic chain of a value of
/// family `fam` (a collection of kind `what`) final, so that no write the
/// program can make (compiled, interpreted or unknown code alike) changes
/// what it finds? The runtime refuses (TypeError at the store) to replace,
/// delete or redefine a member the image gives an intrinsic prototype
/// (`builtin_proto::locked_family`, except `constructor`) and to add a key
/// to `Object.prototype` (`add_locked`). So the read is final when the key
/// is not `constructor` and either an own member of the family's own
/// prototype, that prototype being one of the locked families, or the
/// lookup passes no prototype but `Object.prototype` (a plain object: its
/// members and its absent keys alike). Not final where a family stands for
/// prototypes the runtime leaves open: a function's chain may pass the
/// async/generator function prototypes or a bound target's, the iterator
/// family the Map/Set/String/RegExp iterators' and generators', the error
/// family the `TypeError.prototype`s, `Object(v)` may be `v`, and the
/// undescribed families have no member list here. A key the lookup finds
/// past an add-open prototype (`hasOwnProperty` of an array) may be added
/// there and is not final either.
///
/// The add lock (`add_locked`: `Object.prototype`, `Function.prototype`)
/// makes every key final on a chain that passes no other prototype: a
/// plain object's under any key, a number key (`NUM_KEY`) and a computed
/// one (`STAR_KEY`, the `constructor` it may name aside) included; a
/// function's whose chain is `Function.prototype` only (`FN_PROTO_ONLY`:
/// a parentless class constructor, a plain function, arrow or method; not
/// an async or generator function, whose own intrinsic prototype takes
/// adds). An array's chain refuses index adds on both of its prototypes
/// (`refuse_index_add`): a number key is final there, a named absent key
/// is not (`Array.prototype` takes named adds).
pub(super) fn locked_read(fam: Family, what: Option<&str>, name: &str) -> bool {
    use perry_abi::BuiltinProto as P;
    // The locked prototypes the lookup passes before `Object.prototype`
    // (which follows on every chain), each with whether `name` is one of its
    // image members.
    let own_member = || own(fam, name).is_some();
    let chain: &[(LockHolder, bool)] = match fam {
        Family::Object => &[],
        Family::Function if what == Some(FN_PROTO_ONLY) => {
            &[(LockHolder::Proto(P::Function), own_member())]
        }
        Family::Array => &[(LockHolder::Proto(P::Array), own_member())],
        Family::Str => &[(LockHolder::Proto(P::String), own_member())],
        Family::Num => &[(LockHolder::Proto(P::Number), own_member())],
        Family::Bool => &[(LockHolder::Proto(P::Boolean), own_member())],
        Family::Sym => &[(LockHolder::Proto(P::Symbol), own_member())],
        Family::BigInt => &[(LockHolder::Proto(P::BigInt), own_member())],
        Family::Promise => &[(LockHolder::Proto(P::Promise), own_member())],
        Family::Collection => {
            let (proto, keys) = match what {
                Some("Map") => (P::Map, MAP_KEYS),
                Some("Set") => (P::Set, SET_KEYS),
                Some("WeakMap") => (P::WeakMap, WEAKMAP_KEYS),
                Some("WeakSet") => (P::WeakSet, WEAKSET_KEYS),
                _ => return false,
            };
            let image = keys.contains(&name) && find(COLLECTION, name).is_some();
            &[(LockHolder::Proto(proto), image)]
        }
        // An array iterator's chain: `%ArrayIteratorPrototype%`, then
        // `%IteratorPrototype%`. The iterator family's member list is the
        // union of every iterator kind, so it names neither holder's image;
        // both holders are add-locked, where an image member and an absent
        // key are final alike, so the answer does not depend on it. The
        // Map/Set/String iterator prototypes and the iterator helpers' take
        // adds: no other iterator kind is final.
        // A container the model fills: the chain its creator gave it
        // (`box_chain`). An ordinary object passes `Object.prototype` only,
        // an array `Array.prototype` first; a null-prototype object has no
        // chain, so nothing the program writes reaches a read past its own
        // keys.
        Family::Box => match what.map_or(BoxChain::Unknown, box_chain) {
            BoxChain::Object => &[],
            BoxChain::Array => &[(
                LockHolder::Proto(P::Array),
                own(Family::Array, name).is_some(),
            )],
            BoxChain::Null => return true,
            BoxChain::Unknown => return false,
        },
        Family::Iterator if what == Some(ARRAY_ITERATOR) => &[
            (LockHolder::ArrayIterator, false),
            (LockHolder::Iterator, false),
        ],
        Family::Function | Family::Iterator | Family::Error | Family::Wrapper | Family::Opaque => {
            return false;
        }
    };
    // The lock's one decision on each prototype the lookup passes: a read
    // there is final when no store the program can make there succeeds
    // (`store_admitted`); an image member ends the lookup, an absent key goes
    // on to the next prototype.
    for &(holder, image) in chain {
        if store_admitted(holder, name, image) {
            return false;
        }
        if image && name != "constructor" {
            return true;
        }
    }
    !store_admitted(
        LockHolder::Proto(P::Object),
        name,
        find(OBJECT, name).is_some(),
    )
}

/// DEC 250, the solver's one question about a write onto a built-in
/// prototype: can a store of key `name` onto locked holder `holder` succeed
/// at run time (`image`: the realm image gives `holder` the key)? It asks
/// the runtime's own decision (`perry_abi::lock::refuses`): replacing an
/// image member is refused, adding a key is refused on the add-locked
/// prototypes (an index on `Array.prototype`, a `return` on the Map, Set and
/// String iterator prototypes too), `constructor` is exempt.
/// A refused store throws a TypeError and writes nothing, so a read the
/// store would change is final ([`locked_read`]), and a store into ⊤ (which
/// may be the holder) writes nothing there. Where the runtime admits the
/// store the caller keeps the write.
pub(crate) fn store_admitted(holder: LockHolder, name: &str, image: bool) -> bool {
    use perry_abi::lock::{LockKey, LockMutation, read_by_close, refuses};
    let (key, mutation) = if name == "constructor" {
        (LockKey::Constructor, LockMutation::Replace)
    } else if image {
        (LockKey::Image, LockMutation::Replace)
    } else if name == crate::model::NUM_KEY
        || perry_abi::canonical_array_index_bytes(name.as_bytes()).is_some()
    {
        (LockKey::Index, LockMutation::Add)
    } else if read_by_close(name) {
        (LockKey::Close, LockMutation::Add)
    } else {
        (LockKey::Absent, LockMutation::Add)
    };
    !refuses(holder, key, mutation)
}

/// `derive`'s NativeMember lookup: the member `name` on the chain of every
/// value of family `fam` (an exact Array, a primitive String or Number, a
/// native Promise).
pub(super) fn intrinsic_member(fam: Family, name: &str) -> Option<Mem> {
    match fam {
        Family::Array | Family::Str | Family::Num | Family::Promise => member(fam, name),
        _ => None,
    }
}

/// Builtin iterator template kinds (`TmplKind::BObj::what`, family
/// `Iterator`): the iterator's intrinsic prototype, when the model knows it.
pub(crate) const ANY_ITERATOR: &str = "Iterator";
/// `%ArrayIteratorPrototype%` (`extends %IteratorPrototype%`): the runtime
/// seals and add-locks both (`builtin_proto.rs` `add_locked`:
/// `ITERATOR_FAMILY`, `ARRAY_ITERATOR_FAMILY`), so past them the chain is
/// `Object.prototype`, add-locked too: every read but `constructor` is
/// final (`locked_read`).
pub(crate) const ARRAY_ITERATOR: &str = "ArrayIterator";
pub(crate) const MAP_ITERATOR: &str = "MapIterator";
pub(crate) const SET_ITERATOR: &str = "SetIterator";
/// `%StringIteratorPrototype%` (22.1.5.1), what `String.prototype[@@iterator]`
/// (22.1.3.36) gives its iterator.
pub(crate) const STRING_ITERATOR: &str = "StringIterator";
/// `%RegExpStringIteratorPrototype%` (22.2.9.2), what
/// `RegExp.prototype[@@matchAll]` (22.2.6.9) gives its iterator.
pub(crate) const REGEXP_STRING_ITERATOR: &str = "RegExpStringIterator";
/// `%AsyncFromSyncIteratorPrototype%` (27.1.6.2), the wrapper
/// CreateAsyncFromSyncIterator (27.1.6.1) makes for a `for await` over a
/// sync iterable (perry-runtime `async_from_sync_wrap_iterator`): `next`,
/// `return` and `throw` settle promises of iterator results.
pub(crate) const ASYNC_FROM_SYNC_ITERATOR: &str = "AsyncFromSyncIterator";

/// The intrinsic prototype of builtin object kind `what` whose image members
/// the runtime locks while it takes adds: `%MapIteratorPrototype%`,
/// `%SetIteratorPrototype%`, `%StringIteratorPrototype%` (`builtin_proto.rs`
/// `MAP_ITERATOR_FAMILY`, `SET_ITERATOR_FAMILY`, `STRING_ITERATOR_FAMILY`),
/// `RegExp.prototype` and `Date.prototype` (`seal_realm` seals every
/// `BuiltinProto`). Its realm-table name and its
/// lock holder (`perry_abi::lock`), for `builtins::locked_chain_read` and
/// `builtins::native_locked`: a read of an image member there is final, an
/// absent key is not (but `return` on the three iterator prototypes:
/// `LockHolder::close_locked`).
pub(crate) fn image_locked_prototype(what: &str) -> Option<(&'static str, LockHolder)> {
    use perry_abi::BuiltinProto as P;
    match what {
        MAP_ITERATOR => Some(("%MapIteratorPrototype%", LockHolder::MapIterator)),
        SET_ITERATOR => Some(("%SetIteratorPrototype%", LockHolder::SetIterator)),
        STRING_ITERATOR => Some(("%StringIteratorPrototype%", LockHolder::StringIterator)),
        REGEXP_STRING_ITERATOR => Some((
            "%RegExpStringIteratorPrototype%",
            LockHolder::RegExpStringIterator,
        )),
        "RegExp" => Some(("RegExp.prototype", LockHolder::Proto(P::RegExp))),
        "Date" => Some(("Date.prototype", LockHolder::Proto(P::Date))),
        _ => None,
    }
}

/// Rule R-BORN-ITER: the iterator kind whose intrinsic prototype is `proto`
/// (`image_locked_prototype` read backwards, and `%ArrayIteratorPrototype%`),
/// `None` when `proto` is no builtin iterator prototype the solver has a kind
/// for.
pub(crate) fn iterator_kind_of_prototype(proto: &str) -> Option<&'static str> {
    if proto == "%ArrayIteratorPrototype%" {
        return Some(ARRAY_ITERATOR);
    }
    [
        MAP_ITERATOR,
        SET_ITERATOR,
        STRING_ITERATOR,
        REGEXP_STRING_ITERATOR,
    ]
    .into_iter()
    .find(|k| image_locked_prototype(k).is_some_and(|(p, _)| p == proto))
}

/// The iterator kind a collection of kind `what` (`Map`/`Set`) gives.
pub(super) fn collection_iterator(what: &str) -> &'static str {
    match what {
        "Map" => MAP_ITERATOR,
        "Set" => SET_ITERATOR,
        _ => ANY_ITERATOR,
    }
}

/// The family of a builtin object template kind (`TmplKind::BObj::what`).
pub(crate) fn bobj_family(what: &str) -> Family {
    match what {
        "Map" | "Set" | "WeakMap" | "WeakSet" => Family::Collection,
        ANY_ITERATOR
        | ARRAY_ITERATOR
        | MAP_ITERATOR
        | SET_ITERATOR
        | STRING_ITERATOR
        | REGEXP_STRING_ITERATOR
        | ASYNC_FROM_SYNC_ITERATOR => Family::Iterator,
        "Promise" => Family::Promise,
        "Error" => Family::Error,
        "IterResult"
        | "settledRecord"
        | "unresolved namespace"
        | "CjsParent"
        | "CjsRecord"
        | "require.cache"
        | "require.extensions" => Family::Object,
        "primbox" | "arraybox" | "keys" | "json" | "descriptor" | "descriptors" | "groups"
        | "fromEntries" | "mapGroups" | "hostrecord" | "stringrecord" | "nullrecord" => Family::Box,
        "Object()" | "Object(prim)" | "BoxedNumber" | "BoxedString" | "BoxedBoolean"
        | "BoxedSymbol" | "BoxedBigInt" => Family::Wrapper,
        _ => Family::Opaque,
    }
}

/// The [[Prototype]] a `Family::Box` value of kind `what` is born with:
/// the one its creator allocates it with. `JSON.parse` objects (its arrays
/// are `TmplKind::Arr`), property descriptors and `Object.fromEntries`
/// results are ordinary objects (`OrdinaryObjectCreate(%Object.prototype%)`);
/// own-keys results are arrays (`CreateArrayFromList`); a match's `groups`
/// and an `Object.groupBy` result have a null prototype (`perex_results.rs`
/// `null_groups`, `groupby.rs`). The result of an undescribed method
/// (`primbox`) has no chain the model describes. (A `Map.groupBy` result is
/// a Map, `Family::Collection`, not a box.)
pub(crate) fn box_chain(what: &str) -> BoxChain {
    match what {
        "json" | "descriptor" | "descriptors" | "fromEntries" | "hostrecord" | "stringrecord" => {
            BoxChain::Object
        }
        "keys" | "arraybox" => BoxChain::Array,
        "groups" | "nullrecord" => BoxChain::Null,
        _ => BoxChain::Unknown,
    }
}

/// [`box_chain`]'s answer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum BoxChain {
    Object,
    Array,
    Null,
    Unknown,
}

/// A canonical array index (`"0"`, `"17"`): an element, not a member.
pub(crate) fn is_index_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 10
        && name.bytes().all(|b| b.is_ascii_digit())
        && (name == "0" || !name.starts_with('0'))
}

const FN: Mem = Mem::Fn;
const N: Mem = Mem::Prim(prim::NUM);
const SY: Mem = Mem::Prim(prim::SYMBOL);

/// A namespace's described [[Prototype]], distinct from the broader
/// function family (which also includes async, generator and bound chains).
#[derive(Clone, Copy)]
pub(super) enum NsProto {
    Function,
    Object,
    /// Another builtin constructor (`TypeError`'s is `Error`): its statics
    /// are read through it, and it is the namespace's chain value
    /// (`Model::proto_node`).
    Constructor(BuiltinNs),
    /// An undescribed chain; the family only preserves generic call summaries.
    Unknown(Family),
    /// An ordinary object (never callable) whose [[Prototype]] is the realm
    /// prototype its declaration names (`RealmEntry::proto`:
    /// `node:crypto.webcrypto`'s is `Crypto.prototype`, a host array's
    /// `Array.prototype`): its [[Prototype]] value is that prototype's token
    /// (`stand_in_proto_value`); the members of that chain are not described
    /// here.
    Realm(&'static str),
}

#[derive(Clone, Copy)]
pub(super) struct NsStatics {
    pub(super) members: Option<Own>,
    pub(super) prototype: NsProto,
}

/// A described namespace's own statics: listed here, or the realm's
/// declaration of the constructor (`RealmEntry::own`), the one source of
/// what the runtime defines on it.
#[derive(Clone, Copy)]
pub(super) enum Own {
    Listed(&'static [(&'static str, Mem)]),
    Realm(&'static [RealmOwn]),
}

impl Own {
    fn find(self, name: &str) -> Option<Mem> {
        match self {
            Own::Listed(set) => find(set, name),
            Own::Realm(own) => own
                .iter()
                .find(|p| realm_key_is(p, name))
                .and_then(realm_mem),
        }
    }

    /// Its keys, spelled as atoms are (`@@__perry_wk_species`).
    fn keys(self) -> Vec<String> {
        match self {
            Own::Listed(set) => set.iter().map(|(key, _)| key.to_string()).collect(),
            Own::Realm(own) => own
                .iter()
                .map(|p| match p.key.strip_prefix("@@") {
                    Some(wk) if p.symbol => format!("{}{wk}", super::WK_PREFIX),
                    _ => p.key.to_string(),
                })
                .collect(),
        }
    }
}

/// Is the realm's own property `p` the key atoms spell `name`?
pub(super) fn realm_key_is(p: &RealmOwn, name: &str) -> bool {
    match name.strip_prefix(super::WK_PREFIX) {
        Some(wk) => p.symbol && p.key.strip_prefix("@@") == Some(wk),
        None => !p.symbol && p.key == name,
    }
}

/// The realm constructor a realm constructor's declared [[Prototype]] names
/// (`node:stream.Readable` -> `node:stream.Stream`); `None` for the default
/// `Function.prototype` or a non-constructor.
pub(crate) fn realm_parent_constructor(identity: &str) -> Option<&'static str> {
    let entry = realm_entry(identity)?;
    if entry.kind != RealmKind::Constructor {
        return None;
    }
    let parent = realm_entry(entry.proto?)?;
    (parent.kind == RealmKind::Constructor).then_some(parent.name)
}

/// What a method lookup of a named key finds on the [[Prototype]] chain of
/// an object a realm declaration made (`fresh(P)`, builtin object kind `P`):
/// the own property of the first declaration on `P`'s declared chain that
/// has the key (with that declaration, its holder), that no declaration
/// on it does, or that one without the key does not state its object's
/// properties (`states_layout`), so it may have it.
#[derive(Clone, Copy, Debug)]
pub(crate) enum RealmFind {
    Own(&'static RealmOwn, &'static RealmEntry),
    Absent,
    Unstated,
}

/// Does declaration `e` state what its object holds? One with neither an own
/// property nor a [[Prototype]] names a runtime birth and nothing more (the
/// native packages' module objects, `node:better-sqlite3`, `node:ws`,
/// `node:sqlite`, are born by one generic site that adds their exports by
/// name: native_module.rs): a key it does not list is unknown, never absent.
/// An object a program can reach has a property or a prototype to state.
pub(super) fn states_layout(e: &RealmEntry) -> bool {
    !e.own.is_empty() || e.proto.is_some()
}

/// The realm declaration `P` of a builtin object of kind `what` that a
/// declaration's `fresh(P)` made (`effects::Run::fresh` keeps the name):
/// a prototype declaration of a family this description does not model
/// otherwise, every link of whose [[Prototype]] chain the realm declares.
/// `None`: not such an object, or a link the realm does not declare (the
/// lookup stays undescribed).
pub(super) fn realm_born(what: &str) -> Option<&'static RealmEntry> {
    if bobj_family(what) != Family::Opaque {
        return None;
    }
    let born = realm_entry(what).filter(|e| e.kind == RealmKind::Prototype)?;
    let mut at = born;
    // The realm's chains are short; a cycle is no chain.
    for _ in 0..32 {
        match at.proto {
            None => return Some(born),
            Some(p) => at = realm_entry(p)?,
        }
    }
    None
}

/// `RegExp.prototype`'s realm declaration when a RegExp's member `name` is
/// not one of its own (22.2.6): the member is then its declared chain's
/// (`Object.prototype`'s) or absent, never a RegExp method.
pub(super) fn regexp_inherited(
    name: &str,
) -> Option<&'static perry_hir::realm_manifest::RealmEntry> {
    proto_inherited("RegExp.prototype", name)
}

/// `Date.prototype`'s realm declaration when a Date's member `name` is not
/// one of its own (21.4.4), as `regexp_inherited`.
pub(super) fn date_inherited(name: &str) -> Option<&'static perry_hir::realm_manifest::RealmEntry> {
    proto_inherited("Date.prototype", name)
}

/// `URL.prototype`'s or `URLSearchParams.prototype`'s realm declaration
/// (`what`: `URL`, `URLSearchParams`) when the object's member `name` is not
/// one of that prototype's own, as `regexp_inherited`. A URL or
/// URLSearchParams object has no own property (WHATWG URL 6.1, 6.2: every
/// member is an interface member on the prototype; perry's URL record slots
/// are private keys no program operation names).
pub(super) fn url_inherited(
    what: &str,
    name: &str,
) -> Option<&'static perry_hir::realm_manifest::RealmEntry> {
    match what {
        "URL" => proto_inherited("URL.prototype", name),
        "URLSearchParams" => proto_inherited("URLSearchParams.prototype", name),
        _ => None,
    }
}

/// `{what}.prototype`'s realm declaration when member `name` of an object
/// of kind `what` that owns no property (`realm_born_without_own_props`)
/// is not one of that prototype's own, as `regexp_inherited`.
pub(super) fn ownless_inherited(
    what: &str,
    name: &str,
) -> Option<&'static perry_hir::realm_manifest::RealmEntry> {
    proto_inherited(&format!("{what}.prototype"), name)
}

/// The realm declaration to look member `name` of an object of kind `what`
/// up from, when no prototype below `Object.prototype` declares it: a view's
/// chain is its kind's prototype, `%TypedArray%.prototype`, then
/// `Object.prototype`; a TextEncoder's, a TextDecoder's and a Timeout's
/// prototypes declare none of `Object.prototype`'s methods.
pub(super) fn object_proto_inherited(
    what: &str,
    name: &str,
) -> Option<&'static perry_hir::realm_manifest::RealmEntry> {
    let born = realm_entry(match what {
        "Buffer" => "Buffer.prototype",
        "TypedArray" => "%TypedArray%.prototype",
        "TextCodec" | "Timer" => "Object.prototype",
        _ => return None,
    })?;
    match realm_chain_find(born, name) {
        found if held_by_object_proto(&found) => Some(born),
        // A symbol key no prototype of the chain declares.
        RealmFind::Absent if name.starts_with(super::WK_PREFIX) && what != "Timer" => Some(born),
        _ => None,
    }
}

/// Is member `name` of an object of kind `what` one its realm chain declares
/// as an accessor or a primitive data property, never as a method?
pub(super) fn declared_value_member(what: &str, name: &str) -> bool {
    use perry_hir::realm_manifest::RealmOwnValue as V;
    let start = match what {
        "Buffer" | "TypedArray" => super::loads::view_chain(Some(what)),
        "ArrayBuffer" | "SharedArrayBuffer" | "DataView" | "Date" | "RegExp" | "URL"
        | "URLSearchParams" => realm_entry(&format!("{what}.prototype")),
        _ => None,
    };
    start.is_some_and(|p| {
        matches!(
            realm_chain_find(p, name),
            RealmFind::Own(
                RealmOwn {
                    value: V::Accessor { .. }
                        | V::Undefined
                        | V::Null
                        | V::Boolean
                        | V::Number
                        | V::String
                        | V::Symbol
                        | V::Primitive,
                    ..
                },
                _
            )
        )
    })
}

/// The realm prototype `proto` when `name` is not one of its own members.
fn proto_inherited(
    proto: &str,
    name: &str,
) -> Option<&'static perry_hir::realm_manifest::RealmEntry> {
    let p = realm_entry(proto).filter(|e| e.kind == RealmKind::Prototype)?;
    let own = matches!(realm_chain_find(p, name), RealmFind::Own(_, h) if h.name == p.name);
    (!own).then_some(p)
}

/// `Worker.prototype`'s realm declaration when a Worker's member `name` is
/// neither one of the Worker's own keys (the runtime's list,
/// perry-runtime-manifest `worker_shape`) nor an accessor that
/// `Worker.prototype`'s realm declaration gives it (its metadata getters): the
/// runtime Worker (`worker_object_with_id`) has the worker_threads
/// constructor's prototype as its [[Prototype]], whose declared chain is
/// `EventEmitter.prototype`, then `Object.prototype`.
pub(super) fn worker_inherited(name: &str) -> Option<&'static RealmEntry> {
    use perry_hir::realm_manifest::RealmOwnValue;
    use perry_runtime_manifest::worker_shape::WORKER_OWN_KEYS;
    let proto = realm_entry("node:worker_threads.Worker.prototype")
        .filter(|e| e.kind == RealmKind::Prototype)?;
    let own = name.starts_with(super::WK_PREFIX)
        || WORKER_OWN_KEYS.contains(&name)
        || proto
            .own
            .iter()
            .any(|p| realm_key_is(p, name) && matches!(p.value, RealmOwnValue::Accessor { .. }));
    (!own).then_some(proto)
}

/// The lookup of `name` (spelled as atoms are) on the chain of `born`
/// (`realm_born`): its realm-declared own properties, then those of its
/// declared [[Prototype]]s, to `null`.
pub(crate) fn realm_chain_find(
    born: &'static perry_hir::realm_manifest::RealmEntry,
    name: &str,
) -> RealmFind {
    let mut at = born;
    loop {
        if let Some(p) = at.own.iter().find(|p| realm_key_is(p, name)) {
            return RealmFind::Own(p, at);
        }
        match at.proto.and_then(realm_entry) {
            Some(next) => at = next,
            None if states_layout(at) => return RealmFind::Absent,
            None => return RealmFind::Unstated,
        }
    }
}

/// The string key under which a lookup on the chain of `born` finds the
/// function a lookup of `name` finds there: the realm declares both
/// properties as one reference, one function object under two keys (Web IDL
/// 3.7.9: the `@@iterator` property of a pair iterable's interface
/// prototype object holds the function object of its `entries` property).
/// `None`: `name` finds no declared function on the chain, or no string key
/// of the chain finds the same one.
pub(crate) fn realm_chain_same_function(
    born: &'static perry_hir::realm_manifest::RealmEntry,
    name: &str,
) -> Option<&'static str> {
    let RealmFind::Own(found, _) = realm_chain_find(born, name) else {
        return None;
    };
    let RealmOwnValue::Reference(function) = found.value else {
        return None;
    };
    let mut at = Some(born);
    while let Some(e) = at {
        for p in e.own.iter() {
            if p.symbol || p.value != RealmOwnValue::Reference(function) {
                continue;
            }
            // The first link that declares the key is the one a lookup reads.
            if matches!(realm_chain_find(born, p.key), RealmFind::Own(q, _) if std::ptr::eq(q, p)) {
                return Some(p.key);
            }
        }
        at = e.proto.and_then(realm_entry);
    }
    None
}

/// Is the member a chain lookup found `Object.prototype`'s, with no link below
/// it declaring the key?
pub(super) fn held_by_object_proto(found: &RealmFind) -> bool {
    matches!(found, RealmFind::Own(_, holder) if holder.name == "Object.prototype")
}

/// The keys the realm declares on `start` and on every [[Prototype]] of its
/// declared chain, spelled as atoms are (a well-known symbol key with
/// `WK_PREFIX`), each once.
pub(super) fn realm_chain_keys(start: &'static RealmEntry) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut at = Some(start);
    while let Some(e) = at {
        for p in e.own.iter() {
            let n = match (p.symbol, p.key.strip_prefix("@@")) {
                (true, Some(wk)) => format!("{}{wk}", super::WK_PREFIX),
                (true, None) => continue,
                (false, _) => p.key.to_string(),
            };
            if !out.contains(&n) {
                out.push(n);
            }
        }
        at = e.proto.and_then(realm_entry);
    }
    out
}

/// The realm's declaration `name`: perry's own, then a loaded provider's
/// (HOSTSURF §2.1). A provider that extends `%Global%` gives the global
/// object's declaration (perry's own keys, minus those it `replaces`, plus
/// its globals).
pub(crate) fn realm_entry(name: &str) -> Option<&'static RealmEntry> {
    if name == "%Global%" {
        if let Some(e) = crate::host::current().and_then(|h| h.entry(name)) {
            return Some(e);
        }
    }
    static_realm_entry(name).or_else(|| crate::host::current()?.entry(name))
}

/// Does the row of the method or getter that the realm gives prototype `holder` under
/// `name` declare it `member = replaceable`
/// (`Intl.DurationFormat.prototype.format`, `crypto.subtle`)? The runtime does not lock such a
/// member (DEC 250): no read of it is final.
pub(super) fn replaceable(holder: &str, name: &str) -> bool {
    realm_entry(holder)
        .and_then(|e| e.own.iter().find(|o| o.key == name))
        .is_some_and(|o| match o.value {
            RealmOwnValue::Reference(member)
            | RealmOwnValue::Accessor {
                get: Some(member), ..
            } => realm_entry(member).is_some_and(|e| e.facts.contains("\"replaceable\":true")),
            _ => false,
        })
}

/// Perry's own realm declaration `name` (perry_realm_table::REALM).
pub(crate) fn static_realm_entry(name: &str) -> Option<&'static RealmEntry> {
    // One declaration per name (the realm source sorts them strictly).
    static BY_NAME: std::sync::OnceLock<crate::pts::FxHashMap<&'static str, &'static RealmEntry>> =
        std::sync::OnceLock::new();
    BY_NAME
        .get_or_init(|| {
            crate::native_effects::realm()
                .iter()
                .map(|e| (e.name, e))
                .collect()
        })
        .get(name)
        .copied()
}

/// What the realm's own property `p` of a constructor reads as a member:
/// a primitive of its kind, `prototype`, a native function, or
/// `@@species`, a getter that returns its receiver (the constructor).
/// `None`: a value this description has no member for.
fn realm_mem(p: &RealmOwn) -> Option<Mem> {
    Some(match p.value {
        RealmOwnValue::Undefined => Mem::Prim(prim::UNDEF),
        RealmOwnValue::Null => Mem::Prim(prim::NULL),
        RealmOwnValue::Boolean => Mem::Prim(prim::BOOL),
        RealmOwnValue::Number => Mem::Prim(prim::NUM),
        RealmOwnValue::String => Mem::Prim(prim::STR),
        RealmOwnValue::Symbol => Mem::Prim(prim::SYMBOL),
        RealmOwnValue::Reference(_) if !p.symbol && p.key == "prototype" => Mem::Proto,
        RealmOwnValue::Reference(r) => match realm_entry(r)?.kind {
            RealmKind::Function | RealmKind::Method => Mem::Fn,
            _ => return None,
        },
        RealmOwnValue::Accessor {
            get: Some(get),
            set: None,
        } if p.symbol && p.key == "@@species" && returns_receiver(realm_entry(get)?) => Mem::Ctor,
        _ => return None,
    })
}

/// Does a function object the realm declares (a builtin function or
/// constructor: `get [Symbol.species]` on Array, Map, ...; the host
/// constructors' statics such as `EventEmitter.defaultMaxListeners`) own an
/// accessor under the key atoms spell `name` (`None`: under any key)?
pub(super) fn realm_fn_own_accessor(name: Option<&str>) -> bool {
    crate::native_effects::realm()
        .iter()
        .filter(|e| {
            matches!(
                e.kind,
                RealmKind::Constructor | RealmKind::Function | RealmKind::Method
            )
        })
        .flat_map(|e| e.own.iter())
        .any(|p| {
            matches!(p.value, RealmOwnValue::Accessor { .. })
                && name.is_none_or(|n| realm_key_is(p, n))
        })
}

/// The own accessors of the one function the realm declares as entry
/// `identity`: does its declaration list one (`None`: no declaration)? A
/// builtin function owns the data properties `length` and `name` (10.3
/// CreateBuiltinFunction) and what its declaration lists
/// (`realm_fn_own_accessor` is the union of these).
pub(super) fn realm_entry_own_accessor(identity: &str) -> Option<bool> {
    let e = realm_entry(identity)?;
    Some(
        e.own
            .iter()
            .any(|p| matches!(p.value, RealmOwnValue::Accessor { .. })),
    )
}

/// The own accessors of host object `ns` the realm declares with every own
/// property (`realm_declared_own`: `console`'s one birth): does that
/// declaration list one (`None`: not declared that way)? Its own properties
/// are exactly the declared ones (10.1.5.1 OrdinaryGetOwnProperty), as for
/// a declared builtin function (`realm_entry_own_accessor`).
pub(super) fn realm_declared_own_accessor(ns: BuiltinNs) -> Option<bool> {
    let own = realm_declared_own(ns)?;
    Some(
        own.iter()
            .any(|p| matches!(p.value, RealmOwnValue::Accessor { .. })),
    )
}

fn returns_receiver(e: &RealmEntry) -> bool {
    matches!(e.effects, [RealmEffect::Returns(RealmOperand::Slot(s))]
        if s.root == RealmSlotRoot::This && s.steps.is_empty())
}

/// The statics of constructor `ns` exactly as the realm declares them, when
/// the realm declares it and this description has a member for each;
/// otherwise undescribed (every name may be a member).
fn realm_statics(ns: BuiltinNs, prototype: NsProto) -> NsStatics {
    let members = super::loads::proto_family(ns)
        .and_then(|(_, _, name)| realm_entry(name))
        .map(|e| e.own)
        .filter(|own| own.iter().all(|p| realm_mem(p).is_some()))
        .map(Own::Realm);
    NsStatics { prototype, members }
}

/// A host object the realm declares as entry `name` (its one birth): its
/// own properties (`RealmEntry::own`) and its [[Prototype]]
/// (`RealmEntry::proto`), as the runtime builds them. No declaration, or an
/// own value this description has no member for: undescribed.
fn host_statics(name: &str) -> NsStatics {
    let entry = realm_entry(name);
    let prototype = match entry.and_then(|e| e.proto) {
        Some("Object.prototype") => NsProto::Object,
        Some("Function.prototype") => NsProto::Function,
        _ => NsProto::Unknown(Family::Object),
    };
    let members = entry
        .map(|e| e.own)
        .filter(|own| own.iter().all(|p| realm_mem(p).is_some()))
        .map(Own::Realm);
    NsStatics { prototype, members }
}

/// `Atomics`' realm declaration describes its statics unless
/// `PERRY_FACTS_ATOMICS_NS` is `0`.
fn atomics_described() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_ATOMICS_NS").as_deref() != Ok("0"))
}

/// The own properties the realm declares for namespace `ns` when that
/// declaration describes all of them (`Own::Realm`: `host_statics`,
/// `console`'s one birth, every own key, attribute and value).
pub(crate) fn realm_declared_own(ns: BuiltinNs) -> Option<&'static [RealmOwn]> {
    match ns_statics(ns).members {
        Some(Own::Realm(own)) => Some(own),
        _ => None,
    }
}

/// The [[Prototype]] the realm declares for host object `name`
/// (`RealmEntry::proto`): `Object.prototype`, or another prototype the realm
/// declares (`NsProto::Realm`). No declaration, or none of its prototype:
/// `Object.prototype`, as every module object is born.
fn declared_object_proto(name: &str) -> NsProto {
    match realm_entry(name).and_then(|e| e.proto) {
        Some(p)
            if p != "Object.prototype"
                && realm_entry(p).is_some_and(|e| e.kind == RealmKind::Prototype) =>
        {
            NsProto::Realm(p)
        }
        _ => NsProto::Object,
    }
}

/// The own properties and [[Prototype]] of a builtin namespace. Missing
/// own descriptions remain opaque even when a structural parent is known.
pub(super) fn ns_statics(ns: BuiltinNs) -> NsStatics {
    let (prototype, members): (NsProto, Option<&'static [(&'static str, Mem)]>) = match ns {
        BuiltinNs::Object => (
            NsProto::Function,
            Some(&[
                ("prototype", Mem::Proto),
                ("assign", FN),
                ("create", FN),
                ("defineProperties", FN),
                ("defineProperty", FN),
                ("entries", FN),
                ("freeze", FN),
                ("fromEntries", FN),
                ("getOwnPropertyDescriptor", FN),
                ("getOwnPropertyDescriptors", FN),
                ("getOwnPropertyNames", FN),
                ("getOwnPropertySymbols", FN),
                ("getPrototypeOf", FN),
                ("groupBy", FN),
                ("hasOwn", FN),
                ("is", FN),
                ("isExtensible", FN),
                ("isFrozen", FN),
                ("isSealed", FN),
                ("keys", FN),
                ("preventExtensions", FN),
                ("seal", FN),
                ("setPrototypeOf", FN),
                ("values", FN),
            ]),
        ),
        BuiltinNs::Reflect => (
            NsProto::Object,
            Some(&[
                ("apply", FN),
                ("construct", FN),
                ("defineProperty", FN),
                ("deleteProperty", FN),
                ("get", FN),
                ("getOwnPropertyDescriptor", FN),
                ("getPrototypeOf", FN),
                ("has", FN),
                ("isExtensible", FN),
                ("ownKeys", FN),
                ("preventExtensions", FN),
                ("set", FN),
                ("setPrototypeOf", FN),
                ("@@__perry_wk_toStringTag", Mem::Prim(prim::STR)),
            ]),
        ),
        BuiltinNs::Array => (
            NsProto::Function,
            Some(&[
                ("prototype", Mem::Proto),
                ("from", FN),
                ("fromAsync", FN),
                ("isArray", FN),
                ("of", FN),
                ("@@__perry_wk_species", Mem::Ctor),
            ]),
        ),
        BuiltinNs::Json => (
            NsProto::Object,
            Some(&[
                ("isRawJSON", FN),
                ("parse", FN),
                ("rawJSON", FN),
                ("stringify", FN),
                ("@@__perry_wk_toStringTag", Mem::Prim(prim::STR)),
            ]),
        ),
        BuiltinNs::Math => (
            NsProto::Object,
            Some(&[
                ("E", N),
                ("LN10", N),
                ("LN2", N),
                ("LOG10E", N),
                ("LOG2E", N),
                ("PI", N),
                ("SQRT1_2", N),
                ("SQRT2", N),
                ("abs", FN),
                ("acos", FN),
                ("acosh", FN),
                ("asin", FN),
                ("asinh", FN),
                ("atan", FN),
                ("atan2", FN),
                ("atanh", FN),
                ("cbrt", FN),
                ("ceil", FN),
                ("clz32", FN),
                ("cos", FN),
                ("cosh", FN),
                ("exp", FN),
                ("expm1", FN),
                ("f16round", FN),
                ("floor", FN),
                ("fround", FN),
                ("hypot", FN),
                ("imul", FN),
                ("log", FN),
                ("log10", FN),
                ("log1p", FN),
                ("log2", FN),
                ("max", FN),
                ("min", FN),
                ("pow", FN),
                ("random", FN),
                ("round", FN),
                ("sign", FN),
                ("sin", FN),
                ("sinh", FN),
                ("sqrt", FN),
                ("sumPrecise", FN),
                ("tan", FN),
                ("tanh", FN),
                ("trunc", FN),
                ("@@__perry_wk_toStringTag", Mem::Prim(prim::STR)),
            ]),
        ),
        BuiltinNs::Promise => (
            NsProto::Function,
            Some(&[
                ("prototype", Mem::Proto),
                ("all", FN),
                ("allSettled", FN),
                ("any", FN),
                ("race", FN),
                ("reject", FN),
                ("resolve", FN),
                ("try", FN),
                ("withResolvers", FN),
                ("@@__perry_wk_species", Mem::Ctor),
            ]),
        ),
        // Error: V8's `captureStackTrace`, `prepareStackTrace` and
        // `stackTraceLimit` (node; the realm declares all three).
        BuiltinNs::Error => (
            NsProto::Function,
            Some(&[
                ("prototype", Mem::Proto),
                ("captureStackTrace", FN),
                ("isError", FN),
                ("prepareStackTrace", FN),
                ("stackTraceLimit", N),
            ]),
        ),
        // ECMA-262 20.5.6.2, 20.5.7.2: a NativeError and `AggregateError`
        // own `prototype`; the rest is `Error`'s, their [[Prototype]].
        BuiltinNs::NativeError(_) | BuiltinNs::AggregateError => (
            NsProto::Constructor(BuiltinNs::Error),
            Some(&[("prototype", Mem::Proto)]),
        ),
        // Perry's RegExp owns exactly its realm declaration (`length`,
        // `name`, `prototype`, `escape`, `@@species`): it has none of node's
        // legacy accessors (`$1`, `lastMatch`, `input` ...).
        BuiltinNs::RegExp => return realm_statics(ns, NsProto::Function),
        // Their own statics are the realm's declaration of them (node:
        // `length`, `name`, `prototype`, `Date.now`/`parse`/`UTC`,
        // `ArrayBuffer.isView`, `%TypedArray%.from`/`of`, `@@species`, ...): a
        // key on neither the constructor nor its chain is absent.
        BuiltinNs::Date
        | BuiltinNs::ArrayBuffer
        | BuiltinNs::SharedArrayBuffer
        | BuiltinNs::DataView
        | BuiltinNs::TypedArray => return realm_statics(ns, NsProto::Function),
        // ECMA-262 23.2.6: a concrete typed-array constructor's
        // [[Prototype]] is `%TypedArray%`.
        BuiltinNs::TypedArrayKind(_) => {
            return realm_statics(ns, NsProto::Constructor(BuiltinNs::TypedArray));
        }
        BuiltinNs::Symbol => (
            NsProto::Function,
            Some(&[
                ("prototype", Mem::Proto),
                ("asyncDispose", SY),
                ("asyncIterator", SY),
                ("dispose", SY),
                ("for", FN),
                ("hasInstance", SY),
                ("isConcatSpreadable", SY),
                ("iterator", SY),
                ("keyFor", FN),
                ("match", SY),
                ("matchAll", SY),
                ("replace", SY),
                ("search", SY),
                ("species", SY),
                ("split", SY),
                ("toPrimitive", SY),
                ("toStringTag", SY),
                ("unscopables", SY),
            ]),
        ),
        BuiltinNs::Number => (
            NsProto::Function,
            Some(&[
                ("prototype", Mem::Proto),
                ("EPSILON", N),
                ("MAX_SAFE_INTEGER", N),
                ("MAX_VALUE", N),
                ("MIN_SAFE_INTEGER", N),
                ("MIN_VALUE", N),
                ("NEGATIVE_INFINITY", N),
                ("NaN", N),
                ("POSITIVE_INFINITY", N),
                ("isFinite", FN),
                ("isInteger", FN),
                ("isNaN", FN),
                ("isSafeInteger", FN),
                ("parseFloat", FN),
                ("parseInt", FN),
            ]),
        ),
        BuiltinNs::BigInt => (
            NsProto::Function,
            Some(&[("prototype", Mem::Proto), ("asIntN", FN), ("asUintN", FN)]),
        ),
        BuiltinNs::String => (
            NsProto::Function,
            Some(&[
                ("prototype", Mem::Proto),
                ("fromCharCode", FN),
                ("fromCodePoint", FN),
                ("raw", FN),
            ]),
        ),
        BuiltinNs::Boolean | BuiltinNs::Function => {
            (NsProto::Function, Some(&[("prototype", Mem::Proto)]))
        }
        BuiltinNs::ObjectProtoMethod | BuiltinNs::ObjectProtoOwn(_) => {
            (NsProto::Function, Some(&[]))
        }
        BuiltinNs::Map => (
            NsProto::Function,
            Some(&[
                ("prototype", Mem::Proto),
                ("groupBy", FN),
                ("@@__perry_wk_species", Mem::Ctor),
            ]),
        ),
        BuiltinNs::Set => (
            NsProto::Function,
            Some(&[
                ("prototype", Mem::Proto),
                ("@@__perry_wk_species", Mem::Ctor),
            ]),
        ),
        // No statics, no `@@species`.
        BuiltinNs::WeakMap | BuiltinNs::WeakSet => {
            (NsProto::Function, Some(&[("prototype", Mem::Proto)]))
        }
        BuiltinNs::Iterator => (
            NsProto::Function,
            Some(&[
                ("prototype", Mem::Proto),
                ("from", Mem::Fn),
                ("concat", Mem::Fn),
                ("zip", Mem::Fn),
                ("zipKeyed", Mem::Fn),
            ]),
        ),
        // `console` is one native namespace object (native_module.rs
        // `js_create_native_module_namespace`), its one birth declared by
        // the realm: its own keys and [[Prototype]] are that declaration.
        BuiltinNs::Console => return host_statics(host_entry(ns).unwrap_or_default()),
        BuiltinNs::Stdout | BuiltinNs::Stderr => (NsProto::Unknown(Family::Object), Some(STDOUT)),
        BuiltinNs::Stdin => (NsProto::Unknown(Family::Object), Some(STDIN)),
        BuiltinNs::ReadlineStdinHandle => (NsProto::Unknown(Family::Object), None),
        // `Other`, the HIR global sentinel (what a bare global name is read
        // off), is the global object: an ordinary object, not callable.
        BuiltinNs::GlobalThis | BuiltinNs::Other | BuiltinNs::Process => (NsProto::Object, None),
        // `Atomics` is one ordinary object the realm declares in full
        // (install_static.rs: `Object.prototype`, its thirteen functions and
        // `@@toStringTag`), as `console` is: its own keys and [[Prototype]]
        // are that declaration, so a call of one of its members can be the
        // intrinsic (`derive::namespace_callee`). `PERRY_FACTS_ATOMICS_NS=0`
        // leaves it undescribed.
        BuiltinNs::Module("Atomics") if atomics_described() => return host_statics("Atomics"),
        // A host object the realm declares: its [[Prototype]] is the one its
        // declaration names, `Object.prototype` for a module object.
        BuiltinNs::Module(name) => (declared_object_proto(name), None),
        BuiltinNs::Require => (NsProto::Unknown(Family::Function), None),
    };
    NsStatics {
        members: members.map(Own::Listed),
        prototype,
    }
}

/// The own members of `process.stdout` / `process.stderr` in both of the
/// runtime's layouts (`build_stream_object_with_write`: the TTY write stream
/// and the plain one). Its other keys depend on the layout or its chain: they
/// are not described.
const STDOUT: &[(&str, Mem)] = &[
    ("addListener", FN),
    ("emit", FN),
    ("fd", N),
    ("off", FN),
    ("on", FN),
    ("once", FN),
    ("removeAllListeners", FN),
    ("removeListener", FN),
    ("write", FN),
];

/// The own members of `process.stdin` in both of the runtime's layouts
/// (the TTY read stream and the plain one).
const STDIN: &[(&str, Mem)] = &[
    ("addListener", FN),
    ("destroy", FN),
    ("emit", FN),
    ("fd", N),
    ("isPaused", FN),
    ("listeners", FN),
    ("off", FN),
    ("on", FN),
    ("once", FN),
    ("pause", FN),
    ("read", FN),
    ("ref", FN),
    ("removeAllListeners", FN),
    ("removeListener", FN),
    ("resume", FN),
    ("setEncoding", FN),
    ("unref", FN),
    ("write", FN),
];

/// A host object of perry's runtime (`console`, the stdio streams): its own
/// members are the runtime's host methods (DECISIONS 255 funnel,
/// `builtins::host_of`). `console` is described by its realm declaration,
/// own keys and chain ([`host_statics`]). A stdio stream is born in one of
/// two layouts chosen at run time (`build_stream_object_with_write`:
/// `tty::is_tty_fd`); the realm declares the non-TTY birth only, the TTY one
/// (its tty class, chain `node:tty.WriteStream.prototype`) is not declared:
/// only the members both layouts own are listed, and a key they do not list
/// may be on the TTY layout or its chain, so it is no absent key.
pub(super) fn is_host(ns: BuiltinNs) -> bool {
    matches!(
        ns,
        BuiltinNs::Console | BuiltinNs::Stdout | BuiltinNs::Stderr | BuiltinNs::Stdin
    )
}

/// The statics of a built-in constructor the realm reads by name itself,
/// in operations the model does not run as loads or calls on the
/// constructor: V8's stack hooks (`Error.prepareStackTrace`,
/// `Error.stackTraceLimit`) and the Promise combinators' `C.resolve`
/// (GetPromiseResolve). `@@species` is no such static: SpeciesConstructor
/// and ArraySpeciesCreate read `O.constructor` and then its `@@species` as
/// loads (`collections::species::species_link`, `typed_array_methods::species`, the
/// regexp's), and a constructor that owns `@@species` owns a getter without
/// a setter, which an ordinary store does not change. Operand protocols, a
/// pattern's symbol methods and the formatter's hook are loads and calls on
/// the value, which read what the program stored there. `*` is every key.
pub(super) fn realm_read_statics(ns: BuiltinNs) -> &'static [&'static str] {
    match ns {
        BuiltinNs::Error | BuiltinNs::AggregateError => &["prepareStackTrace", "stackTraceLimit"],
        BuiltinNs::Promise => &["resolve"],
        // `util.inspect` reads any entry, and calls a style that is a function.
        BuiltinNs::Module("node:sys.inspect.styles" | "node:sys.inspect.colors") => &["*"],
        // The two codes of a colour: it reads both and converts them to strings.
        BuiltinNs::Module(name) if name.starts_with("node:sys.inspect.colors.") => &["*"],
        _ => &[],
    }
}

/// [`realm_read_statics`] of the native function value `identity`.
pub(super) fn realm_read_members(identity: &str) -> &'static [&'static str] {
    match identity {
        "node:sys.inspect" => &["styles", "colors"],
        _ => &[],
    }
}

/// The realm entry (and native-module namespace) a host object is born as:
/// `console` is the `console` module's namespace object (native_module.rs
/// `js_create_native_module_namespace`, the global's own `console`).
pub(crate) fn host_entry(ns: BuiltinNs) -> Option<&'static str> {
    match ns {
        BuiltinNs::Console => Some("console"),
        _ => None,
    }
}

/// Does perry-runtime read member `key` (`None`: any member) of the host
/// object `ns` by name at run time (PROCON5, owner 2026-11-24 RTREAD)? The
/// set is derived by the realm table from the runtime's own by-name reads of
/// a namespace member (`RUNTIME_NAMESPACE_READS`, perry-runtime-manifest
/// `realm_global_reads::read_namespace`), never written down. A member
/// compiled code picks (`console.log`, `console[k]`:
/// `js_global_or_console_property_by_name`, `js_console_method_by_value`)
/// is read at that program site, which the model reads there. A member `*`
/// is one the extraction cannot name (any). A host object with no namespace
/// (`host_entry`) answers yes.
pub(crate) fn host_runtime_reads(ns: BuiltinNs, key: Option<&str>) -> bool {
    let Some(entry) = host_entry(ns) else {
        return true;
    };
    perry_realm_table::RUNTIME_NAMESPACE_READS
        .iter()
        .any(|&(m, k)| {
            let m = m.strip_prefix("node:").unwrap_or(m);
            m.split('.').next() == Some(entry) && (k == "*" || key.is_none_or(|key| key == k))
        })
}

/// The members of node module `module`'s namespace object perry-runtime
/// reads by name at run time (`RUNTIME_NAMESPACE_READS`, derived by the
/// realm table from the runtime's own by-name namespace reads, never written
/// down; `*`: a key the extraction cannot name).
pub(crate) fn namespace_runtime_reads(module: &str) -> Vec<&'static str> {
    let module = module.strip_prefix("node:").unwrap_or(module);
    perry_realm_table::RUNTIME_NAMESPACE_READS
        .iter()
        .filter(|&&(m, _)| {
            let m = m.strip_prefix("node:").unwrap_or(m);
            m.split('.').next() == module.split('.').next()
        })
        .map(|&(_, k)| k)
        .collect()
}

/// The global object's own properties perry-runtime reads by name at run
/// time (owner decision 2026-11-24, RTREAD): derived by the realm table
/// from the runtime's own by-name reads (`RUNTIME_GLOBAL_READS`,
/// perry-runtime-manifest `realm_global_reads`), never written down. A name
/// compiled code picks (`x instanceof Name`, a native-module export getter)
/// is read at that program site, which the model reads there. Every other
/// key of the global object is read only by program code, through the
/// global's fields (a declared global's load reads the field beside the
/// realm's value, `declared_global_load`).
pub(super) fn global_runtime_reads(name: &str) -> bool {
    perry_realm_table::RUNTIME_GLOBAL_READS.contains(&name)
}

/// The member `name` of a builtin namespace object: its own statics, then
/// its chain: `Function.prototype` for a constructor, `Object.prototype`
/// for a namespace object (`Math`, `JSON`, `Reflect`). Outer `None`: the
/// namespace is not described (every name may be a member).
pub(super) fn ns_member(ns: BuiltinNs, name: &str) -> Option<Option<Mem>> {
    if let Some(described) = stdio_member(ns, name) {
        return described;
    }
    described_member(ns_statics(ns), name)
}

/// STDOUT-CHAIN switch: `PERRY_FACTS_STDOUTCHAIN=0` turns the two-layout
/// description of `process.stdout` / `process.stderr` off (their listed
/// own members on an undescribed chain, as before).
pub(crate) fn stdout_chain() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_STDOUTCHAIN").as_deref() != Ok("0"))
}

/// The own members of the TTY layout of `process.stdout` / `process.stderr`
/// (os_process_streams_build.rs `build_stream_object_with_write`, class
/// `CLASS_ID_TTY_WRITE_STREAM`: its key list, then `columns` and `rows`,
/// which `tty::refresh_write_stream_size` sets by name). The realm declares
/// this layout's chain (`TTY_WRITE_PROTO`), not its birth.
const TTY_WRITE_OWN: &[(&str, Mem)] = &[
    ("addListener", FN),
    ("columns", N),
    ("emit", FN),
    ("fd", N),
    ("off", FN),
    ("on", FN),
    ("once", FN),
    ("removeAllListeners", FN),
    ("removeListener", FN),
    ("rows", N),
    ("writable", Mem::Prim(prim::BOOL)),
    ("writableHighWaterMark", N),
    ("writableLength", N),
    ("writableNeedDrain", Mem::Prim(prim::BOOL)),
];

/// The [[Prototype]] of the TTY layout (`tty::attach_tty_constructor_prototype`:
/// the class prototype the realm declares as `node:tty.WriteStream.prototype`,
/// extending `node:net.Socket.prototype`).
pub(super) const TTY_WRITE_PROTO: &str = "node:tty.WriteStream.prototype";

/// The [[Prototype]] of the non-TTY layout (`process_stdio_prototype_bits`),
/// which holds `write` and extends `node:stream.Writable.prototype`.
pub(super) const STDIO_PROTO: &str = "process.stdio.<prototype>";

/// What one layout of a stdio write stream holds under a key.
#[derive(Clone, Copy)]
pub(super) enum StdioHas {
    /// Neither an own key nor one of its declared chain: [[Get]] gives
    /// `undefined` (ECMA-262 10.1.8.1 OrdinaryGet).
    Absent,
    /// The realm's declaration of the key on the stream itself or on the
    /// prototype of its chain that holds it.
    Realm(&'static RealmOwn, &'static RealmEntry),
    /// An own member of the TTY layout.
    TtyOwn(Mem),
    /// A [[Prototype]] the realm names but does not declare.
    Undescribed,
}

/// The key `name` on the realm declaration `start` and its declared chain.
fn realm_layout_find(start: &str, name: &str) -> StdioHas {
    let Some(mut at) = realm_entry(start) else {
        return StdioHas::Undescribed;
    };
    loop {
        if let Some(p) = at.own.iter().find(|p| realm_key_is(p, name)) {
            return StdioHas::Realm(p, at);
        }
        match at.proto {
            None if states_layout(at) => return StdioHas::Absent,
            None => return StdioHas::Undescribed,
            Some(next) => match realm_entry(next) {
                Some(e) => at = e,
                None => return StdioHas::Undescribed,
            },
        }
    }
}

/// The [[Prototype]] of the TTY layout of `process.stdin`
/// (`tty::attach_tty_constructor_prototype`, class `CLASS_ID_TTY_READ_STREAM`:
/// `node:tty.ReadStream.prototype`, extending `node:net.Socket.prototype`).
pub(super) const TTY_READ_PROTO: &str = "node:tty.ReadStream.prototype";

/// The own data keys of `process.stdin` (both layouts) the realm does not
/// declare a value kind for: `readableFlowing` is `STDIN_FLOWING_FIELD`,
/// `null` until the stream flows or pauses, then a boolean
/// (os_process_streams.rs `stdin_flowing_value`).
const STDIN_UNDECLARED_OWN: &[(&str, Mem)] =
    &[("readableFlowing", Mem::Prim(prim::NULL | prim::BOOL))];

/// The two layouts of one stdio stream and what each holds under a key
/// (`stdio_layouts`).
#[derive(Clone, Copy)]
pub(super) struct StdioLayouts {
    /// The realm name of the plain (non-TTY) birth.
    pub entry: &'static str,
    /// Where each layout's lookup starts: the plain birth, the TTY layout's
    /// prototype.
    pub starts: [&'static str; 2],
    /// The builtin prototype of each layout's chain a program write of the
    /// key may land on before the intrinsics (`intrinsic_miss_on`).
    pub holders: [Option<&'static str>; 2],
    /// What each layout holds under the key.
    pub has: [StdioHas; 2],
}

/// STDOUT-CHAIN: a stdio stream is one of the two objects
/// `build_stream_object_with_write` makes, chosen at run time by
/// `tty::is_tty_fd`:
/// - `process.stdout` / `process.stderr`: the realm's birth (its declared own
///   keys, on `process.stdio.<prototype>`'s chain, which holds `write`), or
///   the TTY layout (`TTY_WRITE_OWN` on `TTY_WRITE_PROTO`'s declared chain,
///   which holds `write` too);
/// - `process.stdin`: one key list in both layouts (the realm's
///   `process.stdin` birth declares it), on `Object.prototype` (plain) or on
///   `TTY_READ_PROTO`'s declared chain (TTY: `setRawMode`, then
///   `node:stream.Readable.prototype` and `EventEmitter.prototype`).
///
/// What each layout holds under `name`; `None`: not a stdio stream, or the
/// rule is off.
pub(super) fn stdio_layouts(ns: BuiltinNs, name: &str) -> Option<StdioLayouts> {
    if !stdout_chain() {
        return None;
    }
    Some(match ns {
        BuiltinNs::Stdout | BuiltinNs::Stderr => {
            let entry = if ns == BuiltinNs::Stdout {
                "process.stdout"
            } else {
                "process.stderr"
            };
            let tty = match find(TTY_WRITE_OWN, name) {
                Some(mem) => StdioHas::TtyOwn(mem),
                None => realm_layout_find(TTY_WRITE_PROTO, name),
            };
            StdioLayouts {
                entry,
                starts: [entry, TTY_WRITE_PROTO],
                holders: [Some(STDIO_PROTO), Some(TTY_WRITE_PROTO)],
                has: [realm_layout_find(entry, name), tty],
            }
        }
        BuiltinNs::Stdin => {
            let entry = "process.stdin";
            let plain = match find(STDIN_UNDECLARED_OWN, name) {
                Some(mem) => StdioHas::TtyOwn(mem),
                None => realm_layout_find(entry, name),
            };
            // The TTY layout owns the plain birth's keys: the same
            // declarations; past them, its own chain.
            let tty = match plain {
                StdioHas::Realm(_, at) if at.name == entry => plain,
                StdioHas::TtyOwn(_) => plain,
                _ => realm_layout_find(TTY_READ_PROTO, name),
            };
            StdioLayouts {
                entry,
                starts: [entry, TTY_READ_PROTO],
                holders: [None, Some(TTY_READ_PROTO)],
                has: [plain, tty],
            }
        }
        _ => return None,
    })
}

/// Every key an unknown key may select on stdio stream `ns`
/// (`stdio_layouts`): the keys each layout owns (the realm's birth of the
/// stream; a write stream's TTY layout `TTY_WRITE_OWN`), those the realm
/// declares on each layout's chain, and `__proto__`. A stdio stream is a
/// realm object (DECISIONS 250: locked) the program writes no key of unless
/// `opaque_written` says so, so a [[Get]] under any other key finds nothing
/// (`undefined`). `None`: not a stdio stream, the rule is off, or a link of
/// a chain is not declared.
pub(super) fn stdio_any_keys(ns: BuiltinNs) -> Option<Vec<String>> {
    let l = stdio_layouts(ns, "")?;
    let own = match ns {
        BuiltinNs::Stdin => STDIN_UNDECLARED_OWN,
        _ => TTY_WRITE_OWN,
    };
    let mut out: Vec<String> = own.iter().map(|(n, _)| n.to_string()).collect();
    for start in l.starts {
        let mut at = Some(start);
        while let Some(name) = at {
            at = realm_entry(name)?.proto;
        }
        out.extend(realm_chain_keys(realm_entry(start)?));
    }
    out.push("__proto__".to_string());
    out.sort();
    out.dedup();
    Some(out)
}

/// `ns_member` of a stdio stream (`stdio_layouts`): absent from both
/// layouts reads `undefined`; an own member of both of one kind, or one
/// declaration both chains reach (`Object.prototype`'s), is that member. A
/// key the layouts hold apart is no one member (`loads::ns_load` reads each
/// layout's value).
fn stdio_member(ns: BuiltinNs, name: &str) -> Option<Option<Option<Mem>>> {
    let StdioLayouts {
        entry,
        has: [plain, tty],
        ..
    } = stdio_layouts(ns, name)?;
    Some(match (plain, tty) {
        (StdioHas::Absent, StdioHas::Absent) => Some(None),
        (StdioHas::Realm(p, holder), StdioHas::TtyOwn(mem))
            if holder.name == entry && realm_mem(p) == Some(mem) =>
        {
            Some(Some(mem))
        }
        (StdioHas::Realm(p, _), StdioHas::Realm(q, _)) if std::ptr::eq(p, q) => {
            realm_mem(p).map(Some)
        }
        // `write`: one native stub (`process_stream_write_stub`) on each
        // layout's own prototype, so both read the same function.
        (StdioHas::Realm(p, _), StdioHas::Realm(q, _))
            if name == "write"
                && realm_mem(p) == Some(Mem::Fn)
                && realm_mem(q) == Some(Mem::Fn) =>
        {
            Some(Some(Mem::Fn))
        }
        _ => None,
    })
}

/// The realm declarations a builtin namespace stands for (the inverse of
/// `namespace_lookup::ns_by_name`; `ObjectProtoMethod`: each method of
/// `Object.prototype` it may be). Empty: no realm declaration describes it.
pub(super) fn ns_realm_names(ns: BuiltinNs) -> Vec<&'static str> {
    let proto_method = |k: &str| -> Option<&'static str> {
        realm_entry("Object.prototype")?
            .own
            .iter()
            .find(|p| !p.symbol && p.key == k)
            .and_then(|p| match p.value {
                RealmOwnValue::Reference(r) => Some(r),
                _ => None,
            })
    };
    let name = match ns {
        BuiltinNs::ObjectProtoMethod => {
            return object_proto_methods().filter_map(proto_method).collect();
        }
        BuiltinNs::ObjectProtoOwn(p) => return proto_method(p.key()).into_iter().collect(),
        BuiltinNs::Object => "Object",
        BuiltinNs::Reflect => "Reflect",
        BuiltinNs::Array => "Array",
        BuiltinNs::Json => "JSON",
        BuiltinNs::Math => "Math",
        BuiltinNs::Promise => "Promise",
        BuiltinNs::Console => "console",
        BuiltinNs::Error => "Error",
        BuiltinNs::NativeError(n) | BuiltinNs::TypedArrayKind(n) | BuiltinNs::Module(n) => n,
        BuiltinNs::AggregateError => "AggregateError",
        BuiltinNs::Date => "Date",
        BuiltinNs::RegExp => "RegExp",
        BuiltinNs::TypedArray => "%TypedArray%",
        BuiltinNs::DataView => "DataView",
        BuiltinNs::ArrayBuffer => "ArrayBuffer",
        BuiltinNs::SharedArrayBuffer => "SharedArrayBuffer",
        BuiltinNs::Symbol => "Symbol",
        BuiltinNs::Number => "Number",
        BuiltinNs::BigInt => "BigInt",
        BuiltinNs::String => "String",
        BuiltinNs::Boolean => "Boolean",
        BuiltinNs::Function => "Function",
        BuiltinNs::Map => "Map",
        BuiltinNs::Set => "Set",
        BuiltinNs::WeakMap => "WeakMap",
        BuiltinNs::WeakSet => "WeakSet",
        BuiltinNs::Iterator => "Iterator",
        _ => return Vec::new(),
    };
    vec![name]
}

/// R-UNSTATED: does the realm, whose declarations the runtime's self-check
/// compares with the live objects (declaration_keys_tests.rs), confirm that
/// every object `ns` stands for lacks `name`: as an own key (`chain` false),
/// or on the object and its whole declared chain (`chain` true)? A
/// namespace no declaration describes, or a chain that leaves the
/// declarations, confirms nothing.
pub(super) fn realm_confirms_absent(ns: BuiltinNs, name: &str, chain: bool) -> bool {
    // A stdio stream: absent on both layouts' declared chains.
    if let Some(l) = stdio_layouts(ns, name) {
        return l.has.iter().all(|h| matches!(h, StdioHas::Absent));
    }
    let names = ns_realm_names(ns);
    !names.is_empty()
        && names.iter().all(|d| {
            if chain {
                matches!(realm_layout_find(d, name), StdioHas::Absent)
            } else {
                realm_entry(d).is_some_and(|e| {
                    states_layout(e) && !e.own.iter().any(|p| realm_key_is(p, name))
                })
            }
        })
}

/// Does declaration `e` state none of its object's own members? Its only
/// own property is then `__module__`, the field that names the runtime's
/// member table (`fs.constants`, `os.constants`: perry-runtime
/// native_module/constants.rs), which answers a member by name.
///
/// An object declared to extend an interface's prototype object
/// (`node:crypto.webcrypto extends Crypto.prototype`) is a platform object:
/// its operations and attributes are properties of that prototype (Web IDL
/// 3.7.6, 3.7.7), which the realm declares in full, and it owns none. Its
/// layout is stated: a key it lacks is read on that chain
/// (`chain_written`). perry-runtime's
/// `an_instance_answers_no_member_its_declared_chain_lacks` compares the
/// live objects with it.
pub(crate) fn members_unstated(e: &RealmEntry) -> bool {
    matches!(e.own, [p] if p.key == "__module__") && interface_proto(e).is_none()
}

/// The [[Prototype]] declaration `e` names when it is one a program may add
/// members to and the realm declares: any but `Object.prototype`, whose
/// members are locked.
pub(crate) fn interface_proto(e: &RealmEntry) -> Option<&'static str> {
    match declared_object_proto(e.name) {
        NsProto::Realm(p) => Some(p),
        _ => None,
    }
}

/// Does the realm declare `name` on namespace `ns` (MATHB1)?
pub(crate) fn ns_declares(ns: BuiltinNs, name: &str) -> bool {
    matches!(ns_member(ns, name), Some(Some(_)))
}

/// Is `name` an own static function of namespace `ns` (listed on the
/// namespace itself, not found on its chain)?
pub(super) fn ns_own_fn(ns: BuiltinNs, name: &str) -> bool {
    matches!(
        ns_statics(ns).members.and_then(|own| own.find(name)),
        Some(Mem::Fn)
    )
}

/// Is `name` listed on namespace `ns` itself (an own static of any kind,
/// not a member of its chain)?
pub(super) fn ns_own_member(ns: BuiltinNs, name: &str) -> bool {
    ns_statics(ns)
        .members
        .and_then(|own| own.find(name))
        .is_some()
}

fn described_member(description: NsStatics, name: &str) -> Option<Option<Mem>> {
    let own = description.members?;
    if let Some(mem) = own.find(name) {
        return Some(Some(mem));
    }
    match description.prototype {
        NsProto::Function => Some(member(Family::Function, name)),
        NsProto::Object => Some(member(Family::Object, name)),
        NsProto::Constructor(parent) => described_member(ns_statics(parent), name),
        NsProto::Unknown(_) | NsProto::Realm(_) => None,
    }
}

/// Does constructor namespace `ns` reach `%Function.prototype%` without
/// listing `name`: neither its own described statics nor those of a parent
/// constructor on its chain (`NsProto::Constructor`: `TypeError`, then
/// `Error`) hold it? A host or undescribed namespace, or a chain that ends
/// elsewhere: false.
pub(crate) fn ns_ctor_lacks(ns: BuiltinNs, name: &str) -> bool {
    let mut at = ns;
    loop {
        if is_host(at) {
            return false;
        }
        let d = ns_statics(at);
        match d.members {
            Some(own) if own.find(name).is_none() => {}
            _ => return false,
        }
        match d.prototype {
            NsProto::Function => return true,
            NsProto::Constructor(parent) => at = parent,
            NsProto::Object | NsProto::Unknown(_) | NsProto::Realm(_) => return false,
        }
    }
}

/// The broad intrinsic family at the tail of the described namespace chain.
/// This summary does not assert that intervening constructors are locked.
pub(super) fn ns_chain(ns: BuiltinNs) -> Family {
    let mut prototype = ns_statics(ns).prototype;
    loop {
        match prototype {
            NsProto::Function => return Family::Function,
            NsProto::Object | NsProto::Realm(_) => return Family::Object,
            NsProto::Constructor(parent) => prototype = ns_statics(parent).prototype,
            NsProto::Unknown(family) => return family,
        }
    }
}

/// Is namespace `ns` an ordinary object, never callable: the realm
/// describes its [[Prototype]] as `Object.prototype` (`NsProto::Object`:
/// `Reflect`, `JSON`, `Math`, the global object, `process`, a node module
/// namespace object, a host object declared with that prototype such as
/// `console`) or as another declared prototype object (`NsProto::Realm`). Every realm function object has `Function.prototype` or a
/// constructor as its [[Prototype]] (CreateBuiltinFunction, ECMA-262
/// 10.3.4), and [[Call]] is fixed at birth. An undescribed chain
/// (`NsProto::Unknown`) may be a function.
pub(super) fn ns_ordinary_object(ns: BuiltinNs) -> bool {
    matches!(
        ns_statics(ns).prototype,
        NsProto::Object | NsProto::Realm(_)
    )
}

/// What a key that may name any member reads on the family's chain
/// (`Object.prototype` included): the kinds of its data members, and
/// whether its own prototype has a function member (`Object.prototype`'s
/// methods, its `constructor` and `__proto__` are on every chain).
/// The own member table of family `fam`'s intrinsic prototype, when the
/// family is described member by member (`None`: Box, Wrapper, Opaque).
fn own_table(fam: Family) -> Option<&'static [(&'static str, Mem)]> {
    Some(match fam {
        Family::Object => &[],
        Family::Function => FUNCTION,
        Family::Array => ARRAY,
        Family::Str => STRING,
        Family::Num => NUMBER,
        Family::Bool => BOOLEAN,
        Family::Sym => SYMBOL,
        Family::BigInt => BIGINT,
        Family::Collection => COLLECTION,
        Family::Iterator => ITERATOR,
        Family::Promise => PROMISE,
        Family::Error => ERROR,
        Family::Box | Family::Wrapper | Family::Opaque => return None,
    })
}

/// Is family `fam` described member by member (`own_table`)? Box, Wrapper
/// and Opaque are not: every name is a member of unknown kind.
pub(super) fn described(fam: Family) -> bool {
    own_table(fam).is_some()
}

/// The names on family `fam`'s intrinsic chain: its own prototype's, then
/// the `Object.prototype` ones it does not shadow (`member`'s order).
/// `None`: the family has no member table.
pub(crate) fn chain_names(fam: Family) -> Option<impl Iterator<Item = &'static str>> {
    let own = own_table(fam)?;
    let object = OBJECT.iter().filter(move |(n, _)| find(own, n).is_none());
    Some(own.iter().chain(object).map(|(n, _)| *n))
}

/// The own statics of described namespace `ns` and of the constructors
/// its chain passes (`NsProto::Constructor`), spelled as atoms are; `None`
/// where the namespace or a constructor on its chain is undescribed.
pub(super) fn ns_static_names(ns: BuiltinNs) -> Option<Vec<String>> {
    let mut out = Vec::new();
    let mut d = ns_statics(ns);
    loop {
        out.extend(d.members?.keys());
        match d.prototype {
            NsProto::Function | NsProto::Object => return Some(out),
            NsProto::Constructor(parent) => d = ns_statics(parent),
            NsProto::Unknown(_) | NsProto::Realm(_) => return None,
        }
    }
}

pub(super) fn any_member(fam: Family) -> (bool, u16) {
    let own: &[(&str, Mem)] = match fam {
        Family::Object => &[],
        Family::Function => FUNCTION,
        Family::Array => ARRAY,
        Family::Str => STRING,
        Family::Num => NUMBER,
        Family::Bool => BOOLEAN,
        Family::Sym => SYMBOL,
        Family::BigInt => BIGINT,
        Family::Collection => COLLECTION,
        Family::Iterator => ITERATOR,
        Family::Promise => PROMISE,
        Family::Error => ERROR,
        Family::Box | Family::Wrapper | Family::Opaque => return (true, prim::ALL),
    };
    let prims = own.iter().fold(0, |p, (_, m)| match m {
        Mem::Prim(k) => p | k,
        _ => p,
    });
    (own.iter().any(|(_, m)| *m == Mem::Fn), prims)
}

/// Emit the description itself for the compiled-runtime behaviour check.
/// The harness compares observed own keys against these same member tables.
#[test]
fn runtime_member_description() {
    fn keys(d: NsStatics, out: &mut Vec<String>) -> bool {
        let Some(own) = d.members else { return false };
        out.extend(own.keys());
        match d.prototype {
            NsProto::Function => {
                out.extend(FUNCTION.iter().map(|(key, _)| key.to_string()));
                out.extend(OBJECT.iter().map(|(key, _)| key.to_string()));
            }
            NsProto::Object => out.extend(OBJECT.iter().map(|(key, _)| key.to_string())),
            NsProto::Constructor(parent) => return keys(ns_statics(parent), out),
            NsProto::Unknown(_) | NsProto::Realm(_) => return false,
        }
        true
    }
    let mut rows = 0;
    for e in crate::native_effects::realm() {
        let Some(ns) = super::ns_by_name(e.name) else {
            continue;
        };
        let mut names = Vec::new();
        if !keys(ns_statics(ns), &mut names) {
            continue;
        }
        names.sort_unstable();
        names.dedup();
        println!("DESCRIPTION\t{}\t{}", e.name, names.join("\t"));
        rows += 1;
    }
    let mut names: Vec<_> = FUNCTION.iter().chain(OBJECT).map(|(key, _)| *key).collect();
    names.sort_unstable();
    names.dedup();
    for expr in ["Array.prototype.map", "Object.prototype.hasOwnProperty"] {
        println!("DESCRIPTION\t{expr}\t{}", names.join("\t"));
    }
    assert!(rows > 10);
}

/// The constructors whose statics are the realm's declaration: the keys a
/// named read finds as their own are exactly the keys the realm declares on
/// them, and node's (v26.8.1, `Reflect.ownKeys`).
#[test]
fn realm_described_statics_are_the_realm_declaration() {
    let realm = crate::native_effects::realm();
    assert!(
        realm.windows(2).all(|w| w[0].name < w[1].name),
        "the realm table is sorted by name"
    );
    let node: &[(BuiltinNs, &[&str])] = &[
        (
            BuiltinNs::Date,
            &["UTC", "length", "name", "now", "parse", "prototype"],
        ),
        (
            BuiltinNs::ArrayBuffer,
            &[
                "@@__perry_wk_species",
                "isView",
                "length",
                "name",
                "prototype",
            ],
        ),
        (
            BuiltinNs::SharedArrayBuffer,
            &["@@__perry_wk_species", "length", "name", "prototype"],
        ),
        (BuiltinNs::DataView, &["length", "name", "prototype"]),
        (
            BuiltinNs::TypedArray,
            &[
                "@@__perry_wk_species",
                "from",
                "length",
                "name",
                "of",
                "prototype",
            ],
        ),
        (
            BuiltinNs::TypedArrayKind("Uint8Array"),
            &[
                "BYTES_PER_ELEMENT",
                "fromBase64",
                "fromHex",
                "length",
                "name",
                "prototype",
            ],
        ),
    ];
    let mut all: Vec<BuiltinNs> = vec![
        BuiltinNs::Date,
        BuiltinNs::ArrayBuffer,
        BuiltinNs::SharedArrayBuffer,
        BuiltinNs::DataView,
        BuiltinNs::TypedArray,
    ];
    all.extend(
        super::TYPED_ARRAYS
            .iter()
            .map(|&n| BuiltinNs::TypedArrayKind(n)),
    );
    for ns in all {
        let name = super::loads::proto_family(ns).unwrap().2;
        let entry = realm_entry(name).unwrap_or_else(|| panic!("the realm declares {name}"));
        let Some(own @ Own::Realm(_)) = ns_statics(ns).members else {
            panic!("{name}: statics described by the realm");
        };
        let mut declared = own.keys();
        declared.sort();
        assert_eq!(declared.len(), entry.own.len(), "{name}");
        // The read set: every declared key reads its own member, nothing
        // else does.
        let probes = [
            "replace",
            "@@__perry_wk_toPrimitive",
            "@@__perry_wk_iterator",
            "fromBase64",
            "isView",
            "now",
            "from",
            "BYTES_PER_ELEMENT",
            "@@__perry_wk_species",
            "caller",
            "constructor",
        ];
        let mut read: Vec<String> = declared
            .iter()
            .map(String::as_str)
            .chain(probes)
            .filter(|k| own.find(k).is_some())
            .map(str::to_string)
            .collect();
        read.sort();
        read.dedup();
        assert_eq!(read, declared, "{name}");
        for k in &declared {
            assert!(matches!(ns_member(ns, k), Some(Some(_))), "{name}.{k}");
        }
        if let Some((_, keys)) = node.iter().find(|(n, _)| *n == ns) {
            assert_eq!(declared, keys.to_vec(), "{name}: node's own keys");
        }
        if let BuiltinNs::TypedArrayKind(n) = ns {
            if n != "Uint8Array" {
                assert_eq!(
                    declared,
                    ["BYTES_PER_ELEMENT", "length", "name", "prototype"],
                    "{n}"
                );
            }
        }
        // Absent on the constructor and its chain: undefined.
        assert_eq!(ns_member(ns, "replace"), Some(None), "{name}.replace");
        assert_eq!(
            ns_member(ns, "@@__perry_wk_toPrimitive"),
            Some(None),
            "{name}[@@toPrimitive]"
        );
        // The chain's: `Function.prototype.call`.
        assert_eq!(ns_member(ns, "call"), Some(Some(Mem::Fn)), "{name}.call");
    }
    assert_eq!(
        ns_member(BuiltinNs::TypedArrayKind("Int16Array"), "from"),
        Some(Some(Mem::Fn))
    );
    assert_eq!(
        ns_member(BuiltinNs::TypedArrayKind("Int16Array"), "BYTES_PER_ELEMENT"),
        Some(Some(Mem::Prim(prim::NUM)))
    );
    assert_eq!(
        ns_member(BuiltinNs::Date, "prototype"),
        Some(Some(Mem::Proto))
    );
    assert_eq!(
        ns_member(BuiltinNs::ArrayBuffer, "@@__perry_wk_species"),
        Some(Some(Mem::Ctor))
    );
    // Perry's RegExp owns its realm declaration, no legacy accessors.
    assert!(ns_statics(BuiltinNs::RegExp).members.is_some());
    assert!(matches!(
        ns_member(BuiltinNs::RegExp, "escape"),
        Some(Some(_))
    ));
    assert_eq!(ns_member(BuiltinNs::RegExp, "$1"), Some(None));
}

#[test]
fn a_realm_born_object_reads_exactly_its_declared_chain() {
    // W2a: an object `fresh(P)` makes has `P` as its [[Prototype]]. The keys
    // the lookup finds are the realm's own keys of `P` and of every
    // declaration on its declared chain, to `null`; no other key is found.
    let atom = |p: &RealmOwn| match p.key.strip_prefix("@@") {
        Some(wk) if p.symbol => format!("{}{wk}", super::WK_PREFIX),
        _ => p.key.to_string(),
    };
    for (what, chain) in [
        (
            "Response.prototype",
            &["Response.prototype", "Object.prototype"][..],
        ),
        (
            "TypeError.prototype",
            &["TypeError.prototype", "Error.prototype", "Object.prototype"][..],
        ),
        (
            "DOMException.prototype",
            &[
                "DOMException.prototype",
                "Error.prototype",
                "Object.prototype",
            ][..],
        ),
        (
            "AbortSignal.prototype",
            &[
                "AbortSignal.prototype",
                "EventTarget.prototype",
                "Object.prototype",
            ][..],
        ),
    ] {
        let born = realm_born(what).unwrap_or_else(|| panic!("{what} is realm-born"));
        let mut declared = std::collections::BTreeSet::new();
        let mut at = Some(born);
        let mut walked = Vec::new();
        while let Some(e) = at {
            walked.push(e.name);
            declared.extend(e.own.iter().map(atom));
            at = e.proto.map(|p| realm_entry(p).expect("declared link"));
        }
        assert_eq!(walked, chain, "{what}");
        for key in &declared {
            assert!(
                matches!(realm_chain_find(born, key), RealmFind::Own(..)),
                "{what}.{key} is found"
            );
        }
        for key in ["then", "zzNoSuchMember", "@@__perry_wk_iterator", "0"] {
            assert!(!declared.contains(key), "{what}.{key} is not declared");
            assert!(
                matches!(realm_chain_find(born, key), RealmFind::Absent),
                "{what}.{key} is absent"
            );
        }
    }
    // The first declaration on the chain that has the key decides:
    // `Object.prototype.hasOwnProperty` under `Response.prototype`.
    let found = |what: &str, key: &str| match realm_chain_find(realm_born(what).unwrap(), key) {
        RealmFind::Own(p, _) => p.value,
        RealmFind::Absent | RealmFind::Unstated => panic!("{what}.{key} absent"),
    };
    assert_eq!(
        found("Response.prototype", "hasOwnProperty"),
        RealmOwnValue::Reference("Object.prototype.hasOwnProperty")
    );
    assert_eq!(
        found("Response.prototype", "@@__perry_wk_toStringTag"),
        RealmOwnValue::String
    );
    // A described family is not realm-born (its own description decides),
    // nor is a kind no declaration names.
    for what in [
        "Promise",
        "Error",
        "Map",
        "hostrecord",
        "Response",
        "builtin",
    ] {
        assert!(realm_born(what).is_none(), "{what}");
    }
}

/// RTOBJ25 S3: does perry-runtime read no member of the realm-born object
/// `name` on its own? Derived by the realm table from the runtime's holds of
/// that object (`RUNTIME_UNREAD_BIRTHS`, perry-runtime-manifest
/// `realm_birth_holds`: its birth's slots and results, walked to every place
/// they go), never written down. A birth the walk lists may also be the
/// `prototype` static of a container `X` (`X.prototype`): the runtime reads
/// that static on its own only where this model says a realm static is read
/// (`realm_read_statics` of a namespace `X`; no static of a native function
/// that is not one, the store rule of `Model::store` for builtin functions).
pub(crate) fn runtime_unread_birth(name: &str) -> bool {
    let Some(&(_, containers)) = perry_realm_table::RUNTIME_UNREAD_BIRTHS
        .iter()
        .find(|(n, _)| *n == name)
    else {
        return false;
    };
    containers.iter().all(|c| {
        let Some(x) = c.strip_suffix(".prototype") else {
            return false;
        };
        match super::ns_by_name(x) {
            Some(ns) => {
                ns_statics(ns).members.is_some() && !realm_read_statics(ns).contains(&"prototype")
            }
            None => true,
        }
    })
}
