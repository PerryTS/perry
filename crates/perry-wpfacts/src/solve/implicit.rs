//! Implicit protocol touches (`instanceof`, ToPrimitive, JSON, the console
//! formatter): the methods a value's protocols run, and where they throw.

use super::*;

impl Model {
    /// InstanceofOperator on `t` with left-hand side `lhs`: the protocol
    /// touch, its method called with `lhs`. Where the method is not
    /// modeled (⊤, a marker's run, a bound function's target), `lhs` is
    /// passed to unknown code: it escapes.
    pub fn has_instance(&mut self, t: Tok, reason: u32, lhs: NodeId) {
        self.instanceof_walk(lhs);
        let unknown =
            t == TOP || self.is_marker(t) || matches!(self.toks[t as usize], TokKind::Bound(_));
        if unknown {
            self.sink_node(lhs, reason);
            match self.toks[t as usize] {
                // `instanceof` a bound function runs its target's.
                TokKind::Bound(_) => self.escape(t, reason),
                _ => self.implicit(t, reason, Protocol::HasInstance, self.thrown),
            }
            return;
        }
        self.instanceof_prototype(t);
        let arg = self.has_instance_node(t);
        self.edge(lhs, arg);
        self.implicit(t, reason, Protocol::HasInstance, self.thrown);
    }

    /// Rule R-INST-PROTO: OrdinaryHasInstance (ECMA-262 7.3.22) step 4,
    /// `Get(C, "prototype")` on a callable right side `t`: the program's
    /// Load of the key, whose getter runs with `C` as `this`. The property
    /// is an accessor only where the program defined one: a function without
    /// an own `prototype` (arrow, method, async or builtin function) takes
    /// one by defineProperty or inherits it. The value is compared only
    /// (step 6): it goes nowhere. A right side with no [[Call]] ends at step
    /// 1; a bound function at step 2 (its target's InstanceofOperator); a
    /// Proxy's is its own [[Get]] (`implicit`). Once per right side; a
    /// superset where its `@@hasInstance` is another function than
    /// Function.prototype's.
    pub(crate) fn instanceof_prototype(&mut self, t: Tok) {
        if self.no_inst_proto_sabotage
            || matches!(self.toks[t as usize], TokKind::Proxy(_) | TokKind::Bound(_))
            || !self.typeof_function_tok(t)
            || !self
                .idx_done
                .insert((NO_NODE, t, NO_NODE, IDX_INSTANCEOF_PROTO))
        {
            return;
        }
        let home = self.fam_home(t);
        let (recv, dst) = self.per_token_nodes(|m| {
            (
                m.node_l("instanceof-right"),
                m.node_l("instanceof-prototype"),
            )
        });
        self.nodes[recv as usize].frame = home;
        self.nodes[dst as usize].frame = home;
        self.nodes[dst as usize].sink = true;
        let key = Key::Named(self.atom("prototype"));
        self.cons(
            recv,
            Cons::Load {
                key,
                dst,
                region: self.thrown,
            },
        );
        self.add_tok(recv, t);
    }

    /// OrdinaryHasInstance (7.3.22 steps 5-6) walks the left side's chain
    /// with O.[[GetPrototypeOf]]() until it meets C.prototype or null. An
    /// ordinary link runs no code there; a Proxy (the value itself, or one
    /// on its chain) runs its `getPrototypeOf` trap and the forward
    /// (10.5.1, `Cons::ProtoOf` on it), and the walk goes on from what that
    /// returns: the walk node holds every link (`ProtoOf` of the left side
    /// and of the walk node itself). Made for every left side that meets
    /// InstanceofOperator, once per node: a superset where `@@hasInstance`
    /// is another function than Function.prototype's, which walks nothing.
    pub(crate) fn instanceof_walk(&mut self, lhs: NodeId) {
        if !self.idx_done.insert((lhs, TOP, lhs, IDX_INSTANCEOF_WALK)) {
            return;
        }
        let w = self.node_l("instanceof-chain");
        self.nodes[w as usize].frame = self.nodes[lhs as usize].frame;
        self.cons(lhs, Cons::ProtoOf { dst: w });
        self.cons(w, Cons::ProtoOf { dst: w });
    }

