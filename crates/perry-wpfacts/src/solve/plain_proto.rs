//! Rule PROTO-EQ: past `Object.getPrototypeOf(x) === Object.prototype`
//! (`Cons::PlainProto`), `x` holds no value whose [[Prototype]] is surely
//! another object, or null.
//!
//! `Object.getPrototypeOf(x)` and `Reflect.getPrototypeOf(x)` answer
//! `x.[[GetPrototypeOf]]()` (ECMA-262 20.1.2.12, 28.1.7; 10.1.1 for an
//! ordinary object), and two objects are equal only when they are one object
//! (7.2.14, 7.2.15). `Object.prototype` is non-writable and non-configurable
//! (20.1.2.21). The filter drops a value while
//! - every value of its prototype node (`proto_node`: the prototype it was
//!   born with, and each one it was given) is known to be null or an object
//!   that is not `%Object.prototype%` (`is_other_object`): the `prototype`
//!   object a class or function was created with, an intrinsic prototype the
//!   realm declares, or any other object of the program. A prototype token
//!   that stands in for one (`ObjectProto`, the prototype token of an object
//!   layout, a native prototype the realm does not declare) proves nothing,
//!   so the value stays;
//! - no [[Prototype]] write reaches it (`super_relink`: `setPrototypeOf`, a
//!   `__proto__` store) and no code outside the program holds it;
//! - `getPrototypeOf` of the namespace is the realm's function
//!   (`derive::callee::namespace_member_written`, the test a call of it as
//!   the intrinsic takes): the generic arm of a replaced one answers anything.
//!
//! ⊤ (a `structuredClone` result, a value of another realm) and a Proxy
//! (10.5.1: its trap answers) stay. Once a condition fails,
//! `settle_plain_proto` passes the token (a passed token stays passed).
use crate::model::*;

impl Model {
    pub(crate) fn plain_proto_off(&self, condition: &str) -> bool {
        self.plain_proto_sabotage.as_deref() == Some(condition)
    }

    /// Does the program's `ns.getPrototypeOf` still name the realm's function?
    pub(crate) fn reads_own_prototype_of(&self, ns: BuiltinNs) -> bool {
        self.plain_proto_off("member")
            || crate::derive::callee::namespace_member_written(self, ns, "getPrototypeOf").is_none()
    }

    /// Is the [[Prototype]] of `t` surely not `%Object.prototype%` now?
    pub(crate) fn plain_proto_drops(&mut self, t: Tok) -> bool {
        // `made`: an object of a program constructor, whose prototype node
        // has the constructor's `prototype` alone unless another new target
        // made it.
        let made = match self.toks[t as usize] {
            TokKind::Func(..) | TokKind::BuiltinFn(_) | TokKind::ClassObj(_) => false,
            TokKind::Obj(tm, _) => match self.tmpls[tm as usize].kind {
                // A literal's layout (`is_other_object` says the same of it).
                TmplKind::Class {
                    literal_shape: true,
                    ..
                } => return false,
                TmplKind::Class { .. } | TmplKind::FnInst { .. } => true,
                _ => false,
            },
            _ => return false,
        };
        // The optimistic JSON-key rule leaves [[Prototype]] writes out of
        // `super_relink`.
        if self.optimistic_json_key
            || self.super_relink.contains(&t) && !self.plain_proto_off("relink")
            || self.is_escaped(t) && !self.plain_proto_off("escape")
            || made && self.hard.contains_key(&t) && !self.plain_proto_off("relink")
        {
            return false;
        }
        let n = self.proto_node(t);
        if self.plain_proto_off("kept") {
            return true;
        }
        let nd = &self.nodes[n as usize];
        // A constructor whose `prototype` is a primitive makes an object
        // with `%Object.prototype%` (GetPrototypeFromConstructor, 10.1.14
        // step 4). A null prototype ends the chain.
        if nd.dropped() || nd.prim & !prim::NULL != 0 || made && nd.prim != 0 {
            return false;
        }
        let protos = nd.pts.to_sorted();
        protos
            .into_iter()
            .all(|p| self.plain_proto_off("stand-in") || self.is_other_object(p))
    }

    /// Is the prototype value `p` known to be null, or an object that is not
    /// `%Object.prototype%`? A token that stands in for a prototype is not.
    fn is_other_object(&mut self, p: Tok) -> bool {
        match self.toks[p as usize].clone() {
            TokKind::Top | TokKind::ObjectProto => false,
            // The `prototype` object a class or a function was created with
            // (ECMA-262 15.7.14, 10.2.5): its constructor holds it.
            // The prototype token of a layout is held by none: the objects of
            // the layout inherit from `%Object.prototype%`, or from null.
            TokKind::Proto(tm) => {
                if self.tmpls[tm as usize].null_proto {
                    return true;
                }
                let ctor = match self.tmpls[tm as usize].kind {
                    TmplKind::FnInst { func } => Some(self.funcs[func as usize].token),
                    TmplKind::Class { .. } => self.tok_index.get(&TokKind::ClassObj(tm)).copied(),
                    _ => None,
                };
                let a = self.atom("prototype");
                ctor.and_then(|c| self.fields.get(&(c, a)))
                    .is_some_and(|&f| self.nodes[f as usize].pts.contains_tok(p))
            }
            // A prototype the realm declares, but `Object.prototype` under
            // its constructor's name (`class C extends Object`). Any other
            // name stands for a prototype the model does not describe.
            TokKind::NativeProto(name, ns) => {
                ns != Some(BuiltinNs::Object)
                    && name != "Object"
                    && crate::builtins::declared_proto(self, p).is_ok()
            }
            // Objects with an identity of their own.
            TokKind::Obj(..)
            | TokKind::Func(..)
            | TokKind::Bound(_)
            | TokKind::Proxy(_)
            | TokKind::ClassObj(_)
            | TokKind::Builtin(_)
            | TokKind::BuiltinFn(_)
            | TokKind::ModNs(_) => true,
        }
    }

    /// Does the prototype node of `t` hold anything? While the solve runs an
    /// empty one is not filled yet; at its end nothing is known of the
    /// prototype, which is no proof that it is another object.
    fn has_known_proto(&mut self, t: Tok) -> bool {
        let n = self.proto_node(t);
        let nd = &self.nodes[n as usize];
        nd.prim & prim::NULL != 0 || !nd.pts.is_empty()
    }

    /// Once the worklist is empty: pass every held token that no longer
    /// qualifies (`plain_proto_drops`).
    pub(crate) fn settle_plain_proto(&mut self) -> bool {
        if self.plain_proto_held.is_empty() || self.plain_proto_off("late") {
            return false;
        }
        let object = self.reads_own_prototype_of(BuiltinNs::Object);
        let reflect = self.reads_own_prototype_of(BuiltinNs::Reflect);
        let held = std::mem::take(&mut self.plain_proto_held);
        let mut kept = Vec::with_capacity(held.len());
        for (t, ns, dst) in held {
            let intrinsic = if ns == BuiltinNs::Reflect {
                reflect
            } else {
                object
            };
            if intrinsic && self.plain_proto_drops(t) && self.has_known_proto(t) {
                kept.push((t, ns, dst));
            } else {
                self.add_tok(dst, t);
            }
        }
        self.plain_proto_held = kept;
        !self.wl.is_empty()
    }
}
