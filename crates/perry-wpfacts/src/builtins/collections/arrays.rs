//! Array.prototype methods, on arrays and on array-likes.

use super::calls::{
    cb_call, cb_call_read, maybe_absent, recv_call, shared_result_to_prim, to_prim,
};
use super::iteration::{WK_CONCAT_SPREADABLE, WK_ITERATOR, entry_pairs, iter_over};
use super::species::species_from;
use crate::builtins::effects;
use crate::builtins::*;
use crate::model::{ArgList, CallSite, NO_NODE, RecordOf};
use crate::solve::{ConcatItem, IndexCopySrc, index_copy_sabotage};

/// What iterating `t` yields: each index below the length, `undefined` at
/// a hole (`Model::hole`), and at any index of an array-like (ArrayIterator
/// reads each by Get alone, 23.1.5.1; the length anew at every step, so a
/// shortened Array ends the iteration). It depends on `t` alone: one node per token,
/// made by the first call that iterates `t`; each call reads it through
/// its own edge.
fn arr_iterated(m: &mut Model, t: Tok) -> NodeId {
    if let Some(&n) = m.arr_iterated.get(&t) {
        return n;
    }
    let n = m.node_l("arr-iterated");
    m.arr_iterated.insert(t, n);
    let elems = m.array_like_elems(t);
    m.edge(elems, n);
    if m.is_arr(t) {
        let h = m.hole(t);
        m.edge(h, n);
    } else if !m.typed_array_elements(t) {
        m.add_prim(n, prim::UNDEF);
    }
    n
}

/// `Array.prototype.<name>` run with `this` = object `t`, an array or not
/// (`native_receiver`): `array_method`, and for an object that is no array
/// what the method does with it beyond an array's elements. ECMA-262 23.1.3:
/// the method touches `this` only through Get, Set, HasProperty,
/// DeletePropertyOrThrow and CreateDataPropertyOrThrow, under `length` and
/// the indices, any of which may be an accessor, own or inherited. Each is
/// the program's own operation on a node holding `t` (`non_array_this`), so
/// accessors, setters and the chain are the solver's ordinary ones. Its
/// indices are [[Get]]s under a number: its own fields a number key names
/// (`num_fields`: numeric names too, `{ 0: v }`) and past them its chain
/// (`plain_key`: program prototypes' numeric fields; an intrinsic
/// prototype refuses index adds), all of them its elements here; an
/// accessor under a numeric name runs through `array_method`'s
/// `native_index_access`. `concat` takes it as an item (`concat_receiver`).
pub(in crate::builtins) fn array_method_on(m: &mut Model, t: Tok, name: &str, call: CallId) {
    if !m.is_arr(t) {
        non_array_this(m, t, name, call);
    }
    array_method(m, t, Some(name), call);
}

/// What `Array.prototype.<name>` does to a receiver `t` that is no array
/// beyond its indices, each as the program's own operation on `t`:
/// LengthOfArrayLike (Get `length`, then ToLength: ToPrimitive of what it
/// read), Set `length` (the methods that store it), DeletePropertyOrThrow
/// of an index (the program's `delete o[i]`: E7), `toString`'s Invoke of
/// `join`, `concat`'s Get of `@@isConcatSpreadable`, and HasProperty of
/// an index (`index_presence`), which runs program code only as a Proxy's
/// `has` trap, on `t` or on its chain. A Proxy `t` keeps no elements in
/// fields: its index Get and Set are its traps (`proxy_index_access`).
///
/// Everything but `toString`'s `join` call reads `t` and `name` only, never
/// the call: it is made once per (receiver, method) (`array_like_model`,
/// `Model::array_like_this`) and serves every call site that applies the
/// method to `t`. The same constraints on the same nodes once instead of
/// once per site: the same facts.
fn non_array_this(m: &mut Model, t: Tok, name: &str, call: CallId) {
    let a = m.atom(name);
    let recv = match m.array_like_this.get(&(t, a)) {
        Some(&r) => r,
        None => {
            // Made once per (receiver, method), whatever the call: its
            // nodes are this receiver's (NATIVE-RUN), not the call's.
            let r = m.per_token_nodes(|m| array_like_model(m, t, name));
            m.array_like_this.insert((t, a), r);
            r
        }
    };
    if name == "toString" {
        let f = m.node_l("array-like-join");
        let key = Key::Named(m.atom("join"));
        let region = m.thrown;
        m.cons(
            recv,
            Cons::Load {
                key,
                dst: f,
                region,
            },
        );
        invoke_join(m, t, f, call);
    }
}

