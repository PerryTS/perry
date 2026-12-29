//! Locked chains: the intrinsic prototype chains whose members no store can
//! change, read from the realm image.

use crate::builtins::*;
use perry_abi::lock::LockHolder;

/// DEC 250: is the read of key `a` on a chain that passes `Object.prototype`
/// only final (`members::locked_read` of a plain object, on
/// `members::store_admitted`)? Then no store onto `Object.prototype`, the
/// program's or one through ⊤, writes it (the runtime refuses the store).
pub(crate) fn object_chain_locked(m: &Model, a: Atom) -> bool {
    members::locked_read(Family::Object, None, &m.atoms[a as usize])
}

/// R9BIRTH4: neither %Function.prototype% nor %Object.prototype% (a class
/// constructor's chain end) describes `name`.
pub(crate) fn function_chain_lacks(name: &str) -> bool {
    members::member(members::Family::Function, name).is_none()
}

/// `Object.prototype`'s intrinsic description (`members`) lacks `name`
/// (`derive::absent_key`): `constructor`, `toString`, `__proto__` and the
/// other members are not absent.
pub(crate) fn object_proto_lacks(name: &str) -> bool {
    members::member(members::Family::Object, name).is_none()
}

/// Is a builtin object of kind `what` born with a null [[Prototype]] (a
/// match's `groups`, a null-prototype realm record)?
pub(crate) fn born_without_proto(what: &str) -> bool {
    members::bobj_family(what) == Family::Box && members::box_chain(what) == members::BoxChain::Null
}

/// OHOP: `%Object.prototype%`'s intrinsic description holds `name` as a
/// method (`hasOwnProperty`, `toString`, ...; `constructor` and the
/// `__proto__` accessor are none): `derive::object_proto_member`.
pub(crate) fn object_proto_method(name: &str) -> bool {
    members::object_proto_methods().any(|k| k == name)
}

/// `%Array.prototype%`'s intrinsic description lacks `name`, and so does
/// `%Object.prototype%`'s, which follows it on an array's chain
/// (`derive::array_absent`).
pub(crate) fn family_chain_lacks(fam: NativeFamily, name: &str) -> bool {
    let f = match fam {
        NativeFamily::Array => members::Family::Array,
        NativeFamily::Str => members::Family::Str,
        NativeFamily::Num => members::Family::Num,
        NativeFamily::Bool => members::Family::Bool,
        NativeFamily::BigInt => members::Family::BigInt,
        _ => return false,
    };
    members::member(f, name).is_none()
}

/// The native prototypes a lookup that passes the own prototype of builtin
/// kind `holder` passes before `Object.prototype`, each under its own
/// identity: `holder` itself, then every [[Prototype]] the realm declares
/// past it (a Buffer's: `Uint8Array.prototype`, `%TypedArray%.prototype`;
/// OrdinaryGet, ECMA-262 10.1.8.1, walks them all). A program store onto
/// any of them is a write this lookup sees, with or without the realm held.
pub(crate) fn native_chain(holder: &str) -> Vec<String> {
    // Each prototype under its constructor's name (`realm_proto_value`).
    let mut out = vec![
        holder
            .strip_suffix(".prototype")
            .unwrap_or(holder)
            .to_string(),
    ];
    let own = native_chain_start(holder);
    let mut at = own.and_then(|e| e.proto).and_then(members::realm_entry);
    while let Some(e) = at {
        if e.name == "Object.prototype" {
            break;
        }
        let name = e.name.strip_suffix(".prototype").unwrap_or(e.name);
        if !out.iter().any(|n| n == name) {
            out.push(name.to_string());
        }
        at = e.proto.and_then(members::realm_entry);
    }
    out
}

pub(in crate::builtins) fn native_chain_start(
    holder: &str,
) -> Option<&'static perry_hir::realm_manifest::RealmEntry> {
    loads::view_chain(Some(holder)).or_else(|| match holder.ends_with(".prototype") {
        true => members::realm_entry(holder),
        // An exact prototype name such as `process.stdio.<prototype>` first.
        false => members::realm_entry(holder)
            .filter(|e| e.kind == perry_hir::realm_manifest::RealmKind::Prototype)
            .or_else(|| members::realm_entry(&format!("{holder}.prototype"))),
    })
}

