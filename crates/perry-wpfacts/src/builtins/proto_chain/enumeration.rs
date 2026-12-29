//! Enumeration: which builtin values and chains hold no enumerable own
//! property a for-in visits.

use crate::builtins::*;

/// F-B: a builtin function value of the realm (its identity rooted at a
/// language namespace or constructor of `enum_free_ns`: `Object.prototype.
/// valueOf`, `Math.max`, `%TypedArray%.prototype.indexOf`) has no
/// enumerable built-in own property: `length` and `name` are made by
/// SetFunctionLength / SetFunctionName with [[Enumerable]] false (ECMA-262
/// 10.3.4 CreateBuiltinFunction), a constructor's `prototype` and statics
/// are non-enumerable data (clause 18: "every other data property ...
/// [[Enumerable]]: false"). A for-in at such a link visits only what the
/// program wrote on it. A host function is not one (`fs.realpath.native`
/// is enumerable data): its root is a module, not a realm namespace.
pub(crate) fn enum_free_fn(identity: &str) -> bool {
    let root = identity.split('.').next().unwrap_or(identity);
    root != identity && ns_by_name(root).is_some_and(enum_free_ns)
}

/// `dst` ⊇ builtin `ns`'s prototype object as a value (`F.prototype`;
/// `Object.getPrototypeOf(x)` of a builtin receiver `x`, `chain_ns`): the
/// collapsed `ObjectProto`, which every builtin receiver's chain reads (so
/// a write through the value stays a write of it, as a write of any
/// builtin prototype is), and the builtin's own token
/// (`builtin_proto_tok`), so that an object whose chain the value becomes
/// reads the builtin's members and accessors.
/// ENUM1: a constructor, namespace or prototype of the language none of
/// whose built-in properties is enumerable. Not a host object (`console`,
/// `process`, the global object, `require`, a module's exports: their
/// members are enumerable), not the Error constructors (V8's own
/// `Error.stackTraceLimit` is enumerable).
/// ENUM-DEL: the keys the realm installs on the global object enumerable
/// (`enum` rows of `realm_declared_keys.tsv`, generated from the runtime's
/// realm declaration: `fetch`, `setTimeout`, `global`, ...). Every other
/// global the realm installs is non-enumerable ({[[Enumerable]]: false},
/// ECMA-262 17), so a for-in over the global object never yields it.
pub(crate) fn global_enumerable_keys() -> impl Iterator<Item = &'static str> {
    realm_declared::DECLARED.lines().filter_map(|line| {
        let mut row = line.split('\t');
        (row.next()? == "enum" && row.next()? == "%Global%")
            .then(|| row.next())
            .flatten()
    })
}

pub(crate) fn enum_free_ns(ns: BuiltinNs) -> bool {
    use BuiltinNs::*;
    matches!(
        ns,
        Object
            | Reflect
            | Array
            | Json
            | Math
            | Promise
            | Date
            | RegExp
            | TypedArray
            | TypedArrayKind(_)
            | DataView
            | ArrayBuffer
            | SharedArrayBuffer
            | Symbol
            | Number
            | BigInt
            | String
            | Boolean
            | Function
            | Map
            | Set
            | WeakMap
            | WeakSet
            | ObjectProtoMethod
            | ObjectProtoOwn(_)
    )
}

/// ENUM2: the collapsed `ObjectProto` that is the prototype of chain link
/// `from` is an intrinsic prototype none of whose built-in properties is
/// enumerable: `from` is an `enum_free_ns` builtin (its prototype is
/// `Object.prototype`, `Function.prototype` or `%TypedArray%.prototype`), or
/// `from`'s kind seeds its chain with `Object.prototype`, `Array.prototype`
/// or `Function.prototype` (`seed_family`). Not an object a builtin made
/// other than an ordinary box (a host object: `Buffer.prototype`,
/// `URL.prototype` hold enumerable members), not a generator's step closure
/// (its chain holds what `f.prototype` holds). A prototype given to `from`
/// that may be `ObjectProto` puts ⊤ on the chain (`Cons::ProtoGiven`).
pub(crate) fn enum_free_seed(m: &Model, from: Tok) -> bool {
    match &m.toks[from as usize] {
        TokKind::Builtin(_) | TokKind::NativeProto(..) => m.enum_free(from),
        TokKind::Obj(tm, _) if matches!(m.tmpls[*tm as usize].kind, TmplKind::BObj { .. }) => {
            ordinary_box(m, from) || enum_free_link_obj(m, from)
        }
        TokKind::Func(f, _) if m.funcs[*f as usize].gen_step() => false,
        _ => matches!(
            seed_family(m, from),
            Some(Family::Object | Family::Array | Family::Function)
        ),
    }
}

