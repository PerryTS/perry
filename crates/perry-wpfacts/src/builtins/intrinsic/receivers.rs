//! Native receivers: which values a native method accepts as its this
//! value.

use crate::builtins::*;

/// Does receiver token `r` have the family of native member `(fam, what)`,
/// so that the member called on it runs `own_method(r, key)`, the model a
/// call `r.key()` runs: a site builtin object of the same kind, a function
/// value (a class object too) for `Function.prototype`'s. `Array.prototype`'s methods are generic
/// over `this` (ECMA-262 23.1.3: ToObject(this), its `length` and indices
/// through [[Get]]/[[Set]], ArraySpeciesCreate): they run on any object,
/// an array or not (`native_prototype_call`).
pub(crate) fn native_receiver(m: &Model, fam: Family, what: Option<&'static str>, r: Tok) -> bool {
    if fam == Family::Object {
        return r != TOP;
    }
    // Every `Array.prototype` method is intentionally generic (ECMA-262
    // 23.1.3: `ToObject(this)`, then LengthOfArrayLike and Get/HasProperty of
    // its indices; the result of `map`/`filter`/`slice`/... of a non-Array is
    // ArraySpeciesCreate's ArrayCreate): a function, a bound or class
    // object, a builtin object or prototype, a module namespace object run it
    // as an array-like (`array_method_on`), as an object literal does.
    if fam == Family::Array && what.is_none() {
        return r != TOP;
    }
    // `Error.prototype.toString` is generic over an object `this`
    // (ECMA-262 20.5.3.4: steps 1-2 only require an Object; `name` and
    // `message` through [[Get]]): it runs on any object (`error_to_string`).
    if fam == Family::Error && what.is_none() {
        return r != TOP;
    }
    match &m.toks[r as usize] {
        TokKind::Obj(tm, _) => match &m.tmpls[*tm as usize].kind {
            TmplKind::Arr { .. } => fam == Family::Array && what.is_none(),
            // An object a declaration made has the kind `X.prototype`
            // (`effects::Run::fresh`), its natives the owner `X`.
            TmplKind::BObj { what: w, .. } => {
                (what == Some(*w) || what.is_some() && w.strip_suffix(".prototype") == what)
                    && members::bobj_family(w) == fam
            }

            _ => false,
        },
        TokKind::Func(..) | TokKind::Bound(_) | TokKind::BuiltinFn(_) | TokKind::ClassObj(_) => {
            fam == Family::Function
        }
        TokKind::Builtin(_) => fam == Family::Function && builtin_function(m, r),
        _ => false,
    }
}

/// Is receiver token `r` a value that is never callable: an object the
/// program or the runtime made that is no function (a literal, a class
/// instance or prototype, an array, a builtin object of a non-function
/// kind), or `Object.prototype`? `false` for a function value, a parameter
/// marker (it stands for the caller's values), ⊤, and every other token.
/// A `Function.prototype` method called with such a `this` throws a
/// TypeError before it reads `this` or an argument (`Model::native_call`).
pub(crate) fn never_callable(m: &Model, r: Tok) -> bool {
    if m.is_marker(r) || m.is_native_value(r) {
        return false;
    }
    match &m.toks[r as usize] {
        TokKind::Obj(tm, _) => !matches!(&m.tmpls[*tm as usize].kind,
            TmplKind::BObj { what, .. } if members::bobj_family(what) == Family::Function),
        TokKind::Proto(_) | TokKind::ObjectProto => true,
        // R-GEN-NOT-CALLABLE: a generator object is an ordinary object.
        TokKind::Func(..) => m.generator_object(r),
        // A realm namespace object the realm describes with [[Prototype]]
        // `Object.prototype` (`globalThis`, `Math`, `JSON`, `Reflect`,
        // `process`, a node module namespace): an ordinary object, no
        // function (`members::ns_ordinary_object`).
        TokKind::Builtin(ns) => members::ns_ordinary_object(*ns),
        _ => false,
    }
}