/// The own prototype a lookup on builtin receiver `t` passes before
/// `Object.prototype`, by its kind: a builtin object's (`BObj::what`), an
/// array's `Array.prototype`.
pub(crate) fn chain_holder(m: &Model, t: Tok) -> Option<&'static str> {
    if array_chain(m, t) {
        return Some(NativeFamily::Array.chain_holder());
    }
    match &m.toks[t as usize] {
        TokKind::Obj(tm, _) => match &m.tmpls[*tm as usize].kind {
            TmplKind::BObj { what, .. } => Some(*what),
            _ => None,
        },
        _ => None,
    }
}

/// DEC 250: is the read of key `a` on the own prototype of builtin kind
/// `what` final (the lock refuses every store that changes it)? Its image
/// members on a sealed prototype (`image_locked_prototype`), its family's
/// locked chain (`members::locked_read`); anything else is not.
pub(crate) fn proto_read_final(m: &Model, what: &str, a: Atom) -> bool {
    let name = &m.atoms[a as usize];
    if let Some(holder) = members::image_locked_prototype(what) {
        return image_member(m, holder, name);
    }
    members::locked_read(members::bobj_family(what), Some(what), name)
}

/// DEC 250: is the read of named key `a` on the intrinsic chain of builtin
/// receiver `t` final (`members::locked_read` of its family)? A native
/// prototype (a native class a program class extends) is not: past it the
/// collapsed token may stand for an add-open prototype (`%TypedArray%`,
/// `Error.prototype`), not `Object.prototype`.
pub(crate) fn locked_chain_read(m: &Model, t: Tok, a: Atom) -> bool {
    // A bound value's chain is its root target's (`bound_root`); its own
    // keys (`name`, `length`, what the program stored) are the caller's.
    if let TokKind::Bound(b) = m.toks[t as usize] {
        return locked_chain_read(m, m.bound_root[b as usize], a);
    }
    if matches!(m.toks[t as usize], TokKind::NativeProto(..)) {
        return false;
    }
    if let TokKind::Builtin(ns) = m.toks[t as usize] {
        let description = members::ns_statics(ns);
        // A concrete Function.prototype -> Object.prototype chain passes
        // only locked prototypes. A constructor on the chain is mutable;
        // an undescribed chain supplies no final read. Unknown own statics
        // do not change the described prototype chain.
        return matches!(
            description.prototype,
            members::NsProto::Function | members::NsProto::Object
        ) && members::locked_read(Family::Object, None, &m.atoms[a as usize]);
    }
    // A generator object (its step closure): past its own keys and its
    // function's `prototype` (program objects, read through their fields)
    // the chain reaches `%GeneratorPrototype%` / `%AsyncGeneratorPrototype%`,
    // whose declared image members are locked (DEC 250; `constructor`
    // exempt). Every other key may be added there: not final.
    if let TokKind::Func(f, _) = m.toks[t as usize] {
        let fi = &m.funcs[f as usize];
        if fi.gen_step() {
            let holder = if fi.gen_async {
                ("%AsyncGeneratorPrototype%", LockHolder::AsyncGenerator)
            } else {
                ("%GeneratorPrototype%", LockHolder::Generator)
            };
            return image_member(m, holder, &m.atoms[a as usize]);
        }
    }
    // Rule HI: `@@hasInstance` on a class object, whatever its `extends`.
    // The lookup passes the class's own keys and those of its parents
    // (program tokens or ⊤: the chain walk reads them, and a `setPrototypeOf`
    // or `__proto__` store is a parent there), then ends at
    // `%Function.prototype%`: a superclass is a constructor or null (ECMA-262
    // 15.7.14), and every constructor's chain ends there unless a program
    // set its [[Prototype]]. There `@@hasInstance` is non-writable and
    // non-configurable (20.2.3.6), an image member the runtime refuses to
    // replace (DEC 250); a plain store of the key on the class or a parent
    // fails against it (10.1.9.2 step 2.a), so only a define installs one,
    // as an own key the walk reads. The intrinsic end is final.
    if matches!(m.toks[t as usize], TokKind::ClassObj(_))
        && m.atoms[a as usize] == crate::model::WK_HAS_INSTANCE
    {
        return true;
    }
    let what = match &m.toks[t as usize] {
        TokKind::Obj(tm, _) => match &m.tmpls[*tm as usize].kind {
            TmplKind::BObj { what, .. } => Some(*what),
            _ => None,
        },
        TokKind::ClassObj(_) => Some(members::FN_PROTO_ONLY),
        // A function the prototype-kind predicate says is born with
        // `%Function.prototype%`; not a generator's step closure, which
        // stands for the generator object (`FuncInfo::gen_step`).
        TokKind::Func(f, _) => born_with_function_proto(m, *f).then_some(members::FN_PROTO_ONLY),
        _ => None,
    };
    // A Map or Set iterator, a RegExp, a Date: past its own keys the chain
    // reaches `%MapIteratorPrototype%` / `%SetIteratorPrototype%` /
    // `RegExp.prototype` / `Date.prototype`, whose declared image members
    // are locked (DEC 250), and so is the absence of `return` on an iterator's
    // (`LockHolder::close_locked`); every other key may be added there: not
    // final.
    if let Some(holder) = what.and_then(members::image_locked_prototype) {
        return image_member(m, holder, &m.atoms[a as usize]);
    }
    lock_family(m, t).is_some_and(|f| members::locked_read(f, what, &m.atoms[a as usize]))
}