/// GIVEN-OP: the prototypes on the chain of `from` are values: what the
/// program gave it (`new f()`'s `f.prototype`, `Object.create(p)`, a class
/// or `extends <value>` parent, a receiver of its classes), or, for an
/// `Object.create` object, the `Object.prototype` seed. An `ObjectProto`
/// there is such a value or that seed, and a value holding `ObjectProto` is
/// %Object.prototype% only (rule OPROTO: every other intrinsic prototype
/// value carries its own token, `Model::proto_value`'s OPROTO-V included),
/// none of whose built-in properties is enumerable (ECMA-262 clause 18), so
/// EnumerateObjectProperties (14.7.5.9) visits there only what the program
/// wrote. `PERRY_FACTS_GIVENOP=0`: off (a given `ObjectProto` reads in full).
pub(crate) fn given_chain(m: &Model, from: Tok) -> bool {
    if std::env::var("PERRY_FACTS_GIVENOP").as_deref() == Ok("0") {
        return false;
    }
    match &m.toks[from as usize] {
        TokKind::Obj(tm, _) => matches!(
            m.tmpls[*tm as usize].kind,
            TmplKind::Class { .. } | TmplKind::FnInst { .. } | TmplKind::ObjCreate { .. }
        ),
        TokKind::Proto(tm) => {
            let tm = &m.tmpls[*tm as usize];
            tm.parent.is_some() || tm.native_parent.is_some() || tm.parent_value.is_some()
        }
        TokKind::ClassObj(tm) => {
            let tm = &m.tmpls[*tm as usize];
            tm.parent.is_some() || tm.parent_value.is_some()
        }
        _ => false,
    }
}

/// ENUM2: what a store into ⊤ may have written under any key onto a
/// built-in link of an enumerable-key read of the chain of `of`: what a
/// computed read of that chain finds (`family_any`'s `any_written`).
pub(crate) fn enum_top_written_any(m: &mut Model, of: Tok, dst: NodeId) {
    let star = m.atom(crate::STAR_KEY);
    if !locked_chain_read(m, of, star) {
        super::super::native_protocol::enumerable_native_read(m, star, dst);
    }
}

/// ENUM1: what a store into ⊤ may have written under named key `a` onto a
/// built-in object an enumerable-key read reads (`Model::enum_read_tok`):
/// the opaque answer once the key is written there, a replay before.
pub(crate) fn enum_top_written(m: &mut Model, a: Atom, dst: NodeId) {
    super::super::native_protocol::enumerable_native_read(m, a, dst);
}

pub(crate) fn builtin_proto_value(m: &mut Model, ns: Option<BuiltinNs>, dst: NodeId) {
    // R9READ11: the value is the builtin's own prototype object only
    // (ECMA-262 clause 18: `Array.prototype` is %Array.prototype%, whose
    // [[Prototype]] is %Object.prototype%; it is not %Object.prototype%).
    // A read of a key on it reads the builtin's described members, as a
    // receiver of its family reads them (`load_builtin`'s `NativeProto`
    // arm); every other operation on it is also the collapsed
    // builtin-prototype operation (`Model::native_proto_alias`), so a
    // write through the value stays a write of `ObjectProto`, as before.
    // `ObjectProto` alone is the exact `Object.prototype`; a prototype the
    // model does not describe is that and a native prototype of its own
    // (`loads::family_proto_value`), so its reads stay apart from
    // `Object.prototype`'s.
    // Rule OPROTO: `ObjectProto` is %Object.prototype% only; a builtin the
    // model does not describe has its own prototype token (the realm's
    // declaration of it, else an opaque one), never `ObjectProto`.
    match ns.and_then(|ns| builtin_proto_tok(m, ns)) {
        Some(p) => m.add_tok(dst, p),
        None => {
            let p = match ns {
                Some(BuiltinNs::Object) => m.tok(TokKind::ObjectProto),
                Some(ns) => native_proto(m, &format!("{ns:?}")),
                None => native_proto(m, "%UnknownPrototype%"),
            };
            m.add_tok(dst, p);
        }
    }
}

