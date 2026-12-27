//! Objects a builtin call creates at its site: templates, views, arrays and
//! ToObject wrappers.

use crate::builtins::*;

/// A value the host structured-clones into a listener it calls
/// (StructuredDeserialize, HTML 2.7.6; perry-runtime thread/clone_read.rs):
/// fresh ordinary objects and arrays, Map, Set, Date, RegExp, Error,
/// ArrayBuffer and typed arrays, born at `call`, each holding the others
/// and any primitive; never a program object, function or prototype. The
/// solve-time twin of `Gen::message_clone_tree` (a Worker's message). The
/// realm declares the birth as `%ProcessEventClone%` (perry-runtime
/// process/ipc.rs: births `Date`).
pub(crate) fn clone_tree(m: &mut Model, call: CallId) -> Vec<Tok> {
    let mut tree = Vec::new();
    for what in [
        "json",
        "Array",
        "Map",
        "Set",
        "Date",
        "RegExp",
        "Error",
        "ArrayBuffer",
        "TypedArray",
    ] {
        tree.push(site_tmpl(m, call, what));
    }
    for &o in &tree {
        let fa = m.field_any(o);
        m.add_prim(fa, prim::ALL);
        for &x in &tree {
            m.add_tok(fa, x);
        }
    }
    tree
}

/// A per-call-site template (solve-time births: promises, arrays …).
pub(in crate::builtins) fn site_tmpl(m: &mut Model, call: CallId, what: &'static str) -> Tok {
    site_tmpl_in(m, call, what, None)
}

/// `site_tmpl` for the object `call` returns, and nothing else holds
/// first, whose contents come from the call operands `need`: born in
/// `Model::birth_ctx_result`'s context (rule SINKBIRTH).
/// Rule NEWNATIVE: the object `new F(..)` of a constructible native
/// function `F` allocates before its body runs (ECMA-262 10.2.2
/// [[Construct]] step 3: OrdinaryCreateFromConstructor, an ordinary
/// object; perry-runtime's generic construct of a native closure), born at
/// `call`. Its prototype is given apart (`Get(newTarget, "prototype")`).
pub(crate) fn native_new_instance(m: &mut Model, call: CallId) -> Tok {
    site_tmpl(m, call, "hostrecord")
}

pub(crate) fn site_tmpl_result(m: &mut Model, call: CallId, what: &'static str, need: u32) -> Tok {
    site_tmpl_in(m, call, what, Some(need))
}

/// `site_tmpl` for an object whose contents come from the call operands
/// `need` alone, not necessarily its result's only holder: born in
/// `Model::birth_ctx_image`'s context (rule R-RUN-IMAGE).
pub(crate) fn site_tmpl_image(m: &mut Model, call: CallId, what: &'static str, need: u32) -> Tok {
    let site = m.calls[call as usize].site;
    let tm = site_template(m, site, what, false, false, None);
    let ctx = m.birth_ctx_image(call, need);
    m.site_tok(tm, ctx)
}

fn site_tmpl_in(m: &mut Model, call: CallId, what: &'static str, result: Option<u32>) -> Tok {
    let born = |m: &mut Model, what: &'static str| {
        let site = m.calls[call as usize].site;
        let tm = site_template(m, site, what, false, false, None);
        let ctx = match result {
            Some(need) => m.birth_ctx_result(call, need),
            None => m.birth_ctx(call),
        };
        m.site_tok(tm, ctx)
    };
    let t = born(m, what);
    // A view born without a buffer argument allocates its own
    // (23.2.5.1.1 AllocateTypedArray, 23.2.5.1.6 AllocateTypedArrayBuffer):
    // one ArrayBuffer per birth site.
    if matches!(what, "TypedArray" | "Buffer" | "DataView") {
        let ab = born(m, "ArrayBuffer");
        let f = viewed_buffer(m, t);
        m.add_tok(f, ab);
    }
    t
}

