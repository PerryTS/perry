//! Constraint generation, part 4b: the helpers `expr_rest` calls (iterator
//! results, property definition, descriptors, JSON values, error objects,
//! runtime glue, CommonJS factory slots).

use crate::r#gen::{Fx, Gen, StepSlot};
use crate::model::*;
use perry_hir::Expr;

impl<'a> Gen<'a> {
    /// A plain-async step's iter-result slot as written with `done`
    /// (`IterResultSet(value, done)`). The step reads it back right after
    /// its body leaves: under `if (IterResultGetDone)` the last write was a
    /// `return` (done), after that arm an await's operand (not done), so
    /// each read takes the writes of its own flag only.
    pub(crate) fn iter_res_node(&mut self, fx: &Fx, done: bool) -> NodeId {
        self.step_slot(fx, StepSlot::Value(done))
    }

    pub(crate) fn step_slot(&mut self, fx: &Fx, slot: StepSlot) -> NodeId {
        let key = (fx.f, slot);
        if let Some(&n) = self.mods[fx.module as usize].iterres.get(&key) {
            return n;
        }
        let n = self.tmp("iterres");
        self.mods[fx.module as usize].iterres.insert(key, n);
        n
    }

    /// ToPropertyDescriptor of `desc` (`DESCRIPTOR_KEYS`): each key read with
    /// [[Get]], getters run. The values of `value`, `get` and `set`, the keys
    /// a definition uses.
    pub(crate) fn descriptor_reads(&mut self, desc: NodeId) -> [NodeId; 3] {
        let [value, get, set, _] = self.descriptor_fields(desc);
        [value, get, set]
    }

    /// `descriptor_reads`, and the value of `enumerable`.
    fn descriptor_fields(&mut self, desc: NodeId) -> [NodeId; 4] {
        crate::builtins::object_statics::descriptor_fields(&mut self.m, desc, |m| {
            let n = m.node_l("load");
            m.own(n);
            n
        })
    }