/// Rule R-ERR-KIND-PROTO: dst ⊇ the [[Prototype]] value of an error object
/// of the collapsed `Error` kind, beside `%Error.prototype%`. The model
/// keeps one object kind for every error constructor, so the object may be
/// a NativeError's or an AggregateError's instance, born with that
/// constructor's prototype (ECMA-262 20.5.6.1.1 step 2, 20.5.7.1.1 step 2:
/// OrdinaryCreateFromConstructor with "%NativeError.prototype%" /
/// "%AggregateError.prototype%"), whose own [[Prototype]] is
/// `%Error.prototype%` (20.5.6.2, 20.5.7.2). Without them the second
/// `Object.getPrototypeOf` of a `new TypeError()` was `%Object.prototype%`
/// alone, and a read of `name` or `message` there found nothing.
pub(crate) fn error_kind_proto_values(m: &mut Model, dst: NodeId) {
    let kinds = NATIVE_ERRORS
        .into_iter()
        .map(BuiltinNs::NativeError)
        .chain([BuiltinNs::AggregateError]);
    for ns in kinds {
        if let Some(p) = builtin_proto_tok(m, ns) {
            m.add_tok(dst, p);
        }
    }
}

/// An ordinary object a builtin makes (`members::box_chain` Object: a
/// `JSON.parse` object, a property descriptor, an `Object.fromEntries`
/// result): its chain is `Object.prototype`, or a prototype the program
/// gave it, never another builtin prototype.
pub(crate) fn ordinary_box(m: &Model, t: Tok) -> bool {
    matches!(m.toks[t as usize], TokKind::Obj(tm, _)
        if matches!(m.tmpls[tm as usize].kind, TmplKind::BObj { what, .. }
            if members::bobj_family(what) == Family::Box
                && members::box_chain(what) == members::BoxChain::Object))
}

/// ENUM1: an instance of a language builtin none of whose properties is
/// enumerable: a `Map`, `Set`, `WeakMap`, `WeakSet` or `Promise` (ECMA-262
/// 24.1.1.1, 24.2.2.1, 24.3.1.1, 24.4.1.1, 27.2.3.1: OrdinaryCreateFromConstructor
/// with internal slots only, no own property), a `Date` (21.4.2.1: the same,
/// slot [[DateValue]]) or a `RegExp` (22.2.3.1 RegExpAlloc: its one own
/// property `lastIndex` is defined {[[Enumerable]]: false}); the properties
/// of its prototype are non-enumerable, accessors included (clause 18). A
/// for-in over it visits only keys the program wrote on it or its chain
/// (perry-runtime `js_for_in_keys_value`: a Date's or RegExp's enumerable
/// expandos), so `o[k]` of that for-in reads no builtin member. Not an
/// iterator, an Error (except under ENUM-ERROR below), a typed array (its
/// indices are enumerable) or a host object.
///
/// Rule ENUM-ERROR: an Error born at a site the model owns (not a
/// stand-in, `site: u32::MAX`) too. Its built-in own properties are not
/// enumerable: `message`, `cause` and an AggregateError's `errors` are made
/// by CreateNonEnumerableDataPropertyOrThrow (ECMA-262 20.5.1.1 step 3.c,
/// 20.5.8.1, 20.5.7.1.1), Node's `stack` is a non-enumerable own data
/// property, a `[[Set]]` of an existing one keeps its attributes
/// (10.1.9.2), and the members of `Error.prototype` and the NativeError
/// prototypes are non-enumerable (20.5.3, 20.5.6.3, clause 18). Its
/// enumerable own keys are those the program created, and for the core
/// error (`Model::runtime_error`) the host keys the runtime writes
/// (`code`, `errno`, `syscall`, `path`: its any-key field; `requireStack`:
/// R-CEOWN), all fields the enumerable read sees. Not the `Error`
/// constructor (`Error.stackTraceLimit` is enumerable in Node).
/// `PERRY_FACTS_ENUM_ERROR=0` turns it off.
pub(crate) fn enum_free_instance(m: &Model, t: Tok) -> bool {
    matches!(m.toks[t as usize], TokKind::Obj(tm, _)
    if matches!(m.tmpls[tm as usize].kind, TmplKind::BObj { what, site, .. }
        if match members::bobj_family(what) {
            Family::Collection | Family::Promise => true,
            _ if matches!(what, "RegExp" | "Date") => true,
            Family::Error => site != u32::MAX && enum_error(),
            _ => false,
        }))
}

