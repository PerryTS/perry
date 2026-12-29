//! ECMA-262 23.2. The caller has a solved TypedArray-family receiver;
//! own_method's intrinsic_miss replays the opaque path if a method changes.
use super::collections::{cb_call, cb_call_read};
use super::string_methods::{read_prim, to_prim};
use super::*;

fn load(m: &mut Model, recv: NodeId, key: Key) -> NodeId {
    let dst = m.node_l("typed-read");
    m.cons(
        recv,
        Cons::Load {
            key,
            dst,
            region: m.thrown,
        },
    );
    dst
}

/// TypedArray construction/from: GetMethod(@@iterator), iterator steps;
/// otherwise LengthOfArrayLike and indexed Get. Each element is converted
/// to Number/BigInt. Primitive length arguments have no observable hooks.
/// No source object or element identity is retained. ArrayBuffer sharing
/// is recorded separately by the caller; offsets and lengths use ToIndex.
///
/// Rule R-TA-SOURCE-ONCE: the reads depend on the call and the source alone,
/// not on the element kind, so every typed-array constructor one call may
/// run (an unknown species: all of them) shares them.
pub(crate) fn source(m: &mut Model, call: CallId, src: NodeId) -> NodeId {
    if let Some(&vals) = m.ta_sources.get(&(call, src)) {
        return vals;
    }
    read_prim(m, src, "length", "typed-array source length ToLength");
    let ek = m.elem_key();
    let indexed = load(m, src, ek);
    let iterated = iterate(m, call, src);
    let vals = m.node_l("typed-source-element");
    m.edge(indexed, vals);
    m.edge(iterated, vals);
    if !m.ta_source_off {
        m.ta_sources.insert((call, src), vals);
    }
    vals
}

/// SpeciesConstructor reads constructor and @@species. Construct the
/// returned constructor with the algorithm's exact argument list, with
/// the intrinsic result alongside it for the default/nullish case.
fn species(
    m: &mut Model,
    t: Tok,
    call: CallId,
    args: Vec<NodeId>,
    arg_list: ArgList,
) -> (NodeId, NodeId) {
    let (ctor, sp, made) = species_call(m, t, call, args, arg_list);
    m.cons(sp, Cons::New { call: made });
    (ctor, sp)
}

/// The two reads of [`species`] and its construct call; the caller puts the
/// construct on the `@@species` node (the second of the three).
fn species_call(
    m: &mut Model,
    t: Tok,
    call: CallId,
    args: Vec<NodeId>,
    arg_list: ArgList,
) -> (NodeId, NodeId, CallId) {
    let recv = m.node_l("typed-exemplar");
    m.add_tok(recv, t);
    let ca = m.atom("constructor");
    let ctor = load(m, recv, Key::Named(ca));
    let sa = m.atom("@@__perry_wk_species");
    let sp = load(m, ctor, Key::Named(sa));
    let c = m.calls[call as usize].clone();
    // The construct call keeps its origin's source site: the objects it
    // makes are the method call's own templates, not a fresh one per run
    // (a result fed back to the same call would otherwise never settle).
    let made = m.solver_call(
        call,
        CallSite {
            arg_list,
            ordered_spreads: Vec::new(),
            first_arg_fixed: false,
            spread_pos: None,
            this: ThisArg::Undef,
            args,
            spread: vec![],
            ret: c.ret,
            site: c.site,
            region: m.calls[call as usize].region,
            fwd_of: None,
            own_to: None,
        },
    );
    (ctor, sp, made)
}

/// `ArrayBuffer.prototype.slice` / `SharedArrayBuffer.prototype.slice`
/// (ECMA-262 25.1.6.7, 25.2.5.6) on buffer `t` of kind `what`: start and
/// end ToIntegerOrInfinity, then SpeciesConstructor(this) constructed with
/// the new length, beside the intrinsic result (a new buffer of the kind).
pub(super) fn buffer_slice(m: &mut Model, t: Tok, what: &'static str, call: CallId) {
    let c = m.calls[call as usize].clone();
    for &a in c.args.iter().take(2) {
        to_prim(m, a, "buffer slice start/end ToIntegerOrInfinity");
    }
    let out = site_tmpl(m, call, what);
    ret_tok(m, call, out);
    let num = m.node_l("buffer-length");
    m.add_prim(num, prim::NUM);
    species(m, t, call, vec![num], ArgList::Complete);
}

