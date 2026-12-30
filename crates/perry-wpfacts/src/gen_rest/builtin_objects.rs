//! The exhaustive remainder of `Expr`, part: builtin objects (dates, sets, math, strings, regexps and the web algorithms).

use super::*;
use crate::r#gen::StepSlot;
use crate::r#gen::glue::Descriptor;

impl<'a> Gen<'a> {
    /// The other half of a fold HIR chose by the receiver's bare NAME
    /// (`pre_scan_weakref_locals`: `r.deref()` is `Expr::WeakRefDeref`
    /// wherever a binding called `r` holds a `new WeakRef` somewhere in the
    /// module). The runtime helper tests the receiver's kind first and
    /// hands any other receiver to ordinary dispatch
    /// (`dispatch_foreign_weak_receiver`): the receiver's own `method`
    /// runs with `args`, and its result is the expression's. `kind` is the
    /// builtin the helper serves without a lookup.
    fn name_fold_call(
        &mut self,
        recv: NodeId,
        kind: &'static str,
        method: &str,
        args: Vec<NodeId>,
        out: NodeId,
    ) {
        if !self.name_folds {
            return;
        }
        let a = self.m.atom(method);
        // The helper forwards the values: the call's arguments are copies,
        // and the fold's own operands keep the roles the intrinsic gives
        // them (an identity observation, a sink).
        let args = args
            .into_iter()
            .map(|v| {
                let forwarded = self.tmp("name-fold-arg");
                self.m.edge(v, forwarded);
                forwarded
            })
            .collect();
        let (call, ret) = self.new_call(ThisArg::Node(recv), args, vec![]);
        self.m.name_fold_calls.insert(call, kind);
        self.m.cons(
            recv,
            Cons::MCall {
                key: Key::Named(a),
                call,
            },
        );
        self.m.edge(ret, out);
    }

