//! The exhaustive remainder of `Expr`, part: arrays, maps and sets.

use super::*;

impl<'a> Gen<'a> {
    /// The receiver of a generic in-place permutation (`reverse`,
    /// `copyWithin` through `.call`): its arrays' lengths are ⊤ with the
    /// length floor on (`solve::arr_len`).
    fn permuted_len(&mut self, fx: &Fx, r: NodeId) {
        self.len_index_site(fx, r, "permuted");
        self.m.arr_permuted.insert(r);
        if !self.m.arr_floor_off {
            self.m.cons(
                r,
                Cons::LenIndex {
                    lo: crate::model::Iv::TOP.lo,
                    hi: crate::model::Iv::TOP.hi,
                },
            );
        }
    }

    /// Where the storeless `Cons::LenIndex` of receiver `r` runs
    /// (`Model::len_index_sites`). One site per node: a second function's
    /// rule on a node the first owns is a capture, which ends the fact.
    fn len_index_site(&mut self, fx: &Fx, r: NodeId, what: &str) {
        if (self.m.held_lengths || self.m.named_lengths) && !self.m.len_index_sites.contains_key(&r)
        {
            let site = self.store_site(fx.module, fx.f, what.into(), None, false);
            self.m.len_index_sites.insert(r, site);
        }
    }

