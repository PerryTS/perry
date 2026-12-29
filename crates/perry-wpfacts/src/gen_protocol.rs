//! Constraint generation: the promise and iteration protocols.
//!
//! What `await`, promise adoption, an untransformed async body, `for-of`
//! and GetIterator contribute to the model. Split from `gen_expr.rs` (file
//! size cap); the methods stay on `Gen`.

use crate::r#gen::{Fx, Gen};
use crate::model::*;

impl<'a> Gen<'a> {
    /// `await v` / promise adoption: the value itself (non-thenables), the
    /// settled value of promise objects, and for thenables whatever their
    /// `then` passes to the resolve function.
    pub(crate) fn awaited(&mut self, v: NodeId) -> NodeId {
        let (out, rj) = self.awaited_r(v);
        let thrown = self.thrown;
        if rj != thrown && rj != self.m.caught {
            self.m.edge(rj, thrown);
        }
        out
    }

    /// `awaited`, plus what the await rejects with (R-JOBTHROW, 27.7.5.3
    /// Await steps 5-6): the awaited promise's reason and what a
    /// thenable's `then` rejects with; the rejections no promise holds
    /// stay in `thrown`, which the caller reads beside it.
    pub(crate) fn awaited_r(&mut self, v: NodeId) -> (NodeId, NodeId) {
        let out = self.tmp("awaited");
        if !self.m.reach_thenable {
            let ra = crate::builtins::promise_reason_atom(&mut self.m);
            let thrown = self.thrown;
            self.m.cons(
                v,
                Cons::Load {
                    key: Key::Named(ra),
                    dst: thrown,
                    region: self.region(),
                },
            );
            return (self.awaited_plain(v, out), self.m.caught);
        }
        let rj = self.tmp("await-rejected");
        let ra = crate::builtins::promise_reason_atom(&mut self.m);
        self.m.cons(
            v,
            Cons::Load {
                key: Key::Named(ra),
                dst: rj,
                region: self.region(),
            },
        );
        // One rule with `builtins::adopt`: a value fulfils as itself only
        // when its `then` read is not callable (`Cons::Fulfil`).
        self.m.cons(v, Cons::Fulfil { dst: out });
        let pa = crate::builtins::promise_result_atom(&mut self.m);
        self.m.cons(
            v,
            Cons::Load {
                key: Key::Named(pa),
                dst: out,
                region: self.region(),
            },
        );
        // Thenables: `then(resolve, reject)` with runtime resolvers.
        let rn = self.tmp("resolver");
        let jn = self.tmp("rejecter");
        let then = self.m.atom("then");
        let (call, ret) = self.new_call(ThisArg::Node(v), vec![rn, jn], vec![]);
        let res = crate::builtins::resolver(&mut self.m, call, out);
        self.m.add_tok(rn, res);
        let rej = crate::builtins::rejecter(&mut self.m, rj);
        self.m.add_tok(jn, rej);
        self.m.cons(
            v,
            Cons::MCall {
                key: Key::Named(then),
                call,
            },
        );
        let _ = ret;
        (out, rj)
    }

    /// The value an admitted settled resume yields (`AsyncStepResumeNow`):
    /// a primitive as itself, a native promise's fulfilled value. Nothing
    /// rejects and no `then` runs; an object fulfils as itself only through
    /// `Cons::Fulfil` (a superset of the admitted primitives).
    pub(crate) fn settled_now(&mut self, v: NodeId) -> NodeId {
        let out = self.tmp("settled-now");
        if self.m.reach_thenable {
            self.m.cons(v, Cons::Fulfil { dst: out });
        } else {
            self.m.edge(v, out);
        }
        let pa = crate::builtins::promise_result_atom(&mut self.m);
        self.m.cons(
            v,
            Cons::Load {
                key: Key::Named(pa),
                dst: out,
                region: self.region(),
            },
        );
        out
    }

    /// `PERRY_FACTS_REACH_THENABLE=0` (`reach::thenable`): the previous
    /// `awaited`, where the value also flows into `out` as itself and the
    /// resolve function copies what a thenable passes it.
    fn awaited_plain(&mut self, v: NodeId, out: NodeId) -> NodeId {
        self.m.edge(v, out);
        let pa = crate::builtins::promise_result_atom(&mut self.m);
        self.m.cons(
            v,
            Cons::Load {
                key: Key::Named(pa),
                dst: out,
                region: self.region(),
            },
        );
        let t = crate::builtins::plain_resolver(&mut self.m, out);
        let resolver = self.tok_node(t);
        let thrown = self.thrown;
        let t = crate::builtins::plain_resolver(&mut self.m, thrown);
        let rej = self.tok_node(t);
        let then = self.m.atom("then");
        let (call, ret) = self.new_call(ThisArg::Node(v), vec![resolver, rej], vec![]);
        self.m.cons(
            v,
            Cons::MCall {
                key: Key::Named(then),
                call,
            },
        );
        let _ = ret;
        out
    }