/// Rule PXDEFINE: the descriptor object a `defineProperty` trap call
/// `call` is passed (10.5.6 step 6, 6.2.6.4 FromPropertyDescriptor of the
/// data descriptor of an ordinary [[Set]], 10.1.9.2 steps 2.d / 2.e): a new
/// ordinary object, one per trap call, with `value` ⊇ `value`, the Boolean
/// `writable`, `enumerable`, `configurable` (step 2.e; 2.d passes `value`
/// alone) and no `get` / `set`.
pub(crate) fn trap_descriptor(m: &mut Model, call: CallId, value: NodeId) -> Tok {
    let tm = site_template(m, call, "descriptor", false, false, None);
    let ctx = m.birth_ctx(call);
    let t = m.site_tok(tm, ctx);
    let va = m.atom("value");
    let fv = m.field(t, va);
    m.edge(value, fv);
    for name in ["writable", "enumerable", "configurable"] {
        let a = m.atom(name);
        let f = m.field(t, a);
        m.add_prim(f, prim::BOOL | prim::UNDEF);
    }
    for name in ["get", "set"] {
        let a = m.atom(name);
        let f = m.field(t, a);
        m.add_prim(f, prim::UNDEF);
    }
    t
}

/// Rule PXAPPLY: the argument list Array a Proxy trap is passed
/// (CreateArrayFromList, 7.3.16), born at `call`.
pub(crate) fn trap_args_array(m: &mut Model, call: CallId) -> Tok {
    site_tmpl_born(m, call, "Array", false, false)
}

/// The view of `what` born at `call` whose [[ViewedArrayBuffer]] its
/// birth writes itself (`Cons::ViewedBuffer`).
pub(in crate::builtins) fn site_view(m: &mut Model, call: CallId, what: &'static str) -> Tok {
    site_tmpl_born(m, call, what, false, false)
}

/// The view `t`'s [[ViewedArrayBuffer]] (`VIEWED_BUFFER`): the ArrayBuffer
/// its birth made or was given, which `.buffer` returns (23.2.3.2,
/// 25.3.4.1), never the view itself.
pub(crate) fn viewed_buffer(m: &mut Model, t: Tok) -> NodeId {
    let a = m.internal_atom(VIEWED_BUFFER);
    m.field(t, a)
}

/// The ArrayBuffer of Node's Buffer pool (lib/buffer.js `allocPool`):
/// `Buffer.from(string | array | buffer)`, `Buffer.allocUnsafe`,
/// `Buffer.concat` and `fs.readFileSync` may all view the same pool, so
/// one token stands for it and for the buffer a larger such birth makes.
pub(crate) fn buffer_pool(m: &mut Model) -> Tok {
    let tm = site_template(m, CallId::MAX, "ArrayBuffer", false, false, None);
    m.tok(TokKind::Obj(tm, NO_CTX))
}

/// A per-call-site Array born without holes: the builtin that makes it
/// writes every index below its length, or exactly the indices of a source
/// whose holes it carries over (`collections::array_method`). Later stores
/// mark their own holes as on any array.
pub(in crate::builtins) fn site_dense_arr(m: &mut Model, call: CallId) -> Tok {
    site_tmpl_born(m, call, "DenseArray", true, false)
}

/// `site_dense_arr` for the object `call` returns, born in
/// `Model::birth_ctx_result`'s context (rule SINKBIRTH): the default
/// result of a species declaration that keeps the receiver's indices
/// (`map`): an element at each index the receiver has, its holes carried
/// over.
pub(crate) fn site_dense_arr_result(m: &mut Model, call: CallId, need: u32) -> Tok {
    let site = m.calls[call as usize].site;
    let tm = site_template(m, site, "DenseArray", true, false, None);
    let ctx = m.birth_ctx_result(call, need);
    m.site_tok(tm, ctx)
}