/// The Invoke of `join` that `Array.prototype.toString` (ECMA-262 23.1.3.36)
/// makes on its receiver `t` while it runs for `call`: `join` holds what
/// Get(t, "join") gives. A value that is not callable is no throw there
/// (`Model::tostring_join_calls`).
fn invoke_join(m: &mut Model, t: Tok, join: NodeId, call: CallId) {
    let ja = m.atom("join");
    let jc = recv_call(m, call, ja, ThisArg::Tok(t), 0, join, |m, tg, jc| {
        m.tostring_join_calls.insert(jc);
        m.cons(tg, Cons::Call { call: jc });
    });
    let r = m.calls[jc as usize].ret;
    let ret = m.calls[call as usize].ret;
    m.edge(r, ret);
}

/// The program's functions `Array.prototype.toString` finds under `join` on
/// array `t` (Get(array, "join"), 23.1.3.36 step 2): its own fields, an
/// accessor's result, and its program prototypes'. The built-in `join` is not
/// among them: its effects are `array_method_at`'s own, and the runtime
/// refuses to replace it (`locked_chain_read`). One node per array.
fn program_join(m: &mut Model, t: Tok) -> NodeId {
    if let Some(&n) = m.array_program_join.get(&t) {
        return n;
    }
    let n = m.per_token_nodes(|m| {
        let n = m.node_l("array-program-join");
        let join = m.atom("join");
        m.load_program_key(t, join, n);
        n
    });
    m.array_program_join.insert(t, n);
    n
}

/// The call-free part of `non_array_this` for (`t`, `name`): the index
/// reads (`num_fields` into the any-field, the plain-key chain read), the
/// receiver node and what the method does to it. Returns the receiver node.
fn array_like_model(m: &mut Model, t: Tok, name: &str) -> NodeId {
    if m.elems_in_any(t) {
        let own = m.num_fields(t);
        let elems = m.field_any(t);
        m.edge(own, elems);
        m.plain_key(t, ChainAct::Load(elems, m.thrown));
    } else {
        // Rule W10-IDX: the index reads go to their own node, never the
        // any-key field a named read of `t` reads (`array_like_elems`).
        m.array_like_elems(t);
    }
    let recv = m.node_l("array-like-this");
    m.add_tok(recv, t);
    let length = Key::Named(m.atom("length"));
    let len = m.node_l("array-like-length");
    m.cons(
        recv,
        Cons::Load {
            key: length,
            dst: len,
            region: m.thrown,
        },
    );
    to_prim(m, len, "array-like length (ToLength)");
    if matches!(name, "push" | "pop" | "shift" | "unshift" | "splice") {
        let num = m.node_l("array-like-new-length");
        m.add_prim(num, prim::NUM);
        let site = m.anon_store_site();
        m.cons(
            recv,
            Cons::Store {
                key: length,
                src: num,
                site,
                region: m.thrown,
            },
        );
    }
    if matches!(
        name,
        "pop" | "shift" | "splice" | "unshift" | "reverse" | "copyWithin" | "sort"
    ) {
        let reason = m.reason("E7 delete of an index by an Array.prototype method");
        // CASCADE F2: ECMA-262 23.1.3.* (pop, shift, splice, unshift,
        // reverse, copyWithin, sort) delete `this`'s properties only through
        // DeletePropertyOrThrow(O, ! ToString(𝔽(k))): index keys, the numeric
        // range. On an object of the realm (a builtin namespace, function or
        // prototype) that is a delete of the numeric range (`#num`) and of no
        // named member, recorded as the element store beside it records its
        // write (`store_into`). A program object keeps the E7 mark (its
        // layout and hole facts).
        if realm_object_token(m, t) {
            index_delete_on_realm_object(m, t, name);
        } else {
            m.cons(
                recv,
                Cons::Hard {
                    kind: Hard::E7Delete,
                    reason,
                },
            );
        }
        // DeletePropertyOrThrow(O, ToString(index)): an index String.
        let idx = m.node_l("array-method-delete-key");
        m.add_prim(idx, prim::STR);
        m.cons(recv, Cons::DeleteIdx { idx, reason });
    }
    index_presence(m, recv, name);
    if matches!(m.toks[t as usize], TokKind::Proxy(_)) {
        proxy_index_access(m, t, recv, name);
    }
    if name == "concat" {
        spreadable_get(m, recv);
    }
    recv
}

/// IsConcatSpreadable step 2 (ECMA-262 23.1.3.2.1): Get(E,
/// @@isConcatSpreadable) of `concat`'s element `e`, whose getter runs.
fn spreadable_get(m: &mut Model, e: NodeId) {
    let key = Key::Named(m.atom(WK_CONCAT_SPREADABLE));
    let dst = m.node_l("array-like-spreadable");
    m.cons(
        e,
        Cons::Load {
            key,
            dst,
            region: m.thrown,
        },
    );
}