/// ENUM1: the intrinsic prototype of namespace `ns` holds no enumerable
/// built-in property: that of an `enum_free_ns` namespace, and under rule
/// ENUM-ERROR `Error.prototype`, the NativeError prototypes and
/// `AggregateError.prototype` (ECMA-262 20.5.3, 20.5.6.3, 20.5.7.3: their
/// `constructor`, `name`, `message` and `toString` are non-enumerable,
/// clause 18; Node adds none). Not their constructors (`enum_free_ns`):
/// `Error.stackTraceLimit` is enumerable in Node.
pub(crate) fn enum_free_proto_ns(ns: BuiltinNs) -> bool {
    enum_free_ns(ns)
        || matches!(
            ns,
            BuiltinNs::Error | BuiltinNs::NativeError(_) | BuiltinNs::AggregateError
        ) && enum_error()
}

/// Rule ENUM-ERROR is on (`enum_free_instance`): an Error's built-in own
/// properties are born non-enumerable (`Model::error_birth_field`).
pub(crate) fn enum_error() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("PERRY_FACTS_ENUM_ERROR").is_none_or(|v| v != "0"))
}

/// SKINROOT7: a built-in instance on a chain an enumerable-key read walks
/// whose enumerable own properties are what the program wrote on it, plus,
/// for a typed array, its elements (the EnumChain arm adds the element
/// primitive), and whose built-in prototype holds no enumerable built-in
/// property (ECMA-262 clause 18: "every other data property ...
/// [[Enumerable]]: false"; accessors alike):
/// - `ArrayBuffer`, `SharedArrayBuffer`, `DataView`: no own property
///   (25.1.3.1 AllocateArrayBuffer, 25.2.2.1 AllocateSharedArrayBuffer,
///   25.3.2.1 DataView: OrdinaryCreateFromConstructor + internal slots);
/// - `TypedArray`: own properties are the integer-indexed elements
///   (10.4.5.1 [[GetOwnProperty]]: {[[Enumerable]]: true}, a Number or
///   BigInt, 10.4.5.15 TypedArrayGetElement), nothing else (23.2.5.1);
/// - the `enum_free_instance` kinds (Map, Set, WeakMap, WeakSet, Promise,
///   Date, RegExp, an Error under ENUM-ERROR).
///   Not a host `Buffer` (Node's `Buffer.prototype` members are enumerable),
///   A prototype
///   the program gave the instance is the next link (`proto_node`); a
///   program-made member of the built-in prototype is `enum_top_written`.
pub(crate) fn enum_free_link_obj(m: &Model, t: Tok) -> bool {
    enum_free_instance(m, t)
        || matches!(m.toks[t as usize], TokKind::Obj(tm, _)
                    if matches!(m.tmpls[tm as usize].kind, TmplKind::BObj {
                        what: "ArrayBuffer" | "SharedArrayBuffer" | "DataView" | "TypedArray",
                        ..
        }))
}

/// SKINROOT14: a for-in subject (`for (k in b) b[k]`) that is an
/// `ArrayBuffer`, `SharedArrayBuffer` or `DataView` has no own property
/// (ECMA-262 25.1.3.1 AllocateArrayBuffer, 25.2.2.1, 25.3.2.1:
/// OrdinaryCreateFromConstructor with internal slots only) and the members
/// of its prototype are non-enumerable (clause 18): `k` is a key the
/// program wrote on `b` or its chain (14.7.5.9). A typed array is not one
/// (its indices are enumerable own properties).
pub(crate) fn enum_free_buffer(m: &Model, t: Tok) -> bool {
    matches!(m.toks[t as usize], TokKind::Obj(tm, _)
    if matches!(m.tmpls[tm as usize].kind, TmplKind::BObj {
        what: "ArrayBuffer" | "SharedArrayBuffer" | "DataView",
        ..
    }))
}

pub(in crate::builtins) fn is_site_builtin(m: &Model, t: Tok) -> bool {
    matches!(m.toks[t as usize], TokKind::Obj(tm, _)
        if matches!(m.tmpls[tm as usize].kind, TmplKind::BObj { .. }))
}

/// Is `t` an array: an array literal or result (`TmplKind::Arr`), or an
/// array a builtin makes (`members::box_chain` Array: `Object.keys`, the
/// `arraybox` results)? Its chain is `%Array.prototype%` ->
/// `%Object.prototype%`, or a prototype the program gave it
/// (`Model::load_from` reads that one on the chain).
pub(crate) fn array_chain(m: &Model, t: Tok) -> bool {
    matches!(m.toks[t as usize], TokKind::Obj(tm, _)
    if match &m.tmpls[tm as usize].kind {
        TmplKind::Arr { .. } => true,
        TmplKind::BObj { what, .. } => members::bobj_family(what) == Family::Box
            && members::box_chain(what) == members::BoxChain::Array,
        _ => false,
    })
}
