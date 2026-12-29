//! Own properties by builtin kind: which builtins may be arrays, iterate
//! indices, or hold enumerable own properties from birth.

use crate::builtins::*;

pub(crate) fn is_collection(what: &str) -> bool {
    members::bobj_family(what) == Family::Collection
}

/// A builtin object template kind whose iteration reads indices as an
/// Array's does (`Family::Box`: the arrays and records the runtime fills,
/// `Object.keys` results among them). Every other builtin object iterates
/// its internal entries, or has no `@@iterator`.
pub(crate) fn iterates_indices(what: &str) -> bool {
    members::bobj_family(what) == Family::Box
}

/// Rule RP2-false (`Model::array_arm_may_see`): may a builtin object of kind
/// `what` be an Array object? A box whose creator allocates an ordinary or a
/// null-prototype object (`members::box_chain`) is not, nor is a value of a
/// family the model describes as no Array (a collection, an iterator, a
/// promise, an error, a plain object); an array box, an undescribed box, a
/// wrapper (`Object(v)` may be `v`) and an opaque kind may be.
pub(crate) fn bobj_may_be_array(what: &str) -> bool {
    match members::bobj_family(what) {
        Family::Box => !matches!(
            members::box_chain(what),
            members::BoxChain::Object | members::BoxChain::Null
        ),
        fam => family_may_be_array(fam),
    }
}

/// Rule RP2-false: may the builtin namespace value `ns` be an Array object
/// (`members::ns_chain`: the family of its chain)?
pub(crate) fn ns_may_be_array(ns: BuiltinNs) -> bool {
    family_may_be_array(members::ns_chain(ns))
}

fn family_may_be_array(fam: Family) -> bool {
    matches!(
        fam,
        Family::Array | Family::Box | Family::Wrapper | Family::Opaque
    )
}

/// Does the realm give the namespace or constructor `ns` no enumerable own
/// property, so that a copy of its own enumerable properties (`{...ns}`,
/// `Object.assign`, `Object.values`) reads only what the program put on it
/// (`Model::own_props_modelled`)? ECMA-262 18: every property the
/// specification gives a built-in object is non-enumerable (its methods,
/// constants, `prototype`, `length`, `name`), and a [[Set]] of such a key
/// keeps it so. V8 adds one enumerable data property, `Error.stackTraceLimit`.
/// Host objects have enumerable own properties: `console`'s methods,
/// `process`'s, the global object's, `require.resolve`/`cache`, the stdio
/// streams', and a node module's exports (`{...require("fs")}` copies them).
pub(crate) fn realm_own_props_unenumerable(ns: BuiltinNs) -> bool {
    match ns {
        BuiltinNs::Object
        | BuiltinNs::Reflect
        | BuiltinNs::Array
        | BuiltinNs::Json
        | BuiltinNs::Math
        | BuiltinNs::Promise
        | BuiltinNs::NativeError(_)
        | BuiltinNs::AggregateError
        | BuiltinNs::Date
        | BuiltinNs::RegExp
        | BuiltinNs::TypedArray
        | BuiltinNs::TypedArrayKind(_)
        | BuiltinNs::DataView
        | BuiltinNs::ArrayBuffer
        | BuiltinNs::SharedArrayBuffer
        | BuiltinNs::Symbol
        | BuiltinNs::Number
        | BuiltinNs::BigInt
        | BuiltinNs::String
        | BuiltinNs::Boolean
        | BuiltinNs::Function
        | BuiltinNs::Map
        | BuiltinNs::Set
        | BuiltinNs::WeakMap
        | BuiltinNs::WeakSet
        | BuiltinNs::Iterator
        | BuiltinNs::ObjectProtoMethod
        | BuiltinNs::ObjectProtoOwn(_) => true,
        BuiltinNs::Error
        | BuiltinNs::Console
        | BuiltinNs::GlobalThis
        | BuiltinNs::Process
        | BuiltinNs::Require
        | BuiltinNs::Stdout
        | BuiltinNs::Stderr
        | BuiltinNs::Stdin
        | BuiltinNs::ReadlineStdinHandle
        | BuiltinNs::Module(_)
        | BuiltinNs::Other => false,
    }
}

/// Does the realm declare every own property of the host object `ns`
/// (`members::realm_declared_own`)? `console` is one native namespace
/// object (native_module.rs `js_create_native_module_namespace`) whose
/// declaration lists each own key with its attributes and value: its own
/// properties are those and what the program stored on it, so a copy of
/// them or a property descriptor reads the declared values
/// (`declared_own_values`) and the program's fields, nothing unknown.
pub(crate) fn realm_declares_own_props(ns: BuiltinNs) -> bool {
    members::realm_declared_own(ns).is_some()
}