    /// The body of an async function that runs untransformed: one without
    /// `await`, which `async_to_generator` leaves `is_async` and codegen
    /// lowers direct (`lower_async_rejecting_stmts`): a call returns a fresh
    /// promise (`js_async_fn_result`) settled with what the body returns, a
    /// returned thenable adopted, and rejected with what the body throws; a
    /// call never throws. Returns the body's context, whose `ret` is the
    /// settled value, and its throw region, the realm's rejection cell (as
    /// for the async-step driver's step closure, `async_callback`).
    pub(crate) fn async_body(&mut self, fx: &Fx) -> (Fx, NodeId) {
        let settled = self.tmp("async-settled");
        // R-JOBTHROW: the body throws into its own promise's reason
        // (27.7.5.1 AsyncFunctionStart step 4.f-g).
        let (p, rejected) = self.promise_of_r(fx.module, settled);
        self.m.edge(p, fx.ret);
        (
            Fx {
                ret: settled,
                ..fx.clone()
            },
            rejected,
        )
    }

    /// A fresh promise template whose settled value is `value`.
    pub(crate) fn promise_of(&mut self, mi: u32, value: NodeId) -> NodeId {
        self.promise_of_r(mi, value).0
    }

    /// `promise_of`, plus the promise's reason field: what a rejected
    /// `value` (a promise or thenable it adopts) rejects it with.
    pub(crate) fn promise_of_r(&mut self, mi: u32, value: NodeId) -> (NodeId, NodeId) {
        let tm = self.new_bobj_template(mi, "Promise");
        let t = self.m.tok(TokKind::Obj(tm, NO_CTX));
        let a = crate::builtins::promise_result_atom(&mut self.m);
        let f = self.m.field(t, a);
        let (aw, rj) = self.awaited_r(value);
        self.m.edge(aw, f);
        let r = crate::builtins::promise_reason(&mut self.m, t);
        self.m.edge(rj, r);
        (self.tok_node(t), r)
    }

    /// The values produced by iterating whatever `v` holds: elements of
    /// arrays/collections/primitive boxes, and for iterables the protocol:
    /// `v[Symbol.iterator]()`, then `.next()` on the result and on `v`
    /// itself, then `.value`.
    ///
    /// Rule R-ITER-DIRECT: only the engine holds this iterator, so the
    /// protocol takes `v` through `Cons::RecordEntry`: an ordinary Array
    /// whose iteration is the intrinsic one has no iterator object and no
    /// results. Its elements are the read of `v` itself: `Get(O, k)` for each
    /// `k` below the length at that step, a hole's `undefined` and an index
    /// its prototypes hold included (ECMA-262 23.1.5.1), which is all that
    /// `next()` yields. An iterator the program can name keeps its object
    /// (`get_iterator_node`, a written `a[Symbol.iterator]()`).
    pub(crate) fn iterate(&mut self, v: NodeId) -> NodeId {
        let entry = self.record_entry(v, crate::model::RecordOf::Array);
        self.iterate_with(v, entry, false).0
    }

    /// `iterate` by a consumer that can stop before the iterator is done:
    /// what it does with a value may throw (the mapper of `Array.from`, a
    /// `groupBy` callback, the adder of a collection constructor on an
    /// entry that is no object, a property definition), or it hands the
    /// iterator on (`Iterator.from`), and the runtime then closes the
    /// iterator (IteratorClose, ECMA-262 7.4.11): `return` is called on it,
    /// a protocol call as the for-of record's close is (`gen/glue.rs`).
    /// Rule R-ITER-DIRECT as in `iterate`: `%ArrayIteratorPrototype%` has no
    /// `return` (23.1.5.2) while `Cons::RecordEntry` holds the Array back.
    pub(crate) fn iterate_closed(&mut self, v: NodeId) -> NodeId {
        let entry = self.record_entry(v, crate::model::RecordOf::Array);
        let close = self.m.reach_iter_close;
        self.iterate_with(v, entry, close).0
    }