    /// The argument node of the `@@hasInstance` call on `t`, one per token.
    pub(super) fn has_instance_node(&mut self, t: Tok) -> NodeId {
        if let Some(&a) = self.has_instance_arg.get(&t) {
            return a;
        }
        let a = self.node_l("hasinstance-arg");
        self.nodes[a as usize].frame = self.fam_home(t);
        self.has_instance_arg.insert(t, a);
        a
    }

    /// JSON's touch of `t` reads its own values only (`implicit`): a callable
    /// (never descended), an object whose own properties the solver models
    /// (`own_props_modelled`), or a host instance, which owns its fields and
    /// its declared [LegacyUnforgeable] members only
    /// (`host::instance_own`); any other keeps the any-key read.
    pub(super) fn json_reads_own(&self, t: Tok) -> bool {
        t != TOP
            && !self.is_native_value(t)
            && (self.is_callable_tok(t)
                || self.own_props_modelled(t)
                || crate::host::instance_own::host_instance(self, t))
    }

    /// `t` is an Array exotic object (IsArray, 7.2.2, of an ordinary value):
    /// an Array of the program, or an instance of a class whose native
    /// parent (on its class chain) is %Array% (`super()` makes it with
    /// ArrayCreate, 23.1.1.1 step 4).
    pub(super) fn array_exotic(&self, t: Tok) -> bool {
        if self.is_arr(t) {
            return true;
        }
        let TokKind::Obj(tm, _) = self.toks[t as usize] else {
            return false;
        };
        let mut at = Some(tm);
        while let Some(c) = at {
            let tp = &self.tmpls[c as usize];
            if let Some((_, name)) = &tp.native_parent {
                return name == "Array";
            }
            at = tp.parent;
        }
        false
    }

    /// `t` is callable (IsCallable, 7.2.3): a function, class, bound or
    /// builtin function value.
    pub(super) fn is_callable_tok(&self, t: Tok) -> bool {
        matches!(
            self.toks[t as usize],
            TokKind::Func(..) | TokKind::ClassObj(_) | TokKind::Bound(_) | TokKind::BuiltinFn(_)
        ) && !self.generator_object(t)
    }

    /// Rule R-GEN-NOT-CALLABLE: `t` is a generator object (the model's
    /// token of it is its step closure, `FuncInfo::gen_step`). It is an
    /// ordinary object made by OrdinaryCreateFromConstructor (ECMA-262
    /// 27.5.3.1 GeneratorStart's caller, 15.5.2 EvaluateGeneratorBody;
    /// 27.6 for an async one): it has no [[Call]] and no [[Construct]], so
    /// Call (7.3.13 step 2) and Construct of it throw a TypeError and
    /// IsCallable (7.2.3) is false. Its body resumes only through
    /// GeneratorResume / GeneratorResumeAbrupt (27.5.3.3, 27.5.3.4;
    /// 27.6.3.x), which the prototype's `next` / `return` / `throw` reach
    /// with the generator as their `this` (`Model::resume_generator`).
    pub(crate) fn generator_object(&self, t: Tok) -> bool {
        matches!(self.toks[t as usize], TokKind::Func(f, _) if self.funcs[f as usize].gen_step())
            && !self.gencall_sabotage
    }

    /// Rule TYPEOF-CALL: `typeof` of token `t` is surely "function" (an
    /// Object with [[Call]], ECMA-262 13.5.3): a function, class, bound or
    /// builtin function value (`builtins::surely_callable`),
    /// `Function.prototype` (itself a builtin function, 20.2.3), or a
    /// Proxy whose target is callable ([[Call]] is set at ProxyCreate,
    /// 10.5.14 step 7, and never removed). ⊤ and markers are not.
    pub(crate) fn typeof_function_tok(&self, t: Tok) -> bool {
        if t == TOP || self.is_marker(t) {
            return false;
        }
        match &self.toks[t as usize] {
            TokKind::NativeProto(_, Some(BuiltinNs::Function)) => true,
            TokKind::Proxy(p) => self.proxies[*p as usize].callable,
            _ => crate::builtins::surely_callable(self, t),
        }
    }

