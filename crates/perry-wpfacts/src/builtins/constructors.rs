//! Constructor helper protocols, selected after normal callee resolution.
use super::*;

/// ECMA-262 24.1.1.1 / 24.2.1.1 / 24.3.1.1 / 24.4.1.1: `super(iterable)` into
/// `Map`, `WeakMap`, `Set`, or `WeakSet` reads `this.set` / `this.add` on the
/// subclass instance `origin` and invokes it for each item of `iterable`.
pub(crate) fn super_collection_adder(m: &mut Model, ns: BuiltinNs, call: CallId, origin: Tok) {
    let Some((_, args)) = adder_operands(m, ns, call) else {
        return;
    };
    let recv = m.node_l("super-coll-this");
    m.add_tok(recv, origin);
    let ret = m.node_l("super-coll-adder-ret");
    let site = adder_site(m, call, ThisArg::Tok(origin), args, ret);
    let adder_call = m.solver_call(call, site);
    call_adder(m, ns, recv, adder_call);
}

/// The same steps of `Reflect.construct(ns, [iterable], newTarget)` with
/// another new target: the object it made (`made`, its prototype read from
/// the new target, 10.1.14) is what `set` / `add` is read on and called on.
/// An iterable that is `undefined` or `null` ends the constructor before the
/// read (24.1.1.1 step 4).
pub(crate) fn new_target_collection_adder(
    m: &mut Model,
    ns: BuiltinNs,
    target: Tok,
    call: CallId,
    made: NodeId,
) {
    let Some((src, args)) = adder_operands(m, ns, call) else {
        return;
    };
    let run = m.call_run(call);
    let given = m.node_l("new-target-coll-iterable");
    m.set_native_frame(given, run);
    m.cons(src, Cons::Objects { dst: given });
    m.cons(
        src,
        Cons::TypeIs {
            mask: prim::ALL & !(prim::UNDEF | prim::NULL),
            dst: given,
        },
    );
    let recv = m.node_l("new-target-coll-this");
    m.set_native_frame(recv, run);
    m.cons(
        given,
        Cons::TopIfAny {
            dst: recv,
            from: made,
            reason: None,
        },
    );
    let ret = m.node_l("new-target-coll-adder-ret");
    m.set_native_frame(ret, run);
    let site = adder_site(m, call, ThisArg::Node(recv), args, ret);
    let key = (crate::summary::MK_NEW_TARGET_ADDER, target, 0);
    if let Some(adder_call) = m.solver_call_keyed(call, key, Some(recv), site) {
        call_adder(m, ns, recv, adder_call);
    }
}

/// Is `ctor` the realm's `URLSearchParams` constructor?
pub(crate) fn is_search_params_ctor(m: &Model, ctor: Tok) -> bool {
    matches!(
        m.toks[ctor as usize],
        TokKind::BuiltinFn(Native::Member {
            identity: "URLSearchParams",
            ..
        })
    )
}

/// Node's `URLSearchParams` constructor compares the `Symbol.iterator` of an
/// object it is given with the one of the object it fills, in `made` (the
/// instance under construction, or what `Reflect.construct` makes): a getter
/// a subclass defines runs, and nothing else is done with the value.
pub(crate) fn search_params_own_iterator(m: &mut Model, call: CallId, made: NodeId) {
    let c = &m.calls[call as usize];
    if !c.args.is_empty() || !c.spread.is_empty() {
        string_methods::read_only(m, made, WK_ITERATOR);
    }
}

/// The iterable of a collection constructor's `call` and what the adder gets
/// for each item (24.1.1.2 AddEntriesFromIterable step 3.e-h: an entry's "0"
/// and "1"; 24.2.1.1 step 8.d: the item). `None`: no argument, no adder.
fn adder_operands(m: &mut Model, ns: BuiltinNs, call: CallId) -> Option<(NodeId, Vec<NodeId>)> {
    let c = &m.calls[call as usize];
    if c.args.is_empty() && c.spread.is_empty() {
        return None;
    }
    let src = arg(m, call, 0).unwrap_or_else(|| all_arg_values(m, call));
    let vals = iterate(m, call, src);
    if !matches!(ns, BuiltinNs::Map | BuiltinNs::WeakMap) {
        return Some((src, vec![vals]));
    }
    let args = [("0", "coll-adder-key"), ("1", "coll-adder-val")].map(|(key, what)| {
        let key = Key::Named(m.atom(key));
        let dst = m.node_l(what);
        m.set_native_frame(dst, m.call_run(call));
        m.cons(
            vals,
            Cons::Load {
                key,
                dst,
                region: m.thrown,
            },
        );
        dst
    });
    Some((src, args.to_vec()))
}