    pub(super) fn expr_rest_builtin_objects(&mut self, fx: &Fx, e: &Expr) -> NodeId {
        let mi = fx.module;
        match e {
            // Rule R-SPAWN: a `child_process` function the HIR lowers to its
            // own construct is the call of that function's realm value, as
            // a call through the module object is (`child_process_call`).
            Expr::ChildProcessExecSync { .. }
            | Expr::ChildProcessSpawnSync { .. }
            | Expr::ChildProcessSpawn { .. }
            | Expr::ChildProcessFork { .. }
            | Expr::ChildProcessExec { .. }
            | Expr::ChildProcessExecFile { .. }
            | Expr::ChildProcessExecFileSync { .. }
                if !self.m.spawn_off =>
            {
                match self.child_process_call(fx, e) {
                    Some(ret) => ret,
                    None => {
                        let name = variant_name(e);
                        self.fail_closed(fx, e, &name)
                    }
                }
            }
            // ------------------------------------------- builtin objects
            // ECMA-262 26.1.1.1: the WeakRef keeps its target in
            // [[WeakRefTarget]], the slot the realm declarations of the
            // constructor (reached as a value) and of
            // `WeakRef.prototype.deref` name (`islot(.., target)`).
            Expr::WeakRefNew(x) => {
                let v = self.expr(fx, x);
                let (t, n) = self.bobj(mi, "WeakRef");
                let a = crate::builtins::internal_atom(&mut self.m, "target");
                let f = self.m.field(t, a);
                self.m.edge(v, f);
                n
            }
            Expr::WeakRefDeref(x) => {
                let r = self.expr(fx, x);
                let a = crate::builtins::internal_atom(&mut self.m, "target");
                let out = self.load(r, Key::Named(a));
                self.m.add_prim(out, prim::UNDEF);
                self.name_fold_call(r, "WeakRef", "deref", vec![], out);
                out
            }
            // FR-HOST (ECMA-262 26.2.1.1, 9.13 CleanupFinalizationRegistry;
            // perry weakref.rs `queue_pending_finalization_callbacks_after_gc`):
            // the registry keeps the cleanup callback, and the host later
            // calls it as a tick job (`js_queue_next_tick_args`) with `this`
            // undefined and one argument: a held value a `register` of this
            // registry kept (`[[held]]`, the realm declaration of
            // `FinalizationRegistry.prototype.register`), never a target or a
            // token. Its throw goes to the host (HostReportErrors), not to the
            // construct.
            Expr::FinalizationRegistryNew(cb) => {
                let c = self.expr(fx, cb);
                let (t, n) = self.bobj(mi, "FinalizationRegistry");
                let a = crate::builtins::internal_atom(&mut self.m, "held");
                let held = self.m.field_r(t, a);
                let arg = self.tmp("finreg-held");
                self.m.edge(held, arg);
                let (id, _) = self.new_call(ThisArg::Undef, vec![arg], vec![]);
                self.m.calls[id as usize].region = self.m.host_report;
                self.m.cons(c, Cons::Call { call: id });
                n
            }
            Expr::FinalizationRegistryRegister {
                registry,
                target,
                held,
                token,
            } => {
                let r = self.expr(fx, registry);
                // The registry keeps the target and the token by identity
                // (the weak collections' route).
                let t = self.expr(fx, target);
                self.m.identity(t, IdentityRoute::Collection);
                // The held value is the registry's: the fold's call runs the
                // declared `register` on a registry (it keeps the value in
                // `[[held]]`) and the receiver's own method on any other.
                let h = self.expr(fx, held);
                let k = match token {
                    Some(k) => {
                        let k = self.expr(fx, k);
                        self.m.identity(k, IdentityRoute::Collection);
                        k
                    }
                    None => self.prim_node(prim::UNDEF),
                };
                if !self.name_folds {
                    self.send_to_sink(h, "FinalizationRegistry held value");
                    return self.prim_node(prim::UNDEF);
                }
                let out = self.tmp("finreg-register");
                self.m.add_prim(out, prim::UNDEF);
                self.name_fold_call(r, "FinalizationRegistry", "register", vec![t, h, k], out);
                out
            }
            Expr::FinalizationRegistryUnregister { registry, token } => {
                let r = self.expr(fx, registry);
                let t = self.expr(fx, token);
                self.m.identity(t, IdentityRoute::Collection);
                if !self.name_folds {
                    return self.prim_node(prim::BOOL);
                }
                let out = self.tmp("finreg-unregister");
                self.m.add_prim(out, prim::BOOL);
                self.name_fold_call(r, "FinalizationRegistry", "unregister", vec![t], out);
                out
            }
            // Rule BD-A (`CtorPhase::birth_defines`): the constructor's
            // define creates fresh keys on the unobserved instance; each
            // is a birth store of the descriptor's value (or `undefined`).
            Expr::ObjectDefineProperty(o, ..) | Expr::ObjectDefineProperties(o, ..)
                if self.birth_define_owner(fx, e, o).is_some() =>
            {
                self.birth_define(fx, e, o)
            }
            Expr::ObjectDefineProperty(o, k, d)
            | Expr::ReflectDefineProperty {
                target: o,
                key: k,
                descriptor: d,
            } => {
                let on = self.expr(fx, o);
                let kn = self.expr(fx, k);
                let r = self.m.reason("E5 Object.defineProperty");
                let ext = self.sync_region();
                self.m.cons(
                    kn,
                    Cons::Implicit {
                        reason: r,
                        proto: Protocol::ToPrimitive,
                        region: ext,
                    },
                );
                // Rule R-NUM-KEY: DefinePropertyOrThrow's key is
                // ToPropertyKey(k) (ECMA-262 20.1.2.4 step 2, 7.1.19): a
                // constant Number is the name its ToString spells
                // (6.1.6.1.20: 3 -> "3", -0 -> "0", 1.5 -> "1.5"), the
                // receiver deciding as for that String key.
                let key = match self.m.numkey_sabotage {
                    false => self.const_property_key(mi, k),
                    true => self.const_key(mi, k),
                };
                // The wrong-fact control: a Number names a non-numeric key.
                let key = match self.m.numkey_wrong {
                    true => key.map(|s| match s.parse::<f64>() {
                        Ok(_) => format!("n{s}"),
                        Err(_) => s,
                    }),
                    false => key,
                };
                let accessor = self.accessor_descriptor(mi, d);
                // An accessor literal's own `get` / `set` is its constructor
                // argument: each define installs its own, whatever its key.
                // The literal's shape has one constructor for every site, so
                // a read of the built descriptor's field joins them all.
                let (dn, own) = match self.accessor_literal(mi, d) {
                    Some((class_name, args, get, set)) => {
                        let a = self.evaluate_all(fx, args);
                        let own = [get, set].map(|i| i.and_then(|i| a.get(i).copied()));
                        (self.new_named(fx, class_name, a, vec![]), own)
                    }
                    None => (self.expr(fx, d), [None, None]),
                };
                match self.for_in_key_of(mi, k).filter(|_| key.is_none()) {
                    Some(kp) => self.define_keyed(
                        fx,
                        on,
                        kp,
                        Descriptor {
                            desc: dn,
                            r,
                            accessor,
                            own,
                        },
                    ),
                    None => {
                        let hidden = !accessor && self.non_enumerable_literal(mi, d);
                        // A Symbol key (`Symbol.x`, `Symbol.for("s")`):
                        // never the String "__proto__" (R-SYM-DEFINE).
                        let sym = k.known_symbol().is_some();
                        self.define_property(
                            fx,
                            on,
                            key,
                            Descriptor {
                                desc: dn,
                                r,
                                accessor,
                                own,
                            },
                            Some((kn, sym)),
                            hidden,
                        );
                    }
                }
                // Rule R-REFLECT-DEFINE-BOOL: `Object.defineProperty`
                // returns its target (ECMA-262 20.1.2.4 step 6);
                // `Reflect.defineProperty` returns the Boolean of
                // [[DefineOwnProperty]] (28.1.3 step 4), never the target.
                match e {
                    Expr::ReflectDefineProperty { .. } if !self.m.reflect_define_sabotage => {
                        self.prim_node(prim::BOOL)
                    }
                    _ => on,
                }
            }
            Expr::ObjectDefineProperties(o, props) => {
                let on = self.expr(fx, o);
                let pn = self.expr(fx, props);
                let why = if self.m.explain {
                    format!(
                        "E5 Object.defineProperties at {}::{}",
                        self.mods[fx.module as usize].path, self.m.funcs[fx.f as usize].name
                    )
                } else {
                    "E5 Object.defineProperties".to_string()
                };
                let r = self.m.reason(&why);
                // A map of exactly known keys defines each by its descriptor
                // (`Cons::DefineAll`); any other map's own values are these
                // descriptors, defined under a computed key.
                let descs = self.tmp("own-descriptors");
                let reads = self.descriptor_reads(descs);
                let site = self.store_site(fx.module, fx.f, "defineProperty".into(), None, false);
                crate::builtins::object_statics::define_all(
                    &mut self.m,
                    on,
                    pn,
                    descs,
                    reads,
                    site,
                    r,
                );
                on
            }
            Expr::ObjectGetOwnPropertyDescriptor(o, k)
            | Expr::ReflectGetOwnPropertyDescriptor { target: o, key: k } => {
                let on = self.expr(fx, o);
                let kn = self.expr(fx, k);
                self.convert_to_property_key(kn);
                // A for-in run's key is the one property described.
                let key = self.for_in_key_of(mi, k).unwrap_or(kn);
                let d = self.descriptor_of(mi, on, key);
                // 20.1.2.8 / 28.1.7: an absent property gives `undefined`.
                self.m.add_prim(d, prim::UNDEF);
                d
            }
            Expr::ObjectGetOwnPropertyDescriptors(o) => {
                let on = self.expr(fx, o);
                // Rule R-DESCS-KEYED (`Cons::OwnDescs`): the merged
                // descriptor is of the values whose names are not known.
                let rest = self.tmp("descriptors-rest");
                let d = self.descriptor_of(mi, rest, NO_NODE);
                let (t, map) = self.bobj(mi, "descriptors");
                let fa = self.m.field_any(t);
                self.m.edge(d, fa);
                let dst = self.tmp("descriptors");
                self.m.cons(on, Cons::OwnDescs { map, rest, dst });
                dst
            }
            Expr::ObjectCreate(proto, props) => {
                let p = self.expr(fx, proto);
                let r = self.m.reason("E10 Object.create");
                let site = self.next_site(mi);
                let tm = self.m.tmpls.len() as TmplId;
                self.m.tmpls.push(Template {
                    kind: TmplKind::ObjCreate { module: mi, site },
                    display: format!(
                        "{}:Object.create#{site}",
                        self.mods[mi as usize].path_short()
                    ),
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
                    has_computed_members: true,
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
                let t = self.m.tok(TokKind::Obj(tm, NO_CTX));
                crate::builtins::object_statics::create_proto(&mut self.m, p, t, r);
                let n = self.tok_node(t);
                if let Some(props) = props {
                    let pv = self.expr(fx, props);
                    if crate::builtins::object_statics::create_props_rule() {
                        // Rule CREATE-PROPS: 20.1.2.2 step 3 is
                        // ObjectDefineProperties(obj, Properties) (20.1.2.3.1),
                        // `Object.defineProperties` on the object made here:
                        // a map of exactly known keys defines each by its
                        // descriptor (`Cons::DefineAll`).
                        let descs = self.tmp("own-descriptors");
                        let reads = self.descriptor_reads(descs);
                        let site =
                            self.store_site(fx.module, fx.f, "defineProperty".into(), None, false);
                        crate::builtins::object_statics::define_all(
                            &mut self.m,
                            n,
                            pv,
                            descs,
                            reads,
                            site,
                            r,
                        );
                    } else {
                        let descs = self.load(pv, Key::any());
                        self.define_property(
                            fx,
                            n,
                            None,
                            Descriptor {
                                desc: descs,
                                r,
                                accessor: false,
                                own: [None, None],
                            },
                            None,
                            false,
                        );
                    }
                }
                n
            }
            Expr::ObjectFreeze(o) | Expr::ObjectSeal(o) | Expr::ObjectPreventExtensions(o) => {
                let on = self.expr(fx, o);
                let r = self.m.reason("E8 freeze/seal/preventExtensions");
                let kind = match e {
                    Expr::ObjectFreeze(_) => Hard::E8Freeze,
                    Expr::ObjectSeal(_) => Hard::E8Seal,
                    _ => Hard::E8PreventExtensions,
                };
                self.m.cons(on, Cons::Hard { kind, reason: r });
                on
            }
            Expr::ReflectPreventExtensions(o) => {
                let on = self.expr(fx, o);
                let r = self.m.reason("E8 Reflect.preventExtensions");
                self.m.cons(
                    on,
                    Cons::Hard {
                        kind: Hard::E8PreventExtensions,
                        reason: r,
                    },
                );
                self.prim_node(prim::BOOL)
            }
            Expr::ObjectGetPrototypeOf(o) | Expr::ReflectGetPrototypeOf(o) => {
                let on = self.expr(fx, o);
                let out = self.tmp("protoof");
                self.m.cons(on, Cons::ProtoOf { dst: out });
                self.m.add_prim(out, prim::NULL);
                out
            }
            Expr::ObjectSetPrototypeOf(o, p)
            | Expr::ReflectSetPrototypeOf {
                target: o,
                proto: p,
            } => {
                let on = self.expr(fx, o);
                let pn = self.expr(fx, p);
                let r = self.m.reason("E6 Object.setPrototypeOf");
                crate::builtins::object_statics::set_prototype_of(&mut self.m, on, pn, r);
                // ECMA-262 20.1.2.23 step 5: Object.setPrototypeOf returns O
                // itself; 28.1.13 step 4: Reflect.setPrototypeOf returns the
                // Boolean of O.[[SetPrototypeOf]](proto), never O.
                if matches!(e, Expr::ReflectSetPrototypeOf { .. }) {
                    return self.prim_node(prim::BOOL);
                }
                on
            }
            // JSON-RT (`solve::json_rt`): the parse of `JSON.stringify(x)`
            // with no replacer function is a fresh tree mirroring `x`.
            Expr::JsonParse(text) | Expr::JsonParseTyped { text, .. }
                if json_rt_operands(text).is_some() =>
            {
                let (x, rest) = json_rt_operands(text).unwrap();
                // The stringify itself, as its own arm makes it.
                let r = self.m.reason("JSON.stringify value");
                let v = self.expr(fx, x);
                let ext = self.sync_region();
                self.m.cons(
                    v,
                    Cons::Implicit {
                        reason: r,
                        proto: Protocol::Json,
                        region: ext,
                    },
                );
                let _ = self.prim_op(
                    fx,
                    &rest,
                    prim::ALL,
                    "JSON.stringify replacer",
                    Protocol::Any,
                );
                let (obj, _) = self.bobj(mi, "json");
                let arr = self.new_arr_template(mi, "json");
                let at = self.m.tok(TokKind::Obj(arr, NO_CTX));
                let out = self.tmp("json-rt");
                self.m.cons(
                    v,
                    Cons::JsonCopy {
                        dst: out,
                        site: obj,
                        arr: at,
                        at: crate::solve::json_rt::JSON_AT_ROOT,
                    },
                );
                out
            }
            Expr::JsonParse(..) | Expr::JsonParseTyped { .. } | Expr::JsonRawJson(..) => {
                let _ = self.prim_kids(fx, e, prim::STR, "JSON.parse text", Protocol::ToPrimitive);
                {
                    let positions = self.m.json_positions;
                    self.json_value(mi, positions, false)
                }
            }
            Expr::JsonParseReviver { text, reviver }
            | Expr::JsonParseWithReviver(text, reviver) => {
                let _ = self.prim_op(
                    fx,
                    &[text],
                    prim::STR,
                    "JSON.parse text",
                    Protocol::ToPrimitive,
                );
                let rv = self.expr(fx, reviver);
                let born = self.m.tmpls.len();
                let v = self.json_value(mi, false, true);
                let s = self.prim_node(prim::STR);
                // Own values while sure, the rule on (`json_reviver_values`).
                let vals = match self.json_reviver_values(v, born) {
                    Some(own) => own,
                    None => self.load(v, Key::any()),
                };
                let holder = v;
                // The third argument (json/reviver.rs `create_reviver_context`,
                // JSON.parse source text access): a fresh ordinary object per
                // call, owning `source` (the primitive's source text) when the
                // value is a primitive, no own key otherwise.
                let ctx = self.tmp("reviver-context");
                for (what, source) in [
                    ("JsonReviverContext", false),
                    ("JsonReviverSourceContext", true),
                ] {
                    let t = crate::builtins::anon_tmpl(&mut self.m, what);
                    if source {
                        let a = self.m.atom("source");
                        let f = self.m.field(t, a);
                        self.m.add_prim(f, prim::STR);
                    }
                    self.m.add_tok(ctx, t);
                }
                // InternalizeJSONProperty on the tree's object values
                // (`json_reviver_walk`): each walked object is a holder too.
                let revived = self.tmp("json-revived");
                let walked = crate::builtins::json_reviver_walk(&mut self.m, vals, revived);
                let this = self.tmp("json-holder");
                self.m.edge(holder, this);
                self.m.edge(walked, this);
                let ret = self.call_value(rv, ThisArg::Node(this), vec![s, vals, ctx], vec![]);
                self.m.edge(ret, revived);
                // Stored under its key (`json_reviver_calls`).
                self.json_reviver_calls(v, ret, born);
                // The reviver's results replace values in the parsed tree.
                let tmp = self.tmp("revived");
                self.m.edge(ret, tmp);
                self.elem_store(fx, v, tmp, "reviver");
                let out = self.tmp("json-out");
                self.m.edge(v, out);
                self.m.edge(ret, out);
                out
            }
            Expr::JsonStringify(..)
            | Expr::JsonStringifyFull(..)
            | Expr::JsonStringifyPretty { .. } => {
                // toJSON / getters run; replacer functions are called by
                // the runtime with runtime values.
                let ks = kids(e);
                let replacer = match e {
                    Expr::JsonStringifyFull(_, r, _) => Some(&**r),
                    Expr::JsonStringifyPretty { replacer, .. } => replacer.as_deref(),
                    _ => None,
                };
                // A replacer function sees every value serialized, unseen
                // by the model (finding 14): with value
                // records on, the value's identity is observed.
                let replaced = self.m.value_records
                    && replacer.is_some_and(|r| {
                        !matches!(r, Expr::Null | Expr::Undefined | Expr::Array(..))
                    });
                // It is called back with them (`json_replacer_stringify`).
                if let Some(out) = self.json_replacer_stringify(fx, &ks, replacer, replaced) {
                    return out;
                }
                let out = if replaced && !ks.is_empty() {
                    let r = self.m.reason("JSON.stringify value");
                    let v = self.expr(fx, ks[0]);
                    let ext = self.sync_region();
                    self.m.cons(
                        v,
                        Cons::Implicit {
                            reason: r,
                            proto: Protocol::Json,
                            region: ext,
                        },
                    );
                    self.m.identity(v, IdentityRoute::JsonReplacer);
                    let out = self.tmp("primop");
                    self.m.add_prim(out, prim::STR | prim::UNDEF);
                    out
                } else {
                    self.prim_op(
                        fx,
                        &ks[..ks.len().min(1)],
                        prim::STR | prim::UNDEF,
                        "JSON.stringify value",
                        Protocol::Json,
                    )
                };
                let rest = &ks[ks.len().min(1)..];
                let _ = self.prim_op(
                    fx,
                    rest,
                    prim::ALL,
                    "JSON.stringify replacer",
                    Protocol::Any,
                );
                out
            }
            Expr::WebAssemblyCompile(..)
            | Expr::WebAssemblyModuleNew(..)
            | Expr::WebAssemblyModuleExports(..)
            | Expr::WebAssemblyModuleImports(..)
            | Expr::WebAssemblyModuleCustomSections { .. }
            | Expr::WebAssemblyInstantiate { .. }
            | Expr::WebAssemblyCallExport { .. } => self.wasm_construct(fx, e),
            // Web helper algorithms live beside this exhaustive routing match.
            Expr::TextEncoderNew
            | Expr::TextDecoderNew { .. }
            | Expr::TextEncoderEncode(..)
            | Expr::TextEncoderEncodeInto { .. }
            | Expr::TextDecoderDecode { .. }
            | Expr::TextDecoderEncoding(..)
            | Expr::TextDecoderFatal(..)
            | Expr::TextDecoderIgnoreBom(..)
            | Expr::UrlInstanceToString(..)
            | Expr::UrlInstanceToJSON(..)
            | Expr::UrlSearchParamsGet { .. }
            | Expr::UrlSearchParamsGetAll { .. }
            | Expr::UrlSearchParamsHas { .. }
            | Expr::UrlSearchParamsSet { .. }
            | Expr::UrlSearchParamsAppend { .. }
            | Expr::UrlSearchParamsDelete { .. }
            | Expr::UrlSearchParamsToString(..)
            | Expr::UrlSearchParamsSort(..)
            | Expr::UrlSearchParamsEntries(..)
            | Expr::UrlSearchParamsKeys(..)
            | Expr::UrlSearchParamsValues(..)
            | Expr::UrlSearchParamsForEach { .. }
            | Expr::UrlSearchParamsMissingArgs { .. }
            | Expr::UrlGetHref(..)
            | Expr::UrlGetPathname(..)
            | Expr::UrlGetProtocol(..)
            | Expr::UrlGetHost(..)
            | Expr::UrlGetHostname(..)
            | Expr::UrlGetPort(..)
            | Expr::UrlGetSearch(..)
            | Expr::UrlGetHash(..)
            | Expr::UrlGetOrigin(..)
            | Expr::UrlGetSearchParams(..)
            | Expr::UrlSetPathname { .. }
            | Expr::UrlSetSearch { .. }
            | Expr::UrlSetHash { .. }
            | Expr::UrlSetProtocol { .. }
            | Expr::UrlSetHostname { .. }
            | Expr::UrlSetPort { .. }
            | Expr::UrlSetUsername { .. }
            | Expr::UrlSetPassword { .. }
            | Expr::UrlSetHref { .. }
            | Expr::UrlNew { .. }
            | Expr::UrlSearchParamsNew(..)
            | Expr::UrlPatternNew { .. }
            | Expr::UrlParse(..)
            | Expr::UrlParseWithBase { .. }
            | Expr::UrlCanParse(..)
            | Expr::UrlCanParseWithBase { .. } => self.web_expr(fx, e),
            Expr::BufferFrom { .. }
            | Expr::BufferAlloc { .. }
            | Expr::BufferAllocUnsafe(..)
            | Expr::FsReadFileBinary(..) => {
                // Typed arrays / buffers hold numbers; an array argument is
                // read, a buffer/view argument is shared (B1, flow only).
                let ks = kids(e);
                // Each is a Buffer (the host's file contents too): its own
                // methods are `Buffer.prototype`'s, the rest its typed
                // array chain's.
                let (t, n) = self.bobj_view(mi, "Buffer");
                // Its buffer (`VIEWED_BUFFER`): `Buffer.alloc` allocates one
                // (lib/buffer.js `new FastBuffer(size)`); `Buffer.from` of an
                // ArrayBuffer views it; the rest may view the pool.
                let pool = crate::builtins::buffer_pool(&mut self.m);
                let born = match e {
                    Expr::BufferAlloc { .. } => Some(self.bobj_view(mi, "ArrayBuffer").0),
                    Expr::BufferFrom { .. } => None,
                    _ => Some(pool),
                };
                if let Some(ab) = born {
                    let f = crate::builtins::viewed_buffer(&mut self.m, t);
                    self.m.add_tok(f, ab);
                }
                let owner = self.begin_indexed_owner(mi, t, e);
                let mut first = born.is_none();
                for (i, k) in ks.into_iter().enumerate() {
                    let v = self.expr(fx, k);
                    if std::mem::take(&mut first) {
                        self.m.cons(
                            v,
                            Cons::ViewedBuffer {
                                view: t,
                                fresh: Some(pool),
                                share: false,
                            },
                        );
                    }
                    // The birth input is `size`, the first operand
                    // (`fill` and `encoding` only fill the bytes).
                    if owner
                        && i == 0
                        && let TokKind::Obj(tm, _) = self.m.toks[t as usize]
                    {
                        self.m.ta_birth_input.insert(tm, v);
                    }
                    let r = self.m.reason("typed-array source");
                    let ext = self.sync_region();
                    self.m.cons(
                        v,
                        Cons::Implicit {
                            reason: r,
                            proto: Protocol::Any,
                            region: ext,
                        },
                    );
                    self.m.cons(v, Cons::ShareBuffer { ta: t });
                }
                let fa = self.m.field_any(t);
                self.m.add_prim(fa, prim::NUM);
                n
            }
            Expr::Uint8ArrayNew(..) | Expr::Uint8ArrayFrom(..) | Expr::TypedArrayNew { .. } => {
                self.typed_array_new(fx, e)
            }
            Expr::BufferFromArrayBuffer { .. }
            | Expr::BufferSlice { .. }
            | Expr::BufferConcat(..)
            | Expr::BufferConcatWithLength { .. } => {
                let ks = kids(e);
                let mut vs = Vec::new();
                for k in ks {
                    let v = self.expr(fx, k);
                    let it = self.iterate(v);
                    let _ = it;
                    vs.push(v);
                }
                // Each makes a Buffer (lib/buffer.js `new FastBuffer(..)`:
                // `Buffer.from(ab, off, len)`, `slice`, `concat`), as the
                // calls of the same statics by value do (`buffer_statics`).
                let (t, n) = self.bobj_view(mi, "Buffer");
                // Its buffer (`VIEWED_BUFFER`): `Buffer.from(ab, ...)` views
                // ab, a Buffer slice its receiver's, a concatenation may
                // view the pool (lib/buffer.js `allocUnsafe`).
                let pool = crate::builtins::buffer_pool(&mut self.m);
                match (e, vs.first()) {
                    (Expr::BufferFromArrayBuffer { .. } | Expr::BufferSlice { .. }, Some(&v)) => {
                        let share = matches!(e, Expr::BufferSlice { .. });
                        self.m.cons(
                            v,
                            Cons::ViewedBuffer {
                                view: t,
                                fresh: (!share).then_some(pool),
                                share,
                            },
                        );
                    }
                    _ => {
                        let f = crate::builtins::viewed_buffer(&mut self.m, t);
                        self.m.add_tok(f, pool);
                    }
                }
                let fa = self.m.field_any(t);
                self.m.add_prim(fa, prim::NUM);
                n
            }
            Expr::StructuredClone { value, options } => {
                // E17: the clone does not keep identity (⊤-origin result);
                // serializing the source reads its values recursively (own
                // getters run) and calls nothing.
                let v = self.expr(fx, value);
                // The copy keeps the sharing of what it copies.
                self.m.identity(v, IdentityRoute::Clone);
                let r = self.m.reason("structuredClone source");
                let ext = self.sync_region();
                self.m.cons(
                    v,
                    Cons::Implicit {
                        reason: r,
                        proto: Protocol::Clone,
                        region: ext,
                    },
                );
                let o = self.expr(fx, options);
                let rb = self.m.reason("B3 transfer list");
                // Web IDL sequence<object> consumes the transfer iterator,
                // including a replacement on an Array.
                let transfer = self.m.atom("transfer");
                let tl = self.load(o, Key::Named(transfer));
                let items = self.iterate(tl);
                self.m.cons(
                    items,
                    Cons::Hard {
                        kind: Hard::B3Transfer,
                        reason: rb,
                    },
                );
                // The result stays unknown (a transferred object, a host
                // object), and the realm's own families a clone can be are
                // named beside it: a read of `constructor` names the built-in.
                let out = self.m.top_val("structuredClone/transfer result");
                for x in self.message_clone_tree(mi) {
                    self.m.add_tok(out, x);
                }
                for what in [
                    "BoxedNumber",
                    "BoxedString",
                    "BoxedBoolean",
                    "BoxedBigInt",
                    "DataView",
                ] {
                    let (x, _) = self.bobj(mi, what);
                    self.m.add_tok(out, x);
                }
                out
            }
            Expr::LinkGeneratorPrototype {
                obj,
                is_async,
                fixed_state,
                i32_controls,
                i1_controls,
                ..
            } => {
                let o = self.expr(fx, obj);
                // The fixed resume boundary writes the public next value
                // into the step record's third capture before entering its
                // body. Lowering therefore omits the corresponding body store.
                if *fixed_state
                    && let Expr::Closure {
                        params, captures, ..
                    } = &**obj
                {
                    let value = if params.len() == 1 {
                        params.first()
                    } else {
                        params.get(1)
                    };
                    if let (Some(value), Some(&sent)) = (value, captures.get(2)) {
                        let value = self.local(mi, value.id);
                        let sent = self.local(mi, sent);
                        self.m.edge(value, sent);
                    }
                }
                // The generator object is its step closure. Its [[Prototype]]
                // is the running generator function's `prototype` object
                // (OrdinaryCreateFromConstructor at the generator's start):
                // an ordinary object the program may write (`g.prototype.next
                // = ...`), whose members a lookup on the generator object
                // finds before the generator protocol. It is the token a read
                // of `g.prototype` gives (`tok_load`), so what is stored there
                // and what escapes with either is the same value; a generator
                // object born after `g.prototype = o` inherits from `o`, so the
                // chain is the field, not this token. A generator
                // function is never constructed (`new g()` throws), so the
                // instance template's birth keys are never read. Every token
                // of the step function (one per closure context) has it.
                let publish = |r#gen: &mut Self| {
                    let g = fx.f;
                    let tm = r#gen.m.fn_inst_template(g);
                    let p = r#gen.m.tok(TokKind::Proto(tm));
                    let gt = r#gen.m.funcs[g as usize].token;
                    let pa = r#gen.m.atom("prototype");
                    let gf = r#gen.m.field_r(gt, pa);
                    r#gen.m.add_tok(gf, p);
                    // Every token of `g` (one per closure context, made later by
                    // `closure_tok`) feeds its own `prototype` field here.
                    let gp = match r#gen.m.funcs[g as usize].gen_fn_protos {
                        Some(n) => n,
                        None => {
                            let n = r#gen.m.node_l("gen-fn-protos");
                            r#gen.m.funcs[g as usize].gen_fn_protos = Some(n);
                            n
                        }
                    };
                    r#gen.m.edge(gf, gp);
                    for t in r#gen.m.nodes[o as usize].pts.to_sorted() {
                        if let TokKind::Func(f, _) = r#gen.m.toks[t as usize] {
                            r#gen.m.funcs[f as usize].gen_proto = Some(gp);
                            r#gen.m.funcs[f as usize].gen_async = *is_async;
                            // A chain made before this link (`proto_node` seeds
                            // later ones from `gen_proto`).
                            if let Some(&pn) = r#gen.m.proto_node.get(&t) {
                                r#gen.m.edge(gp, pn);
                            }
                        }
                    }
                };
                #[cfg(test)]
                self.packet_generator_effect(fx.f, o, *is_async, publish);
                #[cfg(not(test))]
                publish(self);
                for id in i32_controls.iter().chain(i1_controls.iter()) {
                    let l = self.local(mi, *id);
                    self.m.add_prim(l, prim::NUM | prim::BOOL);
                }
                o
            }
            Expr::AwaitSite {
                site,
                resume,
                value,
            } => {
                let v = self.expr(fx, value);
                let result = self.local(mi, *site);
                if *resume {
                    self.region_read(fx, result)
                } else {
                    // Await (27.7.5.3): only this operand's fulfillment
                    // reaches the normal continuation. The step driver
                    // still observes the operand and routes rejections.
                    let (fulfilled, rejected) = self.awaited_r(v);
                    self.m.edge(fulfilled, result);
                    let normal = self.step_slot(fx, StepSlot::Fulfilled);
                    let error = self.step_slot(fx, StepSlot::Rejected);
                    self.m.edge(fulfilled, normal);
                    self.m.edge(rejected, error);
                    v
                }
            }
            Expr::IterResultSet(v, done) => {
                let vn = self.expr(fx, v);
                let r = self.iter_res_node(fx, *done);
                self.m.edge(vn, r);
                self.prim_node(prim::UNDEF)
            }
            Expr::IterResultGetValue => {
                let done = self.iter_done_arm == Some(fx.f);
                self.iter_res_node(fx, done)
            }
            Expr::AsyncStepChain {
                value,
                step_closure,
            } => {
                let v = self.expr(fx, value);
                let s = self.expr(fx, step_closure);
                // R-JOBTHROW: the error resume carries the awaited
                // promise's reason (and `thrown`, the rejections no promise
                // holds), not an unrelated promise's.
                // A plain-async step resumes with the value as a normal
                // completion and the reason as a throw completion, each
                // through its own carrier (`StepSplits`); any other step
                // takes both through its value parameter.
                let err = match step_closure.as_ref() {
                    Expr::LocalGet(id) => self.step.by_self.get(&(mi, *id)).copied(),
                    _ => None,
                };
                // Plain steps settle each AwaitSite once, before the
                // operand join. Other generators chain the operand here.
                let (arg, rj) = if err.is_some() {
                    (
                        self.step_slot(fx, StepSlot::Fulfilled),
                        self.step_slot(fx, StepSlot::Rejected),
                    )
                } else {
                    self.awaited_r(v)
                };
                let err = err.unwrap_or(arg);
                self.m.edge(rj, err);
                self.m.edge(self.m.caught, err);
                let b = self.prim_node(prim::BOOL);
                self.async_callback(s, vec![arg, b])
            }
            Expr::AsyncStepResumeNow {
                value,
                step_closure,
            } => {
                // On admission the awaited value (promise unwrapped) is the
                // expression's result; a decline yields the TDZ sentinel,
                // which the step stores and `AsyncStepDeclined` reads back:
                // the result is the settled value or the sentinel
                // (`prim::DECLINED`, no Number: the binding takes no int32,
                // Number or i32 slot claim). The step's next resume value is
                // the settled value alone, read through `AsyncStepAdmitted`.
                // It admits only a primitive or a fulfilled native promise
                // (`js_async_step_resume_now`, P4), so it never rejects and
                // calls no `then`: a rejected or pending promise declines to
                // the `AsyncStepChain`, which carries its reason.
                let v = self.expr(fx, value);
                let _ = self.expr(fx, step_closure);
                let out = self.settled_now(v);
                if !self.m.declined_sabotage {
                    self.m.add_prim(out, prim::DECLINED);
                }
                out
            }
            Expr::AsyncStepDeclined(e) => {
                let _ = self.expr(fx, e);
                self.prim_node(prim::BOOL)
            }
            // The not-declined branch's read of the probe's result: the
            // settled value of the probe's operand, without the sentinel.
            Expr::AsyncStepAdmitted { resumed, awaited } => {
                let _ = self.expr(fx, resumed);
                let v = self.expr(fx, awaited);
                self.settled_now(v)
            }
            // `Promise.resolve(value)` where the step ends (the HIR's
            // definition): the activation's result promise settles with the
            // iterator result. An async generator's `next()` returns it (the
            // generator object is its step closure), so a `.then` handler
            // receives `{ value, done }`; a plain async function's first
            // call adopts it (`AsyncFirstCall`).
            Expr::AsyncStepDone {
                value,
                step_closure,
            } => {
                let v = self.expr(fx, value);
                let _ = self.expr(fx, step_closure);
                self.promise_of(mi, v)
            }
            Expr::CurrentStepClosure => {
                let t = self.m.funcs[fx.f as usize].token;
                let n = self.tok_node(t);
                self.m.active_fn.entry(fx.f).or_default().push(n);
                n
            }
            Expr::AsyncFirstCall { step_closure } => {
                let s = self.expr(fx, step_closure);
                let u = self.prim_node(prim::UNDEF);
                let b = self.prim_node(prim::BOOL);
                let r = self.async_callback(s, vec![u, b]);
                self.promise_of(mi, r)
            }
            Expr::AsyncGenResume {
                step_closure,
                value,
                ..
            } => {
                let s = self.expr(fx, step_closure);
                let v = self.expr(fx, value);
                let arg = self.tmp("gen-arg");
                self.m.edge(v, arg);
                self.m.edge(self.m.caught, arg);
                let b = self.prim_node(prim::BOOL);
                let r = self.async_callback(s, vec![arg, b]);
                let p = self.promise_of(mi, r);
                crate::family_reach::top_origin(&mut self.m, None, std::panic::Location::caller());
                self.m.add_tok(p, TOP);
                p
            }
            Expr::WebCryptoImportKey { .. }
            | Expr::WebCryptoExportKey { .. }
            | Expr::WebCryptoSign { .. }
            | Expr::WebCryptoVerify { .. }
            | Expr::WebCryptoDeriveBits { .. }
            | Expr::WebCryptoDeriveKey { .. }
            | Expr::WebCryptoEncrypt { .. }
            | Expr::WebCryptoDecrypt { .. }
            | Expr::WebCryptoGenerateKey { .. }
            | Expr::WebCryptoWrapKey { .. }
            | Expr::WebCryptoUnwrapKey { .. }
            | Expr::CryptoRandomFillSync { .. }
            | Expr::NativeArenaAlloc(..)
            | Expr::NativeArenaView { .. }
            | Expr::NativePodView { .. }
            | Expr::NativeArenaDispose(..)
            | Expr::NativeMemoryFillU32 { .. }
            | Expr::NativeMemoryCopy { .. }
            | Expr::ChildProcessExecSync { .. }
            | Expr::ChildProcessSpawnSync { .. }
            | Expr::ChildProcessSpawn { .. }
            | Expr::ChildProcessFork { .. }
            | Expr::ChildProcessExec { .. }
            | Expr::ChildProcessExecFile { .. }
            | Expr::ChildProcessExecFileSync { .. }
            | Expr::ChildProcessSpawnBackground { .. }
            | Expr::FetchGetWithAuth { .. }
            | Expr::FetchPostWithAuth { .. }
            | Expr::NetCreateServer { .. }
            | Expr::NetCreateConnection { .. }
            | Expr::NetConnect { .. }
            | Expr::StaticPluginResolve(..)
            | Expr::JsLoadModule { .. }
            | Expr::JsGetExport { .. }
            | Expr::JsCallFunction { .. }
            | Expr::JsCallMethod { .. }
            | Expr::JsCallValue { .. }
            | Expr::JsGetProperty { .. }
            | Expr::JsSetProperty { .. }
            | Expr::JsNew { .. }
            | Expr::JsNewFromHandle { .. }
            | Expr::JsCreateCallback { .. }
            | Expr::ProxyGet { .. }
            | Expr::ProxySet { .. }
            | Expr::ProxyHas { .. }
            | Expr::ProxyDelete { .. }
            | Expr::ReflectDefineMetadata { .. }
            | Expr::ReflectGetMetadata { .. }
            | Expr::ReflectGetOwnMetadata { .. }
            | Expr::ReflectHasMetadata { .. }
            | Expr::ReflectHasOwnMetadata { .. }
            | Expr::ReflectGetMetadataKeys { .. }
            | Expr::ReflectGetOwnMetadataKeys { .. }
            | Expr::ReflectDeleteMetadata { .. } => {
                let name = variant_name(e);
                self.fail_closed(fx, e, &name)
            }
            // The construct itself has no model; what its Worker reports is
            // read as any other's.
            Expr::WorkerNew { is_eval: true, .. } => {
                crate::builtins::worker_reports(&mut GenWorker(self));
                let name = variant_name(e);
                self.fail_closed(fx, e, &name)
            }
            // CASCADE F3: `crypto.subtle.digest(algorithm, data)`
            // (perry-stdlib webcrypto/digest.rs `js_webcrypto_digest`). The
            // algorithm is a String, or an object whose `name` the runtime
            // reads (`extract_hash_algo`: one [[Get]] of `name`, no
            // coercion). The data's bytes are copied (`bytes_from_jsvalue`:
            // a String's, a Buffer's or a typed array's payload; anything
            // else is no bytes): no key of it is read, nothing of it is
            // kept. The result is a fresh Promise that settles with a fresh
            // Uint8Array of the digest (`alloc_uint8array_from_slice`) or
            // rejects with a fresh DOMException (`reject_with_dom_exception`).
            // No operand is written or handed to other code.
            Expr::WebCryptoDigest { algo, data } => {
                let a = self.expr(fx, algo);
                let name = self.m.atom("name");
                let _ = self.load(a, Key::Named(name));
                let _ = self.expr(fx, data);
                let (t, n) = self.bobj(mi, "TypedArray");
                let fa = self.m.field_any(t);
                self.m.add_prim(fa, prim::NUM);
                let (p, reason) = self.promise_of_r(mi, n);
                let (_, ex) = self.bobj(mi, "DOMException");
                self.m.edge(ex, reason);
                p
            }
            // `new Worker(filename, options)` (node:worker_threads Worker):
            // the W-HOST construct (`builtins::worker_filename`,
            // `worker_options`, `worker_host`); the result is a fresh host
            // Worker object: no program alias, never a realm global.
            Expr::WorkerNew {
                filename,
                options,
                is_eval: false,
                ..
            } => {
                let f = self.expr(fx, filename);
                let region = self.m.thrown;
                crate::builtins::worker_filename(&mut GenWorker(self), f, region);
                if let Some(o) = options {
                    let o = self.expr(fx, o);
                    crate::builtins::worker_options(&mut GenWorker(self), o, region);
                }
                let (t, n) = self.bobj(mi, "Worker");
                self.worker_host(mi, t, n);
                n
            }
            Expr::BoxedPrimitiveNew { kind, .. } => {
                let _ = self.prim_kids(fx, e, prim::ALL, "boxed primitive", Protocol::ToPrimitive);
                let what = match kind {
                    perry_hir::ir::BoxedPrimitiveKind::Number => "BoxedNumber",
                    perry_hir::ir::BoxedPrimitiveKind::String => "BoxedString",
                    perry_hir::ir::BoxedPrimitiveKind::Boolean => "BoxedBoolean",
                };
                self.bobj(mi, what).1
            }
            Expr::DateNew(..) => {
                let _ = self.prim_kids(fx, e, prim::ALL, "Date operand", Protocol::ToPrimitive);
                self.bobj(mi, "Date").1
            }
            Expr::RegExp { pattern, flags } => {
                let (t, n) = self.bobj(mi, "RegExp");
                if let &TokKind::Obj(tm, _) = &self.m.toks[t as usize] {
                    if crate::builtins::regex_tail::source_is_pattern(pattern) {
                        self.m.regexp_source_of.insert(tm, pattern.to_string());
                    }
                    if let Some(mk) = crate::builtins::regex_tail::global_class(pattern, flags) {
                        self.m.regexp_class_of.insert(tm, mk);
                    }
                    if !flags.contains('d') {
                        self.m.regexp_no_indices.insert(tm);
                    }
                }
                if let (&TokKind::Obj(tm, _), Some(tail)) = (
                    &self.m.toks[t as usize],
                    crate::builtins::regex_tail::analyse(pattern, flags),
                ) {
                    let i = self.m.regexp_tails.len() as u32;
                    self.m.regexp_tails.push(tail);
                    self.m.regexp_tail_of.insert(tm, i);
                }
                n
            }
            // ECMA-262 22.2.4.1: IsRegExp(pattern) reads `@@match`; for a
            // regexp-like pattern `source` and `flags` are read (and in the
            // call form `constructor`, returning the pattern itself); then
            // ToString(pattern) and ToString(flags).
            Expr::RegExpDynamic {
                pattern,
                flags,
                is_call,
            } => {
                use crate::builtins::string_methods::{read_only, read_prim, to_prim};
                let p = self.expr(fx, pattern);
                let wk = format!("{}match", crate::builtins::WK_PREFIX);
                read_only(&mut self.m, p, &wk);
                if *is_call {
                    read_only(&mut self.m, p, "constructor");
                }
                // Step 4: a pattern with [[RegExpMatcher]] gives its
                // [[OriginalSource]] / [[OriginalFlags]] (perry-runtime
                // regex.rs `js_regexp_construct`; `Cons::NotRegExp`).
                let q = self.m.node_l("RegExp pattern");
                self.m.cons(p, Cons::NotRegExp { dst: q });
                read_prim(&mut self.m, q, "source", "RegExp pattern source ToString");
                read_prim(&mut self.m, q, "flags", "RegExp pattern flags ToString");
                to_prim(&mut self.m, q, "RegExp pattern ToString");
                let fnode = flags.as_ref().map(|f| self.expr(fx, f));
                if let Some(f) = fnode {
                    to_prim(&mut self.m, f, "RegExp flags ToString");
                }
                let (t, out) = self.bobj(mi, "RegExp");
                // Rule M9: both operands, for a global one-class pattern.
                if let Some(f) = fnode {
                    self.m.regexp_ctor_args.insert(t, (p, f));
                }
                // Rule M7 (22.2.3.2 RegExpInitialize): a pattern of one String
                // constant and no flags operand is the object's
                // [[OriginalSource]] with flags "", as a literal's
                // (`Model::regexp_pattern`).
                if flags.is_none() {
                    self.m.regexp_ctor_toks.insert(t);
                    self.m.cons(p, Cons::RegExpPattern { tok: t });
                }
                if *is_call {
                    self.m.edge(p, out);
                }
                out
            }
            Expr::ErrorNew(..)
            | Expr::TypeErrorNew(..)
            | Expr::RangeErrorNew(..)
            | Expr::ReferenceErrorNew(..)
            | Expr::SyntaxErrorNew(..) => {
                // ECMA-262 20.5.1.1 step 3: ToString(message), nothing else.
                let _ = self.prim_kids(fx, e, prim::ALL, "Error message", Protocol::ToPrimitive);
                self.error_obj(mi, None)
            }
            Expr::ErrorNewWithCause { message, cause, .. } => {
                let _ = self.prim_op(
                    fx,
                    &[message],
                    prim::ALL,
                    "Error message",
                    Protocol::ToPrimitive,
                );
                let c = self.expr(fx, cause);
                self.error_obj(mi, Some(c))
            }
            Expr::ErrorNewWithOptions {
                message, options, ..
            } => {
                let _ = self.prim_op(
                    fx,
                    &[message],
                    prim::ALL,
                    "Error message",
                    Protocol::ToPrimitive,
                );
                let o = self.expr(fx, options);
                let ca = self.m.atom("cause");
                // InstallErrorCause (20.5.8.1): HasProperty(options,
                // "cause") (a Proxy's `has` trap), then Get when present.
                self.m.cons(
                    o,
                    Cons::HasProp {
                        key: Key::Named(ca),
                        idx: NO_NODE,
                        dst: NO_NODE,
                    },
                );
                let c = self.load(o, Key::Named(ca));
                self.error_obj(mi, Some(c))
            }
            Expr::AggregateErrorNew {
                errors,
                message,
                options,
                ..
            } => {
                let es = self.expr(fx, errors);
                let it = self.iterate(es);
                let arr = self.new_arr_from(mi, "errors", &[it]);
                let _ = self.prim_op(
                    fx,
                    &[message],
                    prim::ALL,
                    "Error message",
                    Protocol::ToPrimitive,
                );
                let c = options.as_ref().map(|o| {
                    let on = self.expr(fx, o);
                    let ca = self.m.atom("cause");
                    // InstallErrorCause (20.5.8.1): HasProperty, then Get.
                    self.m.cons(
                        on,
                        Cons::HasProp {
                            key: Key::Named(ca),
                            idx: NO_NODE,
                            dst: NO_NODE,
                        },
                    );
                    self.load(on, Key::Named(ca))
                });
                let n = self.error_obj(mi, c);
                let ea = self.m.atom("errors");
                let site = self.store_site(mi, fx.f, "AggregateError.errors".into(), None, true);
                self.m.cons(
                    n,
                    Cons::Store {
                        key: Key::Named(ea),
                        src: arr,
                        site,
                        region: self.region(),
                    },
                );
                n
            }
            Expr::ErrorMessage(x) => {
                let v = self.expr(fx, x);
                let a = self.m.atom("message");
                let out = self.load(v, Key::Named(a));
                self.m.add_prim(out, prim::STR);
                out
            }
            // The string methods dispatch on their pattern operand by the
            // spec's algorithm (`builtins::string_methods`): the receiver is
            // ToString'd, and the method runs on a string.
            Expr::StringReplace {
                string,
                pattern,
                replacement,
            } => self.string_method(fx, string, "replace", &[pattern, replacement]),
            Expr::StringSplit(string, sep) => self.string_method(fx, string, "split", &[sep]),
            Expr::StringMatch { string, regex } => {
                self.string_method(fx, string, "match", &[regex])
            }
            Expr::StringMatchAll { string, regex } => {
                self.string_method(fx, string, "matchAll", &[regex])
            }
            _ => unreachable!("internal compiler error: expr_rest: not a builtin_objects variant"),
        }
    }

    /// Rule BD-A: the class whose constructor's birth define `e` is
    /// (`CtorPhase::birth_defines`), when every key it defines is new to the
    /// whole chain: no ancestor's birth key (a redefinition runs 10.1.6.3
    /// on an existing property: the general define, HARD) and no member of a
    /// prototype on the chain (an own data key would shadow it: the general
    /// define handles that as before).
    fn birth_define_owner(&self, fx: &Fx, e: &Expr, o: &Expr) -> Option<TmplId> {
        let tm = self.phase_owner(fx, e, o)?;
        let ks = self
            .ctor_phase
            .get(&tm)?
            .birth_defines
            .get(&(e as *const Expr as usize))?;
        let mut cur = Some(tm);
        let mut own = true;
        while let Some(c) = cur {
            let t = &self.m.tmpls[c as usize];
            for (k, _) in ks {
                let a = self.m.atom_index.get(k.as_str()).copied();
                let held = a.is_some_and(|a| {
                    (!own && t.birth_keys.contains(&a))
                        || t.proto_members.contains(&a)
                        || t.accessor_keys.contains(&a)
                });
                if held {
                    return None;
                }
            }
            if t.parent_value.is_some() && t.parent.is_none() {
                return None;
            }
            own = false;
            cur = t.parent;
        }
        Some(tm)
    }

    /// Rule BD-A lowering: the descriptor fields are evaluated (in order),
    /// then each key is stored at birth with its value, its site carrying
    /// the attribute entry (`StoreSite::define_attrs`).
    fn birth_define(&mut self, fx: &Fx, e: &Expr, o: &Expr) -> NodeId {
        let mi = fx.module;
        let on = self.expr(fx, o);
        let Some(tm) = self.birth_define_owner(fx, e, o) else {
            return on;
        };
        let shapes = crate::ctor_phase::plain_shapes(&self.modules[mi as usize].1.classes);
        let ds = crate::ctor_phase::literal_defines(&shapes, e).unwrap_or_default();
        for (k, attrs, value, values) in ds {
            let mut vn = None;
            for v in values {
                let n = self.expr(fx, v);
                if value.is_some_and(|x| std::ptr::eq(x, v)) {
                    vn = Some(n);
                }
            }
            let src = vn.unwrap_or_else(|| self.prim_node(prim::UNDEF));
            let a = self.m.atom(k);
            self.m.birth_attrs.insert((tm, a), attrs);
            let site = self.store_site(mi, fx.f, format!("define {k}"), Some(tm), false);
            self.m.stores[site as usize].define_attrs = Some(attrs);
            self.m.cons(
                on,
                Cons::Store {
                    key: Key::Named(a),
                    src,
                    site,
                    region: self.region(),
                },
            );
        }
        on
    }
}