    /// `Object.defineProperty(o, key, desc)`: E5 on the target, the
    /// descriptor's value is a post-construction write, and its accessors
    /// become accessors of the target (called with `this` = the target).
    /// `accessor`: the descriptor is an accessor descriptor (FVA 4.3a): with
    /// a constant key the definition is an accessor key on every layout that
    /// does not hold the key as data, and either descriptor a key of a
    /// prototype (`Cons::DefineKey`), not E5 HARD.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn define_property(
        &mut self,
        fx: &Fx,
        o: NodeId,
        key: Option<String>,
        desc: NodeId,
        r: u32,
        accessor: bool,
        own: [Option<NodeId>; 2],
        kn: Option<(NodeId, bool)>,
        hidden: bool,
    ) {
        // The key `o` gains (`STAR_KEY`: a computed one), for the chain keys
        // a given prototype holds (`settle_native_given`).
        let dk = self.m.atom(key.as_deref().unwrap_or(crate::STAR_KEY));
        self.m.define_on.insert((o, dk, !accessor));
        // GLOBK3: a computed key `kn` decides at the solve, by receiver and
        // key (`Cons::DefineAnyKey`, `Model::define_computed_key`).
        if let (None, Some((kn, sym))) = (&key, kn) {
            let [v, dget, dset, en] = self.descriptor_fields(desc);
            let [get, set] = [(dget, own[0]), (dset, own[1])].map(|(r, own)| own.unwrap_or(r));
            let site = match accessor {
                true => u32::MAX,
                false => self.store_site(fx.module, fx.f, "defineProperty".into(), None, false),
            };
            if hidden && !accessor {
                self.m.hidden_data_defines.insert(site);
            }
            let c = self.m.define_rule(crate::model::DefineAny {
                o,
                key: kn,
                value: v,
                get,
                set,
                site,
                reason: r,
                accessor,
                annexb: false,
                desc: NO_NODE,
                en,
            });
            for n in [o, kn, get, set] {
                self.m.cons(n, c);
            }
            // Rule U8-OWN: DefinePropertyOrThrow (20.1.2.4) makes an own key
            // `kn` of `o` whose Get returns the descriptor's value, or what
            // its getter returns (10.1.8.1 step 7). A copy reads enumerable
            // keys only (7.3.25, 20.1.2.1, 20.1.2.3.1): a define with
            // `enumerable: false` records none.
            // Rule R-SYM-DEFINE: a key expression that is a Symbol of known
            // identity is never the String "__proto__" (ToPropertyKey keeps
            // a Symbol, ECMA-262 7.1.19), so its record (which acts only for
            // a key that may be "__proto__", `key_may_be_proto`) is none.
            let sym_key = sym && !self.m.symdef_off;
            if !(hidden && !accessor) && !sym_key && crate::builtins::object_statics::u8own_rule() {
                // An accessor's getter runs when a copy Gets the key, with
                // `this` = the copied object (`Cons::OwnComputedKey`).
                let (val, this) = match accessor {
                    false => (v, NO_NODE),
                    true => {
                        let ret = self.tmp("define-getter-ret");
                        let this = self.tmp("define-getter-this");
                        let callee = self.tmp("define-getter-callee");
                        self.m.getter_ret(get, this, ret, callee);
                        (ret, this)
                    }
                };
                self.m.cons(o, Cons::OwnComputedKey { key: kn, val, this });
            }
            return;
        }
        let [v, dget, dset, en] = self.descriptor_fields(desc);
        match &key {
            Some(k) => {
                let ka = self.m.atom(k);
                self.m.cons(
                    o,
                    Cons::DefineKey {
                        key: ka,
                        data: !accessor,
                        reason: r,
                        en,
                    },
                );
            }
            None => self.m.cons(
                o,
                Cons::Hard {
                    kind: Hard::E5DefineProperty,
                    reason: r,
                },
            ),
        }
        // An accessor descriptor has no value: the getter is the read.
        if !accessor {
            let k = match &key {
                Some(s) => Key::Named(self.m.atom(s)),
                None => Key::any(),
            };
            let site = self.store_site(fx.module, fx.f, "defineProperty".into(), None, false);
            if hidden {
                self.m.hidden_data_defines.insert(site);
            }
            self.m.cons(
                o,
                Cons::Store {
                    key: k,
                    src: v,
                    site,
                    region: self.region(),
                },
            );
        }
        let ka = match &key {
            Some(s) => self.m.atom(s),
            None => self.m.atom(crate::STAR_KEY),
        };
        if key.is_some() {
            self.m.add_accessor_atom(ka);
        }
        for ((read, setter), own) in [(dget, false), (dset, true)].into_iter().zip(own) {
            // A literal descriptor's own get/set (`accessor_literal`).
            let f = own.unwrap_or(read);
            self.m.cons(
                f,
                Cons::Accessor {
                    holder: o,
                    key: ka,
                    setter,
                },
            );
        }
    }

    /// `Object.defineProperty(o, k, desc)` where `k` is the key of the
    /// for-in body being walked (FVA 4.3b): each run decides on its key node
    /// `kn`. The run of one key defines it as `define_property` does a
    /// constant key; any other run defines a computed key. `own`: the
    /// descriptor's own get and set values when it is a literal written in
    /// place (else they are read from `desc`).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn define_keyed(
        &mut self,
        fx: &Fx,
        o: NodeId,
        kn: NodeId,
        desc: NodeId,
        r: u32,
        accessor: bool,
        own: [Option<NodeId>; 2],
    ) {
        self.m.for_in_defines.insert(fx.f);
        let [v, dget, dset, en] = self.descriptor_fields(desc);
        self.m.cons(
            kn,
            Cons::DefineKeyed {
                o,
                reason: r,
                accessor,
                en,
            },
        );
        if !accessor {
            let site = self.store_site(fx.module, fx.f, "defineProperty".into(), None, false);
            self.m.cons(
                kn,
                Cons::StoreKeyed {
                    o,
                    src: v,
                    site,
                    subj: NO_NODE,
                    region: self.region(),
                    copy: None.into(),
                },
            );
        }
        for ((read, setter), own) in [(dget, false), (dset, true)].into_iter().zip(own) {
            let f = own.unwrap_or(read);
            self.m.cons(
                kn,
                Cons::AccessorKeyed {
                    holder: o,
                    f,
                    setter,
                },
            );
        }
    }

    /// `key`: the key node deciding the one property (`NO_NODE`: none).
    pub(crate) fn descriptor_of(&mut self, mi: u32, o: NodeId, key: NodeId) -> NodeId {
        // A summary births a fresh descriptor from the template's incoming
        // edges. Each component needs a writer in the creating frame.
        let writers = std::array::from_fn(|_| self.tmp("load"));
        let (t, n) = self.bobj(mi, "descriptor");
        crate::builtins::object_statics::own_descriptor(&mut self.m, o, key, writers, t);
        n
    }

    /// `positions`: the parse's objects are position classes
    /// (`solve::json_pos`); a reviver may put its results at any position,
    /// so a reviver parse keeps one object token for the whole tree.
    pub(crate) fn json_value(&mut self, mi: u32, positions: bool, reviver: bool) -> NodeId {
        if self.m.arr_lazy_sabotage {
            // Negative control (`arrlazy`): a plain Array of Numbers, where
            // the runtime may return a lazy JSON array header.
            let arr = self.new_arr_birth(mi, "json", false, true);
            let at = self.m.tok(TokKind::Obj(arr, NO_CTX));
            let afa = self.m.field_any(at);
            self.m.add_prim(afa, prim::NUM);
            return self.tok_node(at);
        }
        // JSON text holds strings, numbers, booleans and null and no other
        // primitive (ECMA-262 25.5.1). A reviver's results replace values
        // anywhere in the tree (25.5.1.1 InternalizeJSONProperty), which
        // the reviver path's one store on the root does not place: any
        // primitive then.
        let vals = if reviver { prim::ALL } else { prim::JSON };
        let (t, n) = self.bobj(mi, "json");
        let arr = self.new_arr_template(mi, "json");
        let at = self.m.tok(TokKind::Obj(arr, NO_CTX));
        if positions {
            self.m.json_root(t, at);
            let out = self.tmp("json");
            self.m.edge(n, out);
            self.m.add_tok(out, at);
            self.m.add_prim(out, vals);
            return out;
        }
        // Without a reviver the result `t` / `at` is no value inside its own
        // tree (`Model::json_inner`): every nested object or array is `io` /
        // `ia`. A reviver runs with every object of the tree as its `this`
        // and its results replace values anywhere (25.5.1.1
        // InternalizeJSONProperty): one token for the whole tree.
        let (io, ia) = match reviver {
            true => (t, at),
            false => self.m.json_inner(t, at),
        };
        for o in [t, at, io, ia] {
            let fa = self.m.field_any(o);
            self.m.add_prim(fa, vals);
            self.m.add_tok(fa, io);
            self.m.add_tok(fa, ia);
        }
        let out = self.tmp("json");
        self.m.edge(n, out);
        self.m.add_tok(out, at);
        self.m.add_prim(out, vals);
        out
    }

    pub(crate) fn error_obj(&mut self, mi: u32, cause: Option<NodeId>) -> NodeId {
        let (t, n) = self.bobj(mi, "Error");
        for k in ["message", "stack", "name"] {
            let a = self.m.atom(k);
            let f = self.m.error_birth_field(t, a);
            self.m.add_prim(f, prim::STR);
        }
        if let Some(c) = cause {
            let a = self.m.atom("cause");
            let f = self.m.error_birth_field(t, a);
            self.m.edge(c, f);
        }
        n
    }

    /// `__perry_runtime` glue calls emitted by HIR lowering (iteration,
    /// destructuring, CJS module records).
    pub(crate) fn runtime_glue(
        &mut self,
        fx: &Fx,
        method: &str,
        object: Option<NodeId>,
        args: Vec<NodeId>,
        source_args: &[Expr],
        byte_offset: u32,
    ) -> NodeId {
        let arg = |i: usize| args.get(i).copied();
        match method {
            // `arrayRecordCloseAbsent` (js_array_record_close_absent): a
            // shape lookup of `return` on %ArrayIteratorPrototype%'s chain;
            // an accessor answers false without being called, so no program
            // code runs here; the close itself is `arrayRecordClose`'s model.
            // Rule RP2: the record's source local (`s` of `arrayRecordNeedsIterator(s = s)`).
            "arrayRecordNeedsIterator" => {
                if let Some(Expr::LocalSet(s, v)) = source_args.first() {
                    if matches!(v.as_ref(), Expr::LocalGet(x) if x == s) {
                        self.record_locals.insert((fx.module, *s));
                    }
                }
                self.prim_node(prim::BOOL)
            }
            // The entry of a for-of over a source annotated Map or Set
            // (`js_collection_walk_iterator`): `undefined` for that
            // collection with its intrinsic iteration, which the rest of the
            // loop reads by index; for any other value the iterator of it,
            // or of the result of the view the loop calls (`view`).
            "collectionWalkIterator" => {
                let (Some(v), Some(Expr::Bool(set)), Some(Expr::Integer(view))) =
                    (arg(0), source_args.get(1), source_args.get(2))
                else {
                    return self
                        .m
                        .top_val("collectionWalkIterator without its constants");
                };
                let of = if *set { RecordOf::Set } else { RecordOf::Map };
                let mut v = v;
                // A member of the value itself may replace the view a loop
                // calls, which `record_entry` does not look at: such a loop
                // keeps its question and every value its call.
                if *view == 0 {
                    self.m
                        .collection_walks
                        .push((fx.module, byte_offset, v, of));
                    v = self.record_entry(v, of);
                }
                let called = match view {
                    0 => None,
                    1 | 4 => Some("entries"),
                    2 => Some("keys"),
                    _ => Some("values"),
                };
                if let Some(name) = called {
                    let key = Key::Named(self.m.atom(name));
                    v = self.mcall(v, key, vec![], vec![]);
                }
                let it = self.get_iterator_node(fx.module, v, true);
                let out = self.tmp("collection-walk");
                self.m.edge(it, out);
                self.m.add_prim(out, prim::UNDEF);
                out
            }
            // The first `count` values of an iterator's item, `undefined`
            // past its end, in a fresh Array (`js_collection_walk_entry`).
            "collectionWalkEntry" => {
                let (Some(item), Some(Expr::Integer(count))) = (arg(0), source_args.get(1)) else {
                    return self.m.top_val("collectionWalkEntry without its count");
                };
                let all = self.iterate_closed(item);
                let slot = self.tmp("walk-entry");
                self.m.edge(all, slot);
                self.m.add_prim(slot, prim::UNDEF);
                self.new_dense_arr_from(fx.module, "walk-entry", &vec![slot; *count as usize])
            }
            "arrayRecordCloseAbsent"
            | "arrayRecordForBound"
            | "hasPathModule"
            | "isBuiltin"
            | "typedArrayForOfAdmits" => self.prim_node(prim::BOOL),
            // What codegen lowers them to: the cursor itself, the payload's
            // length, and `mode ? 0 : update`.
            // Rule DESTR-POS: an array pattern's pull at literal position
            // i reads index i (`arrayRecordIndex(c, i)`, perry-hir
            // `IteratorRecordPlan::element`): the Number i
            // (`Gen::num_literal`), so the read of an index-exact Array reads
            // its slot i alone (`Model::exact_index_slot`).
            "arrayRecordIndex" => match (source_args.get(1), arg(0)) {
                (Some(Expr::Integer(i)), _) => self.num_literal(*i as f64),
                (_, Some(a)) => a,
                (_, None) => self.prim_node(prim::NUM),
            },
            "arrayRecordLength" => self.prim_node(prim::NUM),
            "arrayRecordForUpdate" => {
                let out = self.tmp("glue-update");
                self.m.add_prim(out, prim::NUM);
                if let Some(a) = arg(1) {
                    self.m.edge(a, out);
                }
                out
            }
            "requireResolveNodeModules" => self.prim_node(prim::STR | prim::UNDEF),
            // The value checked, nothing else: a second argument is the
            // destructuring source offset (`--debug-symbols`) for the error
            // location, never the result (`js_require_object_coercible`).
            "requireObjectCoercible" => {
                let out = self.tmp("glue-pass");
                if let Some(a) = arg(0) {
                    self.m.edge(a, out);
                }
                out
            }
            // A for-of element: `mode ? value : element` (codegen), where
            // `value` was written by this loop's step after a result that is
            // not done (`step_yield_node`) and `element` is read below the
            // payload's length: what the iteration yields.
            "arrayRecordForValue" if source_args.len() == 3 => {
                let out = self.tmp("for-value");
                match &source_args[1] {
                    Expr::LocalGet(v) => {
                        let y = self.step_yield_node(fx, *v);
                        self.m.edge(y, out);
                    }
                    _ => self.m.edge(args[1], out),
                }
                match &source_args[2] {
                    Expr::IndexGet { object, index, .. }
                    | Expr::RegionOut { object, index, .. }
                        if matches!(object.as_ref(), Expr::LocalGet(_))
                            && matches!(index.as_ref(), Expr::NativeMethodCall { method, .. } if method == "arrayRecordIndex") =>
                    {
                        let Expr::LocalGet(p) = object.as_ref() else {
                            unreachable!()
                        };
                        let payload = self.local(fx.module, *p);
                        let it = self.iterate(payload);
                        self.m.edge(it, out);
                    }
                    _ => self.m.edge(args[2], out),
                }
                out
            }
            "arrayRecordPayload" | "arrayRecordForValue" => {
                // Rule RP2: the payload of a guarded record of source `s`.
                if let (Some(Expr::LocalGet(s)), Some(Expr::LocalSet(p, _))) =
                    (source_args.first(), source_args.get(1))
                {
                    if method == "arrayRecordPayload"
                        && self.record_locals.contains(&(fx.module, *s))
                    {
                        self.record_locals.insert((fx.module, *p));
                    }
                }
                let out = self.tmp("glue-pass");
                // `arrayRecordPayload(s, p = value, s = undefined)` is the
                // payload's value (codegen `native_runtime_branch`): neither
                // the released source nor the `undefined` written over it.
                match (method, args.get(1)) {
                    ("arrayRecordPayload", Some(&p)) => self.m.edge(p, out),
                    _ => {
                        for a in &args {
                            self.m.edge(*a, out);
                        }
                    }
                }
                // The payload of a for-of record is iterated by the loop.
                if method == "arrayRecordPayload" {
                    if let Some(a) = arg(0) {
                        let it = self.iterate(a);
                        let io = self.iter_out_node(fx);
                        self.m.edge(it, io);
                    }
                }
                out
            }
            // A fresh plain Array of exactly its arguments, in order: what
            // codegen lowers the glue to (`js_array_record_literal` allocates
            // an Array and pushes each value), so it is `Expr::Array` of the
            // arguments (gen_expr/literals.rs), its elements the array's field_any.
            "arrayRecordLiteral" => self.new_dense_arr_from(fx.module, "record", &args),
            "iteratorNextMethod" => {
                let Some(it) = arg(0) else {
                    return self.m.top_val("iteratorNextMethod without argument");
                };
                let out = self.tmp("nextmethod");
                self.m.cons(it, Cons::IterNext { dst: out });
                out
            }
            "iteratorStep" => {
                let (Some(it), Some(next)) = (arg(0), arg(1)) else {
                    return self.prim_node(prim::BOOL);
                };
                // Rule RP2: the protocol arm of a guarded record steps its
                // payload only when that is not an Array the runtime takes
                // the array arm for.
                let it = match source_args.first() {
                    Some(Expr::LocalGet(p)) if self.record_locals.contains(&(fx.module, *p)) => {
                        self.record_entry(it, RecordOf::Array)
                    }
                    _ => it,
                };
                // IteratorStep is IteratorNext with no value: `Call(next,
                // iterator, «»)` (ECMA-262 7.4.4, 7.4.7), as `js_iterator_step`
                // does it (a generator resumes with `undefined`, any other
                // `next` gets argc 0). Nothing unknown is passed.
                let res = self.call_value(next, ThisArg::Node(it), vec![], vec![]);
                self.step_done(res);
                // The step output: the value of a result that is not done,
                // or `undefined` the runtime publishes at done
                // (`js_iterator_step`), which destructuring reads.
                let va = self.m.atom("value");
                let v = self.load(res, Key::Named(va));
                let io = self.step_out_node(fx);
                self.m.edge(v, io);
                let all = self.iterate(it);
                self.m.edge(all, io);
                self.m.add_prim(io, prim::UNDEF);
                // A for-of loop reads its value only after a step that is
                // not done: the yielded values (`Model::yield_key`).
                if let Some(Expr::LocalSet(value, out)) = source_args.get(2) {
                    if matches!(out.as_ref(), Expr::NativeMethodCall { method, .. } if method == "iteratorStepOutput")
                    {
                        let yk = self.m.yield_key();
                        let yv = self.load(res, yk);
                        let y = self.step_yield_node(fx, *value);
                        self.m.edge(yv, y);
                        self.m.edge(all, y);
                    }
                }
                self.prim_node(prim::BOOL)
            }
            "iteratorStepOutput" => self.step_out_node(fx),
            // The rest element of an array destructuring (`[a, ...rest] =
            // it`): what codegen lowers it to, `js_array_push_f64(rest,
            // value)`, the array itself as the result.
            "iteratorRestAppend" => {
                let (Some(rest), Some(value)) = (arg(0), arg(1)) else {
                    return self.m.top_val("iteratorRestAppend without arguments");
                };
                // The append defines index `rest.length` (CreateDataProperty,
                // ECMA-262 8.6.2 IteratorBindingInitialization step 4.d,
                // 23.1.3.23 push): its key is a Number, a canonical numeric
                // String, never `@@iterator` or `__proto__`. The site says so
                // before its constraint exists (the solve is online), so the
                // append is no write that may change which `@@iterator` an
                // Array finds (`Model::array_iteration_writes`) and holds no
                // guarded record's protocol arm open (`Cons::RecordEntry`).
                let num = self.prim_node(prim::NUM);
                let site =
                    self.store_site(fx.module, fx.f, "rest element append".into(), None, false);
                self.m.stores[site as usize].key_value = Some(num);
                self.m.cons(
                    rest,
                    Cons::Store {
                        key: Key::any(),
                        src: value,
                        site,
                        region: self.region(),
                    },
                );
                let out = self.tmp("rest-append");
                self.m.edge(rest, out);
                out
            }
            "iteratorCloseOnThrow" | "iteratorCloseIfNotDone" | "arrayRecordClose" => {
                if let Some(a) = arg(0) {
                    // `iterator.return()` runs. An array record's is a
                    // fresh array iterator over its array, at its index
                    // (`js_array_record_close`), not the array.
                    let it = if method == "arrayRecordClose" {
                        let ek = self.m.elem_key();
                        let el = self.load(a, ek);
                        self.new_iter_from(fx.module, crate::builtins::ARRAY_ITERATOR_KIND, &[el])
                    } else {
                        // The record's iterator is what GetIterator's
                        // `v[Symbol.iterator]()` returned; the payload holds
                        // `v` in its place (`Cons::IterNext` steps it), so a
                        // returned iterator distinct from `v` is closed too.
                        let returned = self.iterator_of(a);
                        let it = self.tmp("close-iterator");
                        self.m.edge(a, it);
                        self.m.edge(returned, it);
                        it
                    };
                    // The runtime's IteratorClose: a protocol call.
                    let ra = self.m.atom("return");
                    let (rc, _) = self.new_call(ThisArg::Node(it), vec![], vec![]);
                    self.m.protocol_calls.insert(rc);
                    self.m.cons(
                        it,
                        Cons::MCall {
                            key: Key::Named(ra),
                            call: rc,
                        },
                    );
                }
                let out = self.tmp("close");
                self.m.edge(self.m.caught, out);
                for a in args.iter().skip(1) {
                    self.m.edge(*a, out);
                }
                out
            }
            // A literal CommonJS require (design CJS_LINK §3): the target's
            // init runs (every module body is in the program), and the value
            // is a read of its record binding; the caller reads `.exports`.
            "cjsRequireEdge" => {
                // The target's init guard runs its body here when it has not
                // run yet: what that body throws, this call throws.
                if let Some(Expr::ExternFuncRef { name, .. }) = source_args.first() {
                    let t = self
                        .imports_of(fx.module as usize)
                        .into_iter()
                        .find_map(|i| {
                            let binds = i.specifiers.iter().any(|sp| match sp {
                                perry_hir::ImportSpecifier::Named { local, .. }
                                | perry_hir::ImportSpecifier::Default { local }
                                | perry_hir::ImportSpecifier::Namespace { local } => local == name,
                            });
                            binds.then_some(i.resolved_path.as_ref()).flatten()
                        });
                    if let Some(t) = t.and_then(|p| self.path_index.get(p).copied()) {
                        let rt = self.module_raise(t);
                        let r = self.region();
                        self.m.edge(rt, r);
                    }
                }
                match arg(0) {
                    Some(record) => record,
                    None => self.m.top_val("cjsRequireEdge without its record binding"),
                }
            }
            "registerPathModule" | "registerPathModulePartial" => {
                if let Some(value) = arg(1) {
                    let registry = match source_args.first() {
                        Some(Expr::String(path)) if std::path::Path::new(path).is_absolute() => {
                            self.cjs_path_node(path)
                        }
                        _ => self.cjs_unknown_path,
                    };
                    // A CommonJS record publishes its live `exports`; a raw
                    // publication is the value itself. The registry union
                    // keeps the record for `require.cache`.
                    self.m.cons(value, Cons::CjsPublish { dst: registry });
                    self.m.edge(value, self.cjs_registry);
                    // `require_path` caches the record the registry answers
                    // under its file name. A CommonJS wrapper stores its
                    // record there itself; a JSON module does not.
                    if let Some(Expr::String(path)) = source_args.first() {
                        if std::path::Path::new(path).is_absolute() {
                            let key = Key::Named(self.m.atom(path));
                            let site = self.m.anon_store_site();
                            let region = self.m.thrown;
                            self.m.cons(
                                self.m.cjs_cache,
                                Cons::Store {
                                    key,
                                    src: value,
                                    site,
                                    region,
                                },
                            );
                        }
                    }
                }
                // The partial publication hands over the module's factory:
                // the runtime's path entry keeps it and calls it, with no
                // receiver and no arguments, when the module is required
                // again after its cache entry was deleted.
                if method == "registerPathModulePartial" {
                    if let Some(factory) = arg(2) {
                        // It runs inside a later require: a lazy module body.
                        let lazy = Some(self.m.lazy_raise);
                        let region = std::mem::replace(&mut self.m.gen_region, lazy);
                        let _ = self.call_value(factory, ThisArg::Undef, vec![], vec![]);
                        self.m.gen_region = region;
                    }
                }
                self.prim_node(prim::UNDEF)
            }
            "cjsInstall" => {
                // The CommonJS support module's cache and main record become
                // the runtime's `Module._cache` / `createRequire().cache` and
                // `process.mainModule`. Reads through `createRequire().cache`
                // are modelled (`builtins`, `Require.cache`); the runtime also
                // caches every record a computed specifier loads, under keys
                // it computes. The main record is what `process.mainModule`
                // reads (`builtins`). The result is `require.extensions`.
                if let Some(cache) = arg(0) {
                    // The runtime caches a record under its own canonical
                    // path only: a compiled module's record is the slot's
                    // birth publication already, and a module outside the
                    // graph is cached under a key no static read names. So
                    // a static edge's read of its target's slot (CJL2) sees
                    // that target's record, never the registry summary; the
                    // summary is reached through the computed paths only
                    // (`requirePathModule`, the program's `require` with a
                    // computed specifier, DECISIONS 150).
                    self.m.edge(cache, self.m.cjs_cache);
                }
                if let Some(main) = arg(1) {
                    self.m.edge(main, self.m.cjs_main);
                }
                crate::builtins::require_parts(&mut self.m);
                let out = self.tmp("cjs-extensions");
                self.m.edge(self.m.cjs_ext, out);
                out
            }
            "linkPathModuleParent" => {
                // The helper links an existing record through require.cache;
                // it does not publish a new path-module value.
                // Keep the record in the dynamic loader summary.
                if let Some(record) = arg(0) {
                    self.m.edge(record, self.cjs_registry);
                    // The runtime links the requiring module's cached record,
                    // or a stand-in object it makes for a parent outside the
                    // cache (`module_require.rs` `link_parent`). The whole
                    // program holds the records of the registry union. Per
                    // unit the requiring module is another module, its
                    // record another unit's value: unknown, as all their
                    // code is (`FactsConfig::unit`). Through the registry
                    // cell every CommonJS unit would read every unit's
                    // registry writes for a field its code rarely reads
                    // (opencode: 14879 units, 1929 writes each).
                    // The rest of the link, the parent being whatever the
                    // program's cache holds under the requiring path, and
                    // the push onto its `children`: `builtins::cjs_linked`.
                    let linked = crate::builtins::cjs_linked(&mut self.m);
                    self.m.edge(record, linked);
                    let pa = self.m.atom("parent");
                    let (_, stand_in) = self.bobj(fx.module, "CjsParent");
                    if self.unit_in.is_some() {
                        self.m.add_top(stand_in, |_| {
                            "the requiring module's record: another unit's".into()
                        });
                    } else {
                        let registry = self.cjs_registry;
                        self.m.edge(registry, stand_in);
                    }
                    self.store(
                        fx,
                        record,
                        Key::Named(pa),
                        stand_in,
                        "runtime parent link".into(),
                        None,
                        false,
                    );
                }
                self.prim_node(prim::UNDEF)
            }
            "requirePathModule" => {
                // The registry may run a lazy module body here.
                let r = self.region();
                self.m.edge(self.m.lazy_raise, r);
                // A path an instance knows is as good as a literal.
                let known = match source_args.first().map(|x| self.const_eval(fx.module, x)) {
                    Some(Some(crate::gen_const::Const::Str(s))) => Some(Expr::String(s)),
                    _ => None,
                };
                // A path node holds publications: a record's live exports or
                // a raw value, unwrapped once at registration. The registry
                // union holds the published values themselves (records, for
                // `require.cache`), so a read of it unwraps a record as the
                // runtime does, including an exports replacement during a
                // cycle, and never yields the record (DECISIONS 100).
                let out = self.tmp("require");
                let whole_registry = match known.as_ref().or(source_args.first()) {
                    Some(Expr::String(path)) if std::path::Path::new(path).is_absolute() => {
                        let named = self.cjs_path_node(path);
                        self.m.edge(named, out);
                        self.m.edge(self.cjs_unknown_path, out);
                        // The runtime also accepts directory package-main and
                        // index paths. Keep those on the summary until their
                        // resolver is modeled here as well.
                        std::path::Path::new(path).is_dir()
                    }
                    _ => true,
                };
                // Per unit a computed path is another module's exports:
                // another unit's value, unknown (`FactsConfig::unit`), as
                // the parent link's record is. Read through the registry
                // cell, each such unit took a stand-in of every registry
                // write and published a ⊤ write for each array it let
                // escape (opencode: 1122 units x 3660 arrays, 54.6M writes).
                if whole_registry {
                    if self.unit_in.is_some() {
                        self.m
                            .add_top(out, |_| "a computed require: another unit's exports".into());
                        self.m.add_prim(out, prim::ALL);
                    } else {
                        self.m
                            .cons(self.cjs_registry, Cons::CjsPublish { dst: out });
                    }
                }
                self.m.add_prim(out, prim::UNDEF);
                out
            }
            _ => {
                let why = format!("argument of runtime glue {method}");
                for n in object.into_iter().chain(args) {
                    self.to_sink(n, &why);
                }
                self.m.top_val(&format!("result of runtime glue {method}"))
            }
        }
    }

    /// What the step of the for-of loop whose value local is `value` yields.
    pub(crate) fn step_yield_node(&mut self, fx: &Fx, value: u32) -> NodeId {
        let key = (fx.f, value);
        if let Some(&n) = self.mods[fx.module as usize].stepyield.get(&key) {
            return n;
        }
        let n = self.tmp("stepyield");
        self.mods[fx.module as usize].stepyield.insert(key, n);
        n
    }

    /// What the current `iteratorStep` writes (`Gen::step_out`); outside
    /// a step, the function's output node (`iter_out_node`).
    fn step_out_node(&mut self, fx: &Fx) -> NodeId {
        match self.step_out {
            Some(n) => n,
            None => self.iter_out_node(fx),
        }
    }

    pub(crate) fn iter_out_node(&mut self, fx: &Fx) -> NodeId {
        if let Some(&n) = self.mods[fx.module as usize].iterout.get(&fx.f) {
            return n;
        }
        let n = self.tmp("iterout");
        self.mods[fx.module as usize].iterout.insert(fx.f, n);
        n
    }
}