/// `Buffer.prototype.subarray` / `slice` (Node; the runtime's
/// `buffer_dispatch`) on Buffer `t`: start and end ToIntegerOrInfinity,
/// then a new Buffer over the receiver's bytes (%TypedArray%.prototype.
/// subarray, 23.2.3.28, makes one of the receiver's kind; Node's Buffer
/// `slice` is the same view, lib/buffer.js). The runtime constructs no
/// species. Its elements are Numbers, the receiver's buffer is shared with
/// it, and its [[ViewedArrayBuffer]] is the receiver's (`Cons::ViewedBuffer`,
/// what `.buffer` reads). A spread argument list reaches here as its view
/// (`Model::builtin_args_view`): positions 0 and 1 hold every spread
/// element, so each one is converted.
pub(super) fn buffer_view(m: &mut Model, t: Tok, call: CallId) {
    let c = m.calls[call as usize].clone();
    for &a in c.args.iter().take(2) {
        to_prim(m, a, "buffer view start/end ToIntegerOrInfinity");
    }
    let recv = m.node_l("buffer-receiver");
    m.add_tok(recv, t);
    let view = site_view(m, call, "Buffer");
    note_view(m, view, false, t);
    let fa = m.field_any(view);
    m.add_prim(fa, prim::NUM);
    ret_tok(m, call, view);
    m.cons(recv, Cons::ShareBuffer { ta: view });
    m.cons(
        recv,
        Cons::ViewedBuffer {
            view,
            fresh: None,
            share: true,
        },
    );
}

fn fresh(m: &mut Model, call: CallId) -> Tok {
    let out = site_tmpl(m, call, "TypedArray");
    typed_result(m, call, out)
}

/// The default result of `map` / `filter` on receiver `t` (23.2.3.10,
/// 23.2.3.22: TypedArraySpeciesCreate). A Buffer's is a Buffer: node's
/// species is `Buffer`, and the runtime keeps the receiver's brand
/// (typed_array_proto_thunks.rs `uint8_alloc_keep_brand`). `with`, `toSorted`
/// and `toReversed` (TypedArrayCreateSameType) make a plain `Uint8Array`
/// (`uint8_alloc_same_type`): [`fresh`].
fn fresh_species(m: &mut Model, call: CallId, t: Tok) -> Tok {
    let buffer = matches!(m.toks[t as usize], TokKind::Obj(tm, _)
        if matches!(m.tmpls[tm as usize].kind, TmplKind::BObj { what: "Buffer", .. }));
    let what = if buffer && !m.ta_member_off("1b") {
        "Buffer"
    } else {
        "TypedArray"
    };
    let out = site_tmpl(m, call, what);
    typed_result(m, call, out)
}

/// A typed array of the same memory as the receiver (`subarray`, 23.2.3.29):
/// its [[ViewedArrayBuffer]] is the receiver's.
fn same_memory(m: &mut Model, call: CallId, recv: NodeId) -> Tok {
    let out = site_view(m, call, "TypedArray");
    m.cons(
        recv,
        Cons::ViewedBuffer {
            view: out,
            fresh: None,
            share: true,
        },
    );
    typed_result(m, call, out)
}

/// R-TA-VIEW (`Model::ta_views`): `view` was made over the memory of
/// receiver token `src`; `keeps_kind` for a `subarray` view.
pub(super) fn note_view(m: &mut Model, view: Tok, keeps_kind: bool, src: Tok) {
    let TokKind::Obj(tm, _) = m.toks[view as usize] else {
        return;
    };
    let e = m.ta_views.entry(tm).or_insert((keeps_kind, Vec::new()));
    e.0 &= keeps_kind;
    if !e.1.contains(&src) {
        e.1.push(src);
    }
}