/// Rule R-CONCAT-SPREADABLE: what `concat` does to its argument `a` beside
/// the elements it takes (ECMA-262 23.1.3.2 step 5): Get of
/// `@@isConcatSpreadable` (a), and of a spreadable one LengthOfArrayLike
/// (b.ii: Get `length`, then ToLength) and HasProperty of each index
/// (b.iv.2), each the program's own operation on the argument's values, as
/// `array_like_model` makes them for a receiver. They depend on `a` alone:
/// once per argument node.
fn concat_operand(m: &mut Model, a: NodeId) {
    if m.no_concat_get_sabotage
        || !m
            .idx_done
            .insert((a, TOP, a, crate::model::IDX_CONCAT_OPERAND))
    {
        return;
    }
    m.per_token_nodes(|m| {
        spreadable_get(m, a);
        let key = Key::Named(m.atom("length"));
        let len = m.node_l("array-like-length");
        m.cons(
            a,
            Cons::Load {
                key,
                dst: len,
                region: m.thrown,
            },
        );
        to_prim(m, len, "array-like length (ToLength)");
        index_presence(m, a, "concat");
    });
}

/// Argument `a` of a `concat` as one of its items (ECMA-262 23.1.3.2 step
/// 5): itself unless it is an Array known spreadable
/// (`RecordOf::Spreadable`), and what its indices hold (step 5.b.iv.3.a,
/// `Get(E, ! ToString(𝔽(k)))`), never a method an any-key read could name.
fn concat_item(m: &mut Model, a: NodeId) -> ConcatItem {
    if let Some(&item) = m.concat_items.get(&a) {
        return item;
    }
    concat_operand(m, a);
    let item = m.per_token_nodes(|m| {
        let whole = m.node_l("concat-item");
        let elems = m.node_l("concat-item-elements");
        let of = RecordOf::Spreadable;
        m.cons(a, Cons::RecordEntry { dst: whole, of });
        let key = m.elem_key();
        let region = m.thrown;
        m.cons(
            a,
            Cons::Load {
                key,
                dst: elems,
                region,
            },
        );
        ConcatItem {
            given: a,
            whole,
            elems,
        }
    });
    m.concat_items.insert(a, item);
    item
}

/// Receiver `t` of a `concat` as its first item: its elements are `elems`.
fn concat_receiver(m: &mut Model, t: Tok, elems: NodeId) -> ConcatItem {
    if let Some(&item) = m.concat_receivers.get(&t) {
        return item;
    }
    let item = m.per_token_nodes(|m| {
        let given = m.node_l("concat-this");
        m.add_tok(given, t);
        let whole = m.node_l("concat-item");
        let of = RecordOf::Spreadable;
        m.cons(given, Cons::RecordEntry { dst: whole, of });
        ConcatItem {
            given,
            whole,
            elems,
        }
    });
    m.concat_receivers.insert(t, item);
    item
}

/// Does the array `slice` / `concat` makes at call `c` keep positions
/// (`solve/index_copy.rs`)? Not where a spread or an unstated list hides
/// which argument is which.
fn positional_copy(m: &Model, name: Option<&str>, c: &CallSite) -> bool {
    m.index_copy_sabotage != index_copy_sabotage::OFF
        && matches!(name, Some("slice" | "concat"))
        && c.arg_list == ArgList::Complete
        && c.spread.is_empty()
        && c.ordered_spreads.is_empty()
}

/// HasProperty(O, ! ToString(𝔽(k))) of the receiver `recv` holds, for the
/// Array.prototype methods whose algorithm tests an index before it reads
/// it (ECMA-262 23.1.3): `concat` (IsConcatSpreadable `this`, step 5.b.iv.2),
/// `copyWithin` (step 13.c), `every` / `filter` / `forEach` / `map` / `some`
/// / `reduce` / `reduceRight` (`kPresent`), `flat` / `flatMap`
/// (FlattenIntoArray step 3.b), `indexOf` / `lastIndexOf` (`kPresent`),
/// `reverse` (`lowerExists`, `upperExists`), `shift` / `unshift` /
/// `splice` (`fromPresent`), `slice` (`kPresent`) and `sort`
/// (SortIndexedProperties with skip-holes). The other methods (`at`,
/// `find*`, `includes`, `join`, `to*`, `with`, ...) only Get. On an ordinary
/// object HasProperty goes on along its chain (`Cons::HasProp`), where only
/// a Proxy runs code; on a Proxy it is the `has` trap (10.5.7).
fn index_presence(m: &mut Model, recv: NodeId, name: &str) {
    if matches!(
        name,
        "concat"
            | "copyWithin"
            | "every"
            | "filter"
            | "flat"
            | "flatMap"
            | "forEach"
            | "indexOf"
            | "lastIndexOf"
            | "map"
            | "reduce"
            | "reduceRight"
            | "reverse"
            | "shift"
            | "slice"
            | "some"
            | "sort"
            | "splice"
            | "unshift"
    ) {
        let key = Key::Any(m.number_key_shape());
        m.cons(
            recv,
            Cons::HasProp {
                key,
                idx: NO_NODE,
                dst: NO_NODE,
            },
        );
    }
}