impl<'a> Gen<'a> {
    /// W-HOST: the structured clone a message carries (thread/clone_write.rs,
    /// Message mode; StructuredDeserialize): fresh ordinary objects and
    /// arrays, Map, Set, Date, RegExp, Error, ArrayBuffer and typed arrays,
    /// each holding the others and any primitive; never a program object,
    /// function or program prototype. The tokens of the tree.
    fn message_clone_tree(&mut self, mi: u32) -> Vec<Tok> {
        let (obj, _) = self.bobj(mi, "json");
        let arr = self.new_arr_template(mi, "json");
        let arr = self.m.tok(TokKind::Obj(arr, NO_CTX));
        let mut tree = vec![obj, arr];
        for what in [
            "Map",
            "Set",
            "Date",
            "RegExp",
            "Error",
            "ArrayBuffer",
            "TypedArray",
        ] {
            let (x, _) = self.bobj(mi, what);
            tree.push(x);
        }
        for &o in &tree {
            let fa = self.m.field_any(o);
            self.m.add_prim(fa, prim::ALL);
            for &x in &tree {
                self.m.add_tok(fa, x);
            }
        }
        tree
    }

    /// RTREAD14 (owner 2026-11-23 Phase B, 2026-11-24 RUNTIME_GLOBAL_READS):
    /// what the runtime does with a value it reads from the global object by
    /// name. Every such read is the Worker global's handler
    /// `%WorkerGlobal%.<name>` (perry-stdlib worker_threads/worker_surface.rs
    /// `web_worker_global_handler`), and its one consumer
    /// (channel_pump.rs, the parent port's message) calls a callable value
    /// with `this` = the global object and one argument, the MessageEvent
    /// (`message_event_with_ports`) of the structured clone the parent
    /// posted; the host reports its throw. A value that is not callable is
    /// never touched (`callback_bits_from_value`). So the store under such a
    /// name is the program's field and this call its whole run-time use: no
    /// escape. One event node per program, one call per name, on the name's
    /// global field and every any-key global field that can spell it
    /// (`builtins::runtime_global_call`). The event and its clone are born
    /// when a value first reaches such a field (`runtime_global_event`), so
    /// a program that stores no handler births none of their families.
    pub(crate) fn runtime_global_handlers(&mut self) {
        let names = perry_realm_table::RUNTIME_GLOBAL_READS;
        if self.modules.is_empty() || names.is_empty() {
            return;
        }
        let ev = self.m.node_l("runtime-message-event");
        self.m.runtime_event = Some(ev);
        let g = self.m.tok(TokKind::Builtin(BuiltinNs::GlobalThis));
        for &name in names {
            if crate::builtins::members::realm_entry(&format!(
                "{}{name}",
                crate::builtins::WORKER_GLOBAL_PREFIX
            ))
            .is_none()
            {
                unreachable!(
                    "REALMVAL: the runtime reads global {name} by name, but no \
                     %WorkerGlobal%.{name} handler declares what it does with it"
                );
            }
            let gn = self.tok_node(g);
            let (id, _) = self.new_call(ThisArg::Node(gn), vec![ev], vec![]);
            self.m.calls[id as usize].region = self.m.host_report;
            crate::builtins::runtime_global_call(&mut self.m, name, id);
        }
    }