    /// The throw region of touch `proto` on `t`, fed into `region`: `None`
    /// when the touch is already made (its region then feeds `region` too),
    /// else the new region its calls and nested touches throw into.
    pub(crate) fn implicit_throw(
        &mut self,
        t: Tok,
        proto: Protocol,
        region: NodeId,
    ) -> Option<NodeId> {
        if self.stop_top.is_some() {
            let p = self.stop_top.as_ref().unwrap().cur_pos();
            if p == crate::topstop::NOPOS {
                self.note_nopos(std::panic::Location::caller(), "implicit-request");
            }
            let what = || format!("{proto:?} touch on {}", self.tok_words(t));
            let w = if self
                .stop_top
                .as_ref()
                .unwrap()
                .shared_key
                .contains_key(&(t, proto))
            {
                String::new()
            } else {
                what()
            };
            let s = self.stop_top.as_mut().unwrap();
            let id = s.shared_call((t, proto), || w, p);
            if !self.implicit_done.contains_key(&(t, proto)) {
                // `implicit` builds the touch's nodes and rules under it.
                s.shared_pos = (crate::topstop::SHARED, id);
            }
        }
        if let Some(&throw) = self.implicit_done.get(&(t, proto)) {
            self.edge(throw, region);
            return None;
        }
        let throw = self.node_l("implicit-throw");
        self.implicit_done.insert((t, proto), throw);
        self.edge(throw, region);
        Some(throw)
    }

    /// Builtin protocol touch on `t` (ToPrimitive, iteration, toJSON, then,
    /// inspect …): every function reachable as a property of `t` or its
    /// chain runs with `this` = `t` and unknown primitive arguments, or for
    /// `@@hasInstance` the `instanceof` left-hand sides (`has_instance`).
    /// What those calls throw completes the operation that asked for the
    /// touch (the runtime catches nothing: a throw from a console
    /// argument's `toJSON` or `[util.inspect.custom]` completes that
    /// `console.log`), so it reaches `region`: one `implicit-throw` node per
    /// `(t, proto)` is the region of the touch's calls and of the touches it
    /// runs in turn, and feeds the region of every request.
    #[track_caller]
    pub fn implicit(&mut self, t: Tok, reason: u32, proto: Protocol, region: NodeId) {
        let region = match region == self.thrown {
            true => self.native_extent(),
            false => region,
        };
        self.shared_scope(|m| m.implicit_touch(t, reason, proto, region));
    }

    /// Rule R2 (perry-runtime builtins/formatting.rs): how the formatter
    /// treats the depth of value `t`.
    fn inspect_shape(&self, t: Tok) -> InspectShape {
        match &self.toks[t as usize] {
            // GC_TYPE_CLOSURE (formatting.rs:820, format_function_for_console
            // / format_class_for_console): no limit check, own properties at
            // depth 1. `Object.prototype` stands for every builtin prototype,
            // `Function.prototype` among them; a builtin namespace whose chain
            // is not `Object.prototype` is a constructor or function.
            TokKind::Func(..)
            | TokKind::ClassObj(_)
            | TokKind::Bound(_)
            | TokKind::BuiltinFn(_)
            | TokKind::ObjectProto => InspectShape::Function,
            TokKind::Builtin(ns) if !builtins::ns_is_ordinary(*ns) => InspectShape::Function,
            TokKind::NativeProto(name, _) if name == "Function" => InspectShape::Function,
            // GC_TYPE_ERROR (formatting.rs:720, errors.rs:90), a Promise
            // (:821) and a weak collection (`format_weak_wrapper`, :803):
            // members at depth + 1 with no limit check.
            TokKind::Obj(tm, _) => match self.tmpls[*tm as usize].kind {
                TmplKind::BObj {
                    what: "Error" | "Promise" | "WeakMap" | "WeakSet",
                    ..
                } => InspectShape::Unchecked,
                _ => InspectShape::Ordinary,
            },
            _ => InspectShape::Ordinary,
        }
    }

    /// The protocols run on what touch `proto` reads, an inspection's at
    /// `shown` (rule R2).
    pub(super) fn touches_at(proto: Protocol, shown: Option<InspectAt>) -> Vec<Protocol> {
        proto
            .read_touches()
            .iter()
            .map(|&p| match (p, shown) {
                (Protocol::InspectShown(_), Some(at)) => Protocol::InspectShown(at),
                _ => p,
            })
            .collect()
    }

