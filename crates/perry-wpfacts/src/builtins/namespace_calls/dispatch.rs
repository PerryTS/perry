//! Namespace call dispatch: a call of a builtin namespace value, and the
//! errors it throws.

use crate::builtins::*;

/// CTOR-CALL-THROWS: a builtin constructor whose [[Call]] with an undefined
/// NewTarget throws a TypeError as its first step, before it reads its
/// receiver or any argument: %TypedArray% and each concrete typed-array
/// constructor (ECMA-262 23.2.1.1, 23.2.5.1 step 1), ArrayBuffer (25.1.4.1),
/// SharedArrayBuffer (25.2.3.1), DataView (25.3.2.1), Map (24.1.1.1), Set
/// (24.2.1.1), WeakMap (24.3.1.1), WeakSet (24.4.1.1), Promise (27.2.3.1).
/// The runtime's call path of each is a throwing thunk
/// (`object/global_this/ctor_thunks.rs`: `typed_array_constructor_call_thunk`,
/// `construct_only_builtin_call_thunk`, `map_`/`set_`/`weak_map_`/`weak_set_`/
/// `promise_constructor_call_thunk`). Not here: constructors with a call
/// behaviour (`Array`, `Object`, `String`, `Number`, `Boolean`, `BigInt`,
/// `Symbol`, `Date`, `RegExp`, `Error`s, `Function`).
///
/// The global object (ECMA-262 19), `Math` (21.3), `JSON` (25.5) and
/// `Reflect` (28.1) are ordinary objects without a [[Call]] internal
/// method: Call throws a TypeError at 7.3.14 step 2, before it uses the
/// receiver or an argument.
fn call_throws(ns: BuiltinNs) -> bool {
    matches!(
        ns,
        BuiltinNs::GlobalThis
            | BuiltinNs::Math
            | BuiltinNs::Json
            | BuiltinNs::Reflect
            | BuiltinNs::TypedArray
            | BuiltinNs::TypedArrayKind(_)
            | BuiltinNs::ArrayBuffer
            | BuiltinNs::SharedArrayBuffer
            | BuiltinNs::DataView
            | BuiltinNs::Map
            | BuiltinNs::Set
            | BuiltinNs::WeakMap
            | BuiltinNs::WeakSet
            | BuiltinNs::Iterator
            | BuiltinNs::Promise
    )
}

/// The realm's `Module.prototype.require` native.
pub const MODULE_INSTANCE_REQUIRE: &str = "node:module.Module.prototype.require";

/// A call of `node:module.Module.prototype.require(id)` with receiver
/// `recv` (perry-runtime process/node_module.rs `js_module_instance_require`,
/// the native's thunk in module_cjs.rs): a receiver that is no object throws
/// a TypeError; `Get(this, "filename")` and, unless that is a string,
/// `Get(this, "id")` (`module_get_named_field`: a getter there runs with
/// `this` = the receiver; neither value is converted); then
/// `js_module_create_require(base)`, which throws unless the base is a
/// string or a URL object (`validate_create_require_base`, no conversion
/// protocol), and a call of the require it makes with `id`: the program's
/// require (`BuiltinNs::Require`, as `createRequire`'s result in
/// statics.rs), which resolves per specifier.
pub fn module_instance_require(m: &mut Model, call: CallId, recv: NodeId) {
    for k in ["filename", "id"] {
        let key = Key::Named(m.atom(k));
        let dst = m.node_l("module-require-base");
        m.cons(
            recv,
            Cons::Load {
                key,
                dst,
                region: m.thrown,
            },
        );
    }
    let err = m.runtime_error();
    m.add_tok(m.calls[call as usize].region, err);
    call_builtin_ns(m, BuiltinNs::Require, call);
}

/// Built-in constructor or namespace `ns` called by a lowered node or another
/// built-in's steps.
pub fn call_builtin_ns(m: &mut Model, ns: BuiltinNs, call: CallId) {
    crate::family_reach::namespace(m, ns, None);
    call_ns(m, ns, None, call);
}

/// `call_builtin_ns` of the callee token `t` (`TokKind::Builtin(ns)`).
pub fn call_builtin_tok(m: &mut Model, t: Tok, ns: BuiltinNs, call: CallId) {
    crate::family_reach::namespace_tok(m, t);
    call_ns(m, ns, Some(t), call);
}

/// A call of undescribed built-in `ns`; `t`: its token, when the caller holds
/// it. The reason's text and id are kept per token (`Model::ns_call_why`):
/// both are fixed, and the id is the one its first use interned.
fn unknown_ns_call(m: &mut Model, ns: BuiltinNs, t: Option<Tok>, call: CallId) {
    if let Some((why, r)) = t.and_then(|t| m.ns_call_why.get(&t)).cloned() {
        return unknown_method_reason(m, call, &why, r);
    }
    let text = format!("call of builtin {ns:?}");
    unknown_method(m, call, &text);
    if let Some(t) = t {
        let r = m.reason(&text);
        m.ns_call_why.insert(t, (text.into(), r));
    }
}

