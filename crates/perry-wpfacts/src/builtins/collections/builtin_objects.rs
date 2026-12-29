//! Methods of the other builtin objects (Map, Set, Promise, Date, RegExp,
//! DataView, Worker, ...).

use super::arrays::array_method;
use super::calls::{
    cb_call, cb_call_in, cb_call_read, cb_run_in, maybe_absent, method_call, to_prim,
};
use super::iteration::{WK_ITERATOR, entry_pairs, iter_over, iterate, iterator_method};
use super::species::{
    capability_executor, promise_species, regexp_species, regexp_species_constructor, then_finally,
};
use crate::builtins::effects;
use crate::builtins::*;

pub(in crate::builtins) fn bobj_method(
    m: &mut Model,
    t: Tok,
    what: &str,
    name: Option<&str>,
    call: CallId,
) {
    // R-DV-READONLY (c): a native member other than a read-only one runs
    // with `this` = a DataView of a watch.
    if what == "DataView" {
        crate::dv_watch::method(m, t, name);
    }
    let born = members::realm_born(what);
    if let Some(name) = name {
        let callable = match born {
            Some(b) => matches!(
                members::realm_chain_find(b, name),
                members::RealmFind::Own(p, _) if matches!(p.value, perry_hir::realm_manifest::RealmOwnValue::Reference(_))
            ),
            None => matches!(
                members::member(members::bobj_family(what), name),
                Some(Mem::Fn)
            ),
        };
        if callable {
            m.diagnostic_builtin(call, |_| format!("{what}.prototype.{name}"));
        }
    }

    let c = m.calls[call as usize].clone();
    let elems = m.field_any(t);
    // The four collection kinds share one model of their contents; a
    // member no arm models is looked up on the kind's own chain.
    let (kind, fam) = (what, members::bobj_family(what));
    // A Buffer's method `Buffer.prototype` does not own is its typed
    // array chain's.
    let buffer_owns = |m: &Model, n: &str| {
        m.declarations
            .named("Buffer.prototype", m)
            .is_some_and(|h| m.declarations.property(h, n, m).is_some())
    };
    let what = match fam {
        Family::Collection => "Collection",
        Family::Iterator => "Iterator",
        _ if what == "Buffer" && !name.is_some_and(|n| buffer_owns(m, n)) => "TypedArray",
        _ => what,
    };
    match (what, name) {
        // W-HOST (LADDER18): the host Worker's own methods
        // (`worker_method`).
        ("Worker", Some(n)) if worker_method(m, t, n, call) => {}
        // A member neither the Worker nor `Worker.prototype` owns is its
        // declared chain's (`EventEmitter.prototype`, `Object.prototype`) or
        // absent: `then`, read by a resolve function (27.2.1.3.2), is absent.
        ("Worker", Some(n)) if members::worker_inherited(n).is_some() => {
            let p = members::worker_inherited(n).expect("inherited");
            realm_born_method(m, t, p, n, call, &format!("argument of Worker.{n}"))
        }
        // An object a realm declaration made (`fresh(P)`) has `P` as its
        // [[Prototype]]: the method is the member of `P`'s declared chain,
        // or absent (`realm_born_method`).
        (_, Some(n)) if born.is_some() => {
            let why = format!("argument of {kind}.{n}");
            realm_born_method(m, t, born.expect("born"), n, call, &why)
        }
        // A method the realm declares on the prototype of an object a
        // declaration made (`AbortController.prototype.abort`): its
        // declaration runs.
        (w, Some(n)) if w.ends_with(".prototype") && effects::declared_at(w, n).is_some() => {
            let e = effects::declared_at(w, n).expect("declared");
            effects::run_native(m, e, t, call);
        }
        ("Iterator", _) => iterator_method(m, t, name, call),

        // Iterables or plain results, not iterators: no `next`/`return`/
        // `throw` (a call throws).
        (
            "Collection" | "TypedArray" | "Buffer" | "Promise" | "Error" | "IterResult"
            | "DataView" | "ArrayBuffer" | "SharedArrayBuffer",
            Some("next" | "return" | "throw"),
        ) => {}
        ("Collection", Some(WK_ITERATOR)) => {
            // `[Symbol.iterator]()`: Map entries or Set values. Map.prototype
            // [@@iterator] is Map.prototype.entries (ECMA-262 24.1.3.12): its
            // iterator yields CreateArrayFromList(« key, value ») only
            // (24.1.5.1), never a key or a value itself; Set.prototype
            // [@@iterator] is values (24.2.3.11): the elements.
            let vals = match (kind, m.keyed_collection(t)) {
                (_, true) => {
                    let (keys, vals) = (m.map_keys(t), m.map_vals(t));
                    entry_pairs(m, call, Some(keys), vals)
                }
                ("Set", false) => elems,
                (_, false) => {
                    let pairs = entry_pairs(m, call, Some(elems), elems);
                    let vals = m.node_l("coll-iter");
                    m.edge(elems, vals);
                    m.edge(pairs, vals);
                    vals
                }
            };
            let it = iter_over(m, call, members::collection_iterator(kind), vals);
            ret_tok(m, call, it);
        }
        // No caller passes a key without its name; a member nothing names
        // is unknown code, never the receiver.
        (_, None) => unknown_method(m, call, &format!("argument of an unnamed method of {kind}")),
        ("Collection", Some("set" | "add")) => {
            // The key is compared by SameValueZero (identity for objects).
            if let Some(&k) = c.arg(0) {
                m.identity(k, IdentityRoute::Collection);
            }
            for &a in &c.args {
                m.edge(a, elems);
            }
            if matches!(kind, "Map" | "WeakMap") && name == Some("set") {
                m.map_set(t, &c.args, !c.spread.is_empty());
            }
            ret_tok(m, call, t);
        }
        ("Collection", Some(n @ ("getOrInsert" | "getOrInsertComputed")))
            if matches!(kind, "Map" | "WeakMap") =>
        {
            use crate::builtins::object_statics::arg_or_undef;
            let key = arg_or_undef(m, call, 0);
            let key = maybe_absent(m, &c, key);
            m.identity(key, IdentityRoute::Collection);
            let arg = arg_or_undef(m, call, 1);
            let value = if n == "getOrInsertComputed" {
                cb_call(m, call, arg, ThisArg::Undef, vec![key], ArgList::Complete)
            } else {
                maybe_absent(m, &c, arg)
            };
            // Only the result of the callback enters the map on a miss.
            // A hit can return any existing value, including undefined.
            m.edge(key, elems);
            m.edge(value, elems);
            m.map_set(t, &[key, value], false);
            let vals = m.map_vals(t);
            m.edge(vals, c.ret);
        }
        ("Collection", Some("get")) => {
            if let Some(&k) = c.arg(0) {
                m.identity(k, IdentityRoute::Collection);
            }
            // A Map's or WeakMap's values, not its keys (24.1.3.6, 24.3.3.3;
            // `solve/map_vals.rs`), per String constant key of a closed Map
            // (R-MAP-GET-KEY).
            match kind {
                "Map" | "WeakMap" => m.map_get(t, c.arg(0).copied(), c.ret),
                _ => m.edge(elems, c.ret),
            }
            ret_prim(m, call, prim::UNDEF);
        }
        ("Collection", Some("has" | "delete")) => {
            if let Some(&k) = c.arg(0) {
                m.identity(k, IdentityRoute::Collection);
            }
            ret_prim(m, call, prim::BOOL)
        }
        ("Collection", Some("clear")) => ret_prim(m, call, prim::UNDEF),
        ("Collection", Some(n @ ("keys" | "values"))) => {
            // Map.prototype.values (24.1.3.11) iterates the entries' values
            // only; a Set's values are its elements (24.2.3.10).
            let vals = match (kind, n) {
                ("Map", "values") => m.map_vals(t),
                _ => elems,
            };
            let it = iter_over(m, call, members::collection_iterator(kind), vals);
            ret_tok(m, call, it);
        }
        ("Collection", Some("entries")) => {
            let pairs = match m.keyed_collection(t) {
                true => {
                    let (keys, vals) = (m.map_keys(t), m.map_vals(t));
                    entry_pairs(m, call, Some(keys), vals)
                }
                false => entry_pairs(m, call, Some(elems), elems),
            };
            let it = iter_over(m, call, members::collection_iterator(kind), pairs);
            ret_tok(m, call, it);
        }
        ("Collection", Some("forEach")) => {
            if let Some(&cb) = c.arg(0) {
                let recv = m.node_l("coll");
                m.add_tok(recv, t);
                let this = match c.arg(1) {
                    Some(&n) => ThisArg::Node(maybe_absent(m, &c, n)),
                    None => ThisArg::Undef,
                };
                // Map.prototype.forEach (24.1.3.5) calls back with (value,
                // key, map); a Set's value is its key (24.2.3.6).
                let first = match kind {
                    "Map" => m.map_vals(t),
                    _ => elems,
                };
                let args = vec![first, elems, recv];
                cb_call_read(m, call, cb, this, args, ArgList::Complete, false);
            }
            ret_prim(m, call, prim::UNDEF);
        }
        ("Promise", Some("then" | "catch" | "finally")) => {
            let v = promise_value(m, t);
            let out = site_tmpl(m, call, "Promise");
            let ov = promise_value(m, out);
            // `finally` resolves its capability with what thenFinally or
            // catchFinally returns (`then_finally`), kept in an internal
            // slot of the derived promise.
            let settled = match name {
                Some("finally") => {
                    let fa = effects::internal_atom(m, "FinallyResolution");
                    m.field(out, fa)
                }
                _ => ov,
            };
            let caught = m.caught;
            let exec = capability_executor(m, call, settled, caught);
            let sp = promise_species(m, t, call, exec);
            let mut fin_r = None;
            // R-JOBTHROW (27.2.5.4, 27.2.2.1 NewPromiseReactionJob): the
            // rejection handler reads this promise's reason (and `caught`,
            // the rejections no promise holds); a handler's abrupt
            // completion rejects the derived promise `out`.
            let tr = crate::builtins::promise_reason(m, t);
            let or = crate::builtins::promise_reason(m, out);
            let (on_ok, on_err) = match name {
                Some("then") => (c.arg(0).copied(), c.arg(1).copied()),
                Some("catch") => (None, c.arg(0).copied()),
                _ => (c.arg(0).copied(), c.arg(0).copied()),
            };
            if let Some(f) = on_ok {
                // Both finally reactions invoke the same cleanup with no
                // arguments. The value and reason travel via the thunks.
                let args = if name == Some("finally") {
                    vec![]
                } else {
                    vec![v]
                };
                let r = cb_call_in(m, call, f, ThisArg::Undef, args, ArgList::Complete, or);
                if name != Some("finally") {
                    crate::builtins::adopt_r(m, call, r, ov, or);
                } else {
                    // thenFinally / catchFinally (27.2.5.3.1-2): a rejected
                    // result of the handler rejects the derived promise.
                    fin_r = Some(r);
                    let ra = crate::builtins::promise_reason_atom(m);
                    m.cons(
                        r,
                        Cons::Load {
                            key: Key::Named(ra),
                            dst: or,
                            region: m.thrown,
                        },
                    );
                }
            }
            if let Some(f) = on_err.filter(|_| name != Some("finally")) {
                let ej = m.node_l("rejection");
                m.edge(m.caught, ej);
                m.edge(tr, ej);
                let r = cb_call_in(m, call, f, ThisArg::Undef, vec![ej], ArgList::Complete, or);
                crate::builtins::adopt_r(m, call, r, ov, or);
            }
            // PerformPromiseThen replaces a non-callable handler with
            // an empty one. NewPromiseReactionJob then forwards the
            // original completion, including its fulfillment/throw kind.
            for (handler, from, dst) in [(on_ok, v, ov), (on_err, tr, or)] {
                match handler {
                    Some(f) if name != Some("finally") && c.spread.is_empty() => {
                        m.cons(
                            f,
                            Cons::Guard {
                                test: crate::model::guard::NOT_CALLABLE,
                                from,
                                dst,
                            },
                        );
                    }
                    _ => m.edge(from, dst),
                }
            }
            if name == Some("finally") {
                let ej = m.node_l("rejection");
                m.edge(m.caught, ej);
                m.edge(tr, ej);
                then_finally(m, call, sp, settled, fin_r, v, ej);
            }
            ret_tok(m, call, out);
        }
        ("Error", Some("toString")) => crate::builtins::error_to_string(m, t, call),
        // ECMA-262 21.4.4: getters inspect [[DateValue]], never the
        // operands. The known Date token and intrinsic_miss in own_method
        // guard this rule; a written method also takes the opaque path.
        (
            "Date",
            Some(
                "getTime" | "getDate" | "getDay" | "getFullYear" | "getYear" | "getMonth"
                | "getHours" | "getMinutes" | "getSeconds" | "getMilliseconds" | "getUTCDate"
                | "getUTCDay" | "getUTCFullYear" | "getUTCMonth" | "getUTCHours" | "getUTCMinutes"
                | "getUTCSeconds" | "getUTCMilliseconds" | "getTimezoneOffset" | "valueOf",
            ),
        ) if c.spread.is_empty() => ret_prim(m, call, prim::NUM),
        (
            "Date",
            Some(
                "toString" | "toDateString" | "toTimeString" | "toUTCString" | "toGMTString"
                | "toISOString",
            ),
        ) if c.spread.is_empty() => ret_prim(m, call, prim::STR),
        (
            "Date",
            Some(
                n @ ("setTime" | "setDate" | "setFullYear" | "setYear" | "setMonth" | "setHours"
                | "setMinutes" | "setSeconds" | "setMilliseconds" | "setUTCDate"
                | "setUTCFullYear" | "setUTCMonth" | "setUTCHours" | "setUTCMinutes"
                | "setUTCSeconds" | "setUTCMilliseconds"),
            ),
        ) if c.spread.is_empty() => {
            // Each supplied component is ToNumber'd. The setter retains
            // only the clipped numeric time and returns a Number.
            let count = match n {
                "setFullYear" | "setUTCFullYear" | "setMinutes" | "setUTCMinutes" => 3,
                "setMonth" | "setUTCMonth" | "setSeconds" | "setUTCSeconds" => 2,
                "setHours" | "setUTCHours" => 4,
                _ => 1,
            };
            for &a in c.args.iter().take(count) {
                string_methods::to_prim(m, a, "Date setter ToNumber");
            }
            ret_prim(m, call, prim::NUM);
        }
        ("Date", Some("toJSON")) if c.spread.is_empty() => {
            // 21.4.4.37: ToPrimitive(this, number), then Invoke(this,
            // "toISOString"). Its arbitrary result is returned verbatim;
            // a nonfinite primitive time instead returns null.
            let recv = m.node_l("date");
            m.add_tok(recv, t);
            string_methods::to_prim(m, recv, "Date toJSON time");
            let a = m.atom("toISOString");
            let nested = m.calls.len() as CallId;
            let _nested = m.chain_call(
                call,
                0,
                recv,
                CallSite {
                    arg_list: crate::model::ArgList::Complete,
                    ordered_spreads: Vec::new(),
                    first_arg_fixed: false,
                    spread_pos: None,
                    this: ThisArg::Node(recv),
                    args: vec![],
                    spread: vec![],
                    ret: c.ret,
                    site: nested,
                    region: m.calls[call as usize].region,
                    fwd_of: None,
                    own_to: None,
                },
                move |m, tg, nested| {
                    m.cons(
                        tg,
                        Cons::MCall {
                            key: Key::Named(a),
                            call: nested,
                        },
                    )
                },
            );
            ret_prim(m, call, prim::NULL);
        }

        // WHATWG URL: serialization reads internal slots; arguments are
        // ignored. URLSearchParams' inputs alone undergo USVString.
        ("URL", Some("toString" | "toJSON")) if c.spread.is_empty() => ret_prim(m, call, prim::STR),
        ("URLSearchParams", Some(n @ ("get" | "getAll" | "has" | "delete" | "set" | "append")))
            if c.spread.is_empty() =>
        {
            let count = if matches!(n, "get" | "getAll") { 1 } else { 2 };
            for &a in c.args.iter().take(count) {
                string_methods::to_prim(m, a, "URLSearchParams USVString operand");
            }
            match n {
                "get" => ret_prim(m, call, prim::STR | prim::NULL),
                "has" => ret_prim(m, call, prim::BOOL),
                "getAll" => {
                    let out = site_tmpl(m, call, "Array");
                    let fa = m.field_any(out);
                    m.add_prim(fa, prim::STR);
                    ret_tok(m, call, out);
                }
                _ => ret_prim(m, call, prim::UNDEF),
            }
        }
        ("URLSearchParams", Some("toString")) if c.spread.is_empty() => {
            ret_prim(m, call, prim::STR)
        }
        ("URLSearchParams", Some("sort")) if c.spread.is_empty() => ret_prim(m, call, prim::UNDEF),
        ("URLSearchParams", Some("forEach")) if c.spread.is_empty() => {
            if let Some(&cb) = c.arg(0) {
                let recv = m.node_l("params");
                m.add_tok(recv, t);
                let text = m.node_l("param-string");
                m.add_prim(text, prim::STR);
                let this = c
                    .args
                    .get(1)
                    .copied()
                    .map(ThisArg::Node)
                    .unwrap_or(ThisArg::Undef);
                let args = vec![text, text, recv];
                cb_call_read(m, call, cb, this, args, ArgList::Complete, false);
            }
            ret_prim(m, call, prim::UNDEF);
        }
        (
            "URLSearchParams",
            Some(n @ ("keys" | "values" | "entries" | "@@__perry_wk_iterator")),
        ) if c.spread.is_empty() => {
            let text = m.node_l("param-string");
            m.add_prim(text, prim::STR);
            let vals = if matches!(n, "entries" | "@@__perry_wk_iterator") {
                entry_pairs(m, call, Some(text), text)
            } else {
                text
            };
            let it = iter_over(m, call, members::ANY_ITERATOR, vals);
            ret_tok(m, call, it);
        }
        // Encoding: input ToString for encode/encodeInto, but decode's
        // BufferSource/destination Uint8Array are validated via internal
        // slots, with no JS property reads or identity handout.
        ("TextCodec", Some("encode" | "encodeInto")) if c.spread.is_empty() => {
            if let Some(&src) = c.arg(0) {
                string_methods::to_prim(m, src, "TextEncoder source USVString");
            }
            if name == Some("encode") {
                let out = site_tmpl(m, call, "TypedArray");
                let fa = m.field_any(out);
                m.add_prim(fa, prim::NUM);
                ret_tok(m, call, out);
            } else {
                let out = site_tmpl(m, call, "Object()");
                for key in ["read", "written"] {
                    let a = m.atom(key);
                    let f = m.field(out, a);
                    m.add_prim(f, prim::NUM);
                }
                ret_tok(m, call, out);
            }
        }
        ("TextCodec", Some("decode")) if c.spread.is_empty() => {
            if let Some(&options) = c.arg(1) {
                string_methods::read_only(m, options, "stream");
            } // ToBoolean, no hooks.
            ret_prim(m, call, prim::STR);
        }
        // Node Timeout handles: no argument is consumed, callbacks/args
        // remain in the original registration; ref/refresh return this.
        ("Timer", Some("ref" | "unref" | "refresh" | "close")) if c.spread.is_empty() => {
            ret_tok(m, call, t)
        }
        ("Timer", Some("hasRef")) if c.spread.is_empty() => ret_prim(m, call, prim::BOOL),
        ("Timer", Some("@@__perry_wk_toPrimitive")) if c.spread.is_empty() => {
            ret_prim(m, call, prim::NUM)
        }
        ("Timer", Some("@@__perry_wk_dispose")) if c.spread.is_empty() => {
            ret_prim(m, call, prim::UNDEF)
        }
        // A primitive wrapper object runs the method of the primitive kind
        // it wraps, or its realm chain's (`wrapper_method`).
        (
            "BoxedNumber" | "BoxedString" | "BoxedBoolean" | "BoxedSymbol" | "BoxedBigInt",
            Some(n),
        ) => wrapper_method(m, t, what, n, call),
        ("RegExp", Some(n)) if string_methods::regexp_described(n) => {
            string_methods::regexp_method(m, t, n, call)
        }
        // A member `RegExp.prototype` does not own is its chain's
        // (`Object.prototype.toLocaleString` uses no argument) or absent
        // (the call throws before any argument is used).
        ("RegExp", Some(n)) if members::regexp_inherited(n).is_some() => {
            let p = members::regexp_inherited(n).expect("inherited");
            realm_born_method(m, t, p, n, call, &format!("argument of RegExp.{n}"))
        }
        // The same for a Date (21.4.4): `then`, read by a resolve function
        // (27.2.1.3.2), is `Object.prototype`'s or absent.
        ("Date", Some(n)) if members::date_inherited(n).is_some() => {
            let p = members::date_inherited(n).expect("inherited");
            realm_born_method(m, t, p, n, call, &format!("argument of Date.{n}"))
        }
        // The same for a URL or URLSearchParams (WHATWG URL 6.1, 6.2): a
        // member its prototype does not own (`onUpdate`, `then`) is
        // `Object.prototype`'s or absent, and the absent call throws before
        // any argument is used.
        ("URL" | "URLSearchParams", Some(n)) if members::url_inherited(what, n).is_some() => {
            let p = members::url_inherited(what, n).expect("inherited");
            realm_born_method(m, t, p, n, call, &format!("argument of {what}.{n}"))
        }
        // A member its chain declares as an accessor or a primitive
        // (`view.length()`): EvaluateCall (13.3.6.2) reads it and calls
        // what the read gave.
        (_, Some(n)) if members::declared_value_member(what, n) => {
            let recv = m.node_l("member-value-receiver");
            let read = m.node_l("member-value");
            let key = Key::Named(m.atom(n));
            let region = m.thrown;
            m.cons(
                recv,
                Cons::Load {
                    key,
                    dst: read,
                    region,
                },
            );
            m.cons(read, Cons::Call { call });
            m.add_tok(recv, t);
        }
        // The same for a view, a TextEncoder, a TextDecoder and a Timeout.
        (_, Some(n)) if members::object_proto_inherited(what, n).is_some() => {
            let p = members::object_proto_inherited(what, n).expect("inherited");
            realm_born_method(m, t, p, n, call, &format!("argument of {what}.{n}"))
        }
        (
            "Date" | "RegExp" | "URL" | "URLSearchParams" | "TextCodec" | "builtin" | "Timer",
            Some(n),
        ) if !n.starts_with("on") && n != "addEventListener" => {
            anyfall("builtin method argument", &what, &n);
            implicit_args(m, call, "builtin method argument", Protocol::Any);
            if what == "Date" && n == "toJSON" {
                // 21.4.4.37: ToPrimitive(this), then Invoke(this, "toISOString").
                let recv = m.node_l("date");
                m.add_tok(recv, t);
                to_prim(m, recv, "Date toJSON ToPrimitive");
                method_call(m, call, recv, "toISOString", vec![]);
            }
            if what == "RegExp" && regexp_species(n) {
                regexp_species_constructor(m, t, call);
            }
            match (what, n) {
                // 22.2.6.17: the source and the flags, joined.
                ("RegExp", "toString") => ret_prim(m, call, prim::STR),
                // B.2.4.1 step 4: RegExpInitialize returns the receiver.
                ("RegExp", "compile") => ret_tok(m, call, t),
                // ECMA-402 20.4.1 - 20.4.3: FormatDateTime.
                ("Date", "toLocaleString" | "toLocaleDateString" | "toLocaleTimeString") => {
                    ret_prim(m, call, prim::STR)
                }
                // 21.4.4.45: OrdinaryToPrimitive, never an object.
                ("Date", "@@__perry_wk_toPrimitive") => ret_prim(m, call, prim::ALL),
                _ => ret_undescribed(m, call),
            }
        }
        // A view of the receiver's bytes: a Buffer, as the receiver is (not
        // a container of primitives).
        ("Buffer", Some("subarray" | "slice")) => typed_array_methods::buffer_view(m, t, call),
        // The receiver, filled or byte-swapped in place.
        ("Buffer", Some("fill" | "swap16" | "swap32" | "swap64")) => {
            implicit_args(m, call, "buffer method argument", Protocol::Any);
            ret_tok(m, call, t);
        }
        // A `Buffer.prototype` method the runtime declares the effects of.
        ("Buffer", Some(n)) if effects::declared_at("Buffer.prototype", n).is_some() => {
            let e = effects::declared_at("Buffer.prototype", n).expect("declared");
            effects::run_native(m, e, t, call);
        }
        // A method only `Uint8Array.prototype` holds (`toBase64`, `toHex`,
        // `setFromBase64`, `setFromHex`), on a typed array or a Buffer: its
        // declaration runs. A typed array's template does not keep its kind;
        // on another kind the lookup is `undefined` and the call throws
        // before any of it: the declaration is a superset.
        ("TypedArray" | "Buffer", Some(n))
            if effects::declared_at("Uint8Array.prototype", n).is_some() =>
        {
            let e = effects::declared_at("Uint8Array.prototype", n).expect("declared");
            effects::run_native(m, e, t, call);
        }
        // A key no object of the Buffer's chain holds: [[Get]] is
        // `undefined`, the call throws before its arguments are used
        // (10.1.8.1, 13.3.6.2 EvaluateCall, 7.3.14 Call), unless the
        // program wrote it there.
        ("Buffer", Some(n))
            if crate::builtins::loads::view_member_absent(Some("Buffer"), n)
                && !{
                    let a = m.atom(n);
                    intrinsic_written(m, a)
                } => {}
        ("Buffer", _) => {
            anyfall("buffer method argument", &what, &name);
            implicit_args(m, call, "buffer method argument", Protocol::Any);
            ret_undescribed(m, call);
        }
        ("TypedArray", Some(n)) if typed_array_methods::method(m, t, n, call) => {}
        ("ArrayBuffer", Some("slice")) if c.spread.is_empty() => {
            typed_array_methods::buffer_slice(m, t, "ArrayBuffer", call)
        }
        ("SharedArrayBuffer", Some("slice")) if c.spread.is_empty() => {
            typed_array_methods::buffer_slice(m, t, "SharedArrayBuffer", call)
        }
        (
            "TypedArray" | "ArrayBuffer" | "SharedArrayBuffer",
            Some(n @ ("transfer" | "transferToFixedLength" | "resize" | "grow")),
        ) => {
            let r = m.reason("B2 buffer transfer/resize");
            m.mark_hard(t, Hard::B2BufferResize, r);
            implicit_args(m, call, "buffer resize argument", Protocol::ToPrimitive);
            if matches!(n, "resize" | "grow") {
                // 25.1.6.6, 25.2.5.3: `undefined`.
                ret_prim(m, call, prim::UNDEF);
            } else {
                // ArrayBufferCopyAndDetach (25.1.3.3) allocates the result:
                // a new ArrayBuffer without the receiver's properties.
                // `transfer` keeps a resizable receiver's maximum length.
                let out = site_tmpl(m, call, "ArrayBuffer");
                if n == "transfer" {
                    let r = m.reason("B4 transfer keeps resizability");
                    m.mark_hard(out, Hard::B4Resizable, r);
                }
                ret_tok(m, call, out);
            }
        }
        // DataView.prototype get*/set* (ECMA-262 25.3.4.5-25.3.4.26, GetViewValue
        // and SetViewValue 25.3.1.5/25.3.1.6): ToIndex of the offset and
        // ToNumber / ToBigInt of a stored value (ToPrimitive on an object),
        // ToBoolean of `littleEndian` (no call). A get is a Number, a BigInt
        // for the 64-bit integer kinds; a set is undefined. A spread argument
        // may land at any position: ToPrimitive on its elements.
        ("DataView", Some(n)) if dataview_access(n).is_some() => {
            let (get, big) = dataview_access(n).expect("the guard found it");
            let r = m.reason("DataView offset / value conversion");
            let converted = if get { 1 } else { 2 };
            for &a in c.args.iter().take(converted).chain(c.spread.iter()) {
                m.cons(
                    a,
                    Cons::Implicit {
                        reason: r,
                        proto: Protocol::ToPrimitive,
                        region: m.thrown,
                    },
                );
            }
            let p = match (get, big) {
                (true, true) => prim::BIGINT,
                (true, false) => prim::NUM,
                (false, _) => prim::UNDEF,
            };
            // Rule R-DV-KIND-READ: an integer get is an integer Number in
            // the element type's whole interval, never -0 or NaN (25.3.1.5
            // GetViewValue step 13, 25.1.3.17 RawBytesToNumeric, Table 73),
            // whatever the bytes and the byte order. Float and BigInt kinds
            // have none. A call that throws (offset out of range, detached
            // buffer) returns nothing.
            let kind = dataview_int_range(n)
                .filter(|_| get && !big)
                .map(|(lo, hi)| {
                    let hi = if m.dv_kind_sabotage && n == "getUint8" {
                        127
                    } else {
                        hi
                    };
                    crate::model::Rg {
                        num: crate::model::Iv::int(lo, hi),
                        chr: crate::model::range::CHAR_ANY,
                        frac: false,
                    }
                });
            let saved = match kind {
                Some(rg) => m.cur_range.replace(rg),
                None => m.cur_range,
            };
            ret_prim(m, call, p);
            m.cur_range = saved;
        }
        // R-BUF-INHERITED: an ArrayBuffer, SharedArrayBuffer or DataView
        // owns no property (25.1.4.1 AllocateArrayBuffer, 25.2.2.1, 25.3.2.1:
        // internal slots only), so a member its prototype does not own
        // (`toLocaleString`, `toString`, `valueOf`, `hasOwnProperty`, `then`)
        // is its realm chain's (`Object.prototype`'s, 20.1.3) or absent, as
        // for a Date: `Object.prototype.toLocaleString` (20.1.3.5) invokes
        // `this.toString()` and uses no argument.
        ("DataView" | "ArrayBuffer" | "SharedArrayBuffer", Some(n))
            if members::ownless_inherited(what, n).is_some() =>
        {
            let p = members::ownless_inherited(what, n).expect("inherited");
            realm_born_method(m, t, p, n, call, &format!("argument of {what}.{n}"))
        }
        // A method the buffer's or DataView's prototype chain declares
        // (`slice` spread, `toString`): its arguments converted,
        // its result unknown.
        ("DataView" | "ArrayBuffer" | "SharedArrayBuffer", Some(n))
            if !crate::builtins::loads::buffer_member_absent(m, Some(what), n) =>
        {
            anyfall("buffer method argument", &what, &n);
            implicit_args(m, call, "buffer method argument", Protocol::Any);
            ret_undescribed(m, call);
        }
        // A key neither the buffer's own prototype nor `Object.prototype`
        // declares (`buffer_member_absent`; `@@iterator` among them: a
        // buffer is not iterable): the lookup is `undefined` and the call
        // throws a fresh TypeError. Nothing runs and nothing escapes. A key
        // a program store may have written onto a builtin prototype was
        // already answered by `own_method_inner` (the receiver is described:
        // the written method runs now, or on the replay of the miss).
        ("DataView" | "ArrayBuffer" | "SharedArrayBuffer", Some(_)) => {}
        // A key neither `%TypedArray%.prototype` nor `Object.prototype`
        // declares: the lookup is `undefined` and the call throws a fresh
        // TypeError; nothing runs and nothing escapes (as for a buffer above).
        ("TypedArray", Some(n)) if crate::builtins::loads::typed_array_member_absent(m, n) => {}
        ("TypedArray", Some(_)) => {
            implicit_args(m, call, "typed array method argument", Protocol::Any);
            match name {
                // 23.2.3.34, the function `Array.prototype.toString`
                // (23.1.3.36): what the receiver's `join` returns, or
                // %Object.prototype.toString% of it.
                Some("toString") => {
                    let recv = m.node_l("typed-array");
                    m.add_tok(recv, t);
                    let joined = method_call(m, call, recv, "join", vec![]);
                    let ret = m.calls[call as usize].ret;
                    m.edge(joined, ret);
                    ret_prim(m, call, prim::STR);
                }
                // 23.2.3.31: the elements' texts, joined.
                Some("toLocaleString") => ret_prim(m, call, prim::STR),
                _ => ret_undescribed(m, call),
            }
        }
        (
            "primbox" | "arraybox" | "keys" | "json" | "descriptor" | "descriptors" | "groups"
            | "fromEntries" | "hostrecord" | "stringrecord" | "nullrecord",
            Some(n),
        ) => match members::box_chain(kind) {
            members::BoxChain::Array | members::BoxChain::Unknown => {
                array_method(m, t, Some(n), call)
            }
            // No `Array.prototype` on the chain (`box_chain`): past the own
            // values (never callable) an ordinary object finds
            // `Object.prototype`'s methods, run through the chain, and any
            // other key absent (final, `locked_read`); a null-prototype
            // object finds nothing (a TypeError).
            members::BoxChain::Object => undescribed_method(
                m,
                Family::Object,
                t,
                n,
                call,
                &format!("argument of {kind}.{n}"),
            ),
            members::BoxChain::Null => {}
        },
        // A method the realm declares the effects of on the kind's own
        // prototype (`FinalizationRegistry.prototype.register`): its
        // declaration runs; a key the program or unknown code wrote on the
        // chain calls what was written (`intrinsic_unwritten`).
        (_, Some(n)) if effects::declared_at(&format!("{kind}.prototype"), n).is_some() => {
            let e = effects::declared_at(&format!("{kind}.prototype"), n).expect("declared");
            effects::run_native(m, e, t, call);
            let a = m.atom(n);
            if !intrinsic_unwritten(m, fam, Some(kind), a, NativeMiss::Call(t, call)) {
                unknown_method(m, call, &format!("argument of a written method {n}"));
            }
        }
        (_, Some(n)) => undescribed_method(m, fam, t, n, call, &format!("argument of {kind}.{n}")),
    }
}

