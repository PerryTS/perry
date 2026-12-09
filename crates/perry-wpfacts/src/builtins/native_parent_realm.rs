//! A method looked up on the native prototype of a parent class the model
//! has no summary for (`class R extends WeakRef`: the subclass prototype's
//! [[Prototype]] is `%WeakRef.prototype%`, `TokKind::NativeProto`).
use super::*;

/// `name` called on `origin` past native prototype `np` of constructor
/// `native`. When the realm declares every link of `native.prototype`'s
/// chain (`members::realm_born`), that prototype is the one object a
/// declaration's `fresh(native.prototype)` is born with, so the lookup is
/// the realm-born object's (`realm_born_method`): a method a link below
/// `Object.prototype` owns runs its declared effects on the receiver
/// (`WeakRef.prototype.deref` reads the instance's `[[target]]`), a key no
/// link declares is absent (the subclass's own method, found before this
/// prototype, is the callee). A key found on `Object.prototype`, one the
/// program or unknown code may have written onto `np`, and any other
/// native prototype stay the unknown method they were.
pub(super) fn method(m: &mut Model, np: Tok, native: &str, origin: Tok, name: &str, call: CallId) {
    let why = format!("argument of native {native}.{name}");
    let a = m.atom(name);
    let born = members::realm_born(&format!("{native}.prototype")).filter(|b| {
        !matches!(members::realm_chain_find(b, name),
            members::RealmFind::Own(_, holder) if holder.name == "Object.prototype")
    });
    match born {
        Some(born) if !native_written(m, np, a) => {
            m.native_missing
                .push((np, a, NativeMiss::Call(origin, call)));
            realm_born_method(m, origin, born, name, call, &why)
        }
        _ => unknown_method(m, call, &why),
    }
}