    /// A console call's formatter request on node `n` (rule R2): shown
    /// (`InspectShown`) or consumable by a specifier (`Inspect`), at depth 0
    /// under the call's own limit `floor`. An `ambient` call sets no limit
    /// of its own: it runs under the limit of the extent it runs in, at
    /// least `floor` (`inspect_raised`).
    pub(crate) fn console_inspect(
        &mut self,
        n: NodeId,
        reason: u32,
        shown: bool,
        region: NodeId,
        floor: u8,
        ambient: bool,
    ) {
        let mut limit = floor;
        if ambient {
            self.inspect_reqs.push((n, reason, shown, region, floor));
            limit = limit.max(self.inspect_raised);
        }
        self.console_inspect_at(n, reason, shown, region, limit);
    }

    pub(super) fn console_inspect_at(
        &mut self,
        n: NodeId,
        reason: u32,
        shown: bool,
        region: NodeId,
        limit: u8,
    ) {
        let at = InspectAt::arg(limit.max(INSPECT_DEFAULT_LIMIT));
        let proto = if shown {
            Protocol::InspectShown(at)
        } else {
            Protocol::Inspect(at)
        };
        self.cons(
            n,
            Cons::Implicit {
                reason,
                proto,
                region,
            },
        );
    }

    /// A touch under raised limit `limit` may run program code. The runtime
    /// starts it from the default limit
    /// (`InspectSettingsGuard::for_program_code`); re-issuing every ambient
    /// console request under `limit` over-approximates that (monotone).
    pub(super) fn raise_inspect_limit(&mut self, limit: u8) {
        let limit = limit.min(INSPECT_HARD_CAP);
        if limit <= self.inspect_raised.max(INSPECT_DEFAULT_LIMIT) {
            return;
        }
        self.inspect_raised = limit;
        let reqs = self.inspect_reqs.clone();
        for (n, reason, shown, region, floor) in reqs {
            if floor < limit {
                self.console_inspect_at(n, reason, shown, region, limit);
            }
        }
    }

