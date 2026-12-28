//! Rule NOT-ERROR: the false side of `x instanceof Error`, the right-hand
//! side the bare global name holding the intrinsic constructor
//! (`Cons::NotInstance`), never holds a value whose prototype chain reaches
//! `%Error.prototype%`.
//!
//! InstanceofOperator (ECMA-262 13.10.2) runs `GetMethod(Error,
//! @@hasInstance)`; with no program-installed one it finds
//! `%Function.prototype%[@@hasInstance]` (non-writable, non-configurable,
//! 20.2.3.6), which is OrdinaryHasInstance (7.3.22): true for every object
//! whose chain reaches `Error.prototype` (non-writable, non-configurable,
//! 20.5.2.3). The compiled program answers the same (perry-runtime
//! `instanceof/static_dispatch.rs`: a native Error by its brand, an object
//! by its recorded prototype or its class chain to `CLASS_ID_ERROR`). The
//! filter drops a value while
//! - it is a native Error (`native_error_tok`), or an instance of a program
//!   class whose static `extends` chain (`TmplInfo::parent`) ends at a
//!   built-in `Error` or NativeError (`native_parent`); an `extends`
//!   expression with no static class (`parent_value`) drops nothing;
//! - no code outside the program may hold it, no hard operation marks it
//!   and no [[Prototype]] write may reach it (`super_relink`: a
//!   `setPrototypeOf`, a `__proto__` store), it was made with the
//!   prototype of its own constructor (`birth_proto_kept`,
//!   `class_proto_kept`), and the same for each class
//!   prototype on that chain and a NativeError's prototype;
//! - `hook` (what `Error[@@hasInstance]` may find) holds no value but the
//!   intrinsic `%Function.prototype%[@@hasInstance]` (a program-installed
//!   hook is another value), and the `Error` constructor itself is not
//!   marked hard or relinked.
//!
//! Once one of them fails, `settle_not_error` passes the token (monotone:
//! a released token stays released).
//!
//! Rule NOT-INSTANCE: `x instanceof Array` and `x instanceof Date` false
//! the same way (`Cons::NotInstance` with `ns` `Array`, `Date`): the
//! intrinsic constructor's `prototype` is non-writable and
//! non-configurable (23.1.2.4, 21.4.3.3), and an Array (an `Arr` birth:
//! ArrayCreate, 10.4.2.2) or a Date (OrdinaryCreateFromConstructor with
//! `%Date.prototype%`, 21.4.2.1) has that object as its [[Prototype]] from
//! birth; so does an instance of a program class whose static `extends`
//! chain ends at the built-in `Array` (`Date`). The same conditions hold
//! them back: no outside code, hard operation or [[Prototype]] write on
//! the value or a class prototype of that chain, the intrinsic hook, the
//! constructor intact. `PERRY_FACTS_NOT_INSTANCE=0` turns the `Array` and
//! `Date` forms off (`gen::narrow`).
//!
//! Rule HARD-KEEPS-CHAIN: for a native birth (an Array, a Date, a native
//! Error) only a [[Prototype]] write or outside code counts; a delete, a
//! definition or a freeze on it leaves its chain (`not_instance_drops`).
//! `PERRY_FACTS_HARD_KEEPS_CHAIN=0` turns it off.
use crate::model::*;

/// The constructors whose `prototype` has `%Error.prototype%` on its
/// chain: `Error` and the NativeErrors (20.5.5, 20.5.6), `AggregateError`
/// (20.5.7).
const ERROR_CTORS: &[&str] = &[
    "Error",
    "EvalError",
    "RangeError",
    "ReferenceError",
    "SyntaxError",
    "TypeError",
    "URIError",
    "AggregateError",
];

/// The realm declaration name of `%Function.prototype%[@@hasInstance]`
/// (perry-runtime `object/global_this/typed_array.rs`, its `#[realm]`
/// export).
const FUNCTION_HAS_INSTANCE: &str = "Function.prototype[\"@@hasInstance\"]";

/// `PERRY_FACTS_HARD_KEEPS_CHAIN=0`: rule HARD-KEEPS-CHAIN off (a HARD
/// mark of any kind keeps a native Array, Date or Error on the false side).
fn hard_keeps_chain_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_HARD_KEEPS_CHAIN").as_deref() != Ok("0"))
}

impl Model {
    /// No outside code, hard operation or [[Prototype]] write reaches `t`.
    fn not_error_intact(&self, t: Tok) -> bool {
        !self.is_escaped(t) && !self.hard.contains_key(&t) && !self.super_relink.contains(&t)
    }

    /// Is the [[Prototype]] of class instance `t` its class's prototype
    /// object (`Reflect.construct` with a Proxy new target gives another)?
    fn class_proto_kept(&self, t: Tok) -> bool {
        let TokKind::Obj(tm, _) = self.toks[t as usize] else {
            return false;
        };
        let own = TokKind::Proto(self.constructor_origin(tm));
        self.birth_proto_sabotage
            || self.proto_node.get(&t).is_none_or(|&n| {
                let nd = &self.nodes[n as usize];
                !nd.dropped()
                    && nd.prim == 0
                    && nd
                        .pts
                        .to_sorted()
                        .into_iter()
                        .all(|p| self.toks[p as usize] == own)
            })
    }