/// Proxy receiver `t` (held by `recv`): the index Get(O, ! ToString(𝔽(k)))
/// and Set(O, ! ToString(𝔽(k)), v, true) of Array.prototype `name` are
/// p.[[Get]] / p.[[Set]] with Receiver `p` (10.5.8, 10.5.9: the `get` /
/// `set` trap and the forward), not fields of `t`. What Get returns is an
/// element the method reads (`field_any(t)`, `array_like_elems`), what Set
/// stores are those elements. Get: every method that reads an element
/// (ECMA-262 23.1.3; `keys` reads only `length`, `fill` and `push` only
/// set, `toString` invokes `join`, a call of its own). Set: `copyWithin`,
/// `fill`, `push`, `reverse`, `shift`, `sort`, `splice` and `unshift`.
/// `length` (LengthOfArrayLike, its Set) and DeletePropertyOrThrow are
/// rules of the receiver beside it (`array_like_model`).
fn proxy_index_access(m: &mut Model, t: Tok, recv: NodeId, name: &str) {
    let key = Key::Any(m.number_key_shape());
    let elems = m.field_any(t);
    if !matches!(name, "keys" | "fill" | "push" | "toString") {
        m.cons(
            recv,
            Cons::Load {
                key,
                dst: elems,
                region: m.thrown,
            },
        );
    }
    if matches!(
        name,
        "copyWithin" | "fill" | "push" | "reverse" | "shift" | "sort" | "splice" | "unshift"
    ) {
        let site = m.anon_store_site();
        m.cons(
            recv,
            Cons::Store {
                key,
                src: elems,
                site,
                region: m.thrown,
            },
        );
    }
}

/// An object of the realm whose member writes are recorded per key
/// ([`note_native_write`]): `Object.prototype`, a builtin prototype or a
/// builtin namespace object, whole program (in unit mode they are shared
/// objects whose writes other units replay).
fn realm_object_token(m: &Model, t: Tok) -> bool {
    t != TOP
        && !m.unit_mode
        && matches!(
            m.toks[t as usize],
            TokKind::ObjectProto | TokKind::NativeProto(..) | TokKind::Builtin(_)
        )
}

/// CASCADE F2: Array.prototype `name` deletes index keys of `t`, an object
/// of the realm (`realm_object_token`): ECMA-262 23.1.3.*
/// DeletePropertyOrThrow(O, ! ToString(𝔽(k))) -> 10.1.10 OrdinaryDelete of
/// an index key. What the E7 delete under every key (`mark_hard`) does,
/// scoped to the numeric range (`#num`): any own index may go (holes, the
/// length and the enumeration widen, the index slots merge), a lookup that
/// passes `t` under an index may find it missing (`WriteValue::Absent`),
/// and a chain through a builtin prototype reshapes under the index key
/// only. No named member of `t` is written. (`length` is the named store
/// beside it.)
fn index_delete_on_realm_object(m: &mut Model, t: Tok, name: &str) {
    let num = m.atom(crate::model::NUM_KEY);
    let what = format!("E7 delete of an index by Array.prototype.{name}");
    m.enum_lose(t);
    m.arr_len_top(t);
    m.map_open(t);
    m.index_slots_merge(t);
    m.mark_hole(t);
    m.virt_revoke(t, Some(num));
    if matches!(m.toks[t as usize], TokKind::NativeProto(..)) {
        m.reshape(Some(num));
    }
    m.note_fnproto_write(t, Some(Key::Named(num)), "E7");
    note_native_data_write(m, t, Some(Key::Named(num)), &what, WriteValue::Absent);
}