    pub(super) fn expr_rest_collections(&mut self, fx: &Fx, e: &Expr) -> NodeId {
        let mi = fx.module;
        match e {
            // ------------------------------------------------------ arrays
            Expr::ArrayPushSpread { array_id, source } => {
                let a = self.local(mi, *array_id);
                let s = self.expr(fx, source);
                let it = self.iterate(s);
                self.list_push(a, None);
                self.elem_store(fx, a, it, "push...");
                self.prim_node(prim::NUM)
            }
            Expr::ArrayPop(id) => {
                let a = self.local(mi, *id);
                self.len_index_site(fx, a, "pop");
                // `pop` sets `length` (ArraySetLength): the array's length
                // moves (`solve::arr_len`).
                self.m.cons(
                    a,
                    Cons::LenIndex {
                        lo: crate::model::Iv::TOP.lo,
                        hi: crate::model::Iv::TOP.hi,
                    },
                );
                let out = self.elem_load(a);
                self.m.add_prim(out, prim::UNDEF);
                // The node is the call `a.pop()`: a receiver that holds its
                // own `pop` (an own property, an own prototype, an object
                // behind the Array annotation) runs that method, and its
                // result is the node's value (codegen: the checked entry
                // `js_array_m_pop0`).
                if super::array_method_tiers() {
                    let pop = self.m.atom("pop");
                    self.folded_site(
                        fx,
                        "ArrayPop",
                        &perry_hir::folded_call::Receiver::Local(*id),
                        pop,
                        a,
                    );
                    let ret = self.mcall(a, Key::Named(pop), vec![], vec![]);
                    self.m.edge(ret, out);
                }
                out
            }
            // `Array.prototype.reverse.call(r)`: with the length floor on, a
            // permutation of an Array whose length may grow is ⊤ (Q1,
            // `Model::arr_len_permuted`); this generic form makes it ⊤ for
            // every array receiver, as `pop` does.
            Expr::ArrayReverseValue { receiver } => {
                let r = self.expr(fx, receiver);
                self.permuted_len(fx, r);
                r
            }
            Expr::ArrayCopyWithinValue {
                receiver,
                target,
                start,
                end,
            } => {
                let r = self.expr(fx, receiver);
                self.permuted_len(fx, r);
                let _ = self.prim_op(
                    fx,
                    &[target, start],
                    prim::NUM,
                    "copyWithin",
                    Protocol::ToPrimitive,
                );
                if let Some(x) = end {
                    let _ = self.prim_op(fx, &[x], prim::NUM, "copyWithin", Protocol::ToPrimitive);
                }
                r
            }
            // R-ARRAYLIKE-CALL: the node is a method call (ECMA-262 13.3.6.1):
            // the receiver, then the arguments are evaluated, then the method
            // runs with `this` = the receiver. The array method's own rule
            // hands `thisArg` to the callback; a receiver that holds its own
            // method under the name runs that one (codegen guards the node:
            // `expr/logical_collections.rs`).
            Expr::ArrayLikeMethod {
                method,
                receiver,
                args,
                source,
            } => {
                let r = self.expr(fx, receiver);
                let args = self.evaluate_all(fx, args);
                let key = Key::Named(self.m.atom(method));
                match source {
                    perry_hir::ArrayLikeSource::Receiver => self.mcall(r, key, args, vec![]),
                    // `Array.prototype.m.call(x, ..)`, and a binding that
                    // captured the method: the value under the key of
                    // `%Array.prototype%`, called with `this` = `x`.
                    perry_hir::ArrayLikeSource::Prototype | perry_hir::ArrayLikeSource::Binding => {
                        let p = crate::builtins::native_proto(&mut self.m, "Array");
                        let proto = self.tok_node(p);
                        let callee = self.load(proto, key);
                        self.call_value(callee, ThisArg::Node(r), args, vec![])
                    }
                }
            }

            // ---------------------------------------------- maps and sets
            Expr::MapNew => {
                let (t, n) = self.bobj(mi, "Map");
                self.m.map_born(t);
                n
            }
            Expr::SetNew => self.bobj(mi, "Set").1,
            Expr::MapNewFromArray(x) => {
                // Entries `[key, value]`: the map holds their contents.
                let v = self.expr(fx, x);
                let it = self.iterate_closed(v);
                let ek = self.m.elem_key();
                let inner = self.load(it, ek);
                let (t, n) = self.bobj(mi, "Map");
                let fa = self.m.field_any(t);
                self.m.edge(inner, fa);
                // AddEntriesFromIterable (24.1.1.2 step 4.f): each value is
                // Get(entry, "1"), as the constructor call does
                // (`builtins/constructors.rs`).
                self.m.map_born(t);
                let one = Key::Named(self.m.atom("1"));
                let val = self.load(it, one);
                let mv = self.m.map_vals(t);
                self.m.edge(val, mv);
                // R-MAP-GET-KEY: under every key (`map_common`).
                let mc = self.m.map_common(t);
                self.m.edge(val, mc);
                let zero = Key::Named(self.m.atom("0"));
                let key = self.load(it, zero);
                let mk = self.m.map_keys(t);
                self.m.edge(key, mk);
                n
            }
            Expr::SetNewFromArray(x) => {
                let v = self.expr(fx, x);
                let it = self.iterate_closed(v);
                let (t, n) = self.bobj(mi, "Set");
                let fa = self.m.field_any(t);
                self.m.edge(it, fa);
                n
            }
            // Rule MAP-KV: a typed Map's `[k, v]` for-of reads the key and
            // the value of each entry apart (`Cons::MapEntryAt`); `undefined`
            // for a value that is no collection.
            Expr::MapEntryKeyAt { map, idx } | Expr::MapEntryValueAt { map, idx } => {
                let value = matches!(e, Expr::MapEntryValueAt { .. });
                let m = self.expr(fx, map);
                let _ = self.expr(fx, idx);
                let out = self.tmp("map-entry");
                self.m.cons(m, Cons::MapEntryAt { value, dst: out });
                self.m.add_prim(out, prim::UNDEF);
                out
            }
            Expr::SetValueAt { set: map, idx } => {
                // The for-of index walk over a typed Map or Set (HIR
                // `lower_decl/body_stmt.rs`): the runtime reads the
                // collection's own entry list at a live index
                // (`js_set_value_at`, `js_map_entry_key_at` / `_value_at`),
                // `undefined` for a value that is no collection. No [[Get]]
                // runs, so no prototype member is read: it is the element
                // read of the contents, as `values()` (`SetValues`) is.
                let m = self.expr(fx, map);
                let _ = self.expr(fx, idx);
                let ek = self.m.elem_key();
                let out = self.load(m, ek);
                self.m.add_prim(out, prim::UNDEF);
                out
            }
            Expr::MapEntries(x) => {
                // Rule MAP-KV: each entry of the materialized Map is
                // CreateArrayFromList(« key, value ») (ECMA-262 24.1.5.1):
                // index 0 the key, index 1 the value (`Cons::MapEntryAt`),
                // each its own slot (`Model::index_slot`).
                let m = self.expr(fx, x);
                let tm = self.new_arr_birth(mi, "entry", false, false);
                self.m.ordinary_arrays.insert(tm);
                let t = self.m.tok(TokKind::Obj(tm, NO_CTX));
                for (i, value) in [(0, false), (1, true)] {
                    let part = self.tmp("map-entry");
                    self.m.cons(m, Cons::MapEntryAt { value, dst: part });
                    let s = self.m.index_slot(t, i);
                    self.m.edge(part, s);
                }
                let pair = self.tok_node(t);
                self.new_arr_from(mi, "entries", &[pair])
            }
            Expr::MapKeys(x) | Expr::MapValues(x) | Expr::SetValues(x) => {
                let m = self.expr(fx, x);
                let ek = self.m.elem_key();
                let el = self.load(m, ek);
                self.new_arr_from(mi, "values", &[el])
            }
            Expr::ObjectFromEntries(x) => {
                let v = self.expr(fx, x);
                let it = self.iterate_closed(v);
                // Each entry's key and value: its `"0"` and `"1"` (a
                // [[Get]] under a number key), not every member of its chain.
                let inner = self.tmp("load");
                let (t, n) = self.bobj(mi, "fromEntries");
                crate::builtins::object_statics::from_entries(&mut self.m, it, inner, t);
                n
            }
            Expr::ObjectValues(x) => {
                let v = self.expr(fx, x);
                let el = self.own_values(v);
                self.new_ordinary_arr_from(mi, "values", &[el])
            }
            Expr::ObjectEntries(x) => {
                // Each entry is CreateArrayFromList(« key, value »)
                // (ECMA-262 7.3.23 EnumerableOwnProperties step 4.a.ii.2.b):
                // index 0 the key (`Cons::OwnKeys`, rule EK), index 1 the
                // value, each its own slot (`Model::index_slot`). Keys and
                // values are not paired: each key reads every value.
                let v = self.expr(fx, x);
                let el = self.own_values(v);
                let ks = self.own_keys(v);
                let tm = self.new_arr_birth(mi, "entry", true, false);
                self.m.ordinary_arrays.insert(tm);
                let t = self.m.tok(TokKind::Obj(tm, NO_CTX));
                let k0 = self.m.index_slot(t, 0);
                self.m.edge(ks, k0);
                let v1 = self.m.index_slot(t, 1);
                self.m.edge(el, v1);
                let pair = self.tok_node(t);
                self.new_ordinary_arr_from(mi, "entries", &[pair])
            }
            e @ (Expr::ObjectGroupBy { items, key_fn } | Expr::MapGroupBy { items, key_fn }) => {
                let v = self.expr(fx, items);
                let it = self.iterate_closed(v);
                let f = self.expr(fx, key_fn);
                let num = self.prim_node(prim::NUM);
                let k = self.callback(f, vec![it, num]);
                let group = self.new_arr_from(mi, "group", &[it]);
                // `Object.groupBy` makes a null-prototype object
                // (`members::box_chain`); `Map.groupBy` a Map, whose keys and
                // groups are its contents. Born from groups, not by `new
                // Map()`, it is never closed (`solve/map_vals.rs`): `get`
                // reads its contents.
                let kind = if matches!(e, Expr::MapGroupBy { .. }) {
                    "Map"
                } else {
                    "groups"
                };
                let (t, n) = self.bobj(mi, kind);
                crate::builtins::object_statics::group_by(&mut self.m, k, group, t);
                if kind == "Map" {
                    // A birth of the Map (`map_born`) whose contents no
                    // modelled `set` wrote: open (`map_open`), its values
                    // are the groups in its any-key field.
                    self.m.map_born(t);
                    self.m.map_open(t);
                }
                n
            }
            Expr::ArrayFrom(x, _) => {
                let v = self.expr(fx, x);
                let it = self.iterate_closed(v);
                self.m.cons(v, Cons::FromArrayLike { dst: it });
                match self.own_strict_arguments(fx, x) {
                    // Rule R-FROM-ARGS (`Model::args_copies`): a fresh
                    // Array whose index `k` is the run's `arguments[k]`
                    // (23.1.2.1 step 5.k.iv: no index below the length is
                    // skipped, so no hole). Its elements are `it` too: a
                    // read the copy cannot keep exact reads them all.
                    Some(atm) => {
                        let (tm, n) = self.new_dense_arr_tmpl(mi, "from", &[it]);
                        self.m.args_copies.insert(tm, atm);
                        self.m.rest_owner.insert(tm, fx.f);
                        self.m.ordinary_arrays.insert(tm);
                        n
                    }
                    None => self.new_arr_from(mi, "from", &[it]),
                }
            }
            Expr::IteratorToArray(x) | Expr::ForOfToArray(x) => {
                let v = self.expr(fx, x);
                let it = self.iterate(v);
                self.new_arr_from(mi, "from", &[it])
            }
            Expr::ForAwaitToArray(x) => {
                let v = self.expr(fx, x);
                let it = self.iterate_closed(v);
                let aw = self.awaited(it);
                let arr = self.new_arr_from(mi, "fromAsync", &[aw]);
                self.promise_of(mi, arr)
            }
            Expr::ArrayFromArrayLikeHoley(x) => {
                let v = self.expr(fx, x);
                let el = self.load(v, Key::any());
                self.m.add_prim(el, prim::UNDEF);
                self.new_arr_from(mi, "fromLike", &[el])
            }
            Expr::ArrayFromMapped {
                iterable,
                map_fn,
                this_arg,
            } => {
                let v = self.expr(fx, iterable);
                let it = self.iterate_closed(v);
                self.m.cons(v, Cons::FromArrayLike { dst: it });
                let f = self.expr(fx, map_fn);
                let this = match this_arg {
                    Some(t) => ThisArg::Node(self.expr(fx, t)),
                    None => ThisArg::Undef,
                };
                let num = self.prim_node(prim::NUM);
                let ret = self.call_value(f, this, vec![it, num], vec![]);
                self.new_arr_from(mi, "fromMapped", &[ret])
            }
            Expr::GetAsyncIterator(x) => {
                let v = self.expr(fx, x);
                self.async_iterator_of(mi, v)
            }
            Expr::IteratorFrom(x) | Expr::GetIterator(x) => {
                let v = self.expr(fx, x);
                // Rule RP2: the GetIterator of a guarded record's protocol
                // arm never sees an Array the runtime takes the array arm for.
                let record = matches!(x.as_ref(), Expr::LocalGet(s)
                    if matches!(e, Expr::GetIterator(_))
                        && self.record_locals.contains(&(mi, *s)));
                let v = if record { self.record_entry(v) } else { v };
                // The iterator yields what iterating `v` yields (holes
                // included, `Model::hole` of `v`), and nothing else.
                let (it, returned) = self.iterate_closed_with_iterator(v);
                let (tm, out) = self.new_dense_arr_tmpl(mi, "iterator", &[it]);
                if matches!(e, Expr::GetIterator(_)) {
                    self.m.get_iterator_src.insert(tm, v);
                }
                // R-ITER-SELF (`Cons::IterSelf`): the iterator is what `v`'s
                // `@@iterator` returned (`iterate_with` calls it), and `v`
                // itself only where that read may find no function (the
                // runtime then steps `v`, `js_get_iterator`). A record's
                // payload (`arrayRecordPayload`) is that iterator too: its
                // steps read `next` off it (`Cons::IterNext`).
                let own = self.tmp("get-iterator-self");
                self.m.cons(v, crate::model::Cons::IterSelf { dst: own });
                self.m.edge(own, out);
                self.m.edge(returned, out);
                out
            }
            // `Object(value)` (ECMA-262 20.1.1.1; perry-runtime
            // `js_object_coerce`): for `undefined` / `null` a new ordinary
            // object, else ToObject(value) (7.1.18): the object itself or a
            // wrapper of the primitive's kind. Never the primitive.
            Expr::ObjectCoerce(x) => {
                let v = self.expr(fx, x);
                let ws = ["BoxedNumber", "BoxedString", "BoxedBoolean", "Object(prim)"]
                    .map(|what| self.bobj(mi, what));
                let out = self.tmp("objcoerce");
                crate::builtins::to_object_into(&mut self.m, v, ws, out);
                let (_, o) = self.bobj(mi, "Object()");
                self.m.cons(
                    v,
                    crate::model::Cons::Guard {
                        test: crate::model::guard::NULLISH,
                        from: o,
                        dst: out,
                    },
                );
                out
            }
            _ => unreachable!("internal compiler error: expr_rest: not a collections variant"),
        }
    }
}