fn adder_site(m: &Model, call: CallId, this: ThisArg, args: Vec<NodeId>, ret: NodeId) -> CallSite {
    let c = &m.calls[call as usize];
    CallSite {
        arg_list: crate::model::ArgList::Complete,
        ordered_spreads: Vec::new(),
        first_arg_fixed: false,
        spread_pos: None,
        this,
        args,
        spread: vec![],
        ret,
        site: c.site,
        // What the adder throws, the constructor throws (after closing the
        // iterator, `iterate`).
        region: c.region,
        fwd_of: None,
    }
}

fn call_adder(m: &mut Model, ns: BuiltinNs, recv: NodeId, call: CallId) {
    let is_map = matches!(ns, BuiltinNs::Map | BuiltinNs::WeakMap);
    let key = Key::Named(m.atom(if is_map { "set" } else { "add" }));
    m.cons(recv, Cons::MCall { key, call });
}

pub fn new_builtin_ns(m: &mut Model, ns: BuiltinNs, call: CallId) {
    crate::family_reach::namespace(m, ns, None);
    m.diagnostic_builtin(call, |_| format!("new {ns:?}"));
    // The global object, Math, JSON, Reflect, console and process
    // are ordinary objects without [[Construct]]: `new` throws a TypeError at
    // IsConstructor (ECMA-262 13.3.5.1.1 step 7; 19, 21.3, 25.5, 28.1). It
    // builds no object and runs no code; nothing flows (as `call_throws`).
    if matches!(
        ns,
        BuiltinNs::GlobalThis
            | BuiltinNs::Math
            | BuiltinNs::Json
            | BuiltinNs::Reflect
            | BuiltinNs::Console
            | BuiltinNs::Process
    ) {
        return;
    }
    // A spread shifts argument positions, so a summary that reads fixed
    // positions cannot be trusted. Every fixed and spread value may land in
    // each position such a summary consumes (at most three), so rematch the
    // same site with that widened argument list instead of guessing.
    let c = m.calls[call as usize].clone();
    if !c.spread.is_empty() && ns != BuiltinNs::Array {
        let vals = all_arg_values(m, call);
        let c2 = m.calls.len() as CallId;
        m.calls.push(CallSite {
            arg_list: crate::model::ArgList::Projected,
            ordered_spreads: Vec::new(),
            first_arg_fixed: false,
            spread_pos: None,
            this: ThisArg::Undef,
            args: vec![vals; c.args.len().max(3)],
            spread: vec![],
            ret: c.ret,
            site: c.site,
            region: c.region,
            fwd_of: None,
        });
        m.why_mint(c2, None, u32::MAX);
        return new_builtin_ns(m, ns, c2);
    }
    match ns {
        BuiltinNs::Map | BuiltinNs::Set | BuiltinNs::WeakMap | BuiltinNs::WeakSet => {
            // The template names its collection kind (`members::collection_member`).
            let what = match ns {
                BuiltinNs::Map => "Map",
                BuiltinNs::Set => "Set",
                BuiltinNs::WeakMap => "WeakMap",
                _ => "WeakSet",
            };
            let c = site_tmpl(m, call, what);
            let fa = m.field_any(c);
            if matches!(ns, BuiltinNs::Map | BuiltinNs::WeakMap) {
                // Its values are what `set` and the constructor store
                // (`solve/map_vals.rs`).
                m.map_born(c);
            }
            if let Some(src) = arg(m, call, 0) {
                let vals = iterate(m, call, src);
                if matches!(ns, BuiltinNs::Map | BuiltinNs::WeakMap) {
                    // Entries `[key, value]`: the collection holds both.
                    let ek = m.elem_key();
                    m.cons(
                        vals,
                        Cons::Load {
                            key: ek,
                            dst: fa,
                            region: m.thrown,
                        },
                    );
                    // AddEntriesFromIterable (24.1.1.2 step 4.f, 24.3.1.1):
                    // the value is Get(entry, "1") of each entry object.
                    let one = Key::Named(m.atom("1"));
                    let mv = m.map_vals(c);
                    m.cons(
                        vals,
                        Cons::Load {
                            key: one,
                            dst: mv,
                            region: m.thrown,
                        },
                    );
                    // R-MAP-GET-KEY: what the constructor stored is under
                    // every key (`map_common`).
                    let mc = m.map_common(c);
                    m.cons(
                        vals,
                        Cons::Load {
                            key: one,
                            dst: mc,
                            region: m.thrown,
                        },
                    );
                    let zero = Key::Named(m.atom("0"));
                    let mk = m.map_keys(c);
                    m.cons(
                        vals,
                        Cons::Load {
                            key: zero,
                            dst: mk,
                            region: m.thrown,
                        },
                    );
                } else {
                    m.edge(vals, fa);
                }
            }
            ret_tok(m, call, c);
        }
        BuiltinNs::Promise => {
            let p = site_tmpl(m, call, "Promise");
            let v = promise_value(m, p);
            if let Some(ex) = arg(m, call, 0) {
                let res = resolver(m, call, v);
                // R-JOBTHROW: the reject function and an abrupt executor
                // completion reject this promise (27.2.3.1 steps 9-10).
                let pr = super::promise_reason(m, p);
                let rej = rejecter(m, pr);
                let rn = m.node_l("resolver");
                m.add_tok(rn, res);
                let jn = m.node_l("rejecter");
                m.add_tok(jn, rej);
                let call2 = m.calls.len() as CallId;
                let _call2 = m.chain_call(
                    call,
                    0,
                    ex,
                    CallSite {
                        arg_list: crate::model::ArgList::Complete,
                        ordered_spreads: Vec::new(),
                        first_arg_fixed: false,
                        spread_pos: None,
                        this: ThisArg::Undef,
                        args: vec![rn, jn],
                        spread: vec![],
                        // 27.2.3.1 step 9: only a throw of it is read.
                        ret: crate::model::NO_NODE,
                        site: call2,
                        region: pr,
                        fwd_of: None,
                    },
                    move |m, tg, call2| m.cons(tg, Cons::Call { call: call2 }),
                );
            }
            ret_tok(m, call, p);
        }
        BuiltinNs::Error | BuiltinNs::NativeError(_) | BuiltinNs::AggregateError => {
            // Rule NPARG (as the Error-family native parent, native_protocol.rs
            // `error_parent_args`): the message is ToString'd (Protocol::ToPrimitive,
            // nothing else of it is read or called), `options` gets one [[Get]]
            // of `cause` stored below, later operands are never read. The
            // AggregateError message is operand 1 (operand 0 is iterated).
            let msg_at = usize::from(ns == BuiltinNs::AggregateError);
            // (A spread was widened to every position above.)
            let message: Vec<NodeId> = arg(m, call, msg_at).into_iter().collect();
            let why = m.reason("Error message ToString");
            for &a in &message {
                m.why_implicit(a, why, call);
                m.cons(
                    a,
                    Cons::Implicit {
                        reason: why,
                        proto: Protocol::ToPrimitive,
                        region: m.thrown,
                    },
                );
            }
            // The Error keeps `options.cause` (operand 1, AggregateError's 2)
            // and AggregateError's iterated operand 0, nothing else.
            let need = match ns == BuiltinNs::AggregateError {
                true => 1 << 1 | 1 << 3,
                false => 1 << 2,
            };
            let e = error_tok(m, call, need);
            let options = if ns == BuiltinNs::AggregateError {
                if let Some(src) = arg(m, call, 0) {
                    let vals = iterate(m, call, src);
                    let arr = site_tmpl(m, call, "Array");
                    let elems = m.field_any(arr);
                    m.edge(vals, elems);
                    let errors = m.atom("errors");
                    let f = m.error_birth_field(e, errors);
                    m.add_tok(f, arr);
                }
                2
            } else {
                1
            };
            if let Some(o) = arg(m, call, options) {
                let ca = m.atom("cause");
                let f = m.error_birth_field(e, ca);
                // InstallErrorCause (20.5.8.1): HasProperty(options,
                // "cause") (a Proxy's `has` trap), then Get when present.
                m.cons(
                    o,
                    Cons::HasProp {
                        key: Key::Named(ca),
                        idx: NO_NODE,
                        dst: NO_NODE,
                    },
                );
                m.cons(
                    o,
                    Cons::Load {
                        key: Key::Named(ca),
                        dst: f,
                        region: m.thrown,
                    },
                );
            }
            ret_tok(m, call, e);
        }
        BuiltinNs::Date => {
            // ECMA-262 21.4.2.1: one operand ToPrimitive (unless a Date
            // internal-slot copy); 2..7 operands ToNumber. No operand is
            // retained or called otherwise; surplus operands are ignored.
            let c = m.calls[call as usize].clone();
            for &a in c.args.iter().take(if c.args.len() == 1 { 1 } else { 7 }) {
                string_methods::to_prim(m, a, "Date constructor ToNumber/ToString");
            }
            let o = site_tmpl(m, call, "Date");
            ret_tok(m, call, o);
        }
        BuiltinNs::RegExp => {
            // ECMA-262 22.2.4.1 RegExp(pattern, flags), 22.2.3.2
            // RegExpInitialize: IsRegExp reads `pattern[@@match]`; a pattern
            // without [[RegExpMatcher]] that IsRegExp accepts gives `source`
            // (and `flags` while `flags` is undefined); P and F go through
            // ToString. Nothing else of an operand is read or called (the
            // call arm adds the `constructor` read of `RegExp(re)`); surplus
            // operands are ignored.
            let c = m.calls[call as usize].clone();
            if let Some(&p) = c.arg(0) {
                let wk = collections::WK_PREFIX;
                string_methods::read_only(m, p, &format!("{wk}match"));
                // Step 4: a pattern with [[RegExpMatcher]] gives its
                // [[OriginalSource]] / [[OriginalFlags]] (`Cons::NotRegExp`).
                let q = m.node_l("RegExp pattern");
                m.cons(p, Cons::NotRegExp { dst: q });
                string_methods::read_prim(m, q, "source", "RegExp pattern source ToString");
                string_methods::read_prim(m, q, "flags", "RegExp pattern flags ToString");
                string_methods::to_prim(m, q, "RegExp pattern ToString");
            }
            if let Some(&f) = c.arg(1) {
                string_methods::to_prim(m, f, "RegExp flags ToString");
            }
            let o = site_tmpl(m, call, "RegExp");
            // Rule M7 (22.2.4.1, 22.2.3.2 RegExpInitialize): a pattern
            // operand of one String constant and no flags operand is the
            // object's [[OriginalSource]] with flags "", as a literal's
            // (`Cons::RegExpPattern`, `Model::regexp_pattern`).
            // Rule M9: both operands, for a global one-class pattern.
            if let (Some(&p), Some(&f)) = (c.arg(0), c.arg(1)) {
                m.regexp_ctor_args.insert(o, (p, f));
            }
            if let (Some(&p), None) = (c.arg(0), c.arg(1)) {
                m.regexp_ctor_toks.insert(o);
                m.cons(p, Cons::RegExpPattern { tok: o });
            }
            ret_tok(m, call, o);
        }
        BuiltinNs::TypedArrayKind(_)
        | BuiltinNs::DataView
        | BuiltinNs::ArrayBuffer
        | BuiltinNs::SharedArrayBuffer => {
            // 23.2.5: object sources are iterated or read as array-like;
            // elements ToNumber/ToBigInt. ArrayBuffer length is ToIndex,
            // with only options.maxByteLength read. A DataView's buffer is
            // read through its internal slots; offset and length ToIndex.
            // No identity is kept.
            let buffer = matches!(ns, BuiltinNs::ArrayBuffer | BuiltinNs::SharedArrayBuffer);
            let what = match ns {
                BuiltinNs::DataView => "DataView",
                BuiltinNs::ArrayBuffer => "ArrayBuffer",
                BuiltinNs::SharedArrayBuffer => "SharedArrayBuffer",
                _ => "TypedArray",
            };
            let c = m.calls[call as usize].clone();
            if let Some(&src) = c.arg(0) {
                if buffer {
                    string_methods::to_prim(m, src, "ArrayBuffer byteLength ToIndex");
                    if let Some(&opts) = c.arg(1) {
                        string_methods::read_prim(
                            m,
                            opts,
                            "maxByteLength",
                            "ArrayBuffer maxByteLength ToIndex",
                        );
                    }
                } else if ns == BuiltinNs::DataView {
                    for &a in c.args_from(1).iter().take(2) {
                        string_methods::to_prim(m, a, "DataView byteOffset/byteLength ToIndex");
                    }
                } else {
                    let vals = typed_array_methods::source(m, call, src);
                    string_methods::to_prim(
                        m,
                        vals,
                        "typed-array constructor element ToNumber/ToBigInt",
                    );
                    for &a in c.args_from(1).iter().take(2) {
                        string_methods::to_prim(m, a, "typed-array byteOffset/length ToIndex");
                    }
                }
            }
            let o = match buffer {
                true => site_tmpl(m, call, what),
                false => site_view(m, call, what),
            };
            if ns == BuiltinNs::DataView {
                if let TokKind::Obj(tm, _) = m.toks[o as usize] {
                    crate::dv_watch::born(m, call, tm);
                }
            }
            if let BuiltinNs::TypedArrayKind(name) = ns {
                if let TokKind::Obj(tm, _) = m.toks[o as usize] {
                    crate::ta_slice::site_kind(m, tm, name);
                }
            }
            // A view's buffer: an ArrayBuffer argument (23.2.5.1.3
            // InitializeTypedArrayFromArrayBuffer, 25.3.2.1 DataView), else
            // one AllocateTypedArray allocates (a DataView needs one).
            if !buffer {
                let fresh = (what == "TypedArray").then(|| site_tmpl(m, call, "ArrayBuffer"));
                match m.calls[call as usize].arg(0).copied() {
                    Some(src) => m.cons(
                        src,
                        Cons::ViewedBuffer {
                            view: o,
                            fresh,
                            share: false,
                        },
                    ),
                    None => {
                        if let Some(ab) = fresh {
                            let f = viewed_buffer(m, o);
                            m.add_tok(f, ab);
                        }
                    }
                }
            }
            // A typed array's elements; a buffer or a DataView has none.
            if what == "TypedArray" {
                let fa = m.field_any(o);
                m.add_prim(fa, prim::NUM | prim::BIGINT);
            }
            // Rule R-ABUF-LEN (ECMA-262 25.1.4.1 step 2, 25.2.3.1 step 2):
            // `new ArrayBuffer(x)` and `new SharedArrayBuffer(x)` read `x`
            // by ToIndex alone (modelled above) and allocate a fresh data
            // block (25.1.3.1 AllocateArrayBuffer, 25.2.2.1): the new
            // buffer shares no bytes with `x`, whatever `x` is. Only the
            // constructor of a view keeps its argument's bytes (23.2.5.1.3,
            // 25.3.2.1). `PERRY_FACTS_ABUF_LEN=0`: the buffer constructors
            // share again. `PERRY_FACTS_SABOTAGE=abufview`: no view shares.
            let c = m.calls[call as usize].clone();
            let shares = match buffer {
                true => m.abuf_len_off,
                false => !m.abuf_view_sabotage,
            };
            if let (Some(&src), true) = (c.arg(0), shares) {
                m.cons(src, Cons::ShareBuffer { ta: o });
            }
            if buffer && c.arg(1).is_some() {
                // B4: `new ArrayBuffer(n, { maxByteLength })` is resizable.
                let r = m.reason("B4 resizable ArrayBuffer");
                m.mark_hard(o, Hard::B4Resizable, r);
            }
            ret_tok(m, call, o);
        }
        BuiltinNs::Function => function_ctor_call(m, call, true),
        // Not a constructor (TypeError).
        BuiltinNs::ObjectProtoMethod | BuiltinNs::ObjectProtoOwn(_) => {}
        // A constructor whose [[Construct]] throws a TypeError before it reads
        // an argument: Symbol (20.4.1.1 step 1), BigInt (21.2.1.1 step 1),
        // %TypedArray% (23.2.1.1 step 1). Nothing is constructed.
        BuiltinNs::Symbol | BuiltinNs::BigInt | BuiltinNs::TypedArray => {}
        // Number (21.1.1.1), String (22.1.1.1), Boolean (20.3.1.1) with a
        // NewTarget: ToNumeric / ToString / ToBoolean of the first operand,
        // then a wrapper object OrdinaryCreateFromConstructor(NewTarget, ...)
        // with the primitive in its internal slot. It is the wrapper the
        // syntactic form births (gen `BoxedPrimitiveNew` -> "BoxedNumber" / "BoxedString" / "BoxedBoolean"),
        // so `new Number(x)` and `new C(x)` with C = Number are one model.
        BuiltinNs::Number | BuiltinNs::String | BuiltinNs::Boolean => {
            let c = m.calls[call as usize].clone();
            if ns != BuiltinNs::Boolean {
                if let Some(&a) = c.arg(0) {
                    string_methods::to_prim(
                        m,
                        a,
                        "primitive wrapper constructor ToNumeric/ToString",
                    );
                }
            }
            // The wrapper records its kind (its realm prototype and slot).
            let what = match ns {
                BuiltinNs::Number => "BoxedNumber",
                BuiltinNs::String => "BoxedString",
                _ => "BoxedBoolean",
            };
            let o = site_tmpl(m, call, what);
            ret_tok(m, call, o);
        }
        BuiltinNs::Array => call_builtin_ns(m, ns, call),
        // NewTarget is Object itself (20.1.1.1 step 1 does not apply): the
        // call's result, ToObject of the argument or an ordinary object.
        BuiltinNs::Object => {
            if object_ctor_result(m, call).is_none() {
                call_builtin_ns(m, ns, call);
            }
        }
        _ => {
            implicit_args(m, call, "builtin constructor argument", Protocol::Any);
            let o = site_tmpl(m, call, "builtin");
            ret_tok(m, call, o);
        }
    }
}