    /// `iterate_closed` with the iterator `v[Symbol.iterator]()` returned: the
    /// iterator becomes a value, so every `v` takes the protocol.
    pub(crate) fn iterate_closed_with_iterator(&mut self, v: NodeId) -> (NodeId, NodeId) {
        let close = self.m.reach_iter_close;
        self.iterate_with(v, v, close)
    }

    /// What the loop or the pattern over a record's payload `v` takes: the
    /// elements of an Array, or what the steps of an iterator yield. The
    /// payload is what GetIterator returned, so nothing reads `@@iterator` off
    /// an iterator there (`Cons::ArrayRecordEntry` holds them back).
    pub(crate) fn iterate_payload(&mut self, v: NodeId) -> NodeId {
        let array = self.tmp("payload-array");
        self.m.cons(v, Cons::ArrayRecordEntry { dst: array });
        let out = self.iterate(array);
        self.step_itself(v, out);
        out
    }

    /// The step of `v` itself, whose yielded values go to `out`: the runtime's
    /// (`js_get_iterator` returns a value it finds no iterator for unchanged),
    /// a protocol call as in `builtins::iterate`. R-ITER-SELF: only the values
    /// whose `@@iterator` read may find no function take it
    /// (`Cons::IterSelf`); a value whose read surely holds a method is iterated
    /// through it. Returns the values that are stepped.
    fn step_itself(&mut self, v: NodeId, out: NodeId) -> NodeId {
        let own = self.tmp("iterated-self");
        self.m.cons(v, Cons::IterSelf { dst: own });
        let (call, result) = self.new_call(ThisArg::Node(own), vec![], vec![]);
        self.m.protocol_calls.insert(call);
        let next = Key::Named(self.m.atom("next"));
        self.m.cons(own, Cons::MCall { key: next, call });
        // Only results seen not done: `Model::yield_key`.
        let key = self.m.yield_key();
        let region = self.region();
        self.m.cons(
            result,
            Cons::Load {
                key,
                dst: out,
                region,
            },
        );
        self.step_done(result);
        own
    }

    /// The elements of `v` and what the protocol yields for `entry`, the
    /// values of `v` GetIterator is asked for.
    fn iterate_with(&mut self, v: NodeId, entry: NodeId, close: bool) -> (NodeId, NodeId) {
        let out = self.tmp("iterated");
        let ik = self.m.iter_key();
        self.m.cons(
            v,
            Cons::Load {
                key: ik,
                dst: out,
                region: self.region(),
            },
        );
        let it = self.iterator_of(entry);
        let na = self.m.atom("next");
        let r1 = self.mcall(it, Key::Named(na), vec![], vec![]);
        // Only results seen not done: `Model::yield_key`.
        let va = self.m.yield_key();
        self.m.cons(
            r1,
            Cons::Load {
                key: va,
                dst: out,
                region: self.region(),
            },
        );
        self.step_done(r1);
        let own = self.step_itself(entry, out);
        if close {
            // The iterator is what `v[Symbol.iterator]()` returned, or `v`
            // itself (a value the runtime finds no iterator for: `own`).
            let ra = Key::Named(self.m.atom("return"));
            for recv in [it, own] {
                let (rc, _) = self.new_call(ThisArg::Node(recv), vec![], vec![]);
                self.m.protocol_calls.insert(rc);
                self.m.cons(recv, Cons::MCall { key: ra, call: rc });
            }
        }
        (out, it)
    }

    /// The consumer's read of `done` on the step results in `result`
    /// (`Model::step_done`), a node of the body being walked.
    pub(crate) fn step_done(&mut self, result: NodeId) {
        if let Some(d) = self.m.step_done(result) {
            self.m.own(d);
        }
    }

    /// `new.target` (ECMA-262 13.3.12.1): the constructor whose body reads it,
    /// a class derived from another value (`super()` passes its own target
    /// along), a `Reflect.construct` new target, or what unknown code gives.
    pub(crate) fn new_target_value(&mut self, fx: &Fx) -> NodeId {
        let out = self.tmp("new-target");
        let top = self.m.top_val("new.target");
        self.m.edge(top, out);
        self.m.edge(self.m.reflect_new_targets, out);
        for (mi, (_, module)) in self.modules.iter().enumerate() {
            for c in &module.classes {
                let derived = c.extends.is_some()
                    || c.extends_name.is_some()
                    || c.extends_expr.is_some()
                    || c.native_extends.is_some();
                if let Some(&tm) = self.mods[mi].classes.get(&c.name)
                    && (derived || fx.class == Some(tm))
                {
                    let t = self.m.tok(TokKind::ClassObj(tm));
                    self.m.add_tok(out, t);
                }
            }
        }
        if let Some(f) = fx.new_target {
            let t = self.m.tok(TokKind::Func(f, NO_CTX));
            self.m.add_tok(out, t);
        }
        out
    }