fn typed_result(m: &mut Model, call: CallId, out: Tok) -> Tok {
    let fa = m.field_any(out);
    m.add_prim(fa, prim::NUM | prim::BIGINT);
    ret_tok(m, call, out);
    out
}

/// False means no described algorithm (computed method, spread, DataView
/// or buffer-specific method): retain the existing Protocol::Any arm.
pub(super) fn method(m: &mut Model, t: Tok, name: &str, call: CallId) -> bool {
    let c = m.calls[call as usize].clone();
    if !c.spread.is_empty() {
        return false;
    }
    let recv = m.node_l("typed-receiver");
    m.add_tok(recv, t);
    let num = m.node_l("typed-index");
    m.add_prim(num, prim::NUM);
    let elem = m.node_l("typed-element");
    m.add_prim(elem, prim::NUM | prim::BIGINT);
    let this_arg = || {
        c.args
            .get(1)
            .copied()
            .map(ThisArg::Node)
            .unwrap_or(ThisArg::Undef)
    };
    match name {
        // ToIntegerOrInfinity(index), Number/BigInt(value); no callback.
        "at" | "copyWithin" | "fill" | "with" | "subarray" | "slice" => {
            let count = match name {
                "at" => 1,
                "with" | "slice" | "subarray" => 2,
                _ => 3,
            };
            for &a in c.args.iter().take(count) {
                to_prim(m, a, "typed-array numeric operand");
            }
            match name {
                "at" => ret_prim(m, call, prim::NUM | prim::BIGINT | prim::UNDEF),
                "copyWithin" | "fill" => ret_tok(m, call, t),
                "with" => {
                    // SameType, no species (R-TA-SLICE-OWNER).
                    let out = fresh(m, call);
                    crate::ta_slice::record(m, out, t, None);
                }
                "slice" => {
                    let out = fresh(m, call);
                    let sp = if m.ta_slice_sabotage {
                        None
                    } else {
                        Some(species(m, t, call, vec![num], ArgList::Complete))
                    };
                    crate::ta_slice::record(m, out, t, sp);
                }
                _ => {
                    let out = same_memory(m, call, recv);
                    note_view(m, out, true, t);
                    m.cons(recv, Cons::ShareBuffer { ta: out });
                    // TypedArraySpeciesCreate (step 19) with « buffer,
                    // beginByteOffset, newLength ». For the intrinsic
                    // constructors the receiver stands for the internal
                    // slots; any other species gets the viewed buffer
                    // itself (`Cons::NewViewSpecies`). A length-tracking
                    // view omits the length.
                    let args = vec![recv, num, num];
                    let (ctor, sp, made) = species_call(m, t, call, args, ArgList::Projected);
                    m.cons(
                        sp,
                        Cons::NewViewSpecies {
                            call: made,
                            view: t,
                        },
                    );
                    crate::ta_slice::note_view_species(m, out, (ctor, sp));
                }
            }
        }
        // Search element is compared, never coerced; only fromIndex is.
        "includes" | "indexOf" | "lastIndexOf" => {
            if let Some(&a) = c.arg(1) {
                to_prim(m, a, "typed-array fromIndex ToIntegerOrInfinity");
            }
            ret_prim(
                m,
                call,
                if name == "includes" {
                    prim::BOOL
                } else {
                    prim::NUM
                },
            );
        }
        "set" => {
            if let Some(&src) = c.arg(0) {
                // set does not iterate source, only indexed Get.
                read_prim(m, src, "length", "typed-array set source ToLength");
                let ek = m.elem_key();
                let v = load(m, src, ek);
                to_prim(m, v, "typed-array set element ToNumber/ToBigInt");
            }
            if let Some(&off) = c.arg(1) {
                to_prim(m, off, "typed-array set offset ToIntegerOrInfinity");
            }
            ret_prim(m, call, prim::UNDEF);
        }
        // The `find` family reads each index by Get alone, and an
        // integer-indexed object has every index below its length
        // (10.4.5.15): no `undefined` (`Model::index_get`).
        "forEach" | "map" | "filter" | "some" | "every" | "find" | "findLast" | "findIndex"
        | "findLastIndex" => {
            if let Some(&cb) = c.arg(0) {
                let read = name == "map";
                let args = vec![elem, num, recv];
                let r = cb_call_read(m, call, cb, this_arg(), args, ArgList::Complete, read);
                if read {
                    to_prim(m, r, "typed-array map result ToNumber/ToBigInt");
                }
                // Predicates only ToBoolean their result (no hooks).
            }
            match name {
                "map" | "filter" => {
                    fresh_species(m, call, t);
                    species(m, t, call, vec![num], ArgList::Complete);
                }
                "forEach" => ret_prim(m, call, prim::UNDEF),
                "some" | "every" => ret_prim(m, call, prim::BOOL),
                "find" | "findLast" => ret_prim(m, call, prim::NUM | prim::BIGINT | prim::UNDEF),
                _ => ret_prim(m, call, prim::NUM),
            }
        }
        "reduce" | "reduceRight" => {
            let acc = m.node_l("typed-accumulator");
            m.edge(elem, acc);
            if let Some(&init) = c.arg(1) {
                m.edge(init, acc);
            }
            if let Some(&cb) = c.arg(0) {
                let r = cb_call(
                    m,
                    call,
                    cb,
                    ThisArg::Undef,
                    vec![acc, elem, num, recv],
                    ArgList::Complete,
                );
                m.edge(r, acc);
            }
            m.edge(acc, c.ret); // No coercion or escape of the accumulator.
        }
        "sort" | "toSorted" => {
            if let Some(&cb) = c.arg(0) {
                let r = cb_call(
                    m,
                    call,
                    cb,
                    ThisArg::Undef,
                    vec![elem, elem],
                    ArgList::Complete,
                );
                to_prim(m, r, "typed-array comparator result ToNumber");
            }
            if name == "sort" {
                ret_tok(m, call, t);
            } else {
                fresh(m, call);
            }
        }
        "reverse" => ret_tok(m, call, t),
        "toReversed" => {
            fresh(m, call);
        }
        "join" => {
            if let Some(&a) = c.arg(0) {
                to_prim(m, a, "typed-array separator ToString");
            }
            ret_prim(m, call, prim::STR);
        }
        "toLocaleString" => {
            // ECMA-262 23.2.3.31 with ECMA-402 19.5.1: the method reads
            // neither locales nor options itself; each numeric element's toLocaleString is invoked with the
            // supplied locales/options. Number/BigInt's Intl rule decides
            // their dictionary reads; replacements run through lookup.
            let a = m.atom("toLocaleString");
            let nested = m.calls.len() as CallId;
            // The patched primitive path in native_call_method/typed_array.rs
            // calls with argc zero. Keep the locale projection open.
            let _nested = m.chain_call(
                call,
                0,
                elem,
                CallSite {
                    arg_list: crate::model::ArgList::Projected,
                    ordered_spreads: Vec::new(),
                    first_arg_fixed: false,
                    spread_pos: None,
                    this: ThisArg::Node(elem),
                    args: c.args.iter().take(2).copied().collect(),
                    spread: vec![],
                    ret: crate::model::NO_NODE,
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
                    );
                    super::collections::shared_result_to_prim(
                        m,
                        nested,
                        "typed-array locale element ToString",
                    );
                },
            );
            ret_prim(m, call, prim::STR);
        }
        "toString" => {
            // Array.prototype.toString invokes the receiver's join.
            let a = m.atom("join");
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
            ret_prim(m, call, prim::STR);
        }
        "keys" | "values" | "entries" | "@@__perry_wk_iterator" => {
            let vals = if name == "entries" {
                super::collections::entry_pairs(m, call, None, elem)
            } else if name == "keys" {
                num
            } else {
                elem
            };
            let it = super::collections::iter_over(m, call, members::ARRAY_ITERATOR, vals);
            ret_tok(m, call, it);
        }
        _ => return false,
    }
    true
}