/// A name-keyed fold's helper on a receiver of its own kind `brand`
/// (`Gen::name_fold_call`; perry weakref.rs `js_finreg_register` /
/// `js_finreg_unregister`, the bodies the prototype methods call too): what
/// the realm declares of the prototype method of that name, when it does
/// (`FinalizationRegistry.prototype.register` keeps the held value in
/// `[[held]]`, `WeakRef.prototype.deref` reads `[[target]]` or gives
/// `undefined`); else the fold's own operands are its whole model.
pub(crate) fn name_fold_own(m: &mut Model, t: Tok, brand: &str, key: Key, call: CallId) {
    let Key::Named(a) = key else { return };
    let n = m.atoms[a as usize].to_string();
    if let Some(e) = effects::declared_at(&format!("{brand}.prototype"), &n) {
        effects::run_native(m, e, t, call);
    }
}

/// A DataView.prototype accessor method (ECMA-262 25.3.4): `(is a get, is a
/// 64-bit BigInt kind)`.
pub(crate) fn dataview_access(n: &str) -> Option<(bool, bool)> {
    match n {
        "getInt8" | "getUint8" | "getInt16" | "getUint16" | "getInt32" | "getUint32"
        | "getFloat16" | "getFloat32" | "getFloat64" => Some((true, false)),
        "getBigInt64" | "getBigUint64" => Some((true, true)),
        "setInt8" | "setUint8" | "setInt16" | "setUint16" | "setInt32" | "setUint32"
        | "setFloat16" | "setFloat32" | "setFloat64" => Some((false, false)),
        "setBigInt64" | "setBigUint64" => Some((false, true)),
        _ => None,
    }
}

