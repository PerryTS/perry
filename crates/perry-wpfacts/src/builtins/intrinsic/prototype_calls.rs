//! Prototype calls: native prototype methods called on primitives and
//! objects, and undescribed member loads.

use crate::builtins::*;

/// The primitive kinds whose ToObject wrapper an `Array.prototype` method
/// called with that primitive as `this` runs on (`method_on_prim`).
pub(crate) const ARRAY_BOXED_PRIMS: u16 =
    prim::STR | prim::NUM | prim::BOOL | prim::SYMBOL | prim::BIGINT;

/// The `Object.prototype` methods whose steps convert `this` with
/// ToObject (ECMA-262 20.1.3.2-4, 20.1.3.6-7, B.2.2.2-5): every function
/// member but `toLocaleString` (20.1.3.5, Invoke(this, "toString") on the
/// value itself).
pub(crate) fn object_proto_method_to_object(name: &str) -> bool {
    matches!(
        name,
        "hasOwnProperty"
            | "isPrototypeOf"
            | "propertyIsEnumerable"
            | "toString"
            | "valueOf"
            | "__defineGetter__"
            | "__defineSetter__"
            | "__lookupGetter__"
            | "__lookupSetter__"
    )
}

/// A `fam` (`Array` or `Object`) prototype method `key` called with `this` a
/// primitive of kind `k` (one of `ARRAY_BOXED_PRIMS`) whose first use of
/// `this` is ToObject (7.1.18): it runs on a new wrapper object of `k`
/// (22.1.1.1 String exotic objects, 21.1.1.1, 20.3.1.1, 20.4.1, 21.2.1),
/// born at the call, as on any object of that family's model.
pub(crate) fn method_on_prim(m: &mut Model, fam: Family, k: u16, key: Atom, call: CallId) {
    let what = match k {
        prim::STR => "BoxedString",
        prim::NUM => "BoxedNumber",
        prim::SYMBOL => "BoxedSymbol",
        prim::BIGINT => "BoxedBigInt",
        _ => "BoxedBoolean",
    };
    let w = site_tmpl(m, call, what);
    if k == prim::STR {
        let chars = m.num_fields(w);
        m.add_prim(chars, prim::STR);
    }
    native_prototype_call(m, fam, w, key, call);
}

/// Invoke the prototype member's model, rather than redispatching a
/// callable namespace receiver as a static namespace call.
pub(crate) fn native_prototype_call(m: &mut Model, fam: Family, r: Tok, key: Atom, call: CallId) {
    let prev = m.cur_this.replace(r);
    match fam {
        Family::Function => {
            let name = m.atoms[key as usize].clone();
            function_method(m, r, Some(&name), call);
        }
        Family::Object => {
            let proto = m.tok(TokKind::ObjectProto);
            proto_method(m, proto, r, Key::Named(key), call);
        }
        // The method itself, whatever chain the receiver has.
        Family::Array => {
            let name = m.atoms[key as usize].clone();
            array_method_on(m, r, &name, call);
        }
        Family::Error if m.atoms[key as usize] == "toString" => error_to_string(m, r, call),
        _ => own_method_inner(m, r, Key::Named(key), call),
    }
    m.cur_this = prev;
}

/// ECMA-262 20.5.3.4 `Error.prototype.toString` on object `r`:
/// `Get(O, "name")` and `Get(O, "message")` (a getter there runs with
/// `this` = `r`), each ToString'd unless undefined (ToPrimitive, hint
/// string: the value's own `@@toPrimitive`/`toString`/`valueOf` run); the
/// result is a string. Nothing else is called, nothing is kept.
pub(crate) fn error_to_string(m: &mut Model, r: Tok, call: CallId) {
    let reason = m.reason("ToString of an Error.prototype.toString operand");
    let recv = m.node_l("error-tostring-recv");
    for k in ["name", "message"] {
        let key = Key::Named(m.atom(k));
        let dst = m.node_l("error-tostring-read");
        m.cons(
            recv,
            Cons::Load {
                key,
                dst,
                region: m.thrown,
            },
        );
        m.cons(
            dst,
            Cons::Implicit {
                reason,
                proto: Protocol::ToPrimitive,
                region: m.thrown,
            },
        );
    }
    m.add_tok(recv, r);
    ret_prim(m, call, prim::STR);
}

/// The primitive kinds whose chain is family `fam`'s (`prim_families`).
pub(crate) fn native_prims(fam: Family) -> u16 {
    match fam {
        Family::Str => prim::STR,
        Family::Num => prim::NUM,
        Family::Bool => prim::BOOL,
        Family::Sym => prim::SYMBOL,
        Family::BigInt => prim::BIGINT,
        _ => 0,
    }
}

/// The opaque member: what a key a store into ⊤ (or unmodeled code) may
/// have written onto a builtin prototype holds: any value (⊤) and any
/// primitive. No builtin function value beside ⊤: ⊤ already stands for any
/// builtin function.
pub(in crate::builtins) fn opaque_member(m: &mut Model, dst: NodeId) {
    m.add_top(dst, |_| {
        "member of a builtin prototype written through ⊤".into()
    });
    m.add_prim(dst, prim::ALL);
}

/// A member of an intrinsic the model does not describe (a typed array's,
/// a `Date`'s): a builtin function value or any primitive. Unless written
/// (`opaque_member`), it is no value of the program.
#[track_caller]
pub(in crate::builtins) fn undescribed_member(m: &mut Model, dst: NodeId) {
    let bf = builtin_fn(m, "undescribed member");
    m.add_tok_arm(dst, bf, "undescribed_member");
    m.add_prim(dst, prim::ALL);
}

/// A read on `ObjectProto` itself, not through a chain: the methods of
/// `Object.prototype` no builtin prototype overrides (`ProtoOwn`).
pub fn intrinsic_proto_own(m: &mut Model, key: Key, dst: NodeId) {
    if m.is_constructor_key(key) {
        return;
    }
    // A method no builtin prototype overrides is `Object.prototype`'s on
    // every one of them; replaced (DECISIONS 234's writes), it is the
    // opaque member.
    if let Key::Named(a) = key {
        if let Some(own) = crate::model::ProtoOwn::of_name(&m.atoms[a as usize]) {
            let f = m.tok(TokKind::Builtin(BuiltinNs::ObjectProtoOwn(own)));
            m.add_tok(dst, f);
            if !intrinsic_miss(m, a, NativeMiss::Load(dst)) {
                opaque_member(m, dst);
            }
            return;
        }
    }
    // Rule OPROTO: `ObjectProto` is %Object.prototype% only, whose
    // declared own keys `tok_load` reads; every other prototype is a token
    // of its own with its own (realm or opaque) read.
}