/// Does the realm give the builtin function value `identity` no enumerable
/// own property, so that a copy of its own enumerable properties
/// (`{...[].map}`, `Object.assign(t, Array.prototype.map)`) reads only what
/// the program put on it (`Model::own_props_modelled`)? A function the
/// specification gives a realm namespace or prototype is a built-in function
/// object (ECMA-262 10.3.4 CreateBuiltinFunction): its own `length` and
/// `name` are defined non-enumerable (10.2.9 SetFunctionName, 10.2.10
/// SetFunctionLength), as is a constructor's `prototype`. Its owner decides:
/// a function of a host object (`fs.realpath` owns an enumerable `native`)
/// keeps its own properties out of the model, unless the realm's
/// declaration of the function itself gives it none: the runtime makes a
/// function object it declares with the own properties of that
/// declaration (`RealmEntry::own`, as rule R1 reads them), so a callable
/// declaration (`parseFloat`, 19.2.5: `length` and `name`, non-enumerable)
/// whose own properties are all non-enumerable, string and symbol keys
/// alike (20.1.2.1 step 3.a.ii copies both), has none to copy.
pub(crate) fn realm_function_own_props_unenumerable(identity: &str) -> bool {
    let owner = identity.split(['.', '[']).next().unwrap_or("");
    ns_by_name(owner).is_some_and(realm_own_props_unenumerable)
        || members::realm_entry(identity).is_some_and(|e| {
            use perry_hir::realm_manifest::RealmKind as K;
            matches!(e.kind, K::Function | K::Method | K::Constructor)
                && e.own.iter().all(|p| !p.enumerable)
        })
}

/// Does the realm create a builtin object of kind `what` with no enumerable
/// own property, so that a copy of its own enumerable properties reads only
/// what the program stored on it (its fields, `Model::load_from`)? A RegExp
/// object owns only `lastIndex`, defined `[[Enumerable]]: false` (ECMA-262
/// 22.2.3.1 RegExpAlloc); a Promise owns none (27.2.3.1, 27.2.4.7: internal
/// slots only).
pub(crate) fn realm_object_own_props_unenumerable(what: &str) -> bool {
    matches!(what, "RegExp" | "Promise")
}

/// Does the realm's constructor create a builtin object of kind `what` with
/// no own property at all, only internal slots: Map, Set, WeakMap, WeakSet
/// (ECMA-262 24.1.1.1, 24.2.2.1, 24.3.1.1, 24.4.1.1), Date (21.4.2.1),
/// ArrayBuffer, SharedArrayBuffer, DataView (25.1.4.1, 25.2.3.1, 25.3.2.1),
/// WeakRef, FinalizationRegistry (26.1.1.1, 26.2.1.1), Headers (WHATWG
/// Fetch 5.2)? A copy of its own
/// enumerable properties reads only what the program stored on it (its
/// fields). Only for a birth of this unit's code (`site != u32::MAX`).
pub(crate) fn realm_born_without_own_props(what: &str) -> bool {
    matches!(
        what,
        "Map"
            | "Set"
            | "WeakMap"
            | "WeakSet"
            | "Date"
            | "ArrayBuffer"
            | "SharedArrayBuffer"
            | "DataView"
            | "WeakRef"
            | "FinalizationRegistry"
            // A Headers object (WHATWG Fetch 5.2: its header list is an
            // internal slot, every member is on Headers.prototype), the
            // realm's `fresh(Headers.prototype)`: perry-stdlib fetch/headers.rs
            // `headers_object` allocates it with no own field
            // (`native_payload::alloc_with_prototype(.., &[], proto)`).
            | "Headers.prototype"
    )
}