    #[track_caller]
    pub(super) fn implicit_touch(&mut self, t: Tok, reason: u32, proto: Protocol, region: NodeId) {
        // R-BYTES-OPERAND: `Any` on a value that is no byte view.
        let proto = self.bytes_operand_on(t, proto);
        // A Proxy's ToPrimitive runs its [[Get]]s (`proxy_to_primitive`),
        // the formatter shows it running no trap (`proxy_inspect_shown`),
        // JSON serializes it through its internal methods (`proxy_json`).
        if let TokKind::Proxy(p) = self.toks[t as usize] {
            match proto {
                Protocol::ToPrimitive => return self.proxy_to_primitive(p, reason, region),
                Protocol::InspectShown(at) => {
                    return self.proxy_inspect_shown(p, at, reason, region);
                }
                Protocol::Json | Protocol::JsonValue => {
                    return self.proxy_json(p, reason, proto, region);
                }
                Protocol::Inspect(at) => return self.proxy_inspect(p, at, reason, region),
                _ => {}
            }
        }
        // Rule R2: the formatter reads a value only down to the inspect
        // depth limit (`InspectAt`): past the hard cap nothing; an ordinary
        // object past the limit prints `[Object]` with no read and no hook
        // lookup; a function's own values are at depth 1; an Error's, a
        // Promise's and a weak collection's are read with no limit check.
        let shown = match proto.inspect_at() {
            None => None,
            Some(at) => {
                if at.depth > INSPECT_HARD_CAP {
                    return;
                }
                let next = if self.unknown_kind(t) {
                    at.member()
                } else {
                    match self.inspect_shape(t) {
                        InspectShape::Function => at.fn_member(),
                        InspectShape::Unchecked => at.member(),
                        InspectShape::Ordinary if at.depth > at.limit => return,
                        InspectShape::Ordinary => at.member(),
                    }
                };
                if at.limit > INSPECT_DEFAULT_LIMIT && t != TOP {
                    self.raise_inspect_limit(at.limit);
                }
                Some(next)
            }
        };
        // I32 at rest (PR B): a protocol touch reads elements undecoded.
        self.rest_used(t);
        // The formatter's `%j` serializes the ARGUMENT (JSON.stringify,
        // 25.5.2.1): its own values are serialized by that touch's own
        // reads, never a value only the formatter shows (a chain member,
        // a class's `prototype`).
        if matches!(proto, Protocol::Inspect(_)) {
            self.implicit(t, reason, Protocol::Json, region);
        }
        // The touch looks up and calls the protocol's keys and reads its
        // values, nothing else.
        // `Protocol::Any` (a runtime operation whose protocol the model does
        // not name, e.g. a builtin method's argument) is runtime code: it
        // CALLS only methods whose names it spells, the keys some runtime
        // protocol names (`Protocol::runtime_keys`, as the protocol lookups
        // on a given prototype in `settle_native_given`; 11-24 decision),
        // never a method under an unknown key (`bind`, `call`, `apply`, a
        // program method). It may still READ any key (an array-like's
        // `length` and elements, a record's own values, a typed-array
        // source): those are loads (`reads`: getters run, each value is
        // touched by the same protocol), not calls. Calling every member of
        // the value's chain per touched value, each result touched again
        // (`of_result`), bound every builtin function a program holds at
        // every arity, and its solve did not end.
        let keys: Option<Vec<Atom>> = proto
            .keys()
            .map(|ks| ks.iter().map(|k| self.atom(k)).collect());
        // `Protocol::Callback` (program code handed the value) keeps every
        // key: `None`.
        let looked_up: Option<Vec<Atom>> = match &keys {
            Some(ks) => Some(ks.clone()),
            None if proto == Protocol::Callback => None,
            None => Some(
                Protocol::runtime_keys()
                    .iter()
                    .map(|k| self.atom(k))
                    .collect(),
            ),
        };
        let mut reads: Vec<Key> = proto
            .reads()
            .iter()
            .map(|k| Key::Named(self.atom(k)))
            .collect();
        // Of a typed array alone the text of depth -1 has the `length` (node
        // lib/internal/util/inspect.js `formatRaw`): no key of `READS`, which
        // is read on every value.
        if proto == Protocol::ShallowInspect && self.may_be_typed_array(t) {
            let length = self.atom("length");
            reads.push(Key::Named(length));
        }
        // JSON (25.5.2.2 SerializeJSONProperty): after the `toJSON` lookup
        // (a chain [[Get]], `keys`), a callable value serializes as
        // `undefined` and is never descended (step 10); any other object
        // serializes its ENUMERABLE OWN properties (25.5.2.5 / 25.5.2.6 via
        // EnumerableOwnProperties, 7.3.23): never its chain (`constructor`,
        // methods) nor a non-enumerable own one (a function's `prototype`).
        // `json_own`: those values (`Cons::OwnValues`, getters of own
        // accessors run) where the solver models the own properties.
        let mut json_own = false;
        if proto == Protocol::Any {
            reads.push(Key::any());
        }
        // R-BYTES-OPERAND: node reads `data.byteLength` with a [[Get]]
        // (writeFileSync `length = data.byteLength`, then writeSync's
        // validateOffsetLengthWrite): an accessor there runs. The native
        // copy reads the elements of a typed array or Buffer (a DataView's
        // bytes are no elements). `byteLength` is a DataView `READS` key
        // and names no buffer key, so the read observes nothing else.
        if proto == Protocol::BytesOperand {
            let bl = Key::Named(self.atom("byteLength"));
            reads.push(bl);
            let dv = matches!(
                self.toks[t as usize],
                TokKind::Obj(tm, _) if matches!(
                    self.tmpls[tm as usize].kind,
                    TmplKind::BObj { what: "DataView", .. }
                )
            );
            if !dv {
                let ek = self.elem_key();
                reads.push(ek);
            }
        }
        if proto.reads_all() {
            if matches!(proto, Protocol::Json | Protocol::JsonValue) && self.json_reads_own(t) {
                json_own = !self.is_callable_tok(t);
                // SerializeJSONArray (25.5.2.6 step 7.a) reads Get(value,
                // index): a hole reads an index on the chain (an accessor
                // there runs). The element key's load walks it.
                if self.array_exotic(t) {
                    let ek = self.elem_key();
                    reads.push(ek);
                }
            } else {
                reads.push(Key::any());
            }
        }
        let calls = keys.as_ref().is_none_or(|k| !k.is_empty());
        if !calls && reads.is_empty() && !json_own {
            return;
        }
        // `PERRY_WPF_IMPLSRC=1`: one stderr line per protocol request on `t`
        // (`keys` `None`: any method may run), naming the requesting rule
        // (the escape ledger's reason), the protocol, the token and its
        // kind; a second line names the implicit call the request opens.
        if implsrc_on() {
            let kind = format!("{:?}", self.toks[t as usize]);
            eprintln!(
                "perry: wpfacts implsrc: tok={t} marker={} done={} proto={proto:?} reason={:?} name={:?} kind={}",
                self.is_marker(t),
                self.implicit_done.contains_key(&(t, proto)),
                self.reasons[reason as usize],
                self.tok_name(t),
                &kind[..kind.len().min(80)]
            );
        }
        self.mark_use(t, proto.touch_bit());
        // A marker: the protocol runs on the values beside it; on the
        // marker it calls what the marker reaches under the protocol's
        // keys, an escape of that (`method_on`, DECISIONS 111). It has no
        // accessors, so its reads run nothing; what JSON serializes in turn
        // is what it reaches, touched (DECISIONS 45).
        if self.is_marker(t) {
            match &keys {
                None => {
                    let r = self.reach_of(t);
                    self.mark_escape_why(r, &|_| "protocol: on a marker".into());
                }
                Some(ks) => {
                    let inst: Vec<Atom> = proto
                        .instance_of_reads()
                        .iter()
                        .map(|k| self.atom(k))
                        .collect();
                    for &a in ks.iter().chain(&inst) {
                        let m = self.marker_load(t, Some(a));
                        self.mark_escape_why(m, &|_| "protocol: on a marker".into());
                    }
                }
            }
            if proto.reads_all() {
                let r = self.reach_of(t);
                self.mark_use(r, crate::model::MARK_TOUCH);
            }
            return;
        }
        if t == TOP {
            return;
        }
        let Some(throw) = self.implicit_throw(t, proto, region) else {
            return;
        };
        // The protocol calls on a marker family's token are of its run
        // (`call_run`): what they find on it is the family's.
        let home = self.fam_home(t);
        // Rule JSON-TOJSON (25.5.2.2 step 2): where `toJSON` is callable its
        // result replaces the value: nothing of `t` itself is read. The own
        // reads (`Protocol::JsonValue` on `t`) are made once the lookup may
        // give another value or none (`Cons::JsonOwn`), now or later in the
        // solve. A native value's lookup states no absence: its reads stay.
        if proto == Protocol::Json && !self.is_native_value(t) {
            if json_own || !reads.is_empty() {
                let f = self.node_l("json-tojson");
                self.nodes[f as usize].frame = home;
                self.nodes[f as usize].sink = true;
                let reads = self.read_region();
                self.cons(
                    f,
                    Cons::JsonOwn {
                        t,
                        reason,
                        region: throw,
                        reads,
                    },
                );
                let key = Key::Named(self.atom("toJSON"));
                self.load_from(t, t, key, f);
            }
            json_own = false;
            reads.clear();
        }
        // The values the protocol reads (getters run in the load) and, for
        // JSON, serializes in turn.
        for key in reads {
            let recv = self.node_l("implicit-recv");
            let dst = self.node_l("implicit-read");
            self.nodes[recv as usize].frame = home;
            self.nodes[dst as usize].frame = home;
            self.nodes[dst as usize].sink = true;
            self.cons(
                recv,
                Cons::Load {
                    key,
                    dst,
                    region: self.read_region(),
                },
            );
            for proto in Self::touches_at(proto, shown) {
                self.cons(
                    dst,
                    Cons::Implicit {
                        reason,
                        proto,
                        region: throw,
                    },
                );
            }
            self.add_tok(recv, t);
        }
        if json_own {
            let recv = self.node_l("implicit-recv");
            let dst = self.node_l("implicit-read");
            self.nodes[recv as usize].frame = home;
            self.nodes[dst as usize].frame = home;
            self.nodes[dst as usize].sink = true;
            self.cons(
                recv,
                Cons::OwnValues {
                    dst,
                    region: self.read_region(),
                },
            );
            for proto in Self::touches_at(proto, shown) {
                self.cons(
                    dst,
                    Cons::Implicit {
                        reason,
                        proto,
                        region: throw,
                    },
                );
            }
            self.add_tok(recv, t);
        }
        // An Error's `errors` elements (errors.rs:77 format_error_array) are
        // shown one level below the array, with no limit check either.
        if let (Some(at), true) = (shown, self.native_error_tok(t)) {
            let key = Key::Named(self.atom("errors"));
            let ek = self.elem_key();
            let recv = self.node_l("implicit-recv");
            let arr = self.node_l("implicit-read");
            let dst = self.node_l("implicit-read");
            for n in [recv, arr, dst] {
                self.nodes[n as usize].frame = home;
            }
            self.nodes[arr as usize].sink = true;
            self.nodes[dst as usize].sink = true;
            self.cons(
                recv,
                Cons::Load {
                    key,
                    dst: arr,
                    region: self.read_region(),
                },
            );
            self.cons(
                arr,
                Cons::Load {
                    key: ek,
                    dst,
                    region: self.read_region(),
                },
            );
            self.cons(
                dst,
                Cons::Implicit {
                    reason,
                    proto: Protocol::InspectShown(at.member()),
                    region: throw,
                },
            );
            self.add_tok(recv, t);
        }
        // `t instanceof C` for the constructors on its chain: `C`'s
        // `@@hasInstance` runs with `t` (`has_instance`).
        for k in proto.instance_of_reads() {
            let key = Key::Named(self.atom(k));
            let recv = self.node_l("implicit-recv");
            let dst = self.node_l("implicit-ctor");
            let lhs = self.node_l("implicit-lhs");
            for n in [recv, dst, lhs] {
                self.nodes[n as usize].frame = home;
            }
            self.nodes[dst as usize].sink = true;
            self.cons(
                recv,
                Cons::Load {
                    key,
                    dst,
                    region: self.read_region(),
                },
            );
            self.cons(dst, Cons::HasInstance { reason, arg: lhs });
            // The text names the value by that constructor's `name`: a
            // [[HasProperty]] (a Proxy's `has` trap runs), a [[Get]] (its
            // getter runs), then ToString of what it gives
            // (node lib/internal/errors.js `determineSpecificType`,
            // lib/internal/util/inspect.js `getConstructorName`).
            let name = self.node_l("implicit-ctor-name");
            self.nodes[name as usize].frame = home;
            self.nodes[name as usize].sink = true;
            let key = Key::Named(self.atom("name"));
            self.cons(
                dst,
                Cons::HasProp {
                    key,
                    idx: NO_NODE,
                    dst: NO_NODE,
                },
            );
            self.cons(
                dst,
                Cons::Load {
                    key,
                    dst: name,
                    region: self.read_region(),
                },
            );
            self.cons(
                name,
                Cons::Implicit {
                    reason,
                    proto: Protocol::ToPrimitive,
                    region: throw,
                },
            );
            self.add_tok(lhs, t);
            self.add_tok(recv, t);
        }
        if !calls {
            return;
        }
        // JSON-RT reads what `toJSON` returns (`json_rt_ret`).
        let ret = match proto {
            Protocol::Json => self.json_rt_ret(t),
            _ => self.node_named("implicit-ret", || format!("implicit-ret({t})")),
        };
        if proto == Protocol::ToPrimitive {
            self.to_prim_ret.insert(t, ret);
            self.to_prim_ret_nodes.insert(ret);
        }
        // Protocol results go back to the runtime only (touched below);
        // an awaited one is adopted first (below).
        self.nodes[ret as usize].sink = !proto.awaits_result();
        self.nodes[ret as usize].frame = home;
        // Protocol arguments are primitives (hints, keys), except
        // `@@hasInstance`'s, the `instanceof` left-hand sides. The
        // one protocol that hands user code runtime functions,
        // `then(resolve, reject)`, is modeled where it happens
        // (`builtins::adopt`): the resolvers there are synthetic functions
        // whose argument reaches the result.
        let args = match proto {
            Protocol::HasInstance => vec![self.has_instance_node(t)],
            _ => {
                let arg = self.node_l("implicit-arg");
                self.nodes[arg as usize].frame = home;
                self.add_prim(arg, prim::ALL);
                vec![arg; 4]
            }
        };
        let arg = args[0];
        let call = self.calls.len() as CallId;
        self.calls.push(CallSite {
            arg_list: crate::model::ArgList::Unstated,
            ordered_spreads: Vec::new(),
            first_arg_fixed: false,
            spread_pos: None,
            this: ThisArg::Tok(t),
            args,
            spread: vec![],
            ret,
            site: 0,
            region: throw,
            fwd_of: None,
        });
        self.protocol_calls.insert(call);
        self.why_mint(call, Some(t), reason);
        self.rel(|| format!("implicitcall {call} {t} {ret} {arg}"));
        if implsrc_on() {
            eprintln!(
                "perry: wpfacts implsrc-call: call={call} tok={t} proto={proto:?} reason={:?}",
                self.reasons[reason as usize]
            );
        }
        // The inspect hook alone gets an options object and the `inspect`
        // function (`Model::inspect_hook_args`).
        let hook = self.atom(crate::model::INSPECT_CUSTOM_METHOD);
        let hook_call = match &looked_up {
            Some(ks) if ks.contains(&hook) => {
                let args = self.inspect_hook_args(home);
                let site = CallSite {
                    args,
                    ..self.calls[call as usize].clone()
                };
                let hook_call = self.calls.len() as CallId;
                self.calls.push(site);
                self.protocol_calls.insert(hook_call);
                self.inspect_hook_calls.insert(hook_call);
                self.why_mint(hook_call, Some(t), reason);
                hook_call
            }
            _ => call,
        };
        let call_of = |key: Key| match key {
            Key::Named(a) if a == hook => hook_call,
            _ => call,
        };
        // A Proxy's protocol keys are its [[Get]]s (10.5.8, `proxy_get`),
        // each value called with `this` = the Proxy; OrdinaryHasInstance
        // (7.3.21 step 4) also reads Get( p, "prototype" ), a value compared
        // only.
        if let TokKind::Proxy(p) = self.toks[t as usize] {
            let mut ks: Vec<Key> = match &looked_up {
                None => vec![Key::any()],
                Some(ks) => ks.iter().map(|&a| Key::Named(a)).collect(),
            };
            if proto == Protocol::HasInstance {
                ks.push(Key::Named(self.atom("prototype")));
            }
            for key in ks {
                let f = self.proxy_get(p, key, NO_NODE);
                self.cons(f, Cons::Call { call: call_of(key) });
            }
        } else {
            match looked_up {
                None => self.method_on(t, Key::any(), call),
                Some(ks) => {
                    for a in ks {
                        self.method_on(t, Key::Named(a), call_of(Key::Named(a)));
                    }
                }
            }
        }
        // Results of protocol methods flow back to the runtime: what the
        // protocol runs on them (an iterator's `next`, a result's `value`,
        // what `toJSON` returns) is a touch of its own.
        if let Some(next) = proto.of_result() {
            let settled = if proto.awaits_result() {
                let dst = self.node_l("implicit-settled");
                self.nodes[dst as usize].sink = true;
                self.nodes[dst as usize].frame = home;
                crate::builtins::adopt(self, call, ret, dst);
                dst
            } else {
                ret
            };
            self.cons(
                settled,
                Cons::Implicit {
                    reason,
                    proto: next,
                    region: throw,
                },
            );
        }
    }
}