/// The Array `Array.prototype.slice` bears from an Array receiver, with
/// `Model::array_reps` on a plain one (`TmplKind::Arr::plain`): the default
/// species arm of `js_array_slice` (`array::species::
/// array_species_create`) allocates a fresh `GC_TYPE_ARRAY` with its elements
/// at the front (`js_array_alloc_with_length`), never a lazy header, never
/// frozen, and copies the receiver's slots (its holes with them). A program
/// species constructor's result is another value of the call
/// (`species_from`), with its own token; a realm constructor other than
/// `%Array%` makes this token's value itself, so `bindings::arr_rep` admits
/// the token only while `derive::exact_array` holds. No birth length is
/// recorded: the rep's floor is 0. `PERRY_FACTS_SLICE_BIRTHS=0` keeps the
/// dense, not plain, birth.
pub(in crate::builtins) fn site_slice_arr(m: &mut Model, call: CallId) -> Tok {
    let reps = m.array_reps;
    site_tmpl_born(m, call, "DenseArray", true, reps)
}

/// `PERRY_FACTS_SLICE_BIRTHS=0` (`off`, `false`): a `slice` result is no
/// plain Array (`site_slice_arr`).
pub(crate) fn slice_births_enabled() -> bool {
    !matches!(
        std::env::var("PERRY_FACTS_SLICE_BIRTHS").as_deref(),
        Ok("0") | Ok("off") | Ok("false")
    )
}

/// The Array `new Array(...)` or `Array(...)` births (`BuiltinNs::Array`):
/// `js_array_constructor*` allocates a fresh `GC_TYPE_ARRAY` with its
/// elements at the front, of at least its recorded birth length
/// (`solve::arr_len`), so with `Model::array_reps` on it is plain
/// (`TmplKind::Arr::plain`). The receiver of a fused fill
/// (`SiteBirth::hole_free`, `Gen::call_with`) is born hole-free.
pub(in crate::builtins) fn site_new_array(m: &mut Model, call: CallId) -> Tok {
    let site = m.calls[call as usize].site;
    let birth = m.arr_len_at_site.get(&site).copied().unwrap_or_default();
    let reps = m.array_reps;
    let hole_free = reps && (birth.hole_free || birth.one_elem || m.arr_dense_sabotage);
    site_tmpl_born(m, call, "Array", hole_free, reps)
}

/// The template of `what` born at `call`'s source site. The key holds
/// `plain` (REVIEW-p4l1 R1): a call whose callee holds two builtins
/// (`const f = c ? Array : JSON.parse; f(s)`) births one template per
/// kind, so a lazy JSON array never shares the plain `Array` birth's
/// template, and only a plain birth ever makes or finds a plain template.
pub(crate) fn site_tmpl_born(
    m: &mut Model,
    call: CallId,
    what: &'static str,
    hole_free: bool,
    plain: bool,
) -> Tok {
    // Keyed by the SOURCE call site: calls derived while solving (bindings
    // through relays, protocol touches) share their origin's template.
    let site = m.calls[call as usize].site;
    let tm = site_template(m, site, what, hole_free, plain, None);
    let ctx = m.birth_ctx(call);
    m.site_tok(tm, ctx)
}

/// Array literal allocated by a realm declaration. Several literal expressions
/// in one native call have distinct source locations and allocation templates.
pub(in crate::builtins) fn declared_array(
    m: &mut Model,
    call: CallId,
    entry: &'static str,
    offset: usize,
    len: usize,
) -> Tok {
    let site = m.calls[call as usize].site;
    let tm = site_template(m, site, "Array", true, false, Some((entry, offset)));
    m.ordinary_arrays.insert(tm);
    m.arr_birth_len.insert(tm, len as i64);
    let ctx = m.birth_ctx(call);
    m.site_tok(tm, ctx)
}