    /// The intrinsic `%Function.prototype%[@@hasInstance]` (20.2.3.6), what
    /// `GetMethod(Error, @@hasInstance)` finds when no program installed
    /// one: OrdinaryHasInstance. It is non-writable and non-configurable,
    /// so the slot holds the realm's own method.
    fn is_function_has_instance(&self, t: Tok) -> bool {
        matches!(
            self.toks[t as usize],
            TokKind::BuiltinFn(Native::Member {
                identity: FUNCTION_HAS_INSTANCE,
                holder: None,
            })
        )
    }

    /// Is `t` a native object of constructor `ns`'s family, born with a
    /// chain that reaches `%ns.prototype%`: a native Error, an Array birth,
    /// a Date.
    fn native_instance_tok(&self, t: Tok, ns: BuiltinNs) -> bool {
        match ns {
            BuiltinNs::Error => self.native_error_tok(t),
            BuiltinNs::Array => matches!(self.toks[t as usize], TokKind::Obj(tm, _)
                if matches!(self.tmpls[tm as usize].kind, TmplKind::Arr { .. })),
            BuiltinNs::Date => matches!(self.toks[t as usize], TokKind::Obj(tm, _)
                if matches!(self.tmpls[tm as usize].kind, TmplKind::BObj { what: "Date", .. })),
            _ => false,
        }
    }

    /// Does the false side of `instanceof ns` (`Error`, `Array`, `Date`)
    /// never see `t` now?
    pub(crate) fn not_instance_drops(&mut self, t: Tok, ns: BuiltinNs, hook: NodeId) -> bool {
        if t == TOP || self.is_marker(t) {
            return false;
        }
        // Rule HARD-KEEPS-CHAIN: a native birth's chain is changed only by
        // [[SetPrototypeOf]] (`super_relink`: `setPrototypeOf`, a
        // `__proto__` store) or by code outside the program (`is_escaped`).
        // No other HARD kind reaches it: a delete (OrdinaryDelete, 10.1.10),
        // a definition (10.1.6) and an integrity level (7.3.15) touch own
        // keys only, and E10, E11, E21 mark class and function instances,
        // never an Array, Date or native Error birth. `hard` keeps one kind
        // per token, so the test is "no [[SetPrototypeOf]]", not the kind.
        let native = self.native_instance_tok(t, ns);
        let intact = if native && hard_keeps_chain_on() {
            !self.is_escaped(t) && !self.super_relink.contains(&t)
        } else {
            self.not_error_intact(t)
        };
        // The constructor may have made `t` with the prototype of another
        // new target. It can arrive after `t` was dropped: `settle_not_error`
        // asks again for every held token.
        let born = if native {
            self.birth_proto_kept(t)
        } else {
            self.class_proto_kept(t)
        };
        if !intact || !born {
            return false;
        }
        if !self.nodes[hook as usize]
            .pts
            .to_sorted()
            .iter()
            .all(|&h| self.is_function_has_instance(h))
        {
            return false;
        }
        let ctor = self.tok(TokKind::Builtin(ns));
        if self.hard.contains_key(&ctor) || self.super_relink.contains(&ctor) {
            return false;
        }
        if native {
            return true;
        }
        let TokKind::Obj(tm, _) = self.toks[t as usize] else {
            return false;
        };
        if !matches!(self.tmpls[tm as usize].kind, TmplKind::Class { .. }) {
            return false;
        }
        // The chain the instance is born with (`proto_node`): its class's
        // prototype, then each `extends` parent's.
        let mut q = self.constructor_origin(tm);
        // A chain longer than any the program declares is no proof.
        for _ in 0..self.tmpls.len() {
            // A prototype no value holds yet has no token, nor any mark.
            let p = self.tok_index.get(&TokKind::Proto(q)).copied();
            if p.is_some_and(|p| !self.not_error_intact(p)) {
                return false;
            }
            let info = &self.tmpls[q as usize];
            match (info.parent, info.native_parent.clone()) {
                (Some(parent), _) => q = self.constructor_origin(parent),
                (None, Some((module, name))) => {
                    if module != "builtin" {
                        return false;
                    }
                    if ns != BuiltinNs::Error {
                        // `extends Array` (`Date`): the class chain ends at
                        // the intrinsic `prototype` itself.
                        return name == format!("{ns:?}");
                    }
                    if !ERROR_CTORS.contains(&name.as_str()) {
                        return false;
                    }
                    if name == "Error" {
                        return true;
                    }
                    let np = crate::builtins::native_proto(self, &name);
                    return self.not_error_intact(np);
                }
                (None, None) => return false,
            }
        }
        false
    }

    /// Once the worklist is empty: pass every held token that no longer
    /// qualifies (`not_error_drops`).
    pub(crate) fn settle_not_error(&mut self) -> bool {
        if self.not_instance_held.is_empty() {
            return false;
        }
        let held = std::mem::take(&mut self.not_instance_held);
        let mut kept = Vec::with_capacity(held.len());
        for (t, ns, hook, dst) in held {
            if self.not_instance_drops(t, ns, hook) {
                kept.push((t, ns, hook, dst));
            } else {
                self.add_tok(dst, t);
            }
        }
        self.not_instance_held = kept;
        !self.wl.is_empty()
    }
}