/// Rule R-DV-KIND-READ: the interval of an integer `DataView.prototype`
/// get (ECMA-262 Table 73 element types). Float and BigInt kinds: none.
pub(crate) fn dataview_int_range(n: &str) -> Option<(i64, i64)> {
    Some(match n {
        "getInt8" => (-128, 127),
        "getUint8" => (0, 255),
        "getInt16" => (-32768, 32767),
        "getUint16" => (0, 65535),
        "getInt32" => (i64::from(i32::MIN), i64::from(i32::MAX)),
        "getUint32" => (0, i64::from(u32::MAX)),
        _ => return None,
    })
}

/// `postMessage(v, transfer)` of a Worker (`worker_method`) and of the
/// Worker global (WGPOST, builtins.rs: perry-stdlib worker_surface.rs
/// `web_worker_post_message` ignores `this` and calls the same
/// `js_worker_threads_post_message`): StructuredSerialize of `v`, the
/// transfer list's items detached, `undefined` returned. A call with a
/// spread argument is not this (the callers keep the generic path).
pub(in crate::builtins) fn worker_post_message(m: &mut Model, call: CallId) {
    let c = m.calls[call as usize].clone();
    if let Some(&v) = c.arg(0) {
        let r = m.reason("Worker postMessage value cloned");
        m.cons(
            v,
            Cons::Implicit {
                reason: r,
                proto: Protocol::Clone,
                region: m.thrown,
            },
        );
    }
    if let Some(&tl) = c.arg(1) {
        transfer_list(m, call, tl);
    }
    ret_prim(m, call, prim::UNDEF);
}