impl Gen<'_> {
    /// Rule R-FROM-ARGS: the template of the `arguments` object `x` reads
    /// when it is the walked function's own object in strict code: an
    /// unmapped object (10.4.4.6) that no code can rebind (`arguments` is
    /// no assignment target in strict code, 13.15.1) and whose indices no
    /// parameter write reaches. A sloppy function's mapped object
    /// (10.4.4.7) aliases its parameters: no rule, the copy holds every
    /// argument.
    fn own_strict_arguments(&mut self, fx: &Fx, x: &Expr) -> Option<TmplId> {
        if self.m.fromargs_off {
            return None;
        }
        let Expr::LocalGet(id) = x else { return None };
        let (n, strict) = self.m.funcs.get(fx.f as usize)?.arguments?;
        if !strict || self.local(fx.module, *id) != n {
            return None;
        }
        self.m.nodes[n as usize]
            .pts
            .to_sorted()
            .into_iter()
            .find_map(|t| match self.m.toks[t as usize] {
                crate::model::TokKind::Obj(tm, crate::model::NO_CTX)
                    if matches!(
                        self.m.tmpls[tm as usize].kind,
                        crate::model::TmplKind::Args { .. }
                    ) =>
                {
                    Some(tm)
                }
                _ => None,
            })
    }
}
