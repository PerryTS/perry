//! The exhaustive remainder of `Expr`, part: proxy and reflect, then the variants `gen_expr::expr` models.

use super::*;

impl<'a> Gen<'a> {
    /// ToPropertyKey (ECMA-262 7.1.19) of the key value `key`: the one place
    /// an operation of the program's own syntax says it converts a key
    /// (`o[k]` read, store, update, call, `delete o[k]`, `k in o`,
    /// `super[k]`, computed class member and field names, the reflective
    /// key operands). An object key runs its `@@toPrimitive`, else
    /// OrdinaryToPrimitive( hint string ): `toString`, then `valueOf`
    /// (7.1.1), with `this` = the key; `Protocol::ToPrimitive` names them.
    pub(crate) fn to_property_key(&mut self, key: NodeId) {
        let r = self.m.reason("ToPropertyKey");
        let ext = self.sync_region();
        self.m.cons(
            key,
            Cons::Implicit {
                reason: r,
                proto: Protocol::ToPrimitive,
                region: ext,
            },
        );
    }

    pub(super) fn expr_rest_reflection(&mut self, fx: &Fx, e: &Expr) -> NodeId {
        let mi = fx.module;
        match e {
            // --------------------------------------------- proxy / reflect
            // PROXY2: `new Proxy( t, h )` makes a Proxy object (`solve/proxy.rs`),
            // through a call each summary instance replays.
            Expr::ProxyNew { target, handler } => {
                let t = self.expr(fx, target);
                let h = self.expr(fx, handler);
                let (call, ret) = self.new_call(ThisArg::Undef, vec![t, h], vec![]);
                let hn = self.m.node_l("new-proxy");
                let mark = self.m.tok(TokKind::Builtin(BuiltinNs::Other));
                self.m.add_tok(hn, mark);
                let name = self.m.atom(crate::solve::proxy::PROXY_NEW);
                self.m.cons(hn, Cons::NewNamed { name, call });
                ret
            }
            // PROXY2: the HIR's forms for a local bound to `new Proxy`: the
            // ordinary operations on the value (a Proxy token's go to
            // `solve/proxy.rs`).
            Expr::ProxyGet { proxy, key } => {
                let o = self.expr(fx, proxy);
                let dst = self.tmp("proxy.get");
                match key.as_ref() {
                    Expr::String(s) => {
                        let k = Key::Named(self.m.atom(s));
                        self.m.cons(
                            o,
                            Cons::Load {
                                key: k,
                                dst,
                                region: self.region(),
                            },
                        );
                    }
                    // A computed key reads as `o[k]` does (`Expr::IndexGet`):
                    // the key node goes with the read, so the `get` trap of
                    // a Proxy gets that key (rule PX-KEY-NUM,
                    // `Model::proxy_key_arg`), not any String or Symbol.
                    other => {
                        let k = self.expr(fx, other);
                        self.to_property_key(k);
                        let c = match self.read_key(mi, other) {
                            Key::Named(a) => Cons::Load {
                                key: Key::Named(a),
                                dst,
                                region: self.region(),
                            },
                            Key::Any(_) => Cons::IdxLoad {
                                idx: k,
                                dst,
                                shape: self.key_shape(mi, other),
                                enumerable: false,
                                kept: false,
                                conv: false,
                                region: self.region(),
                            },
                        };
                        self.m.cons(o, c);
                    }
                }
                self.raise_on(o);
                dst
            }
            Expr::ProxySet { proxy, key, value } => {
                let o = self.expr(fx, proxy);
                let k = match key.as_ref() {
                    Expr::String(s) => Key::Named(self.m.atom(s)),
                    other => {
                        let kn = self.expr(fx, other);
                        self.to_property_key(kn);
                        Key::any()
                    }
                };
                let v = self.expr(fx, value);
                self.store(fx, o, k, v, "proxy.set".to_string(), None, false);
                self.raise_on(o);
                v
            }
            Expr::ProxyHas { proxy, key } => {
                let o = self.expr(fx, proxy);
                let (k, idx) = match key.as_ref() {
                    Expr::String(s) => (Key::Named(self.m.atom(s)), NO_NODE),
                    other => {
                        let kn = self.expr(fx, other);
                        self.to_property_key(kn);
                        (Key::any(), kn)
                    }
                };
                // Reflect.has (28.1.9): HasProperty, rule R-IN.
                let dst = self.tmp("in");
                self.m.cons(o, Cons::HasProp { key: k, idx, dst });
                self.raise_on(o);
                dst
            }
            Expr::ProxyDelete { proxy, key } => {
                let o = self.expr(fx, proxy);
                let r = self.m.reason("E7 delete");
                match key.as_ref() {
                    Expr::String(s) => {
                        let k = self.m.atom(s);
                        self.m.cons(o, Cons::DeleteKey { key: k, reason: r });
                    }
                    other => {
                        let kn = self.expr(fx, other);
                        self.to_property_key(kn);
                        self.m.cons(
                            o,
                            Cons::Hard {
                                kind: Hard::E7Delete,
                                reason: r,
                            },
                        );
                        self.m.cons(o, Cons::DeleteIdx { idx: kn, reason: r });
                    }
                }
                self.raise_on(o);
                self.prim_node(prim::BOOL)
            }
            // Rule PXAPPLY: the HIR's call and `new` of a Proxy local
            // (`p( ... )`, `new p( ... )`): the value's [[Call]] with
            // `this` undefined and its [[Construct]] with newTarget = the
            // value, as for any callee value (`solve/proxy.rs`
            // `proxy_call`).
            Expr::ProxyApply { proxy, args } => {
                let c = self.expr(fx, proxy);
                let a = self.evaluate_all(fx, args);
                let (call, ret) = self.new_call(ThisArg::Undef, a, vec![]);
                self.m.cons(c, Cons::Call { call });
                ret
            }
            Expr::ProxyConstruct { proxy, args } => {
                let c = self.expr(fx, proxy);
                let a = self.evaluate_all(fx, args);
                let (call, ret) = self.new_call(ThisArg::Undef, a, vec![]);
                let at = self.callee_gate(fx, c);
                self.m.cons(at, Cons::New { call });
                ret
            }
            Expr::ProxyRevocable { target, handler } => {
                // E9: the target is reached only through traps; the proxy
                // value itself is ⊤.
                let t = self.expr(fx, target);
                let r = self.m.reason("E9 Proxy target");
                self.m.cons(
                    t,
                    Cons::Hard {
                        kind: Hard::E9Proxy,
                        reason: r,
                    },
                );
                self.m.cons(t, Cons::TopSink { reason: r });
                let h = self.expr(fx, handler);
                self.to_sink(h, "E9 Proxy handler");
                self.m.top_val("E9 Proxy value")
            }
            Expr::ReflectGet {
                target,
                key,
                receiver,
            } => {
                let t = self.expr(fx, target);
                let k = self.expr(fx, key);
                let r = self.m.reason("ToPropertyKey");
                let ext = self.sync_region();
                self.m.cons(
                    k,
                    Cons::Implicit {
                        reason: r,
                        proto: Protocol::ToPrimitive,
                        region: ext,
                    },
                );
                // 28.1.5 passes the Receiver to target.[[Get]] and does
                // nothing else with it: the code that sees it, a getter on the
                // target's chain (`this`) and a Proxy's get trap (its
                // `receiver` argument), runs with it below (`Cons::SuperFrom`;
                // an unknown chain escapes it there).
                let rv = receiver
                    .as_ref()
                    .map_or(t, |receiver| self.expr(fx, receiver));
                let key = match key.as_ref() {
                    Expr::String(s) => Key::Named(self.m.atom(s)),
                    _ => Key::any(),
                };
                // DECISIONS 217: a computed key is `o[k]`'s (`IdxLoad`: the
                // key's values decide what it names). Under `__proto__`
                // Object.prototype's getter runs on the receiver.
                let out = match key {
                    Key::Any(_) => {
                        let dst = self.tmp("reflect.get");
                        self.m.cons(
                            t,
                            Cons::IdxLoad {
                                idx: k,
                                dst,
                                shape: 0,
                                enumerable: false,
                                kept: false,
                                conv: false,
                                region: self.region(),
                            },
                        );
                        dst
                    }
                    _ => self.load(t, key),
                };
                // 28.1.5: target.[[Get]](key, receiver); an accessor found on
                // target's chain runs with this = receiver (10.1.8.1 step 7):
                // the lookup starts at target itself, each token of the
                // receiver its `this` (the `super.x` form, `Cons::SuperFrom`).
                // A computed key names what its values name (`ReflectRecv`:
                // the forward per receiver, by the key node), never every key.
                match key {
                    Key::Any(_) => self.m.cons(
                        rv,
                        Cons::ReflectRecv {
                            target: t,
                            idx: k,
                            dst: out,
                            region: self.region(),
                        },
                    ),
                    _ => self.m.cons(
                        t,
                        Cons::SuperFrom {
                            recv: rv,
                            key,
                            act: ChainAct::Load(out, self.region()),
                        },
                    ),
                }
                if self.m.is_proto_key(key) {
                    self.m.cons(rv, Cons::ProtoOf { dst: out });
                }
                out
            }
            Expr::ReflectSet {
                target,
                key,
                value,
                receiver,
            } => {
                let t = self.expr(fx, target);
                let k = self.expr(fx, key);
                let r = self.m.reason("ToPropertyKey");
                let ext = self.sync_region();
                self.m.cons(
                    k,
                    Cons::Implicit {
                        reason: r,
                        proto: Protocol::ToPrimitive,
                        region: ext,
                    },
                );
                let v = self.expr(fx, value);
                let rv = receiver
                    .as_ref()
                    .map_or(t, |receiver| self.expr(fx, receiver));
                let key = match key.as_ref() {
                    Expr::String(s) => Key::Named(self.m.atom(s)),
                    _ => Key::any(),
                };
                self.store(fx, t, key, v, "Reflect.set".into(), None, false);
                // 10.1.9.2 step 2: what target.[[Set]] writes on the receiver
                // is a definition, which no setter of the receiver's chain
                // intercepts.
                if rv != t {
                    let desc = "Reflect.set receiver".into();
                    let site = self.store_site(fx.module, fx.f, desc, None, false);
                    // The solve is online: the flag precedes the constraint.
                    self.m.stores[site as usize].reflect_receiver = true;
                    let (src, region) = (v, self.region());
                    self.m.cons(
                        rv,
                        Cons::Store {
                            key,
                            src,
                            site,
                            region,
                        },
                    );
                }
                // 28.1.12: target.[[Set]](key, v, receiver); a setter found on
                // target's chain runs with this = receiver (10.1.9.2 step 7).
                self.m.cons(
                    t,
                    Cons::SuperFrom {
                        recv: rv,
                        key,
                        act: ChainAct::Store(v, self.region()),
                    },
                );
                self.prim_node(prim::BOOL)
            }
            Expr::ReflectDelete { target, key } => {
                let t = self.expr(fx, target);
                let k = self.expr(fx, key);
                self.to_property_key(k);
                let r = self.m.reason("E7 Reflect.deleteProperty");
                self.m.cons(
                    t,
                    Cons::Hard {
                        kind: Hard::E7Delete,
                        reason: r,
                    },
                );
                self.m.cons(t, Cons::DeleteIdx { idx: k, reason: r });
                self.prim_node(prim::BOOL)
            }
            Expr::ReflectApply {
                func,
                this_arg,
                args,
            } => {
                let f = self.expr(fx, func);
                let t = self.expr(fx, this_arg);
                let a = self.expr(fx, args);
                self.call_value(f, ThisArg::Node(t), vec![], vec![a])
            }
            Expr::ReflectConstruct {
                target,
                args,
                new_target,
            } => {
                let t = self.expr(fx, target);
                let a = self.expr(fx, args);
                let nt = self.expr(fx, new_target);
                let r = self.m.reason("E11 Reflect.construct newTarget");
                self.m.cons(nt, Cons::NewTargetHard { reason: r });
                // A new target picks the prototype of whatever the target
                // constructs, an Array exotic object included (#13645).
                #[cfg(test)]
                let recorded = self
                    .m
                    .packet_emit(crate::summary::packet::Emission::ArrayMemberWrite(r));
                #[cfg(not(test))]
                let recorded = false;
                if !recorded {
                    self.m.array_member_write.get_or_insert(r);
                }
                let (call, ret) = self.new_call(ThisArg::Undef, vec![], vec![a]);
                self.m.cons(
                    t,
                    Cons::ReflectNew {
                        call,
                        new_target: nt,
                    },
                );
                ret
            }
            Expr::DynamicImport {
                paths,
                arg,
                options,
                synchronous,
                ..
            } => {
                let a = self.expr(fx, arg);
                let r = self.m.reason("dynamic import specifier");
                let ext = self.sync_region();
                self.m.cons(
                    a,
                    Cons::Implicit {
                        reason: r,
                        proto: Protocol::ToPrimitive,
                        region: ext,
                    },
                );
                // EvaluateImportCall step 10: the runtime reads `options.with`
                // and every enumerable own value of it (#13488), so a getter
                // on either runs. A throw there is no throw of the call: the
                // runtime's `check_options` (module_require/data_import.rs)
                // rejects the promise with the thrown value
                // (IfAbruptRejectPromise), whichever arm the site then takes.
                // (A getter's own throw still reaches THROWN as well until a
                // `Cons::Load` carries its region, ACCREGION step 2.)
                let mut options_thrown = None;
                if let Some(o) = options {
                    let o = self.expr(fx, o);
                    let thrown = self.tmp("import options throw");
                    let region = self.m.gen_region.replace(thrown);
                    let with = self.m.atom("with");
                    let attributes = self.load(o, Key::Named(with));
                    let _ = self.own_values(attributes);
                    self.m.gen_region = region;
                    options_thrown = Some(thrown);
                }
                // DECISIONS 226: `paths` holds each specifier as written; the
                // module's dynamic import entry for it names the module, as
                // codegen's dispatch resolves it. A native target matches
                // only a specifier naming it, as the fallback's builtin
                // module does (below); per unit, another unit's module is ⊤.
                let out = self.tmp("dynimport");
                for p in paths {
                    self.dynimport_seen.insert((mi, p.clone()));
                }
                let imports = self.imports_of(mi as usize);

                for p in paths {
                    let import = imports
                        .iter()
                        .find(|i| &i.source == p && (i.is_dynamic || i.is_dynamic_target));
                    let loads = import
                        .and_then(|i| i.resolved_path.as_ref())
                        .and_then(|r| self.path_index.get(r).copied());
                    // A native package (`argon2`) has no compiled module and
                    // is no builtin the fallback knows: the site yields what
                    // `import * as` of it binds.
                    if import.is_some_and(|i| i.is_native && i.resolved_path.is_none()) {
                        let ns = self.builtin_module_value(p).unwrap_or_else(|| {
                            self.m.top_val(&format!("import() of native module {p}"))
                        });
                        self.m.edge(ns, out);
                    }

                    // The site loads its target: its body runs.
                    if let Some(t) = loads.filter(|t| self.dynamic_only.contains(t)) {
                        let f = self.init_fn_of[&t];
                        let at = self.m.cur_fn;
                        self.m
                            .effect_in(at, crate::model::Effect::Activate(f, "import"));
                    }
                    let target = loads.filter(|_| !self.dynimport_sabotage);
                    if let Some(t) = target {
                        let ns = self.mods[t as usize].ns_tok;
                        self.m.add_tok(out, ns);
                    }
                }
                // A synchronous CommonJS `require(expr)` (codegen
                // `lower_dynamic_require`): its no-match fallback is
                // `js_module_ambient_require_apply`, the require function's
                // own `require_thunk`, so it resolves as a `require` call of
                // the specifier does (R-SPEC, `builtins::require_by_spec`).
                // node's CJS loader returns the target value itself: no
                // promise, and no `then` adoption. A require that fails
                // (MODULE_NOT_FOUND, the ambient require's own errors) throws
                // a realm error at the site.
                if *synchronous {
                    let (call, ret) = self.new_call(ThisArg::Undef, vec![a], vec![]);
                    self.m.cons(a, Cons::RequireSpec { call });
                    // The path registry may run a lazy module body inside it.
                    let (lazy, region) = (self.m.lazy_raise, self.m.calls[call as usize].region);
                    self.m.edge(lazy, region);
                    self.m.edge(ret, out);
                    let r = self.region();
                    self.m.add_tok(r, self.runtime_error);
                    if let Some(t) = options_thrown {
                        self.m.edge(t, r);
                    }
                    return out;
                }
                // Codegen always emits the no-match fallback
                // (`js_module_dynamic_import_fallback`, `_deferred`): it
                // resolves the specifier, as a registered loader hook may
                // rewrite it, per value (`builtins::import_by_spec`: an
                // import attribute loader's namespace, a builtin module, a
                // data: URL module), else it rejects with a realm Error
                // (ERR_MODULE_NOT_FOUND; also an invalid options TypeError,
                // a loader's read or parse error). Per unit a path whose
                // module is another unit's resolves to that unit's value.
                let spec = self.tmp("dynimport specifier");
                self.m.edge(a, spec);
                let hooked = self.m.import_hook_url;
                self.m.edge(hooked, spec);
                let loaders = options.is_some();
                let (call, ret) = self.new_call(ThisArg::Undef, vec![spec], vec![]);
                self.m.cons(spec, Cons::ImportSpec { call, loaders });
                self.m.edge(ret, out);
                let (p, reason) = self.promise_of_r(mi, out);
                let rt = self.runtime_error;
                self.m.add_tok(reason, rt);
                if let Some(t) = options_thrown {
                    self.m.edge(t, reason);
                }
                p
            }

            // Variants modeled in `gen_expr::expr` (never routed here).
            Expr::Undefined
            | Expr::Null
            | Expr::Bool(..)
            | Expr::Number(..)
            | Expr::Integer(..)
            | Expr::BigInt(..)
            | Expr::String(..)
            | Expr::WtfString(..)
            | Expr::I18nString { .. }
            | Expr::LocalGet(..)
            | Expr::LocalSet(..)
            | Expr::ScopedTemp { .. }
            | Expr::GlobalGet(..)
            | Expr::GlobalSet(..)
            | Expr::WithGet { .. }
            | Expr::WithSet { .. }
            | Expr::Update { .. }
            | Expr::Binary { .. }
            | Expr::Unary { .. }
            | Expr::Compare { .. }
            | Expr::Logical { .. }
            | Expr::Call { .. }
            | Expr::RegionCall { .. }
            | Expr::CallSpread { .. }
            | Expr::SuperCallSpread(..)
            | Expr::FuncRef(..)
            | Expr::ExternFuncRef { .. }
            | Expr::PropertyGet { .. }
            | Expr::PropertySet { .. }
            | Expr::PropertyUpdate { .. }
            | Expr::BufferLength(..)
            | Expr::Uint8ArrayLength(..)
            | Expr::BufferIndexGet { .. }
            | Expr::Uint8ArrayGet { .. }
            | Expr::IndexGet { .. }
            | Expr::RegionOut { .. }
            | Expr::BufferIndexSet { .. }
            | Expr::Uint8ArraySet { .. }
            | Expr::IndexSet { .. }
            | Expr::IndexUpdate { .. }
            | Expr::Object(..)
            | Expr::ObjectSpread { .. }
            | Expr::ObjectAssign { .. }
            | Expr::LiteralChunks(..)
            | Expr::LiteralChunkObject
            | Expr::LiteralSlotInit { .. }
            | Expr::Array(..)
            | Expr::ArraySpread(..)
            | Expr::Conditional { .. }
            | Expr::TypeOf(..)
            | Expr::Void(..)
            | Expr::InstanceOf { .. }
            | Expr::In { .. }
            | Expr::Await(..)
            | Expr::Yield { .. }
            | Expr::New { .. }
            | Expr::NewDynamic { .. }
            | Expr::NewDynamicSpread { .. }
            | Expr::NewTarget
            | Expr::ClassRef(..)
            | Expr::EnumMember { .. }
            | Expr::EnumImage { .. }
            | Expr::StaticFieldGet { .. }
            | Expr::StaticFieldSet { .. }
            | Expr::ClassStaticSymbolSet { .. }
            | Expr::RegisterClassParentDynamic { .. }
            | Expr::RegisterClassCaptures { .. }
            | Expr::RefreshClassExprCaptures { .. }
            | Expr::ClassEnvGet { .. }
            | Expr::ClassEnvSet { .. }
            | Expr::ClassEnvStamp { .. }
            | Expr::ClassEnvCurrent { .. }
            | Expr::ClassCaptureValue { .. }
            | Expr::RegisterClassStaticSymbol { .. }
            | Expr::RegisterClassComputedMethod { .. }
            | Expr::RegisterClassComputedAccessor { .. }
            | Expr::ClassExprFresh { .. }
            | Expr::ClassIsFirstEvaluation { .. }
            | Expr::SetFunctionPrototype { .. }
            | Expr::RegisterPrototypeMethod { .. }
            | Expr::RegisterFunctionPrototypeMethod { .. }
            | Expr::GetFunctionPrototypeMethod { .. }
            | Expr::StaticMethodCall { .. }
            | Expr::This
            | Expr::SuperCall(..)
            | Expr::SuperMethodCall { .. }
            | Expr::SuperMethodCallSpread { .. }
            | Expr::SuperPropertyGet { .. }
            | Expr::SuperPropertySet { .. }
            | Expr::ModuleTopThis
            | Expr::Sequence(..)
            | Expr::Delete(..)
            | Expr::Closure { .. }
            | Expr::ObjectRest { .. }
            | Expr::PutValueSet { .. } => self.fail_closed(fx, e, "routed"),
            _ => unreachable!("internal compiler error: expr_rest: not a reflection variant"),
        }
    }
}