pub(in crate::builtins) fn array_method(m: &mut Model, t: Tok, name: Option<&str>, call: CallId) {
    // A key that names no method of the array's intrinsic chain
    // (`Array.prototype`, then `Object.prototype`) has no builtin callee:
    // the lookup (7.3.2 GetMethod, 7.3.14 Call) finds a program-written
    // function, which the chain read runs (`own_method_inner`), or nothing.
    // A protocol that probes such a key (`[inspect.custom]`, `toJSON` on a
    // plain Array) then calls nothing; a source call throws. Neither runs
    // a builtin on the receiver.
    if name.is_some_and(|n| !matches!(members::member(Family::Array, n), Some(Mem::Fn))) {
        return;
    }
    // I32 at rest (PR B): a builtin method touches the elements undecoded,
    // but the fused fill of an at-rest birth (`rest_elems`) and the negative
    // control `restelem`.
    if !m.rest_elem_sabotage && !crate::rest_elems::fused_fill(m, call) {
        m.rest_used(t);
    }
    // DEADFN15 C1, C2: a rest array keeps its front for one `shift()`
    // site in its function's own body outside any loop (one run per
    // activation), the only method call that writes it.
    if m.is_rest_arr(t) && !crate::const_arrays::method_reads_only(name) {
        let site = m.calls[call as usize].site;
        let own = name == Some("shift")
            && m.rest_owner_of(t)
                .is_some_and(|f| m.call_place.get(&site) == Some(&(f, 0)));
        if !own || *m.rest_front_site.entry(t).or_insert(site) != site {
            m.rest_front_widen(t);
        }
    }
    if let Some(name) = name {
        if matches!(members::member(Family::Array, name), Some(Mem::Fn)) {
            let owner = if matches!(members::member(Family::Object, name), Some(Mem::Fn)) {
                "Object"
            } else {
                "Array"
            };
            m.diagnostic_builtin(call, |_| format!("{owner}.prototype.{name}"));
        }
    }

    // A method that may move the receiver's length (`solve::arr_len`);
    // these never do.
    let keeps_length = matches!(
        name,
        Some(
            WK_ITERATOR
                | "next"
                | "return"
                | "throw"
                | "at"
                | "indexOf"
                | "lastIndexOf"
                | "includes"
                | "join"
                | "toString"
                | "toLocaleString"
                | "slice"
                | "concat"
                | "map"
                | "filter"
                | "forEach"
                | "every"
                | "some"
                | "find"
                | "findIndex"
                | "findLast"
                | "findLastIndex"
                | "reduce"
                | "reduceRight"
                | "flat"
                | "flatMap"
                | "keys"
                | "values"
                | "entries"
                | "fill"
                | "copyWithin"
                | "reverse"
                | "sort"
                | "toReversed"
                | "toSorted"
                | "toSpliced"
                | "with"
        )
    );
    if !crate::const_arrays::method_reads_only(name) {
        m.arr_written(t);
    }
    if !keeps_length {
        // `push` included: it is no `keeps_length` name (`held_lengths`).
        m.len_event(t, call, true);
    }
    if name == Some("push") {
        m.arr_len_append(t);
    } else if !keeps_length {
        if !(m.arr_front_sabotage && name == Some("shift")) {
            m.arr_len_top(t);
        }
    } else if matches!(name, Some("reverse" | "copyWithin")) {
        m.arr_len_permuted(t);
    }
    let c = m.calls[call as usize].clone();
    // Rule W10-IDX: what the method reads at the receiver's indices
    // (`elems`) and what it writes there (`put`): one node, the any-key
    // field, for an Array (`elems_in_any`); on any other receiver the
    // index reads and the program's [[Set]] under an index key, so no
    // write reaches a name that is no index.
    let elems = m.array_like_elems(t);
    let put = m.array_like_put(t);
    if put != elems
        && matches!(
            name,
            Some("copyWithin" | "reverse" | "sort" | "splice" | "shift" | "unshift")
        )
    {
        // The method moves values between indices (Set(O, to, Get(O, from))).
        m.edge(elems, put);
    }
    // Every method here reads or writes the receiver's indices through its
    // [[Get]] and [[Set]] (ECMA-262 23.1.3), hand-modeled or declared: the
    // program's accessors under those keys run.
    m.native_index_access(t, elems);
    array_method_at(m, t, name, call, c, elems, put);
}

/// A node holding receiver `t`: the last argument of a callback (ECMA-262
/// 23.1.3.15 step 5.c.ii and its kin), or the receiver relay of a fused fill.
fn arr_recv(m: &mut Model, t: Tok) -> NodeId {
    let recv = m.node_l("arr-recv");
    m.add_tok(recv, t);
    recv
}