/// Worker and MessagePort postMessage read an Array by index and iterate
/// other lists. A node can carry both kinds, directly or in options.transfer.
/// Join both reads for B3, even when an Array replaces its iterator.
pub(in crate::builtins) fn transfer_list(m: &mut Model, call: CallId, tl: NodeId) {
    let rb = m.reason("B3 transfer list");
    let ta = m.atom("transfer");
    let option = m.node_l("transfer-option");
    m.cons(
        tl,
        Cons::Load {
            key: Key::Named(ta),
            dst: option,
            region: m.thrown,
        },
    );
    for list in [tl, option] {
        let items = iterate(m, call, list);
        let key = m.elem_key();
        m.cons(
            list,
            Cons::Load {
                key,
                dst: items,
                region: m.thrown,
            },
        );
        m.cons(
            items,
            Cons::Hard {
                kind: Hard::B3Transfer,
                reason: rb,
            },
        );
    }
}

/// W-HOST (LADDER18): a method of the host Worker `t` (perry-stdlib
/// worker_threads/worker_surface.rs, worker_pump.rs; Node worker_threads,
/// HTML Workers). `false`: a member this does not describe (generic).
/// - `postMessage(v, transfer)`: StructuredSerialize of `v` (a [[Get]] of
///   every own value, own getters run, deep; nothing is stored into `v`,
///   nothing is called); the transfer list's items (a list, or the
///   `transfer` of an options object) are detached.
/// - `addEventListener(type, cb)`: the runtime calls `cb` with an event of
///   `[[WorkerEvent]]`: a message's with `this` = the Worker
///   (`call_message_callback1`), any other's with the plain receiver.
/// - `on` / `once` / `addListener` / `prependListener` /
///   `prependOnceListener(type, cb)`: `cb` is called with the plain call
///   receiver and the payload `[[WorkerPayload]]` (`js_closure_call1`).
/// - A throw of a listener is reported by the host (`host_report`).
/// - `removeEventListener` / `off` / `removeListener` /
///   `removeAllListeners`, `ref`, `unref`: compare or flip host state, call
///   nothing; `terminate()` calls nothing and returns a Promise.
fn worker_method(m: &mut Model, t: Tok, n: &str, call: CallId) -> bool {
    let c = m.calls[call as usize].clone();
    if !c.spread.is_empty() {
        return false;
    }
    match n {
        "postMessage" => worker_post_message(m, call),
        "addEventListener"
        | "on"
        | "once"
        | "addListener"
        | "prependListener"
        | "prependOnceListener" => {
            let web = n == "addEventListener";
            let slot = if web { "WorkerEvent" } else { "WorkerPayload" };
            let a = effects::internal_atom(m, slot);
            let payload = m.field_r(t, a);
            let this = m.node_l("worker-listener-this");
            // A message listener runs with `this` = the Worker
            // (`call_message_callback1`), any other with the plain call
            // receiver (`js_closure_call1`).
            if web {
                m.add_tok(this, t);
            }
            m.add_prim(this, prim::UNDEF);
            if let Some(&cb) = c.arg(1) {
                let host = m.host_report;
                cb_run_in(
                    m,
                    call,
                    cb,
                    ThisArg::Node(this),
                    vec![payload],
                    ArgList::Unstated,
                    host,
                );
            }
            if web {
                ret_prim(m, call, prim::UNDEF);
            } else {
                ret_tok(m, call, t);
            }
        }
        "removeEventListener"
        | "off"
        | "removeListener"
        | "removeAllListeners"
        | "ref"
        | "unref" => {
            if n == "removeEventListener" || n == "ref" || n == "unref" {
                ret_prim(m, call, prim::UNDEF);
            } else {
                ret_tok(m, call, t);
            }
        }
        "terminate" => {
            let pr = site_tmpl(m, call, "Promise");
            // worker_pump resolves a pending termination with the exit
            // code. worker_terminate_by_id resolves an already stopped
            // worker immediately with undefined.
            let value = promise_value(m, pr);
            m.add_prim(value, prim::NUM | prim::UNDEF);
            ret_tok(m, call, pr);
        }
        _ => return false,
    }
    true
}