/// The read of named key `a` on builtin receiver `t` is final
/// (`locked_chain_read`) and its intrinsic chain defines `a`: a locked
/// native member is found, never the chain end's `undefined`
/// (`Promise.prototype.then` on a promise).
pub(crate) fn locked_chain_defines(m: &Model, t: Tok, a: Atom) -> bool {
    if let TokKind::Bound(b) = m.toks[t as usize] {
        return locked_chain_defines(m, m.bound_root[b as usize], a);
    }
    if !locked_chain_read(m, t, a) {
        return false;
    }
    // A RegExp, a Date, a Map/Set/String iterator: the locked prototype
    // (`members::image_locked_prototype`) defines `a` when its declaration
    // holds it (a locked absent key is final too, and defines nothing).
    if let TokKind::Obj(tm, _) = m.toks[t as usize]
        && let TmplKind::BObj { what, .. } = m.tmpls[tm as usize].kind
        && let Some((holder, _)) = members::image_locked_prototype(what)
    {
        return m.declarations.named(holder, m).is_some_and(|h| {
            m.declarations
                .property(h, &m.atoms[a as usize], m)
                .is_some()
        });
    }
    lock_family(m, t).is_some_and(|f| members::member(f, &m.atoms[a as usize]).is_some())
}

/// Is a read of `name` on the declared intrinsic prototype `holder` final?
/// `holder` is its realm-table name (`%GeneratorPrototype%`,
/// `%MapIteratorPrototype%` …, the same declaration the runtime seals) and
/// its lock holder; the lock's one decision (`perry_abi::lock::final_on`)
/// classes the key ([`lock_key`]): `constructor` and a member its row declares
/// replaceable stay writable, any other image member is locked, an absent key
/// may be added (`return` not on every one: `LockHolder::close_locked`).
fn image_member(m: &Model, (holder, lock): (&str, LockHolder), name: &str) -> bool {
    let image = m
        .declarations
        .named(holder, m)
        .is_some_and(|h| m.declarations.property(h, name, m).is_some());
    perry_abi::lock::final_on(lock, lock_key(lock, holder, name, image))
}

/// The lock's class of key `name` of the declared intrinsic prototype `holder`
/// (`image`: the realm declares the member), as the runtime that builds the
/// prototype from the same realm rows treats it.
pub(crate) fn lock_key(
    lock: LockHolder,
    holder: &str,
    name: &str,
    image: bool,
) -> perry_abi::lock::LockKey {
    use perry_abi::lock::{LockKey, read_by_close, read_by_protocol};
    match image {
        _ if name == "constructor" => LockKey::Constructor,
        true if members::replaceable(holder, name)
            || (matches!(lock, LockHolder::Runtime(_)) && read_by_protocol(name)) =>
        {
            LockKey::Replaceable
        }
        true => LockKey::Image,
        false if read_by_close(name) => LockKey::Close,
        false => LockKey::Absent,
    }
}