/// The realm constructor `new AsyncLocalStorage()` runs.
const ALS: &str = "node:async_hooks.AsyncLocalStorage";

/// The realm constructor `new AsyncResource(type, opts)` runs.
const ASYNC_RESOURCE: &str = "node:async_hooks.AsyncResource";

/// `new Name(...)` where `Name` is not a program class: a builtin by name.
pub fn construct_named(m: &mut Model, name: &str, call: CallId) {
    construct_realm(m, name, call, true);
}

/// Is `identity` the value of the realm's own global constructor (the
/// `%Global%` property of that name: `TextEncoder`, `URL`), not a node
/// module's or a host's member?
pub(crate) fn realm_global_constructor(identity: &str) -> bool {
    use perry_hir::realm_manifest::RealmKind;
    !identity.contains(['.', ':', '%', '['])
        && super::members::realm_entry(identity)
            .is_some_and(|e| e.kind == RealmKind::Constructor && e.module.is_none())
}

/// `new` of the realm's constructor `name`: `by_name`, `new Name(...)` of
/// the global binding while it holds the intrinsic (the program stored over
/// it: the unknown constructor); else `new` of a value that is the
/// intrinsic itself (`new util.TextEncoder()`: node:util's export is the
/// global's value, perry-runtime native_module/constants.rs
/// `builtin_constructor_value`), whose [[Construct]] is the intrinsic's
/// whatever the binding holds now (perry-runtime class_registry/construct/
/// builtin.rs `web_text_construct`, builtin_alias_construct.rs: the same
/// `js_text_encoder_new` the by-name lowering calls). Every realm
/// constructor alike: one without a model here is the unknown constructor
/// either way.
pub(crate) fn construct_realm(m: &mut Model, name: &str, call: CallId, by_name: bool) {
    if matches!(name, "TextEncoderStream" | "TextDecoderStream") {
        super::native_protocol::global_any_disable(m);
    }
    crate::family_reach::global(m, name);
    m.diagnostic_builtin(call, |_| format!("new {name}"));
    if let Some(ns) = ns_by_name(name) {
        return new_builtin_ns(m, ns, call);
    }
    match name {
        "URL" => {
            let c = m.calls[call as usize].clone();
            for &a in c.args.iter().take(2) {
                string_methods::to_prim(m, a, "URL constructor USVString");
            }
            let o = site_tmpl(m, call, "URL");
            ret_tok(m, call, o);
        }
        "URLSearchParams" => {
            if let Some(src) = arg(m, call, 0) {
                // WebIDL union: primitive -> USVString (no hooks), object
                // -> iterable pairs or record. Coerce only entry values.
                let vals = iterate(m, call, src);
                let pair = iterate(m, call, vals);
                string_methods::to_prim(m, pair, "URLSearchParams pair USVString");
                let fields = m.node_l("params-record-value");
                m.cons(
                    src,
                    Cons::Load {
                        key: Key::any(),
                        dst: fields,
                        region: m.thrown,
                    },
                );
                string_methods::to_prim(m, fields, "URLSearchParams record USVString");
            }
            let o = site_tmpl(m, call, "URLSearchParams");
            ret_tok(m, call, o);
        }
        "TextEncoder" | "TextDecoder" => {
            if name == "TextDecoder" {
                if let Some(label) = arg(m, call, 0) {
                    string_methods::to_prim(m, label, "TextDecoder label DOMString");
                }
                if let Some(opts) = arg(m, call, 1) {
                    for key in ["fatal", "ignoreBOM"] {
                        string_methods::read_only(m, opts, key);
                    }
                }
            }
            let o = site_tmpl(m, call, "TextCodec");
            ret_tok(m, call, o);
        }
        // Rule PROXYNEW: %Proxy%'s [[Construct]] is ProxyCreate(target,
        // handler) (ECMA-262 28.2.1.1, 10.5.14) whichever reference reached
        // it: the global read (the native-host lowering's `NewDynamic`), an
        // alias, `globalThis.Proxy`. The same Proxy object `new Proxy(t, h)`
        // by name makes (`solve/proxy.rs` `proxy_new`). A spread argument
        // list has no known target and handler position: the unknown
        // constructor, as before.
        "Proxy" if m.calls[call as usize].spread.is_empty() => m.proxy_new(call),
        "Proxy" => {
            let c = m.calls[call as usize].clone();
            let r = m.reason("E9 new Proxy (by name)");
            if let Some(&t) = c.arg(0) {
                m.cons(
                    t,
                    Cons::Hard {
                        kind: Hard::E9Proxy,
                        reason: r,
                    },
                );
            }
            unknown_method(m, call, "E9 Proxy");
        }
        // Perry lowers `new AsyncLocalStorage()`, and the HIR's fold of
        // `new async_hooks.AsyncLocalStorage()` (`Expr::New` by class name),
        // to the body of node:async_hooks' constructor (perry-codegen
        // lower_call/builtin.rs: `js_async_local_storage_new`): what its
        // declaration says.
        "AsyncLocalStorage"
            if !m.unit_mode && super::effects::declared_construct(ALS).is_some() =>
        {
            let e = super::effects::declared_construct(ALS).expect("guarded");
            super::effects::run_construct(m, e, call);
        }
        // The same for `new AsyncResource(type, opts)` and the fold of
        // `new async_hooks.AsyncResource(..)` (perry-codegen
        // lower_call/builtin.rs: `js_async_resource_new(type, opts)`).
        "AsyncResource"
            if !m.unit_mode && super::effects::declared_construct(ASYNC_RESOURCE).is_some() =>
        {
            let e = super::effects::declared_construct(ASYNC_RESOURCE).expect("guarded");
            super::effects::run_construct(m, e, call);
        }
        _ => match super::effects::declared_ctor(name) {
            // The realm's constructor, while the global holds it: what its
            // declaration says. A write of a value under the name (now, or
            // later in the solve: the replay) is the unknown constructor
            // again; a delete only makes the binding absent, whose `new`
            // throws the realm's ReferenceError (`native_value_written`).
            Some(e) if !m.unit_mode && !by_name => super::effects::run_construct(m, e, call),
            Some(e) if !m.unit_mode => {
                let g = m.tok(TokKind::Builtin(BuiltinNs::GlobalThis));
                let a = m.atom(name);
                if super::native_protocol::native_value_written(m, g, a) {
                    unknown_method(m, call, &format!("argument of written constructor {name}"));
                } else {
                    m.native_missing.push((g, a, NativeMiss::New(call)));
                    super::effects::run_construct(m, e, call);
                }
            }
            _ => unknown_method(m, call, &format!("argument of unknown constructor {name}")),
        },
    }
}