    /// GetIterator(v, async) (ECMA-262 7.4.3; the runtime's
    /// `js_get_async_iterator`, what `for await` iterates): `v[@@asyncIterator]()`,
    /// a protocol call whose result is the iterator; where `v` has none,
    /// CreateAsyncFromSyncIterator(GetIterator(v, sync)) (27.1.6.1): a fresh
    /// wrapper whose `next()` settles to a result whose value is the awaited
    /// sync value (AsyncFromSyncIteratorContinue, 27.1.6.4: a rejection
    /// rejects the step, which the loop's `await` throws, and closes the sync
    /// iterator, the `return` call `iterate_closed` makes). The loop's
    /// `await it.next()` and `.value` read are the program's own nodes.
    pub(crate) fn async_iterator_of(&mut self, mi: u32, v: NodeId) -> NodeId {
        let out = self.tmp("async-iterator");
        let (pc, it) = self.new_call(ThisArg::Node(v), vec![], vec![]);
        let wk = Key::Named(self.m.atom(crate::builtins::WK_ASYNC_ITERATOR));
        self.m.protocol_calls.insert(pc);
        self.m.rel(|| format!("protocolcall {pc}"));
        self.m.cons(v, Cons::MCall { key: wk, call: pc });
        self.m.edge(it, out);
        let vals = self.iterate_closed(v);
        let settled = self.awaited(vals);
        let wrapper = self.new_iter_from(
            mi,
            crate::builtins::ASYNC_FROM_SYNC_ITERATOR_KIND,
            &[settled],
        );
        self.m.edge(wrapper, out);
        out
    }

    /// What `v[Symbol.iterator]()` returns (GetIterator, ECMA-262 7.4.3):
    /// a protocol call.
    pub(crate) fn iterator_of(&mut self, v: NodeId) -> NodeId {
        let (pc, it) = self.new_call(ThisArg::Node(v), vec![], vec![]);
        let wk = Key::Named(self.m.atom(crate::builtins::WK_ITERATOR));
        self.m.protocol_calls.insert(pc);
        self.m.rel(|| format!("protocolcall {pc}"));
        self.m.cons(v, Cons::MCall { key: wk, call: pc });
        it
    }

    /// The disposal call of `using` / `await using` (perry-hir
    /// `lower_stmts_using_aware`: `x.__perry_dispose__()` /
    /// `await x.__perry_async_dispose__()` at every exit of the scope). The
    /// runtime (`try_symbol_dispose_dispatch`) first calls the method under
    /// `[Symbol.dispose]` (async: `[Symbol.asyncDispose]`, else
    /// `[Symbol.dispose]`) with `this` = the resource, and only without one
    /// the method of that name (a class method HIR renames). ECMA-262
    /// DisposeResources / Dispose: Call(method, value). The named call is the
    /// program site's own `MCall`; this adds the symbol-keyed calls, whose
    /// results are the call's result (what `await` settles, what it throws).
    /// They are runtime protocol calls (`Model::protocol_calls`), as the
    /// iterator protocol's are: the runtime makes them, not a program site.
    /// `await using` calls both keys: GetDisposeMethod takes
    /// `[Symbol.asyncDispose]`, and `[Symbol.dispose]` only where that is
    /// absent; a key the resource does not hold calls nothing.
    ///
    /// `x.__perry_using_check__(isAsync)` at the declaration
    /// (CreateDisposableResource) is the runtime's own validation, which no
    /// object has a method for: it returns undefined or throws.
    pub(crate) fn using_disposal(&mut self, recv: NodeId, property: &str, ret: NodeId) {
        let keys: &[&str] = match property {
            "__perry_using_check__" => {
                self.m.add_prim(ret, crate::model::prim::UNDEF);
                return;
            }
            "__perry_dispose__" => &["@@__perry_wk_dispose"],
            "__perry_async_dispose__" => &["@@__perry_wk_asyncDispose", "@@__perry_wk_dispose"],
            _ => return,
        };
        if self.m.using_dispose_sabotage {
            return;
        }
        for k in keys {
            let key = Key::Named(self.m.atom(k));
            let (pc, r) = self.new_call(ThisArg::Node(recv), vec![], vec![]);
            self.m.protocol_calls.insert(pc);
            self.m.rel(|| format!("protocolcall {pc}"));
            self.m.cons(recv, Cons::MCall { key, call: pc });
            self.m.edge(r, ret);
        }
    }
}