impl Model {
    /// The arguments of `[util.inspect.custom](depth, options, inspect)`
    /// (perry-runtime builtins/formatting.rs `run_inspect_custom_hook`): a
    /// primitive, then two values the runtime makes. Those are unknown here,
    /// but only for a hook that takes them: [`Self::inspect_hook_found`].
    pub(super) fn inspect_hook_args(&mut self, home: u32) -> Vec<NodeId> {
        let depth = self.node_l("implicit-arg");
        self.nodes[depth as usize].frame = home;
        self.add_prim(depth, prim::ALL);
        let made = self.node_l("implicit-arg");
        self.nodes[made as usize].frame = home;
        vec![depth, made, made, depth]
    }

    /// `callee` can run `call`: an inspect hook that takes more than the
    /// depth then gets its objects.
    pub(super) fn inspect_hook_found(&mut self, call: CallId, callee: Tok) {
        let takes_them = match self.toks[callee as usize] {
            TokKind::Func(f, _) => {
                let f = &self.funcs[f as usize];
                f.params.len() > 1 || f.rest.is_some() || f.has_arguments || f.foreign_params
            }
            TokKind::Bound(_) | TokKind::Proxy(_) => true,
            _ => false,
        };
        if takes_them && self.inspect_hook_calls.remove(&call) {
            let made = self.calls[call as usize].args[1];
            self.add_tok(made, TOP);
        }
    }
}

/// `PERRY_WPF_IMPLSRC=1` (`Model::implicit`).
pub(crate) fn implsrc_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("PERRY_WPF_IMPLSRC").is_some())
}

/// How the runtime's formatter treats a value's depth (rule R2,
/// `Model::inspect_shape`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum InspectShape {
    /// Read only at a depth within the limit; members one level deeper.
    Ordinary,
    /// Read at any depth within the hard cap; own values at depth 1.
    Function,
    /// Read at any depth within the hard cap; members one level deeper.
    Unchecked,
}
