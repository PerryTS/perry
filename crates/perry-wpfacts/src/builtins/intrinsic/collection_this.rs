//! Rule COLLTHIS: a `Map`, `Set`, `WeakMap` or `WeakSet` prototype method
//! called with a receiver that has no internal slot of its kind.

use crate::builtins::*;

/// Is `r` a receiver on which a method of `%Map.prototype%`,
/// `%Set.prototype%`, `%WeakMap.prototype%` or `%WeakSet.prototype%` (a
/// receiver of another kind than `native_receiver` accepts) finds no
/// [[MapData]], [[SetData]], [[WeakMapData]] or [[WeakSetData]]?
///
/// Every such method starts with RequireInternalSlot(this, <its slot>)
/// (ECMA-262 24.1.3, 24.2.4, 24.3.3, 24.4.3; `size` and the iteration
/// methods check it first too), which throws a TypeError before any
/// argument is used: no trap, getter or method of the receiver runs, and
/// nothing is handed to other code. Only the four constructors make the
/// slots (24.1.1.1, 24.2.1.1, 24.3.1.1, 24.4.1.1, also through a
/// subclass's `super()`), and a later prototype change adds none. The
/// runtime's checks: collection_proto_thunks.rs `map_receiver_or_throw` /
/// `set_receiver_or_throw` (a subclass instance passes through its
/// backing), weakref/operations.rs `View::prove` under
/// `Receiver::Prototype`.
///
/// `false` (the receiver may carry the slot, or the model does not know):
/// ⊤, a marker, a Proxy, an instance of a class whose chain may reach a
/// built-in constructor, a builtin object of an undescribed kind, a realm
/// prototype object.
pub(crate) fn no_collection_slot(m: &Model, r: Tok) -> bool {
    if m.is_marker(r) {
        return false;
    }
    match &m.toks[r as usize] {
        TokKind::Obj(tm, _) => match &m.tmpls[*tm as usize].kind {
            // A Map, Set, WeakMap or WeakSet here is one of another kind
            // than the method's (`native_receiver` took its own): its slot
            // is not the one the method requires. An iterator, a Promise, an
            // Error, a runtime record, a primitive wrapper and a box whose
            // creator makes an ordinary object, an array or a null-prototype
            // object are made by their own allocators with none of the four.
            TmplKind::BObj { what: w, .. } => match members::bobj_family(w) {
                Family::Collection
                | Family::Iterator
                | Family::Promise
                | Family::Error
                | Family::Object
                | Family::Wrapper => true,
                Family::Box => members::box_chain(w) != members::BoxChain::Unknown,
                _ => false,
            },
            // A program object, an array, a literal: ordinary (ECMA-262
            // 10.1.12, 10.4.2.2) unless its class chain may reach a built-in
            // constructor whose `super()` allocates it.
            _ => !super::receivers::builtin_heritage(m, *tm),
        },
        // A class prototype and `Object.prototype` are ordinary objects; a
        // function, a bound function, a class object and a builtin function
        // object carry no collection slot (ECMA-262 10.2, 10.4.1, 10.3.4);
        // a module namespace object is exotic with none (10.4.6).
        TokKind::Proto(_)
        | TokKind::ObjectProto
        | TokKind::Func(..)
        | TokKind::Bound(_)
        | TokKind::ClassObj(_)
        | TokKind::BuiltinFn(_)
        | TokKind::ModNs(_) => true,
        // A builtin function object, or a realm namespace object the realm
        // describes as an ordinary object (`globalThis`, `Math`, `JSON`).
        TokKind::Builtin(ns) => builtin_function(m, r) || members::ns_ordinary_object(*ns),
        _ => false,
    }
}