/// One of the several objects of kind `what` a builtin's one call makes
/// beside its result: part `part` of the operation that makes it, a template
/// of its own per (site, part).
pub(in crate::builtins) fn site_part(
    m: &mut Model,
    call: CallId,
    what: &'static str,
    hole_free: bool,
    part: (&'static str, usize),
) -> Tok {
    let site = m.calls[call as usize].site;
    let tm = site_template(m, site, what, hole_free, false, Some(part));
    let ctx = m.birth_ctx(call);
    m.site_tok(tm, ctx)
}

/// The array `slice` or `concat` makes at `call` when it keeps positions
/// (`solve/index_copy.rs`): a template of its own beside what any other
/// method makes at the site (a computed name), so only the copy fills it.
pub(in crate::builtins) fn site_index_copy(
    m: &mut Model,
    call: CallId,
    dense: bool,
    plain: bool,
) -> Tok {
    let site = m.calls[call as usize].site;
    let what = if dense { "DenseArray" } else { "Array" };
    let tm = site_template(m, site, what, dense, plain, Some(("index-copy", 0)));
    let ctx = m.birth_ctx(call);
    m.site_tok(tm, ctx)
}

/// The template of `what` born at source site `site` (`site_tmpl_born`).
fn site_template(
    m: &mut Model,
    site: CallId,
    what: &'static str,
    hole_free: bool,
    plain: bool,
    literal: Option<(&'static str, usize)>,
) -> TmplId {
    let site = if m.finite_fallback {
        m.fallback_origin(site)
    } else {
        site
    };
    let key = (site, what, plain, literal);
    if let Some(&t) = m.site_tmpls.get(&key) {
        return m.tmpl_of(t).expect("site template");
    }
    let tm = m.tmpls.len() as TmplId;
    let kind = if what == "Array" || hole_free {
        TmplKind::Arr {
            module: u32::MAX,
            site,
            hole_free,
            plain,
        }
    } else {
        TmplKind::BObj {
            module: u32::MAX,
            site,
            what,
        }
    };
    m.tmpls.push(Template {
        kind,
        display: format!("{what}@call{site}"),
        birth_keys: vec![],
        definite: vec![],
        declared: Vec::new(),
        reserved: Vec::new(),
        inert_definite: Vec::new(),
        inert_reads: Vec::new(),
        parent: None,
        ctor: None,
        native_parent: None,
        accessor_keys: vec![],
        has_computed_members: false,
        named_writes: false,
        field_init: None,
        proto_members: vec![],
        parent_value: None,
        parent_links: Vec::new(),
        null_proto: false,
        chain_miss: false,
        chain_miss_open: false,
        species: None,
        per_evaluation: false,
        static_methods: Vec::new(),
    });
    // The birth length is the `new Array(k)` birth's: with array reps on,
    // only the plain template's (`site_new_array`).
    if literal.is_none() && what == "Array" && plain == m.array_reps {
        if let Some(k) = m.arr_len_at_site.get(&site).and_then(|b| b.len) {
            m.arr_birth_len.insert(tm, k);
        }
        // A push-filled `new Array()` is born with its final length.
        if let Some(&fill) = m.push_fill_new_sites.get(&site) {
            crate::push_fills::born(m, tm, fill);
        }
    }
    let t = m.tok(TokKind::Obj(tm, NO_CTX));
    m.site_tmpls.insert(key, t);
    tm
}

/// ToObject(`v`) (ECMA-262 7.1.18) into a new node (`to_object_into`),
/// its wrapper objects born at `call` (one per primitive kind, as
/// `method_on_prim` names them). One node per (`v`, wrapper tokens)
/// (`Model::to_objects`): a body that runs once per receiver of its call
/// reads the same conversion each time.
pub(crate) fn to_object(m: &mut Model, v: NodeId, call: CallId) -> NodeId {
    let ts = ["BoxedNumber", "BoxedString", "BoxedBoolean", "Object(prim)"]
        .map(|what| site_tmpl(m, call, what));
    if let Some(&to) = m.to_objects.get(&(v, ts)) {
        return to;
    }
    let ws = ts.map(|t| {
        let w = m.node_l("to-object-wrapper");
        m.add_tok(w, t);
        (t, w)
    });
    let to = m.node_l("to-object");
    to_object_into(m, v, ws, to);
    m.to_objects.insert((v, ts), to);
    to
}

/// `Object(value)` / `new Object(value)` with Object itself as NewTarget
/// (ECMA-262 20.1.1.1): for `undefined` or `null`, or no argument, a new
/// ordinary object (`OrdinaryObjectCreate(%Object.prototype%)`, the
/// `Object()` template); for any other value ToObject(value) (7.1.18): the
/// object itself, or a wrapper of the primitive's kind (`to_object`). With
/// spread arguments the first argument is not one node: `None`. The
/// receiver is not read: every run of the call after the first states the
/// same result (`Model::object_ctors`).
pub(crate) fn object_ctor_result(m: &mut Model, call: CallId) -> Option<()> {
    let c = m.calls[call as usize].clone();
    if !c.spread.is_empty() {
        return None;
    }
    let ordinary = site_tmpl(m, call, "Object()");
    let Some(&v) = c.args.first() else {
        m.add_tok(c.ret, ordinary);
        return Some(());
    };
    let to = to_object(m, v, call);
    if !m.object_ctors.insert((call, ordinary, to)) {
        return Some(());
    }
    m.edge(to, c.ret);
    let o = m.node_l("object-ctor-ordinary");
    m.add_tok(o, ordinary);
    m.cons(
        v,
        Cons::Guard {
            test: crate::model::guard::NULLISH,
            from: o,
            dst: c.ret,
        },
    );
    Some(())
}

/// `to` ⊇ ToObject(`v`) (ECMA-262 7.1.18): `v`'s objects as they are
/// (`Cons::Objects`), and for each primitive kind `v` may hold the wrapper
/// of that kind (`wrappers`: token and the node holding it, in the order
/// Number, String, Boolean, BigInt-or-Symbol, the guards `BOXED_NUM`,
/// `BOXED_STR`, `BOXED_BOOL`, `BOXED_OTHER`); `undefined` / `null` throw
/// and add nothing. The primitive itself never reaches `to`. A String
/// wrapper's own indices hold its characters (22.1.1.1 String exotic
/// objects): the String wrapper's elements are strings.
pub(crate) fn to_object_into(m: &mut Model, v: NodeId, wrappers: [(Tok, NodeId); 4], to: NodeId) {
    let chars = m.num_fields(wrappers[1].0);
    m.add_prim(chars, prim::STR);
    m.cons(v, Cons::Objects { dst: to });
    for (test, (_, from)) in [
        guard::BOXED_NUM,
        guard::BOXED_STR,
        guard::BOXED_BOOL,
        guard::BOXED_OTHER,
    ]
    .into_iter()
    .zip(wrappers)
    {
        m.cons(
            v,
            Cons::Guard {
                test,
                from,
                dst: to,
            },
        );
    }
}

/// The objects `JSON.parse` makes at `call`: ordinary objects and arrays
/// (`members::box_chain`), as `Gen::json_value` models them, whose fields
/// and elements are such objects or primitives.
///
/// `positions`: the objects are position classes (`solve::json_pos`); a
/// reviver parse keeps one object token for the whole tree.
/// Without a reviver the primitives are strings, numbers, booleans and
/// null (25.5.1 ParseJSON: JSON text has no other value); a reviver's
/// results are any value (25.5.1.1 InternalizeJSONProperty).
pub(crate) fn json_value(
    m: &mut Model,
    call: CallId,
    positions: bool,
    reviver: bool,
) -> (Tok, Tok) {
    let j = site_tmpl(m, call, "json");
    let ja = site_tmpl(m, call, "Array");
    if positions {
        m.json_root(j, ja);
        return (j, ja);
    }
    let vals = if reviver { prim::ALL } else { prim::JSON };
    // Without a reviver the result `j` / `ja` is no value inside its own
    // tree (`Model::json_inner`): every nested object or array is `io` /
    // `ia`. A reviver runs with every object of the tree as its `this` and
    // its results replace values anywhere (25.5.1.1
    // InternalizeJSONProperty): one token for the whole tree.
    let (io, ia) = match reviver {
        true => (j, ja),
        false => m.json_inner(j, ja),
    };
    for o in [j, ja, io, ia] {
        let f = m.field_any(o);
        m.add_prim(f, vals);
        m.add_tok(f, io);
        m.add_tok(f, ia);
    }
    (j, ja)
}

/// `JSON.parse(text, reviver)`: InternalizeJSONProperty (ECMA-262 25.5.1.1)
/// on each object value of the tree, `vals` (the values the reviver is
/// passed: what Get(holder, name) read, step 1). A value is an object the
/// parse made, or one the program stored into a holder ahead of the walk
/// (`this[k] = o` in the reviver, a Proxy among them); either is walked
/// (step 2) with the same operations, which on an object the parse made
/// add nothing to its own rules. The walked objects (`Objects`: no
/// primitive is walked) are returned: each is a holder, the `this` of the
/// reviver's calls under its keys (step 3). Each one's operations, as the
/// object's own rules (on a Proxy its traps, with the forwards):
/// - IsArray( val ) (2.a: a Proxy answers by its target, no trap), then
///   LengthOfArrayLike( val ) (2.b.i): Get( "length" ) and ToLength of it
///   (its ToPrimitive);
/// - EnumerableOwnProperties( val, key ) (2.c.i: [[OwnPropertyKeys]] and
///   [[GetOwnProperty]] of each key) and Get( val, P ) of each key and
///   index (step 1 of the nested walk): `Cons::OwnValues`, whose values are
///   values of the tree in turn (into `vals`);
/// - with the reviver's result `revived`: val.[[Delete]]( P ) when it is
///   undefined (2.b.iii.2, 2.c.ii.2: `Cons::DeleteIdx` under a String key),
///   else CreateDataProperty( val, P, newElement ) (2.b.iii.3, 2.c.ii.3:
///   [[DefineOwnProperty]], `Cons::DefineOwn`).
pub(crate) fn json_reviver_walk(m: &mut Model, vals: NodeId, revived: NodeId) -> NodeId {
    let walked = m.node_l("json-walked");
    m.cons(vals, Cons::Objects { dst: walked });
    let region = m.thrown;
    m.cons(walked, Cons::OwnValues { dst: vals, region });
    let length = Key::Named(m.atom("length"));
    let len = m.node_l("json-walked-length");
    m.cons(
        walked,
        Cons::Load {
            key: length,
            dst: len,
            region,
        },
    );
    let r = m.reason("ToLength of a revived array's length (InternalizeJSONProperty)");
    m.cons(
        len,
        Cons::Implicit {
            reason: r,
            proto: Protocol::ToPrimitive,
            region,
        },
    );
    let prop = m.node_l("json-walked-key");
    m.add_prim(prop, prim::STR);
    let dr =
        m.reason("delete of an undefined revived value on its holder (InternalizeJSONProperty)");
    m.cons(
        walked,
        Cons::DeleteIdx {
            idx: prop,
            reason: dr,
        },
    );
    m.cons(
        walked,
        Cons::DefineOwn {
            key: Key::any(),
            value: revived,
            region,
        },
    );
    walked
}

/// RTOBJ33: a message clone site at `call` (`Model::clone_value`): its
/// ordinary object and Array templates (StructuredDeserialize makes
/// ordinary objects of %Object.prototype% and Arrays, HTML 2.7.6).
pub(crate) fn clone_site(m: &mut Model, call: CallId) -> (Tok, Tok) {
    (site_tmpl(m, call, "json"), site_tmpl(m, call, "Array"))
}

/// RTOBJ33: the other objects StructuredDeserialize makes at `call` (HTML
/// 2.7.6: Map, Set, Date, RegExp, Error, ArrayBuffer, a view), as the
/// worker message tree has them (`Gen::message_clone_tree`).
pub(crate) fn clone_kinds(m: &mut Model, call: CallId) -> Vec<Tok> {
    [
        "Map",
        "Set",
        "Date",
        "RegExp",
        "Error",
        "ArrayBuffer",
        "TypedArray",
    ]
    .into_iter()
    .map(|what| site_tmpl(m, call, what))
    .collect()
}