/// What array method `name`, run at `call` (`c`) on `t`, does with the
/// receiver's elements: `elems` is what it reads at the indices, `put` where
/// it writes them.
fn array_method_at(
    m: &mut Model,
    t: Tok,
    name: Option<&str>,
    call: CallId,
    c: CallSite,
    elems: NodeId,
    put: NodeId,
) {
    let num = m.prim_src(prim::NUM, "num");
    if crate::rest_elems::fused_fill(m, call) {
        // I32 at rest: the fused fill's own receiver relay (`rest_elems`).
        let relay = arr_recv(m, t);
        m.rest_fill_relays.push(relay);
    }
    let this_arg = |m: &mut Model, i: usize| match c.arg(i) {
        Some(&n) => ThisArg::Node(maybe_absent(m, &c, n)),
        None => ThisArg::Undef,
    };
    // The index operands each method's own algorithm converts with
    // ToIntegerOrInfinity (7.1.5: ToNumber, so an object's `@@toPrimitive`,
    // `valueOf` or `toString` runs): `at` (23.1.3.1) its index; `flat`
    // (23.1.3.13) its depth; `slice` (23.1.3.28), `splice` (23.1.3.31) and
    // `toSpliced` (23.1.3.35) start and end / deleteCount; `copyWithin`
    // (23.1.3.4) target, start and end; `with` (23.1.3.39) its index;
    // `lastIndexOf` (23.1.3.20) fromIndex. The other operands (items,
    // values, the searched element) are not converted. A spread may place
    // any argument at an index position.
    let index_operands: &[usize] = match name {
        Some("at" | "flat" | "with") => &[0],
        Some("slice" | "splice" | "toSpliced") => &[0, 1],
        Some("copyWithin") => &[0, 1, 2],
        Some("lastIndexOf") => &[1],
        _ => &[],
    };
    if !index_operands.is_empty() {
        let spread = c.spread.iter().copied();
        let at = index_operands.iter().filter_map(|&i| c.arg(i).copied());
        for a in at.chain(spread) {
            to_prim(m, a, "array index operand ToIntegerOrInfinity");
        }
    }
    match name {
        // `[Symbol.iterator]()`: a fresh iterator over the elements.
        Some(WK_ITERATOR) => {
            let iterated = arr_iterated(m, t);
            let it = iter_over(m, call, members::ARRAY_ITERATOR, iterated);
            ret_tok(m, call, it);
        }
        // Any other computed-key method: one that returns the receiver, or
        // one that makes an array through its `constructor` (`splice`, `map`
        // ...). A runtime protocol's call (`Model::protocol_calls`) is made
        // per touched value and its result goes back to the runtime only:
        // an array made there holds the receiver's elements, which the
        // touch of the receiver already reaches, so the receiver stands
        // for it (an array per such call would be touched in turn, without
        // end).
        None => {
            ret_tok(m, call, t);
            if m.protocol_calls.contains(&call) {
                return;
            }
            let out = site_tmpl(m, call, "Array");
            let ofa = m.field_any(out);
            m.edge(elems, ofa);
            species_from(m, out, t, call, None);
            ret_tok(m, call, out);
        }
        // Arrays and strings are iterables, not iterators: no `next`,
        // `return` or `throw` (a call throws; `Gen::iterate` tries `next`
        // on every iterable).
        Some("next" | "return" | "throw") => {}
        // A spread argument supplies its elements, never a member a
        // computed key could name.
        Some("unshift") => {
            for &a in &c.args {
                m.edge(a, put);
            }
            let key = m.elem_key();
            for &s in &c.spread {
                m.cons(
                    s,
                    Cons::Load {
                        key,
                        dst: put,
                        region: m.thrown,
                    },
                );
            }
            ret_prim(m, call, prim::NUM);
        }
        Some("pop" | "shift" | "at") => {
            if name == Some("shift") && m.is_rest_arr(t) && !m.rest_front_open.contains(&t) {
                let f = m.rest_front(t);
                m.edge(f, c.ret);
                m.rest_front_reads.entry(t).or_default().push(c.ret);
            } else {
                m.edge(elems, c.ret);
            }
            ret_prim(m, call, prim::UNDEF);
        }
        // The removed elements, in an array made through the receiver's
        // `constructor`.
        Some("splice") => {
            for &a in c.args_from(2).iter() {
                m.edge(a, put);
            }
            let out = site_tmpl(m, call, "Array");
            let ofa = m.field_any(out);
            m.edge(elems, ofa);
            species_from(m, out, t, call, None);
            ret_tok(m, call, out);
        }
        // In place: the receiver itself.
        Some("copyWithin") => ret_tok(m, call, t),
        // A new array, born at this call site, holding the receiver's
        // elements and what the call adds. It is not the receiver: a write
        // into the copy never reaches the source (`args.slice()` then
        // `copy[i] = v`).
        Some("slice" | "concat" | "toReversed" | "flat" | "with" | "toSpliced") => {
            // `slice` keeps exactly the receiver's holes (it skips an absent
            // index, ECMA-262 23.1.3.28 step 15.c); `toReversed`, `with` and
            // `toSpliced` write every index, reading a hole as `undefined`.
            // An array-like receiver may lack any index, and `concat` and
            // `flat` keep the general birth.
            let dense =
                matches!(name, Some("slice" | "toReversed" | "with" | "toSpliced")) && m.is_arr(t);
            // `slice` of an Array bears a plain Array (`site_slice_arr`).
            let plain_copy = name == Some("slice") && m.slice_births && dense;
            // Rules R-SLICE-POS, R-CONCAT-POS (`solve/index_copy.rs`).
            let copies_positions = positional_copy(m, name, &c);
            let out = if copies_positions {
                site_index_copy(m, call, dense, plain_copy && m.array_reps)
            } else if plain_copy {
                site_slice_arr(m, call)
            } else if dense {
                site_dense_arr(m, call)
            } else {
                site_tmpl(m, call, "Array")
            };
            if dense {
                if name == Some("slice") {
                    let source_holes = m.hole(t);
                    let out_holes = m.hole(out);
                    m.edge(source_holes, out_holes);
                } else {
                    // Rule R-GET-ABSENT: each index by Get alone.
                    let got = m.index_get(t);
                    let out_elems = m.field_any(out);
                    m.edge(got, out_elems);
                }
            }
            // Rule COPY-LEN: `slice()` copies every index below the
            // receiver's length (`count` = `len`), so the copy is born
            // with that length.
            if name == Some("slice")
                && dense
                && c.args.is_empty()
                && c.spread.is_empty()
                && c.ordered_spreads.is_empty()
            {
                m.arr_copy_len(out, t);
            }
            if matches!(name, Some("slice" | "concat" | "flat")) {
                species_from(m, out, t, call, None);
            }
            let ofa = m.field_any(out);
            if copies_positions && name == Some("slice") {
                let start = c.arg(0).copied();
                m.index_copy_from(
                    out,
                    IndexCopySrc::Slice {
                        recv: t,
                        elems,
                        start,
                    },
                );
            }
            if name == Some("concat") {
                // Step 5 on the receiver: an item like the arguments, the
                // one that may give its elements at every receiver.
                let recv = concat_receiver(m, t, elems);
                m.edge(recv.whole, ofa);
                let mut items = vec![recv];
                items.extend(c.args.iter().map(|&a| concat_item(m, a)));
                for item in &items[1..] {
                    m.edge(item.whole, ofa);
                    m.edge(item.elems, ofa);
                }
                if copies_positions {
                    m.index_copy_from(out, IndexCopySrc::Concat { items });
                }
            }
            m.edge(elems, ofa);
            let added: &[NodeId] = match name {
                Some("with") => c.args_from(1),
                Some("toSpliced") => c.args_from(2),
                _ => &[],
            };
            for &a in added {
                m.edge(a, ofa);
            }
            if name == Some("flat") {
                // FlattenIntoArray (ECMA-262 23.1.3.13.1): an element that
                // IsArray gives `Get(element, ToString(k))` for its indices,
                // never a member of its chain; another element is itself.
                let key = m.elem_key();
                m.cons(
                    elems,
                    Cons::Load {
                        key,
                        dst: ofa,
                        region: m.thrown,
                    },
                );
            }
            ret_tok(m, call, out);
        }
        // toSorted has no interpreted declaration; its comparator's result
        // is converted (ToNumber).
        Some("toSorted") => {
            if let Some(&cb) = c.arg(0) {
                let r = cb_call(
                    m,
                    call,
                    cb,
                    ThisArg::Undef,
                    vec![elems, elems],
                    ArgList::Complete,
                );
                let why = m.reason("sort comparator result");
                m.cons(
                    r,
                    Cons::Implicit {
                        reason: why,
                        proto: Protocol::ToPrimitive,
                        region: m.thrown,
                    },
                );
            }
            // SortIndexedProperties with read-through-holes (23.1.3.34 step
            // 5): each index by Get alone (`index_get`). The comparator never
            // gets an `undefined` (CompareArrayElements steps 1-3).
            let out = site_tmpl(m, call, "Array");
            let ofa = m.field_any(out);
            let got = m.index_get(t);
            m.edge(got, ofa);
            ret_tok(m, call, out);
        }
        // `forEach` is declared, kept here: its declaration passes the
        // callback a Map/Set receiver's key as the second argument
        // (`prim(num) | elems(this)`), an array's is a number. `map` and
        // `filter` run their declarations (`species(this, ...)`).
        Some("forEach" | "flatMap") => {
            let Some(&cb) = c.arg(0) else {
                return;
            };
            let this = this_arg(m, 1);
            // Only `flatMap` keeps what the callback returns; `forEach` drops
            // it.
            let read = name == Some("flatMap");
            let recv = arr_recv(m, t);
            let args = vec![elems, num, recv];
            let r = cb_call_read(m, call, cb, this, args, ArgList::Complete, read);
            match name {
                Some("flatMap") => {
                    let out = site_tmpl(m, call, "Array");
                    species_from(m, out, t, call, None);
                    let ofa = m.field_any(out);
                    m.edge(r, ofa);
                    // FlattenIntoArray at depth 1 (23.1.3.12 step 3): the
                    // indices of a returned array, as for `flat`.
                    let key = m.elem_key();
                    m.cons(
                        r,
                        Cons::Load {
                            key,
                            dst: ofa,
                            region: m.thrown,
                        },
                    );
                    ret_tok(m, call, out);
                }
                _ => ret_prim(m, call, prim::UNDEF),
            }
        }
        Some("reduce" | "reduceRight") => {
            let Some(&cb) = c.arg(0) else {
                return;
            };
            let acc = m.node_l("acc");
            match c.arg(1) {
                Some(&i) => m.edge(i, acc),
                None => m.edge(elems, acc),
            }
            if !c.spread.is_empty() {
                m.edge(elems, acc);
            }
            let recv = arr_recv(m, t);
            let r = cb_call(
                m,
                call,
                cb,
                ThisArg::Undef,
                vec![acc, elems, num, recv],
                ArgList::Complete,
            );
            m.edge(r, acc);
            m.edge(acc, c.ret);
        }
        Some("lastIndexOf" | "findIndexOf") => {
            ret_prim(m, call, prim::NUM | prim::BOOL);
        }
        // Each element's own `toLocaleString(locales, options)` is invoked
        // (ECMA-402 19.5.1), its result made a string; a hole or a nullish
        // element is skipped.
        Some("toLocaleString") => {
            let a = m.atom("toLocaleString");
            let nested = recv_call(
                m,
                call,
                a,
                ThisArg::Node(elems),
                2,
                elems,
                move |m, tg, nested| {
                    m.cons(
                        tg,
                        Cons::MCall {
                            key: Key::Named(a),
                            call: nested,
                        },
                    );
                    let why = "array join (locale element ToString)";
                    shared_result_to_prim(m, nested, why);
                },
            );
            let params = m.calls[nested as usize].args.clone();
            // The runtime supplies both slots even when omitted. A spread
            // may supply either slot or end before it.
            for (i, p) in params.into_iter().enumerate() {
                if let Some(&x) = c.arg(i) {
                    m.edge(x, p);
                }
                if c.arg(i).is_none() || !c.spread.is_empty() {
                    m.add_prim(p, prim::UNDEF);
                }
            }
            ret_prim(m, call, prim::STR);
        }
        Some("toString") => {
            let why = m.reason("array join (element ToString)");
            m.cons(
                elems,
                Cons::Implicit {
                    reason: why,
                    proto: Protocol::ToPrimitive,
                    region: m.thrown,
                },
            );
            implicit_args(m, call, "join separator", Protocol::ToPrimitive);
            if array_chain(m, t) {
                let join = program_join(m, t);
                invoke_join(m, t, join, call);
            }
            ret_prim(m, call, prim::STR);
        }
        Some("keys") => {
            let it = iter_over(m, call, members::ARRAY_ITERATOR, num);
            ret_tok(m, call, it);
        }
        Some("values") => {
            let iterated = arr_iterated(m, t);
            let it = iter_over(m, call, members::ARRAY_ITERATOR, iterated);
            ret_tok(m, call, it);
        }
        Some("entries") => {
            let iterated = arr_iterated(m, t);
            let pairs = entry_pairs(m, call, None, iterated);
            let it = iter_over(m, call, members::ARRAY_ITERATOR, pairs);
            ret_tok(m, call, it);
        }
        Some("hasOwnProperty") => ret_prim(m, call, prim::BOOL),
        // A method the runtime declares the effects of (and no arm above
        // models): its declaration runs (`effects::run_native`). A name
        // `Array.prototype` does not define is no method of the array:
        // `Object.prototype`'s run through the chain, any other is absent
        // (`split`, `valueOf` through ToPrimitive, a class's method name on
        // a value that may also be an array).
        Some(n) => match effects::declared(Family::Array, n) {
            Some(e) => effects::run_native(m, e, t, call),
            None => undescribed_method(
                m,
                Family::Array,
                t,
                n,
                call,
                &format!("argument of unmodeled array method {n}"),
            ),
        },
    }
}