    /// W-HOST (LADDER18): what the runtime does with the host Worker `t`
    /// (node `n`) made at this site (perry-stdlib worker_threads
    /// worker_pump.rs `dispatch_worker_event_with_ports`, worker_threads.rs
    /// `call_callback1` / `call_message_callback1` / `event_object` /
    /// `worker_new_prepared`; HTML Workers, StructuredDeserialize).
    ///
    /// - A message crosses as a structured clone the runtime makes
    ///   (thread/clone_write.rs, Message mode: a function is a
    ///   DataCloneError, a class instance becomes a plain object): the
    ///   clone tree `[[WorkerPayload]]` is fresh ordinary objects and
    ///   arrays, Map, Set, Date, RegExp, Error, ArrayBuffer and typed
    ///   arrays, each holding the others and any primitive; never a
    ///   program object, function or program prototype. It is also the
    ///   payload of the `error` (an Error) and `exit` (a Number) events.
    /// - A web listener (`onmessage` / `onerror` / `onmessageerror`,
    ///   `addEventListener`) gets an event of `[[WorkerEvent]]`: for a
    ///   message a fresh MessageEvent (chain %MessageEvent.prototype% ->
    ///   %Event.prototype% -> %Object.prototype%) whose `[[data]]` is the
    ///   clone tree; for any other event a fresh plain record (HOSTEV) of
    ///   own `type`, `target` and `currentTarget` (the Worker),
    ///   `defaultPrevented` and `constructor` (a plain `{ name: "Event" }`).
    /// - A property handler is called with `this` = the Worker and the
    ///   event; its throw is reported by the host
    ///   (`run_resource_scope_catching`): no program `catch` sees it.
    /// - The construct queues `process.emit("worker", worker)`: [[Get]]
    ///   of `emit` on `process`, called with the Worker.
    ///
    /// Listener registration and `postMessage` are the Worker methods of
    /// `bobj_method` (builtins/collections/builtin_objects.rs `worker_method`).
    /// The births are this site's; the rest is `builtins::worker_host`.
    fn worker_host(&mut self, mi: u32, t: Tok, n: NodeId) {
        let tree = self.message_clone_tree(mi);
        let payload = self.tmp("worker-payload");
        self.m.add_prim(payload, prim::ALL);
        for &x in &tree {
            self.m.add_tok(payload, x);
        }
        let (mev, _) = self.bobj(mi, "MessageEvent.prototype");
        let (ev, _) = self.bobj(mi, "hostrecord");
        let (ctor, _) = self.bobj(mi, "hostrecord");
        crate::builtins::worker_host(&mut GenWorker(self), t, n, payload, mev, ev, ctor);
    }
}