/// The family whose intrinsic chain the lock sees on `t`: `seed_family`'s,
/// and for an instance of a parentless class (an object literal's shape
/// class included) `Object`: past its class prototype the chain is
/// `Object.prototype`, as for that prototype itself (`TokKind::Proto`).
/// A class object whose `extends` chain is program classes, down to a root
/// `seed_family` gives `Function`, has `Function` too: its chain is those
/// class objects, read through their own keys, then the root's.
fn lock_family(m: &Model, t: Tok) -> Option<Family> {
    match &m.toks[t as usize] {
        TokKind::ClassObj(c) => program_class_chain(m, *c).then_some(Family::Function),
        TokKind::Obj(tm, _) => match &m.tmpls[*tm as usize] {
            tm if matches!(tm.kind, TmplKind::Class { .. }) => {
                (tm.parent.is_none() && tm.native_parent.is_none() && tm.parent_value.is_none())
                    .then_some(Family::Object)
            }
            _ => seed_family(m, t),
        },
        _ => seed_family(m, t),
    }
}

/// Is every link of class `c`'s `extends` chain a program class, down to a
/// root that `seed_family` gives `Function`: one that extends nothing or a
/// native constructor (`Error` ...), whose own chain the lookup reads as it
/// does for that root alone? A value parent (`parent_value`) ends the chain
/// in values the lock does not see.
fn program_class_chain(m: &Model, mut c: TmplId) -> bool {
    loop {
        let tp = &m.tmpls[c as usize];
        if tp.parent_value.is_some() {
            return false;
        }
        match tp.parent {
            Some(p) if p != c => c = p,
            Some(_) => return false,
            None => return true,
        }
    }
}

/// DEC 250 (Q2): no program write defines named key `name` on
/// `Object.prototype` (`members::locked_read` of the Object family: an add
/// there is refused, a member is locked, `constructor` is exempt).
pub(crate) fn object_final_read(name: &str) -> bool {
    members::locked_read(Family::Object, None, name)
}

/// DEC 250: is a read of key `a` on every value of native family `fam`
/// (`derive`'s NativeMember receivers) final?
pub(crate) fn native_locked(m: &Model, fam: NativeFamily, a: Atom) -> bool {
    let name = m.atoms[a as usize].as_str();
    match fam {
        NativeFamily::Str => members::locked_read(Family::Str, None, name),
        NativeFamily::Array => members::locked_read(Family::Array, None, name),
        NativeFamily::Collection(w) => members::locked_read(Family::Collection, Some(w), name),
        // `RegExp.prototype` is sealed (DEC 250) and takes adds: an image
        // member is final, an absent key is not (`locked_chain_read`'s
        // predicate for a RegExp object).
        NativeFamily::RegExp => members::image_locked_prototype("RegExp")
            .is_some_and(|holder| image_member(m, holder, name)),
        // `Buffer.prototype` is a host prototype the program may write: its
        // writes are obligation 4's (`derive::builtin_protos_unwritten`).
        NativeFamily::Buffer => false,
        NativeFamily::Num => members::locked_read(Family::Num, None, name),
        NativeFamily::Promise => members::locked_read(Family::Promise, None, name),
        NativeFamily::Bool => members::locked_read(Family::Bool, None, name),
        NativeFamily::BigInt => members::locked_read(Family::BigInt, None, name),
        // `%TypedArray%.prototype` is no locked prototype: its writes are
        // obligation 4's (`derive::builtin_protos_unwritten`).
        NativeFamily::TypedArray => false,
        // `%DataView.prototype%` is no locked prototype either.
        NativeFamily::DataView => false,
        // A host prototype the program may write: obligation 4's.
        NativeFamily::Declared(_) => false,
    }
}

/// Is `name` a WebIDL attribute of `URL.prototype`: a String key the realm
/// declares own there as an accessor with a getter (`href`, `origin`, ...,
/// `searchParams`, `hash`)? The reads codegen lowers to the getter's body
/// (`derive::native_calls::url_getter_reads_of`).
pub(crate) fn url_attribute(name: &str) -> bool {
    members::realm_entry("URL.prototype").is_some_and(|e| {
        e.own.iter().any(|o| {
            !o.symbol
                && o.key == name
                && matches!(
                    o.value,
                    perry_hir::realm_manifest::RealmOwnValue::Accessor { get: Some(_), .. }
                )
        })
    })
}