/// Rule R-ITER-OWN: is a builtin object of kind `what` a builtin iterator
/// (`Family::Iterator`), which the realm creates with no own property at
/// all, only internal slots? Every one is an OrdinaryObjectCreate with a
/// list of internal slots: an Array Iterator (ECMA-262 23.1.5.1
/// CreateArrayIterator, a typed array's too), a Map Iterator (24.1.5.1), a
/// Set Iterator (24.2.6.1), a String Iterator (22.1.3.36 step 3,
/// CreateIteratorFromClosure 27.5.3.3), a RegExp String Iterator (22.2.9.1),
/// an iterator helper and the wrapper `Iterator.from` makes (27.1.2.1,
/// 27.1.3.2.1.1), the CreateAsyncFromSyncIterator wrapper (27.1.6.1), and
/// a URLSearchParams iterator (Web IDL 3.7.10.2: a default iterator object
/// holds its target, kind and index, its `next` is on the iterator
/// prototype object). Their members are all on the intrinsic prototypes
/// (`%ArrayIteratorPrototype%.next`, 23.1.5.2). So an iterator owns what the
/// program stored on it: a copy of its own properties (`Object.values`,
/// `Object.entries`, a spread, `Object.assign`), a property descriptor and
/// a `for-in` read its fields, never an unknown value
/// (`Model::own_props_modelled`). Decided by the family, not by a kind's
/// name. Only for a birth of this unit's code (`site != u32::MAX`). A
/// generator object is a program token already, and an iterator the
/// program implements a program object.
pub(crate) fn iterator_born_without_own_props(what: &str) -> bool {
    members::bobj_family(what) == Family::Iterator
}

/// Rule ERR-OWN: are the enumerable own properties of a builtin object of
/// kind `what` (an Error of any kind: the template does not keep it) what
/// the program stored on it? An Error is born with own `message` (ECMA-262
/// 20.5.1.1 step 3.c), `cause` (20.5.8.1 InstallErrorCause) and, for an
/// AggregateError, `errors` (20.5.7.1.1), each made by
/// CreateNonEnumerableDataPropertyOrThrow; Node's `stack` is an own
/// non-enumerable data property too, and so are those of an Error that
/// StructuredDeserialize makes (HTML 2.7.6). A `[[Set]]` of an existing own
/// data property keeps its attributes (10.1.9.2 step 2.d.iv), so the
/// enumerable own keys are those the program created (`e.code = ..`). A copy
/// (CopyDataProperties 7.3.25, `Object.assign` 20.1.2.1) reads its fields:
/// those stores and the birth fields, never an unknown value. Only for a
/// birth of this unit's code. `PERRY_FACTS_ERROR_OWN=0` turns it off.
pub(crate) fn error_own_props_are_stores(what: &str) -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    what == "Error"
        && *ON.get_or_init(|| std::env::var("PERRY_FACTS_ERROR_OWN").as_deref() != Ok("0"))
}

/// Is a builtin object of kind `what` a primitive's wrapper
/// (`Family::Wrapper`: `Object(x)` and `new Object(x)` (ECMA-262 20.1.1.1),
/// the ToObject of `Object.assign`'s target (20.1.2.1, 7.1.18), `new
/// Number/String/Boolean(x)` (21.1.1.1, 22.1.1.1, 20.3.1.1), a method's
/// ToObject(this))? It is born with no own property but a String
/// wrapper's indices and its non-enumerable `length` (10.4.3.3
/// StringCreate); for a non-primitive argument `Object(x)` is `x` itself,
/// a value of its own, and for undefined or null a new ordinary object with
/// none. A copy of its own enumerable properties reads what the program
/// stored on it (its fields) and a String wrapper's indices
/// (`wrapper_may_wrap_string`). Only for a birth of this unit's code.
pub(crate) fn wrapper_own_props_are_stores(what: &str) -> bool {
    members::bobj_family(what) == Family::Wrapper
}

/// May a wrapper of kind `what` wrap a String (`wrapper_own_props_are_stores`):
/// its own index properties are the characters of the string (10.4.3.5).
pub(crate) fn wrapper_may_wrap_string(what: &str) -> bool {
    matches!(what, "BoxedString" | "Object(prim)")
}

/// A builtin object whose template is a container the model fills
/// (`Family::Box`: `JSON.parse` values, `Object.keys` and `Reflect.ownKeys`
/// arrays, `Object.groupBy` and `Object.fromEntries` results, property
/// descriptors): its birth stores every value the runtime gives its own
/// enumerable properties under its any key, and none of them is an
/// accessor at birth (one the program defines later runs as on any
/// object: `Model::load_from`). A copy of its own properties reads those fields
/// (`Model::own_props_modelled`). A `primbox` is not: the result of an
/// undescribed primitive, Date or typed-array method (`generic_result`,
/// `prim_method_generic`) is born with an empty any key, its primitives
/// given by the load rule (`loads.rs`, "a container of primitives").
pub(crate) fn own_values_filled(what: &str) -> bool {
    members::bobj_family(what) == Family::Box && what != "primbox"
}