/// The generator's construct site of rule W-HOST (`Expr::WorkerNew`):
/// nodes of the current function, host calls of the generator.
struct GenWorker<'g, 'a>(&'g mut Gen<'a>);

impl crate::builtins::WorkerSite for GenWorker<'_, '_> {
    fn model(&mut self) -> &mut Model {
        &mut self.0.m
    }

    fn node(&mut self, what: &'static str) -> NodeId {
        self.0.tmp(what)
    }

    fn host_call(&mut self, this: ThisArg, args: Vec<NodeId>, _disc: u32) -> CallId {
        let (id, _) = self.0.new_call(this, args, vec![]);
        self.0.m.calls[id as usize].region = self.0.m.host_report;
        id
    }
}

/// JSON-RT: the value and the other operands of a `JSON.stringify` text
/// with no replacer function (absent, `null` or `undefined`: 25.5.2.1
/// step 4 then keeps every key); `None` for a text of any other origin.
fn json_rt_operands(text: &Expr) -> Option<(&Expr, Vec<&Expr>)> {
    let nullish = |r: &Expr| matches!(r, Expr::Null | Expr::Undefined);
    match text {
        Expr::JsonStringify(x) => Some((x, vec![])),
        Expr::JsonStringifyPretty {
            value,
            replacer,
            space,
        } if replacer.as_deref().is_none_or(nullish) => {
            let mut rest: Vec<&Expr> = replacer.as_deref().into_iter().collect();
            rest.push(space);
            Some((value, rest))
        }
        Expr::JsonStringifyFull(x, r, s) if nullish(r) => Some((x, vec![&**r, &**s])),
        _ => None,
    }
}