fn call_ns(m: &mut Model, ns: BuiltinNs, t: Option<Tok>, call: CallId) {
    m.diagnostic_builtin(call, |_| format!("{ns:?}"));
    if call_throws(ns) {
        // As a class called without `new` (`solve/call_and_construct.rs`
        // `ClassObj`): the call throws before it uses anything; nothing
        // flows into its result, no receiver or argument reaches code.
        return;
    }
    match ns {
        BuiltinNs::Require => {
            // The path registry may run a lazy module body inside the call.
            let (lazy, region) = (m.lazy_raise, m.calls[call as usize].region);
            m.edge(lazy, region);
            // R-SPEC: the call resolves per value of its specifier. A
            // literal is the one-value case; a computed specifier resolves
            // each value that reaches it (`Cons::RequireSpec`).
            match m.call_lit.get(&call).copied() {
                Some(a) => require_by_spec(m, call, Some(a)),
                None => {
                    if let Some(a0) = m.calls[call as usize].arg(0).copied() {
                        m.cons(a0, Cons::RequireSpec { call });
                    }
                }
            }
        }
        BuiltinNs::Function => function_ctor_call(m, call, false),
        BuiltinNs::ObjectProtoMethod => object_proto_method_call(m, call),
        BuiltinNs::ObjectProtoOwn(own) => object_proto_own_call(m, own, call),
        BuiltinNs::Error
        | BuiltinNs::NativeError(_)
        | BuiltinNs::AggregateError
        | BuiltinNs::RegExp => {
            new_builtin_ns(m, ns, call);
            if ns == BuiltinNs::RegExp {
                // `RegExp(re)` can return the existing regexp object, after
                // comparing `re.constructor` with the active function.
                if let Some(src) = arg(m, call, 0) {
                    string_methods::read_only(m, src, "constructor");
                    let ret = m.calls[call as usize].ret;
                    m.edge(src, ret);
                }
            }
        }
        BuiltinNs::Date => ret_prim(m, call, prim::STR),
        // Called as functions: String 22.1.1.1, Number 21.1.1.1 (ToNumeric),
        // BigInt 21.2.1.1 (ToPrimitive, then ToBigInt), Symbol 20.4.1.1
        // (ToString of the description) convert by ToPrimitive; Boolean
        // 20.3.1.1 is ToBoolean (no call). The result kind is fixed.
        BuiltinNs::Boolean => ret_prim(m, call, prim::BOOL),
        BuiltinNs::String | BuiltinNs::Number | BuiltinNs::BigInt | BuiltinNs::Symbol => {
            implicit_args(m, call, "ToPrimitive", Protocol::ToPrimitive);
            let p = match ns {
                BuiltinNs::String => prim::STR,
                BuiltinNs::Number => prim::NUM,
                BuiltinNs::BigInt => prim::BIGINT,
                _ => prim::SYMBOL,
            };
            ret_prim(m, call, p);
        }
        BuiltinNs::Object => {
            if object_ctor_result(m, call).is_some() {
                return;
            }
            // Spread arguments: the first is any of them; ToObject of each
            // value, and an ordinary object for a nullish or missing one.
            let c = m.calls[call as usize].clone();
            let vals = all_arg_values(m, call);
            let to = to_object(m, vals, call);
            m.edge(to, c.ret);
            let o = site_tmpl(m, call, "Object()");
            ret_tok(m, call, o);
        }
        BuiltinNs::Array => {
            let arr = site_new_array(m, call);
            let fa = m.field_any(arr);
            let c = m.calls[call as usize].clone();
            match (c.args.as_slice(), c.spread.is_empty()) {
                // One argument: a Number is the length, not an element.
                (&[a], true) => m.cons(a, Cons::ArrayLenArg { dst: fa }),
                _ => {
                    let vals = all_arg_values(m, call);
                    m.edge(vals, fa);
                }
            }
            ret_tok(m, call, arr);
        }
        _ => unknown_ns_call(m, ns, t, call),
    }
}

/// `need`: the call operands the Error keeps (bit 1 + i argument i; the
/// message is only converted, ToString, so never one): a `new Error(msg)` in
/// a per-site run keeps none, and is born once per birth site (rule
/// R-RUN-IMAGE, `Model::birth_ctx_image`).
pub(in crate::builtins) fn error_tok(m: &mut Model, call: CallId, need: u32) -> Tok {
    let e = site_tmpl_image(m, call, "Error", need);
    for k in ["message", "stack", "name"] {
        let a = m.atom(k);
        let f = m.error_birth_field(e, a);
        m.add_prim(f, prim::STR);
    }
    e
}

/// Rule PXINV: O.[[IsExtensible]]() of what `o` holds (`Object.isExtensible`,
/// `Reflect.isExtensible`), and with `integrity` TestIntegrityLevel's
/// (7.3.16) O.[[OwnPropertyKeys]]() and O.[[GetOwnProperty]](k) of each key
/// (`Object.isFrozen` / `isSealed`). An ordinary object runs no code there;
/// a Proxy runs its traps (`Cons::Meta`, `Cons::OwnProp`).
pub(crate) fn is_extensible_ops(m: &mut Model, o: NodeId, integrity: bool) {
    let reason = m.reason("[[IsExtensible]] / TestIntegrityLevel");
    m.cons(
        o,
        Cons::Meta {
            op: MetaOp::IsExtensible,
            reason,
        },
    );
    if integrity {
        m.cons(
            o,
            Cons::Meta {
                op: MetaOp::OwnKeys,
                reason,
            },
        );
        m.cons(
            o,
            Cons::OwnProp {
                key: Key::any(),
                idx: NO_NODE,
            },
        );
    }
}