/// Whether a `Number`/`Boolean`/`Symbol`/`BigInt` prototype method
/// (family `fam`) finds no [[NumberData]]/[[BooleanData]]/[[SymbolData]]/
/// [[BigIntData]] on receiver `r`: `r` is an object that is no primitive
/// wrapper (a program object, a prototype, a builtin function; not a
/// builtin namespace: `Number.prototype` is itself a Number object, 21.1.3;
/// only `Family::Wrapper` objects carry such a slot, 21.1.1.1, 20.3.1.1,
/// 20.4.1, 21.2.1, 7.1.18). A marker or an unknown value may be one.
///
/// A `%TypedArray%.prototype` method (`what` `TypedArray`; a concrete
/// typed array prototype's own methods too) starts with ValidateTypedArray
/// or ValidateUint8Array (ECMA-262 23.2.4.4, 23.2.3): [[TypedArrayName]]
/// is missing from every object no typed array constructor made (a program
/// object or array, a function, a builtin function or namespace, a
/// prototype, a builtin object of a described kind that is no typed
/// array); a `TypedArray`/`Buffer` object, an undescribed (`Box`/`Opaque`
/// family) builtin object, a marker or an unknown value may have it. The
/// runtime's check: `typed_array_proto_thunks.rs` `ta_receiver_or_throw`.
/// Rule PRIMTHIS: every method of `Number.prototype`, `Boolean.prototype`,
/// `Symbol.prototype` and `BigInt.prototype` starts with thisNumberValue /
/// thisBooleanValue / thisSymbolValue / thisBigIntValue (ECMA-262 21.1.3,
/// 20.3.3, 20.4.3, 21.2.3; perry-runtime primitive_proto_thunks.rs
/// `number_receiver_or_throw` and its siblings), which reads the internal
/// slot of an object receiver (a wrapper, a subclass instance, a runtime
/// container of primitives that may be one) and throws a TypeError for any
/// other: no trap, getter or method of the receiver runs, and the receiver
/// is handed to no one. The call on an object receiver is then the method
/// on that primitive kind. `None`: another family, or the receiver ⊤.
pub(crate) fn primitive_this_prim(fam: Family, r: Tok) -> Option<u16> {
    if r == TOP {
        return None;
    }
    match fam {
        Family::Num => Some(prim::NUM),
        Family::Bool => Some(prim::BOOL),
        Family::Sym => Some(prim::SYMBOL),
        Family::BigInt => Some(prim::BIGINT),
        _ => None,
    }
}