impl<'a> Gen<'a> {
    /// Rule R-SPAWN (lane SPAWN1): `spawn(file, args, options)` and its
    /// siblings, which the HIR lowers to `Expr::ChildProcessSpawn` ... with
    /// the operands in the call's argument order (codegen passes them to the
    /// runtime body in that order, perry-codegen expr/child_proc.rs). The
    /// construct is the call of the module member's realm value with those
    /// arguments, `this` undefined: what the member's declaration says
    /// (perry-runtime child_process/exec.rs, node lib/child_process.js) is
    /// what it does. `None` when the member declares nothing: the
    /// construct fails closed, its operands untouched so far.
    fn child_process_call(&mut self, fx: &Fx, e: &Expr) -> Option<NodeId> {
        let (method, ops): (&str, Vec<Option<&Expr>>) = match e {
            Expr::ChildProcessExecSync { command, options } => {
                ("execSync", vec![Some(&**command), options.as_deref()])
            }
            Expr::ChildProcessSpawnSync {
                command,
                args,
                options,
            } => (
                "spawnSync",
                vec![Some(&**command), args.as_deref(), options.as_deref()],
            ),
            Expr::ChildProcessSpawn {
                command,
                args,
                options,
            } => (
                "spawn",
                vec![Some(&**command), args.as_deref(), options.as_deref()],
            ),
            Expr::ChildProcessFork {
                module,
                args,
                options,
            } => (
                "fork",
                vec![Some(&**module), args.as_deref(), options.as_deref()],
            ),
            Expr::ChildProcessExec {
                command,
                options,
                callback,
            } => (
                "exec",
                vec![Some(&**command), options.as_deref(), callback.as_deref()],
            ),
            Expr::ChildProcessExecFile {
                file,
                args,
                options,
                callback,
            } => (
                "execFile",
                vec![
                    Some(&**file),
                    args.as_deref(),
                    options.as_deref(),
                    callback.as_deref(),
                ],
            ),
            Expr::ChildProcessExecFileSync {
                file,
                args,
                options,
            } => (
                "execFileSync",
                vec![Some(&**file), args.as_deref(), options.as_deref()],
            ),
            _ => return None,
        };
        let t = self.namespace_member_callee("child_process", method)?;
        // The lowering fills the operands from the call's arguments in
        // order: the present ones are the arguments.
        let a: Vec<NodeId> = ops
            .into_iter()
            .map_while(|o| o)
            .map(|o| self.expr(fx, o))
            .collect();
        let callee = self.tok_node(t);
        let (call, ret) = self.new_call(ThisArg::Undef, a, vec![]);
        let at = self.callee_gate(fx, callee);
        self.m.cons(at, Cons::Call { call });
        Some(ret)
    }
}
