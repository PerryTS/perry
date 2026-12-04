//! Rule PRIMBRAND: a `RegExp`, `Map`, `Set`, `WeakMap` or `WeakSet`
//! prototype member called with a primitive `this` (the member a value:
//! DOMPurify's `unapply(RegExp.prototype.test)` called on a string).

use crate::builtins::*;

/// Does every member of family `fam` (`what` its builtin kind) throw a
/// TypeError when `this` is a primitive, before it reads an argument or
/// calls anything?
///
/// - `%RegExp.prototype%` (ECMA-262 22.2.6): `exec` and Annex B `compile`
///   start with RequireInternalSlot(this, [[RegExpMatcher]]); `test`,
///   `toString`, `@@match`, `@@matchAll`, `@@replace`, `@@search`, `@@split`
///   and the `flags` getter with "If R is not an Object, throw a TypeError";
///   `source` and the flag getters (RegExpHasFlag) with the same step.
///   The runtime: regex/perex_dispatch.rs `require_object` (after
///   `exec_is_builtin`, which only a RegExp passes), regex_proto_thunks.rs
///   `regex_instance_or_throw` / `regex_receiver_or_throw`.
/// - `%Map.prototype%`, `%Set.prototype%`, `%WeakMap.prototype%`,
///   `%WeakSet.prototype%` (24.1.3, 24.2.4, 24.3.3, 24.4.3; rule COLLTHIS):
///   RequireInternalSlot(this, <its slot>), whose step 1 throws on a
///   non-Object (10.1.15). The runtime: collection_proto_thunks.rs
///   `map_receiver_or_throw` / `set_receiver_or_throw`, weakref
///   operations.rs `Receiver::Prototype`.
///
/// So a primitive `this` reaches no code and hands nothing on: no callee,
/// nothing escapes (as `thisNumberValue` & co. on a foreign primitive).
pub(crate) fn primitive_this_throws(fam: Family, what: Option<&str>) -> bool {
    fam == Family::Collection || (fam == Family::Opaque && what == Some("RegExp"))
}