pub(crate) fn no_this_value(m: &Model, fam: Family, what: Option<&str>, r: Tok) -> bool {
    // Rule COLLTHIS (`collection_this`): RequireInternalSlot of a
    // collection method.
    if fam == Family::Collection {
        return super::collection_this::no_collection_slot(m, r);
    }
    let typed = fam == Family::Opaque && what == Some("TypedArray");
    // `ArrayBuffer.prototype.{resize, slice, transfer, transferToFixedLength}`
    // and `SharedArrayBuffer.prototype.{grow, slice}` start with
    // RequireInternalSlot(this, [[ArrayBufferData]]) (or
    // [[ArrayBufferMaxByteLength]]) and IsSharedArrayBuffer, before any
    // argument coercion (ECMA-262 25.1.6.6 step 2, 25.1.6.7 steps 2-4,
    // 25.1.6.8-9 via ArrayBufferCopyAndDetach step 2, 25.2.5.3 step 2,
    // 25.2.5.6 steps 2-3; the runtime: typed_array.rs
    // `array_buffer_method`, `array_buffer_slice_thunk`,
    // `shared_array_buffer_slice_thunk`). Only AllocateArrayBuffer and
    // AllocateSharedArrayBuffer make the slot: the solver's
    // BObj{ArrayBuffer | SharedArrayBuffer} (an Opaque kind, kept open below).
    let buffer = fam == Family::Opaque && matches!(what, Some("ArrayBuffer" | "SharedArrayBuffer"));
    let slot = typed || buffer;
    if !(slot
        || matches!(
            fam,
            Family::Num | Family::Bool | Family::Sym | Family::BigInt
        ))
        || m.is_marker(r)
    {
        return false;
    }
    match &m.toks[r as usize] {
        // A builtin object of an undescribed kind (`primbox`) may be one. A
        // box its creator makes an ordinary object, an array or a
        // null-prototype object (`members::box_chain`: a `JSON.parse`
        // object, a descriptor, an own-keys array) is none: only
        // TypedArrayCreate makes an object with [[TypedArrayName]] (ECMA-262
        // 10.4.5), and a later prototype change adds no internal slot.
        TokKind::Obj(tm, _) => match &m.tmpls[*tm as usize].kind {
            // A view (a typed array, a Node `Buffer`: a Uint8Array, a
            // DataView) holds [[ViewedArrayBuffer]], never [[ArrayBufferData]]
            // or [[ArrayBufferMaxByteLength]] (ECMA-262 10.4.5, 23.2.5.1.1
            // AllocateTypedArray, 25.3.2.1): a buffer method on it throws.
            TmplKind::BObj {
                what: "TypedArray" | "Buffer" | "DataView",
                ..
            } if buffer => true,
            // A box whose creator makes an ordinary object, an array or a
            // null-prototype object (`members::box_chain` known: a
            // `JSON.parse` object, ECMA-262 25.5.1 / 10.1.12
            // OrdinaryObjectCreate, 10.4.2.2 ArrayCreate) has no
            // [[NumberData]], [[BooleanData]], [[SymbolData]] or
            // [[BigIntData]] either: only the wrapper constructors and
            // ToObject make those (21.1.1.1, 20.3.1.1, 20.4.1, 21.2.1,
            // 7.1.18), so thisNumberValue & co. throw a TypeError on it.
            TmplKind::BObj { what: w, .. } if !slot => match members::bobj_family(w) {
                Family::Box => members::box_chain(w) != members::BoxChain::Unknown,
                // A Map / Set / WeakMap / WeakSet, a builtin iterator, a
                // Promise, an Error and the runtime's ordinary records are
                // made by their own allocators (24.1.1.1, 24.2.2.1, 27.2.3.1,
                // 20.5.1.1 OrdinaryCreateFromConstructor with their own
                // slots; 7.4.14 CreateIterResultObject, 10.1.12
                // OrdinaryObjectCreate): none has [[NumberData]],
                // [[BooleanData]], [[SymbolData]] or [[BigIntData]]
                // (perry-runtime primitive_proto_thunks.rs
                // `number_receiver_or_throw` and its siblings: only the
                // boxed-primitive class id or the prototype itself passes).
                Family::Collection
                | Family::Iterator
                | Family::Promise
                | Family::Error
                | Family::Object => true,
                _ => false,
            },
            TmplKind::BObj { what: w, .. } => {
                slot && !matches!(*w, "TypedArray" | "Buffer")
                    && match members::bobj_family(w) {
                        Family::Opaque => false,
                        Family::Box => members::box_chain(w) != members::BoxChain::Unknown,
                        _ => true,
                    }
            }
            // An instance of a class whose chain may reach a built-in
            // constructor (`extends ArrayBuffer`, `extends Number`, an
            // `extends` value) was allocated by that constructor's
            // `super()` with its internal slots (ECMA-262 10.1.13
            // OrdinaryCreateFromConstructor in the base constructor): it may
            // carry the brand. Every other program object is ordinary.
            _ => !builtin_heritage(m, *tm),
        },
        TokKind::Proto(_) | TokKind::ObjectProto | TokKind::BuiltinFn(_) => true,
        // A function value (a function, a bound function, a class object)
        // is an ordinary function object or a bound function exotic object
        // (ECMA-262 10.2, 10.4.1): none has [[NumberData]], [[BooleanData]],
        // [[SymbolData]], [[BigIntData]], [[TypedArrayName]] or
        // [[ArrayBufferData]], so thisNumberValue & co. throw a TypeError
        // before any argument is used; the runtime agrees
        // (primitive_proto_thunks.rs `number_receiver_or_throw` 235-257: a
        // closure or class ref is no boxed Number and not Number.prototype).
        // A console `%s` / ToPrimitive lookup that finds such a native on a
        // class (three.core.js `error()`, rule CONSOLE-PCT) only throws.
        TokKind::Func(..) | TokKind::Bound(_) | TokKind::ClassObj(_) => true,
        // A built-in function object (a constructor such as `Object`, a
        // namespace method value) is made by CreateBuiltinFunction (ECMA-262
        // 10.3.4) with no [[NumberData]], [[BooleanData]], [[SymbolData]]
        // or [[BigIntData]]; a typed array or buffer slot only a non-function
        // namespace may stand for (`Number.prototype` is itself a Number
        // object, 21.1.3: no function).
        TokKind::Builtin(_) => slot || builtin_function(m, r),
        _ => false,
    }
}

/// Does template `tm` or a parent template it extends have a parent that is
/// no class of the program (a native parent, or an `extends` value), whose
/// constructor may allocate its instances?
pub(super) fn builtin_heritage(m: &Model, tm: TmplId) -> bool {
    let mut at = Some(tm);
    while let Some(t) = at {
        let k = &m.tmpls[t as usize];
        if k.native_parent.is_some() || k.parent_value.is_some() {
            return true;
        }
        at = k.parent.filter(|&p| p != t);
    }
    false
}
