//! Constraint generation, part 3: calls, closures, `new`, `super`, class
//! environments and runtime externs (`ExternFuncRef js_*`).

use crate::r#gen::FnForm;
use crate::r#gen::{Fx, Gen, ReadSite};
use crate::gen_expr::properties::stores::StoreOwner;
use crate::model::*;
use perry_hir::{Expr, Stmt};

mod class_binding;

impl<'a> Gen<'a> {
    pub(crate) fn fn_by_id(&mut self, mi: u32, id: u32) -> FnIdx {
        if let Some(&f) = self.mods[mi as usize].funcs.get(&id) {
            return f;
        }
        // A FuncRef to a body we have not registered (should not happen):
        // a fresh function whose behaviour is unknown.
        let f = self.synthetic_fn(mi, &format!("<unknown fn {id}>"));
        let ret = self.m.funcs[f as usize].ret;
        self.m.add_top(ret, |_| "unregistered function id".into());
        let t = self.m.funcs[f as usize].token;
        let r = self.m.reason("unregistered function id");
        self.m.escape(t, r);
        self.mods[mi as usize].funcs.insert(id, f);
        f
    }

    pub(crate) fn call_expr(
        &mut self,
        fx: &Fx,
        callee: &Expr,
        args: &[Expr],
        _extra: &[NodeId],
        site: Option<(u32, u32)>,
    ) -> NodeId {
        // The object-literal IIFE: `(o => { js_object_literal_define(o, …);
        // …; return o })(seed)`. Its defines are the literal's birth.
        if let (
            Expr::Closure {
                params, func_id, ..
            },
            [seed],
        ) = (callee, args)
            && crate::decl_units::obj_literal_iife(params)
            && literal_seed(seed)
        {
            // An exported method literal's seed is its shape class,
            // its constructor storing `undefined` into every field the
            // defines then store, in order, before the object is
            // returned: no code sees a placeholder (the value
            // expressions cannot name the literal). The birth is the
            // layout's object, born as a literal is, without running
            // that constructor (design §18.9).
            let shape = match seed {
                Expr::New { class_name, .. } => self.mods[fx.module as usize]
                    .classes
                    .get(class_name)
                    .copied(),
                _ => None,
            };
            let lit = match shape {
                Some(tm) => {
                    let t = self.m.tok(TokKind::Obj(tm, NO_CTX));
                    self.tok_node(t)
                }
                None => self.expr(fx, seed),
            };
            #[cfg(test)]
            let direct_birth = self
                .m
                .packet_scope
                .as_ref()
                .map(|_| self.m.packet_direct_template(lit));
            let by_tokens = || {
                self.m.nodes[lit as usize]
                    .pts
                    .to_sorted()
                    .into_iter()
                    .find_map(|t| self.m.tmpl_of(t))
            };
            #[cfg(test)]
            let tm = direct_birth.unwrap_or_else(by_tokens);
            #[cfg(not(test))]
            let tm = by_tokens();
            if let Some(tm) = tm {
                // SITEW: register_fn must create the parameter in the
                // IIFE's own frame. Calling local here creates it in
                // the caller, so the IIFE summary installs each run's
                // getter on the union of every run's literal births.
                self.iife_birth.insert((fx.module, *func_id), tm);
            }
            #[cfg(test)]
            if let Expr::Closure { func_id, .. } = callee {
                self.m
                    .packet_shared_birth(self.modules[fx.module as usize].0, *func_id, lit);
            }
            let c = self.expr(fx, callee);
            if let Expr::Closure { func_id, .. } = callee {
                // Its parameter is the literal's birth, not a call input
                // (`foreign_params`: its result is not bound as a
                // returned parameter). Rule SITEW: the IIFE is still
                // summarized: it runs once per evaluation of the
                // literal, in the run of the body that evaluates it,
                // and the call binds its parameter to that run's
                // birth; its defines are ordinary stores. So the
                // accessors it makes close over that run's frame
                // (ECMA-262 13.2.5.5, 15.4.4: a literal's get/set
                // closures are created in the running execution
                // context), and what they capture stays a term of the
                // run instead of one node every run shares.
                let f = self.fn_by_id(fx.module, *func_id);
                self.m.funcs[f as usize].foreign_params = true;
            }
            return self.call_value(c, ThisArg::Undef, vec![lit], vec![]);
        }
        // Rule CU: decided on the text before the key is walked (a key
        // `i++` writes the counter its narrowing tested).
        self.code_unit_arg = match (callee, args) {
            (
                Expr::PropertyGet {
                    object, property, ..
                },
                [key],
            ) if property == "charCodeAt" => self.code_unit_read(fx, object, key),
            _ => false,
        };
        // Call arguments: the callee classifies them (`zero_sign`).
        let a: Vec<NodeId> = args.iter().map(|x| self.expr_zs(fx, x)).collect();
        if let Some((offset, _)) = site.filter(|_| self.int_ranges)
            && matches!(callee, Expr::PropertyGet { .. })
        {
            self.call_args_at.push((fx.module, offset, a.clone()));
        }
        self.call_lit_arg = if matches!(callee, Expr::PropertyGet { .. } | Expr::IndexGet { .. }) {
            args.first()
                .and_then(|x| self.const_property_key(fx.module, x))
                .map(|s| self.m.atom(&s))
        } else {
            match args.first().and_then(|x| self.const_eval(x)) {
                Some(crate::gen_const::Const::Str(s)) => Some(self.m.atom(&s)),
                _ => None,
            }
        };
        if let Expr::ExternFuncRef { name, .. } = callee
            && self.is_runtime_extern(fx.module, name)
            && (self.m.native_externs.is_empty()
                || !self
                    .m
                    .native_externs
                    .contains_key(&(String::new(), name.clone())))
        {
            let lits: Vec<Option<String>> = args
                .iter()
                .enumerate()
                .map(|(i, x)| match x {
                    Expr::String(s) => Some(s.clone()),
                    // Rule LIT-ACC-KEY: an object literal's accessor under
                    // a computed key that names one property key (a
                    // well-known symbol, a constant) is that key's
                    // accessor, as a class's is (`accessor_key`).
                    _ if i == 1
                        && name == "js_object_define_accessor"
                        && crate::r#gen::lit_acc_key_rule() =>
                    {
                        self.accessor_key(fx.module, x)
                            .map(|a| self.m.atoms[a as usize].to_string())
                    }
                    _ if matches!(
                        name.as_str(),
                        "js_object_define_getter" | "js_object_define_setter"
                    ) =>
                    {
                        self.const_property_key(fx.module, x)
                    }
                    _ => None,
                })
                .collect();
            self.zs_observe(&a);
            return self.runtime_extern(fx, name, a, vec![], lits);
        }
        let result = self.call_with(fx, callee, a, vec![], site);
        // Every call with a site: a method call, a direct call of a
        // function, a call of any other callee value.
        if let Some((offset, _)) = site {
            self.call_results_at.push((fx.module, offset, result));
        }
        result
    }

    /// The key of member access `object.property`: a guarded private
    /// field access (`obj.#x`, lowered with the field's storage key) names
    /// the private field, any other the public key of that spelling.
    pub(crate) fn member_atom(&mut self, object: &Expr, property: &str) -> Atom {
        match object {
            Expr::PrivateGuard { kind: 0, .. } => self.m.private_atom(property),
            _ => self.m.atom(property),
        }
    }

    pub(crate) fn call_with(
        &mut self,
        fx: &Fx,
        callee: &Expr,
        args: Vec<NodeId>,
        spread: Vec<NodeId>,
        site: Option<(u32, u32)>,
    ) -> NodeId {
        let lit = self.call_lit_arg.take();
        let code_unit = std::mem::take(&mut self.code_unit_arg);
        if let Expr::ExternFuncRef { name, .. } = callee
            && let Some(sig) = self.native_signature(fx.module, name)
        {
            if spread.is_empty() && args.len() <= sig.params.len() {
                return self.native_call(fx, args, site.map(|s| s.0), sig);
            }
            return self.native_foreign(fx.module, &sig, args, spread);
        }
        if let Expr::PropertyGet {
            object, property, ..
        } = callee
            && let Some(member) =
                crypto_chain_member(object, property).filter(|_| !self.chain_call_sabotage)
        {
            return self.crypto_chain_call(fx, object, member, args, spread);
        }
        match callee {
            // The HIR's fused member call on a Proxy local: the runtime reads
            // the member off the Proxy and calls it with `this` = the Proxy
            // (codegen `try_lower_proxy_method_call`; `call`/`apply` run the
            // Proxy's own [[Call]], `try_lower_proxy_fn_call_apply`).
            Expr::ProxyGet { proxy, key } if matches!(key.as_ref(), Expr::String(_)) => {
                let Expr::String(s) = key.as_ref() else {
                    unreachable!("matched above")
                };
                let o = self.expr(fx, proxy);
                let a = self.m.atom(s);
                let (call, ret) = self.new_call(ThisArg::Node(o), args, spread);
                let at = self.callee_gate(fx, o);
                self.m.cons(
                    at,
                    Cons::MCall {
                        key: Key::Named(a),
                        call,
                    },
                );
                self.raise_on(o);
                ret
            }
            // A computed key on a Proxy local, `p[k]( ... )`: codegen lowers
            // it as any computed-key call (`lower_computed_key_call`):
            // ToPropertyKey( k ), p.[[Get]]( k ), then Call( f, p, args ),
            // with `this` = the Proxy (ECMA-262 13.3.6.1).
            Expr::ProxyGet { proxy, key } => {
                let o = self.expr(fx, proxy);
                let i = self.expr(fx, key);
                self.convert_to_property_key(i);
                let (call, ret) = self.new_call(ThisArg::Node(o), args, spread);
                match self.read_key(fx.module, key) {
                    Key::Named(a) => {
                        let at = self.callee_gate(fx, o);
                        self.m.cons(
                            at,
                            Cons::MCall {
                                key: Key::Named(a),
                                call,
                            },
                        );
                    }
                    Key::Any(_) => {
                        let shape = self.key_shape(fx.module, key);
                        let at = self.callee_gate(fx, o);
                        self.m.cons(
                            at,
                            Cons::IdxMCall {
                                idx: i,
                                call,
                                shape,
                            },
                        );
                    }
                }
                self.raise_on(o);
                ret
            }
            Expr::PropertyGet {
                object,
                property,
                byte_offset: pb,
                byte_end: pe,
                ..
            } => {
                let fused_fill = self.m.array_reps
                    && property == "fill"
                    && args.len() == 1
                    && spread.is_empty()
                    && fused_fill_receiver(object);
                self.new_array_site = None;
                let o = self.expr(fx, object);
                if let Some(getter) = self.private_getter_callee(fx.module, object) {
                    return self.private_getter_value_call(getter, o, args, spread, lit);
                }
                if fused_fill {
                    // DESIGN-p4l1 §2.6: `new Array(k).fill(v)` is born
                    // hole-free. The receiver is the fresh array, with no
                    // binding and no own `fill`, whose prototype is
                    // `%Array.prototype%`; the intrinsic lock refuses any
                    // Replace, Delete or Redefine of its image key `fill`
                    // and any index add on it (`perry-abi/src/lock.rs`), so
                    // the call is the native `fill`, and with one argument
                    // it writes every index below the length. The array
                    // the program sees is `fill`'s return value, the same
                    // object. `new_array_site` is the outer `new Array`'s:
                    // its arguments were generated before its own call.
                    if let Some(site) = self.new_array_site.take() {
                        self.m.arr_len_at_site.entry(site).or_default().hole_free = true;
                        // I32 at rest (PR B): a birth an at-rest template
                        // may have, keyed as codegen keys the call.
                        let offset = *pb;
                        let (module, recv) = (fx.module, o);
                        let fill = crate::rest_elems::RestFill {
                            module,
                            offset,
                            recv,
                            site,
                            fill_site: u32::MAX,
                        };
                        self.m.rest_fills.push(fill);
                    }
                }
                self.own_test_recv = Some(o);
                if property == "push" {
                    // A `push` site, for the list births it may reach.
                    self.list_push(o, spread.is_empty().then_some(args.len() as u32));
                }
                let private = self.private_method_callee(fx.module, object);
                let a = self.member_atom(object, property);
                // S8: a bare call of a name the main realm declares neither
                // on the global object nor on its chain calls the value of
                // [[Get]](globalThis, name) (`loads::tok_load`, rule G) with
                // `this` undefined (ECMA-262 13.3.6.1 EvaluateCall: the
                // reference's base is an environment record, WithBaseObject
                // undefined; 9.1.1.4.6 GetBindingValue): this call, bound to
                // that value. Absent: the runtime's ReferenceError, nothing
                // is called. In a module a Worker may run (`Model::
                // worker_side`) the value is also the Worker global's own
                // member of that name, as the bare read has it
                // (`builtins::worker_global_member`).
                let global_get =
                    private.is_none() && self.bare_user_global(fx.module, object, property);
                let callee_v = if global_get {
                    let v = self.load(o, Key::Named(a));
                    if self.m.worker_side_module(fx.module) {
                        crate::builtins::worker_global_member(&mut self.m, property, v);
                    }
                    Some(v)
                } else {
                    private
                };
                // The method site is the callee member read's identity.
                let (off, end) = (*pb, *pe);
                let rec = self.call_sites_at.len();
                self.call_sites_at.push(crate::signatures::CallSiteRec {
                    module: fx.module,
                    offset: off,
                    end,
                    args: args.clone(),
                    spread: !spread.is_empty(),
                    callee: None,
                    call: crate::model::NO_CTX,
                });
                self.read_sites.push(ReadSite {
                    global_get,
                    access: crate::derive::Access::Read,
                    module: fx.module,
                    byte_offset: off,
                    key: a,
                    recv: callee_v.unwrap_or(o),
                    is_call: true,
                    value_call: callee_v.is_some(),
                    func: fx.f,
                });
                let this = if global_get {
                    ThisArg::Undef
                } else {
                    ThisArg::Node(o)
                };
                let (call, ret) = self.new_call(this, args, spread);
                if let Some(f) = self
                    .m
                    .rest_fills
                    .last_mut()
                    .filter(|f| fused_fill && f.recv == o)
                {
                    f.fill_site = self.m.calls[call as usize].site;
                }
                self.call_sites_at[rec].call = call;
                if let Some(a) = lit {
                    self.m.call_lit.insert(call, a);
                }
                self.str_index_bound(object, property, call);
                if code_unit && property == "charCodeAt" {
                    self.m.code_unit_calls.insert(call);
                }
                match callee_v {
                    Some(callee) => self.m.cons(callee, Cons::Call { call }),
                    None => {
                        self.m.named_calls.insert(call, (a, o));
                        let at = self.callee_gate(fx, o);
                        self.m.cons(
                            at,
                            Cons::MCall {
                                key: Key::Named(a),
                                call,
                            },
                        );
                        self.using_disposal(o, property, ret);
                    }
                }
                ret
            }
            Expr::IndexGet { object, index, .. } => {
                let o = self.expr(fx, object);
                let i = self.index_key_node(fx, index);
                self.convert_to_property_key(i);
                let key = self.read_key(fx.module, index);
                let idx = self.for_in_key_of(fx.module, index).unwrap_or(i);
                self.element_site(fx, callee, o, idx, key, crate::derive::ElementOp::Call);
                let (call, ret) = self.new_call(ThisArg::Node(o), args, spread);
                if let Some(a) = lit {
                    self.m.call_lit.insert(call, a);
                }
                match self.read_key(fx.module, index) {
                    Key::Named(a) => {
                        let at = self.callee_gate(fx, o);
                        self.m.cons(
                            at,
                            Cons::MCall {
                                key: Key::Named(a),
                                call,
                            },
                        );
                        ret
                    }
                    // DECISIONS 217: the key's values decide which members
                    // it may name (`Cons::IdxMCall`).
                    Key::Any(_) => {
                        let shape = self.key_shape(fx.module, index);
                        let at = self.callee_gate(fx, o);
                        self.m.cons(
                            at,
                            Cons::IdxMCall {
                                idx: i,
                                call,
                                shape,
                            },
                        );
                        ret
                    }
                }
            }
            // Direct host timer calls use the same guarded global lookup
            // as globalThis.setTimeout. Import/module bindings shadow them.
            // Unit contracts retain their direct model. The whole-program
            // path below reads the same value an alias reads.
            Expr::ExternFuncRef { name, .. } if self.is_runtime_extern(fx.module, name) => {
                self.zs_observe(&args);
                self.runtime_extern(fx, name, args, spread, vec![])
            }
            _ => {
                // A body-less declaration without a modeled signature calls foreign code.
                let foreign = match callee {
                    Expr::ExternFuncRef { name, .. } => self.declared_extern(fx.module, name),
                    _ => false,
                };
                let c = if foreign {
                    let Expr::ExternFuncRef { name, .. } = callee else {
                        unreachable!()
                    };
                    self.m.top_val(&format!("runtime extern value {name}"))
                } else {
                    self.expr(fx, callee)
                };
                self.own_test_recv = Some(c);
                let rec = site.map(|_| self.call_sites_at.len());
                if let Some((offset, end)) = site {
                    self.call_sites_at.push(crate::signatures::CallSiteRec {
                        module: fx.module,
                        offset,
                        end,
                        args: args.clone(),
                        spread: !spread.is_empty(),
                        callee: Some(c),
                        call: crate::model::NO_CTX,
                    });
                }
                // A call through a value is a site: the bodies the callee
                // node holds.
                let value_site =
                    site.filter(|_| perry_hir::namespace_pairs::is_value_callee(callee));
                if let Some((byte_offset, _)) = value_site {
                    let key = self.m.atom("()");
                    self.read_sites.push(ReadSite {
                        global_get: false,
                        access: crate::derive::Access::Read,
                        module: fx.module,
                        byte_offset,
                        key,
                        recv: c,
                        is_call: true,
                        value_call: true,
                        func: fx.f,
                    });
                }
                // The literal is the call's before its callee resolves it:
                // a callee node that already holds the callee (the program's
                // `require` from `createRequire`) runs the call at `cons`.
                // Rule R-STATIC-CALLEE: `A.fn(...)` with `fn` a declared
                // static field is a call through the property reference
                // `A.fn`, whose base is `this` (ECMA-262 13.3.6.1
                // EvaluateCall step 1.b); the HIR spells the callee as a
                // static field read, and codegen binds the class.
                let this = match callee {
                    Expr::StaticFieldGet { class_name, .. } if !self.m.static_callee_sabotage => {
                        ThisArg::Node(self.class_value(fx.module, class_name))
                    }
                    _ => ThisArg::Undef,
                };
                let (call, ret) = self.new_call(this, args, spread);
                if foreign {
                    self.m.foreign_calls.insert(call);
                    // What foreign code returns is its ⊤: it may be a
                    // function foreign code made, so a call of ⊤ may run
                    // foreign code, as when the extern itself is read as a
                    // value (`extern_value`).
                    self.m.foreign_fn_value = true;
                }
                if let Some(i) = rec {
                    self.call_sites_at[i].call = call;
                }
                if let Some(a) = lit {
                    self.m.call_lit.insert(call, a);
                }
                self.m.cons(c, Cons::Call { call });
                if !foreign {
                    self.m.idx_self.last_call = Some(call);
                }
                ret
            }
        }
    }

    /// S8: `object.property` is a bare name on the global sentinel (the
    /// module declares no global 0) that the sentinel does not route by
    /// name and the main realm declares neither on the global object nor
    /// on its chain (`sentinel_user_global`).
    pub(crate) fn bare_user_global(&self, mi: u32, object: &Expr, property: &str) -> bool {
        matches!(object, Expr::GlobalGet(0))
            && !self.modules[mi as usize]
                .1
                .globals
                .iter()
                .any(|g| g.id == 0)
            && crate::builtins::sentinel_user_global(&self.m, property)
    }

    /// `name` is a body-less `declare function` of module `mi`
    /// (`Module::extern_funcs`) that no import or module binding shadows.
    fn declared_extern(&self, mi: u32, name: &str) -> bool {
        !name.starts_with("js_")
            && !self.is_import(mi, name)
            && !self.mods[mi as usize].scope.contains_key(name)
            && self.modules[mi as usize]
                .1
                .extern_funcs
                .iter()
                .any(|(n, _, _)| n == name)
    }

    fn is_runtime_extern(&self, mi: u32, name: &str) -> bool {
        name.starts_with("js_")
            && !self.is_import(mi, name)
            && !self.mods[mi as usize].scope.contains_key(name)
    }

    /// `ExternFuncRef { name }` read as a value: an import binding, a
    /// module-scope name, or an unknown runtime/global value (⊤).
    pub(crate) fn extern_value(&mut self, mi: u32, name: &str) -> NodeId {
        if let Some(n) = self.import_value(mi, name) {
            return n;
        }
        if let Some(&n) = self.mods[mi as usize].scope.get(name) {
            return n;
        }
        // REALMVAL: no binding of the program: [[Get]] of the global object
        // under the name (ECMA-262 9.1.1.4.6), which reads the realm's
        // declared member or the program's store (`loads::tok_load`). A
        // runtime extern (`js_*`) is no global: its value is EXTERN's; nor
        // is a body-less `declare function` (`Module::extern_funcs`, an FFI
        // symbol: native code outside the program, perry-hir
        // lower_module_fn.rs), whose value stays the extern model.
        let declared_extern = self.modules[mi as usize]
            .1
            .extern_funcs
            .iter()
            .any(|(n, _, _)| n == name);
        if !name.starts_with("js_") && !declared_extern {
            let t = self.m.tok(TokKind::Builtin(BuiltinNs::GlobalThis));
            let dst = self.m.node_l("global-function-value");
            let key = Key::Named(self.m.atom(name));
            self.m.load_from(t, t, key, dst);
            return dst;
        }
        // A declared extern read as a value: a call of ⊤ may call it.
        // With a manifest signature of a library that declares the premise
        // it is its own token (R-EXT-CALLEE); otherwise it stays unknown
        // code.
        if declared_extern && let Some(sig) = self.native_signature(mi, name).filter(|s| s.handed) {
            return self.native_fn_value(mi, &sig.symbol);
        }
        if declared_extern && !name.starts_with("js_") {
            self.m.foreign_fn_value = true;
        }
        self.m.top_val(&format!("runtime extern value {name}"))
    }

    /// A closure expression: register, walk its body, return its token.
    pub(crate) fn closure(&mut self, fx: &Fx, e: &Expr) -> NodeId {
        let Expr::Closure { func_id: id, .. } = e else {
            return self.m.top_src("closure(): not a closure expression");
        };
        let canonical = self.emitted_closure(fx.module, *id).unwrap_or(e);
        self.feed_closure_captures(fx.module, e, canonical);
        let Expr::Closure {
            func_id,
            params,
            body,
            captures_this,
            is_arrow,
            ..
        } = canonical
        else {
            return self.m.top_src("closure(): canonical body is not a closure");
        };
        let mi = fx.module;
        let name = self.modules[mi as usize]
            .1
            .closure_display_names
            .get(func_id)
            // DECISIONS 108: local functions of one name are different
            // functions (decision 23): the name carries the function id.
            .map(|n| format!("{n}#{func_id}"))
            .unwrap_or_else(|| format!("closure{func_id}"));
        let Expr::Closure {
            is_async,
            is_generator,
            ..
        } = canonical
        else {
            unreachable!()
        };
        let module = self.modules[mi as usize].1;
        let kind = perry_hir::fn_proto::FnProtoKind::of_closure(
            module,
            *func_id,
            *is_async,
            *is_generator,
            body,
        );
        let f = self.register_fn(
            mi,
            *func_id,
            &name,
            params,
            body,
            FnForm {
                lexical_this: *is_arrow,
                is_closure: true,
                proto: Some(kind),
            },
        );
        // R-FNPROTO-NOENUM: a function expression, a generator and an async
        // generator expression are born with an own `prototype` (ECMA-262
        // 10.2.5 MakeConstructor, 15.5.x, 15.6.x); an arrow, a method, an
        // accessor and an async function are not (15.3, 15.4, 15.8).
        if !*is_arrow
            && !*captures_this
            && kind != perry_hir::fn_proto::FnProtoKind::Async
            && !module.non_constructor_funcs.contains(func_id)
        {
            self.m.born_proto_fns.insert(f);
        }
        self.feed_capture_writes(mi, e, canonical, f);
        self.split_ret(f, params, body, *is_async || *is_generator);
        let info = self.m.funcs[f as usize].clone();
        // An arrow captures the enclosing `this` only when its body (or an
        // arrow nested in it) reads `this` or `super` (design §14.2 rule
        // 1): a `this` nothing reads carries nothing, and capturing it
        // would key the closure's context by its creator's frame.
        if *captures_this || (*is_arrow && body.iter().any(stmt_reads_this)) {
            // Captured `this` (arrow semantics, or a slot the runtime
            // patches): the enclosing `this` flows in.
            self.m.edge(fx.this, info.this);
            self.m.captures.insert((fx.this, f));
            if fx.class.is_some() && perry_hir::calls_super(e) {
                self.feed_arrow_super(fx, info.this, f);
            }
        }
        let fn_ctor = !*is_arrow;
        let cfx = Fx {
            guard: None,
            live: None,
            ret_live: None,
            module: mi,
            f,
            this: info.this,
            ret: info.rest_ret(),
            class: fx.class,
            ctor_of: None,
            new_target: if fn_ctor { Some(f) } else { fx.new_target },
            fn_ctor,
        };
        if !self.walked.contains(&f) {
            if fn_ctor {
                let ph = crate::ctor_phase::analyze_closure(params, body, self.m.ns_pairs);
                self.note_fn_phase(f, ph);
                self.note_fn_own(f, params, body);
            }
            // DECISIONS 225: its body is walked once the closure can run.
            let deferred = match self.emitted_closure(mi, *func_id) {
                Some(c) => self.defer_walk(f, crate::r#gen::PendingWalk::Closure(cfx.clone(), c)),
                None => {
                    #[cfg(test)]
                    {
                        if self.m.packets_inert {
                            self.pending_walk.entry(f).or_default().push(
                                crate::r#gen::PendingWalk::OwnedClosure(
                                    cfx.clone(),
                                    Box::new(canonical.clone()),
                                ),
                            );
                            true
                        } else {
                            false
                        }
                    }
                    #[cfg(not(test))]
                    {
                        false
                    }
                }
            };
            if !deferred {
                self.walk_closure_body(&cfx, canonical);
            }
        }
        self.tok_node(info.token)
    }

    /// Closure `f` calls `super()`: what the parent constructor returned
    /// becomes the `this` of the constructor around it (ECMA-262 13.3.7.1
    /// SuperCall step 9, BindThisValue on its environment), and its result
    /// (10.2.2 step 12), as it does for a call in the constructor's own code.
    fn feed_arrow_super(&mut self, fx: &Fx, this: NodeId, f: FnIdx) {
        self.m.edge(this, fx.this);
        self.m.rest_front_watch(fx.this, NO_FN);
        if fx.ctor_of.is_some() {
            self.m.edge(this, fx.ret);
            self.m.captures.insert((fx.ret, f));
        }
    }

    /// The body of closure `e` in its context `cfx` (once per function).
    /// The plain-async step closure (`build_async_step_driver_direct`): two
    /// parameters, and a body that first binds `CurrentStepClosure` (which
    /// only that driver emits). It gets its error carrier and its value
    /// carrier (`StepSplits`), and the value parameter's node holds what the
    /// run-time parameter holds: every normal resume value and every reason.
    fn step_register(&mut self, f: FnIdx, mi: u32, params: &[perry_hir::Param], body: &[Stmt]) {
        let (
            [v, flag],
            Some(Stmt::Let {
                id: me,
                init: Some(Expr::CurrentStepClosure),
                ..
            }),
        ) = (params, body.first())
        else {
            return;
        };
        let err = self.tmp("step-error");
        let prev = std::mem::replace(&mut self.m.cur_fn, f);
        let n = self.local(mi, v.id);
        self.m.cur_fn = prev;
        // The calls pass to the parameter's argument node when the body
        // writes the parameter (rule PARAM-ENTRY, `register_fn`); the driver
        // always does (the resume in place). Without one the parameter's
        // node is the only carrier of the values.
        let passed = self.entry_args.get(&(mi, v.id)).copied();
        // The driver's first call is `step(undefined, false)`
        // (`Expr::AsyncFirstCall`, the HIR's definition).
        self.m
            .add_prim(passed.unwrap_or(n), crate::model::prim::UNDEF);
        if !self.step_reason_sabotage {
            self.m.edge(err, n);
        }
        if let Some(a) = passed {
            let val = self.tmp("step-value");
            self.m.edge(a, val);
            self.step.value.insert((mi, v.id), val);
        }
        self.step.by_value.insert((mi, v.id), err);
        self.step.by_flag.insert((mi, flag.id), v.id);
        self.step.by_self.insert((mi, *me), err);
    }

    pub(crate) fn walk_closure_body(&mut self, cfx: &Fx, e: &Expr) {
        if self.walked.contains(&cfx.f) {
            return;
        }
        let plain_async = matches!(
            e,
            Expr::Closure {
                is_async: true,
                is_generator: false,
                ..
            }
        );
        if plain_async {
            let (afx, rejected) = self.async_body(cfx);
            let region = self.m.gen_region.replace(rejected);
            self.walk_closure_body_region(&afx, e);
            self.m.gen_region = region;
            return;
        }
        let r = self.m.raise_of(cfx.f);
        let region = self.m.gen_region.replace(r);
        self.walk_closure_body_region(cfx, e);
        self.m.gen_region = region;
    }

    fn walk_closure_body_region(&mut self, cfx: &Fx, e: &Expr) {
        let f = cfx.f;
        if !self.walked.insert(f) {
            return;
        }
        self.m.note_walked(f);
        let Expr::Closure {
            params,
            body,
            is_async,
            is_generator,
            is_arrow,
            is_strict,
            captures,
            func_id,
            ..
        } = e
        else {
            return;
        };
        // The body's completion: the call result, or for an async function
        // the value its promise settles with (`async_body`).
        let ret = cfx.ret;
        // A sloppy function expression's body reads its `this` through the
        // view (`sloppy_this`); an arrow's `this` is its creator's.
        let sloppy = !*is_strict && !*is_arrow && crate::ctor_phase::code_reads_this(params, body);
        let mut sfx;
        let cfx = if sloppy {
            sfx = cfx.clone();
            let prev = std::mem::replace(&mut self.m.cur_fn, f);
            sfx.this = self.sloppy_this(cfx.module, cfx.this);
            self.m.cur_fn = prev;
            &sfx
        } else {
            cfx
        };
        // RPG1b: its statements are ordered in its own body; a parameter
        // default is not.
        let saved = (self.order_ok, self.loop_depth);
        (self.order_ok, self.loop_depth) = (false, 0);
        // Rule ONCE: this body's own at-most-once fact.
        let amo_saved = std::mem::replace(
            &mut self.at_most_once_pos,
            self.m.funcs[f as usize].at_most_once.is_some(),
        );
        let list_saved = self.list_enter_body();
        #[cfg(test)]
        let packet_prior = self.m.packet_body(f);
        #[cfg(test)]
        let packet_read_start = self.read_sites.len();
        #[cfg(test)]
        self.m.packet_declarations(body);
        // Rule WEB: the body's webs before its parameters are walked.
        let resumable = *is_async
            || *is_generator
            || self.modules[cfx.module as usize]
                .1
                .async_step_closures
                .contains(func_id)
            || perry_hir::fn_proto::function_body_returns_generator_object(body);
        self.webs_enter(cfx.module, params, body, resumable);
        self.params(cfx, params);
        self.step_register(f, cfx.module, params, body);
        if *is_generator {
            self.m
                .add_top(ret, |_| "async/generator closure result".into());
        }
        self.order_ok = true;
        let own = self.own_helper_shape(params, body, *is_async || *is_generator);
        let scope = self.narrow_enter_body(cfx.module, f, params, body, captures, resumable);
        let total = self.completion_enter(body);
        self.stmts(cfx, body);
        // The body's normal completion returns `undefined`.
        self.completion_exit(total, body, ret);
        self.narrow_exit_body(scope);
        self.webs_exit();
        self.own_helper_finish(f, own);
        #[cfg(test)]
        {
            self.packet_reads(packet_read_start);
            self.m.packet_end(packet_prior, true);
        }
        (self.order_ok, self.loop_depth) = saved;
        self.at_most_once_pos = amo_saved;
        self.list_body = list_saved;
        let _: &Vec<Stmt> = body;
    }

    /// `new Name(args)`.
    pub(crate) fn new_named(
        &mut self,
        fx: &Fx,
        name: &str,
        args: Vec<NodeId>,
        spread: Vec<NodeId>,
    ) -> NodeId {
        let mi = fx.module;
        let callee = if let Some(&tm) = self.mods[mi as usize].classes.get(name) {
            let t = self.m.tok(TokKind::ClassObj(tm));
            let c = self.tok_node(t);
            // A default-derived specialization may be constructed as the
            // class it was specialized from (codegen `super_constructor::new`
            // constructs that class value when the heritage is live): the
            // program then builds an instance of the class as written and
            // runs its default constructor and field initializers. Which of
            // the two the program builds is decided by facts about the
            // heritage, so the callee holds both.
            for origin in self.written_classes(mi, name) {
                let o = self.m.tok(TokKind::ClassObj(origin));
                self.m.add_tok(c, o);
            }
            Some(c)
        } else {
            let value = self
                .import_value(mi, name)
                .or_else(|| self.mods[mi as usize].scope.get(name).copied());
            // `new Name(..)` of an imported or a bound function.
            self.new_callees_at.extend(value.map(|c| (mi, 0, c)));
            value
        };
        match callee {
            Some(c) => {
                let (call, ret) = self.new_call(ThisArg::Undef, args, spread);
                let at = self.callee_gate(fx, c);
                self.m.cons(at, Cons::New { call });
                ret
            }
            None => self.new_builtin(fx, name, args, spread),
        }
    }

    /// The classes a default-derived specialization `name` of module `mi`
    /// was specialized from, nearest first (`Class::is_default_derived`).
    fn written_classes(&self, mi: u32, name: &str) -> Vec<TmplId> {
        let module = self.modules[mi as usize].1;
        let mut out = Vec::new();
        let mut cur = module.classes.iter().find(|c| c.name == name);
        for _ in 0..module.classes.len() {
            let Some(c) = cur.filter(|c| c.is_default_derived()) else {
                break;
            };
            let Some(origin) = c.specialized_from.as_deref() else {
                break;
            };
            let Some(&tm) = self.mods[mi as usize].classes.get(origin) else {
                break;
            };
            out.push(tm);
            cur = module.classes.iter().find(|k| k.name == origin);
        }
        out
    }

    /// `new Name(...)` of a name that is not a program class: a builtin.
    pub(crate) fn new_builtin(
        &mut self,
        fx: &Fx,
        name: &str,
        args: Vec<NodeId>,
        spread: Vec<NodeId>,
    ) -> NodeId {
        if let Some((n, offset)) = self.dv_buf_arg.take()
            && name == "DataView"
            && args.first() == Some(&n)
            && spread.is_empty()
        {
            crate::dv_watch::watch(&mut self.m, n, fx.module, offset);
        }
        // `new Array(k)` of an integer literal: the length its birth has,
        // when the runtime backs it densely (`capacity >= k`, every slot a
        // hole: `js_array_constructor_single`). A longer one has length `k`
        // over an empty store, so no birth length: its capacity says
        // nothing about its length (`solve::arr_len`).
        let dense = if self.m.arr_cap_sabotage {
            u32::MAX
        } else {
            perry_abi::MAX_FRESH_DENSE_ARRAY_LENGTH
        };
        let birth_len = match args.as_slice() {
            [a] if self.arr_lengths && name == "Array" && spread.is_empty() => self
                .num_lits
                .iter()
                .find(|&(_, &n)| n == *a)
                .map(|(&k, _)| k)
                .filter(|k| (0..=i64::from(dense)).contains(k)),
            _ => None,
        };
        // `new Array(x)` of an `x` that is never a Number
        // (`Gen::new_array_elem`): the Array of the one element `x`
        // (ECMA-262 23.1.1.1 step 5), length 1 with no hole
        // (`js_array_constructor_single`: `js_array_alloc(1)`, length 1,
        // slot 0 written).
        let one_elem = std::mem::take(&mut self.new_array_elem)
            && name == "Array"
            && spread.is_empty()
            && args.len() == 1;
        let (call, ret) = self.new_call(ThisArg::Undef, args, spread);
        if name == "Array" {
            let site = self.m.calls[call as usize].site;
            if let Some(k) = birth_len {
                self.m.arr_len_at_site.entry(site).or_default().len = Some(k);
            }
            if one_elem {
                let b = self.m.arr_len_at_site.entry(site).or_default();
                if self.arr_lengths {
                    b.len = Some(1);
                }
                b.one_elem = true;
            }
            // A push-filled `new Array()` (`push_fills`): born empty, so
            // without a hole, and with its fill's final length.
            if let Some(fill) = self.push_fill_new.take() {
                self.m.arr_len_at_site.entry(site).or_default().hole_free = true;
                self.m.push_fill_new_sites.insert(site, fill);
            }
            // The fused fill (`call_with`) marks this birth after it.
            self.new_array_site = Some(site);
        }
        let h = self.m.node_l("new-named");
        let mark = self.m.tok(TokKind::Builtin(BuiltinNs::Other));
        self.m.add_tok(h, mark);
        let name = self.m.atom(name);
        let h = self.callee_gate(fx, h);
        self.m.cons(h, Cons::NewNamed { name, call });
        ret
    }

    pub(crate) fn class_value(&mut self, mi: u32, name: &str) -> NodeId {
        if let Some(&tm) = self.mods[mi as usize].classes.get(name) {
            let t = self.m.tok(TokKind::ClassObj(tm));
            return self.tok_node(t);
        }
        if let Some(n) = self.import_value(mi, name) {
            return n;
        }
        if let Some(&n) = self.mods[mi as usize].scope.get(name) {
            return n;
        }
        self.global_binding(name)
            .unwrap_or_else(|| self.m.top_val(&format!("unresolved class value {name}")))
    }

    /// No binding of the program: [[Get]] of the global object under the
    /// name (ECMA-262 9.1.1.4.6; `AbortSignal`): the realm's declared
    /// member while the program writes no value under the key
    /// (`native_written`), what it wrote once it does, and `undefined`
    /// (the runtime's ReferenceError) for a name nobody declares. `None` in
    /// unit mode (another unit may bind the name).
    pub(crate) fn global_binding(&mut self, name: &str) -> Option<NodeId> {
        let g = self.m.tok(TokKind::Builtin(BuiltinNs::GlobalThis));
        let gn = self.tok_node(g);
        let a = self.m.atom(name);
        Some(self.load(gn, Key::Named(a)))
    }

    /// The class value of `instanceof Name` when `Name` is a user class
    /// (local, or imported): codegen tests against that value
    /// (`js_instanceof_dynamic`), not a class id. `None`: a builtin name.
    pub(crate) fn instanceof_class(&mut self, mi: u32, name: &str) -> Option<NodeId> {
        if let Some(&tm) = self.mods[mi as usize].classes.get(name) {
            let t = self.m.tok(TokKind::ClassObj(tm));
            return Some(self.tok_node(t));
        }
        self.import_value(mi, name)
    }

    /// One captured value of a class body (a slot of the class's capture
    /// environment): each slot is its own node, as each is its own binding.
    pub(crate) fn class_env(&mut self, mi: u32, name: &str, index: usize) -> NodeId {
        let key = format!("{mi}:{name}:{index}");
        if let Some(&n) = self.class_envs.get(&key) {
            return n;
        }
        let n = self
            .m
            .node_named("classenv", || format!("classenv({name}.{index})"));
        self.class_envs.insert(key, n);
        n
    }

    /// The home objects of a `super` access in a method of `fx`'s class:
    /// its prototype and its class object (`Fx` does not say whether the
    /// method is static); ⊤ outside a known class.
    pub(crate) fn super_homes(&mut self, fx: &Fx) -> NodeId {
        let n = self.tmp("super.home");
        match fx.class {
            Some(tm) => {
                let p = self.m.tok(TokKind::Proto(tm));
                self.m.add_tok(n, p);
                let c = self.m.tok(TokKind::ClassObj(tm));
                self.m.add_tok(n, c);
            }
            None => {
                crate::family_reach::top_origin(&mut self.m, None, std::panic::Location::caller());
                self.m.add_tok(n, TOP)
            }
        }
        n
    }

    /// `super[key]` (a read, store or call) in a method whose home object
    /// is in `homes`: the lookup starts at the home object's
    /// [[GetPrototypeOf]] at the access (`Cons::ProtoOf`: its declared
    /// parent and what `Object.setPrototypeOf` of the home wrote), with each
    /// token of `recv` as the receiver.
    pub(crate) fn super_access(&mut self, homes: NodeId, recv: NodeId, key: Key, act: ChainAct) {
        let base = self.tmp("super.base");
        self.m.cons(homes, Cons::ProtoOf { dst: base });
        self.m.cons(base, Cons::SuperFrom { recv, key, act });
    }

    pub(crate) fn super_ctor(&mut self, fx: &Fx, args: Vec<NodeId>, spread: Vec<NodeId>) -> NodeId {
        let (call, ret) = self.new_call(ThisArg::Node(fx.this), args, spread);
        match fx.class {
            Some(tm) => {
                self.m.cons(fx.this, Cons::SuperCtor { class: tm, call });
            }
            None => {
                let c = self.m.calls[call as usize].clone();
                for a in c.args.iter().chain(c.spread.iter()) {
                    self.send_to_sink(*a, "super() outside a known class");
                }
            }
        }
        // A superclass can return a replacement object, including a builtin
        // array. Subsequent derived-body this accesses must retain that flow.
        // SuperCall is Construct(func, args, NewTarget) (ECMA-262 13.3.7.1
        // step 6): the parent body's result binds `this` only where it is
        // an Object (10.2.2 step 10); a primitive, the `undefined` of a
        // completing body included, leaves the this-object (`fx.this`).
        let objs = self
            .m
            .node_named("super-objs", || format!("super-objs({call})"));
        self.m.cons(ret, Cons::Objects { dst: objs });
        self.m.edge(objs, fx.this);
        self.m.edge(objs, fx.ret);
        // ECMA-262 13.3.7.1 SuperCall step 7: InitializeInstanceElements runs
        // on the object returned by `super()`, so the derived class's instance
        // field initializers also observe any replacement object (e.g. a Proxy).
        if let Some(fi) = fx
            .class
            .filter(|tm| self.m.fielded_tmpls.contains(tm))
            .and_then(|tm| self.m.tmpls[tm as usize].field_init)
        {
            let ft = self.m.funcs[fi as usize].token;
            let fnode = self.m.node_l("super-field-init");
            self.m.add_tok(fnode, ft);
            self.m.cons(fnode, Cons::ThisFrom { recv: objs });
        }
        fx.this
    }

    pub(crate) fn super_method(
        &mut self,
        fx: &Fx,
        method: &str,
        args: Vec<NodeId>,
        spread: Vec<NodeId>,
    ) -> NodeId {
        let (call, ret) = self.new_call(ThisArg::Node(fx.this), args, spread);
        let a = self.m.atom(method);
        let homes = self.super_homes(fx);
        let homes = self.callee_gate(fx, homes);
        self.super_access(homes, fx.this, Key::Named(a), ChainAct::Call(call));
        ret
    }

    // ------------------------------------------------- runtime externs

    /// Direct calls to runtime entries that HIR lowering emits by name.
    fn runtime_extern(
        &mut self,
        fx: &Fx,
        name: &str,
        args: Vec<NodeId>,
        spread: Vec<NodeId>,
        lits: Vec<Option<String>>,
    ) -> NodeId {
        let lit = |i: usize| lits.get(i).cloned().flatten();
        let arg = |i: usize| args.get(i).copied();
        // Is the first argument the parameter of an object-literal IIFE?
        let birth_tm = self.iife_param_template(fx, &args);
        match name {
            "js_class_lexical_binding_get" if args.len() == 1 => self.class_binding_get(args[0]),
            "js_iterator_result_validate" if args.len() == 1 => {
                self.iterator_result_validate(args[0])
            }
            "js_class_lexical_binding_set" if args.len() == 2 => {
                self.class_binding_set(args[0], args[1])
            }
            "js_object_literal_define"
            | "js_object_set_method_by_name"
            | "js_object_set_symbol_method"
            | "js_object_set_property_key_method"
            | "js_object_literal_set_computed" => {
                let (Some(o), Some(v)) = (arg(0), arg(2)) else {
                    return self.extern_fail(name, &args, &spread);
                };
                let key = match (name, lit(1)) {
                    ("js_object_literal_define" | "js_object_set_method_by_name", Some(k)) => {
                        Key::Named(self.m.atom(&k))
                    }
                    _ => Key::any(),
                };
                if let Key::Named(a) = key {
                    if let Some(tm) = birth_tm {
                        crate::r#gen::push_unique(&mut self.m.tmpls[tm as usize].birth_keys, a);
                        crate::r#gen::push_unique(&mut self.m.tmpls[tm as usize].definite, a);
                    }
                } else if let Some(tm) = birth_tm {
                    self.m.tmpls[tm as usize].birth_keys.clear();
                    self.m.tmpls[tm as usize].definite.clear();
                    self.m.tmpls[tm as usize].has_computed_members = true;
                }
                // A computed member's key values decide the property (as
                // `o[k] = v`, `Cons::StoreIndexed`): a String constant or a
                // Symbol of known identity (rule SYM-ID) defines the one
                // property it names, any other key the Any key.
                let key_node = match key {
                    Key::Named(_) => None,
                    Key::Any(_) => arg(1).map(|k| self.prop_key_of.get(&k).copied().unwrap_or(k)),
                };
                if let Some(k) = key_node {
                    // The member is defined (CreateDataPropertyOrThrow,
                    // DefineMethodProperty: ECMA-262 13.2.5.5, 15.4.4), never
                    // a [[Set]]: under `"__proto__"` it is an own property and
                    // runs no setter (B.3.1 is the non-computed form only),
                    // `Model::own_define_site`.
                    let site = self.store_site(
                        fx.module,
                        fx.f,
                        format!("define {name}"),
                        birth_tm,
                        birth_tm.is_some(),
                    );
                    self.m.stores[site as usize].key_value = Some(k);
                    self.m.cons(
                        k,
                        Cons::StoreIndexed {
                            o,
                            src: v,
                            site,
                            shape: 0,
                            region: self.region(),
                        },
                    );
                } else {
                    self.store(
                        fx,
                        o,
                        key,
                        v,
                        name.to_string(),
                        StoreOwner {
                            owner: birth_tm,
                            birth: birth_tm.is_some(),
                        },
                    );
                }
                // U8: the literal's own key of computed name: an
                // `Object.assign` copy of it may be a `__proto__` Set.
                if name == "js_object_literal_set_computed"
                    && let Some(k) = arg(1)
                {
                    let k = self.prop_key_of.get(&k).copied().unwrap_or(k);
                    let this = crate::model::NO_NODE;
                    self.m.cons(
                        o,
                        Cons::OwnComputedKey {
                            key: k,
                            val: v,
                            this,
                        },
                    );
                }
                // Method closures see the object as `this`.
                if name != "js_object_literal_define" && name != "js_object_literal_set_computed" {
                    self.m.cons(v, Cons::ThisFrom { recv: o });
                }
                self.prim_node(prim::UNDEF)
            }
            "js_object_define_accessor" => {
                let Some(o) = arg(0) else {
                    return self.extern_fail(name, &args, &spread);
                };
                let k = lit(1);
                let a = match &k {
                    Some(k) => self.m.atom(k),
                    None => self.m.atom(crate::STAR_KEY),
                };
                if k.is_some() {
                    self.m.add_accessor_atom(a);
                }
                self.m.define_on.insert((o, a, false));
                if let Some(tm) = birth_tm {
                    // An accessor is never a data field (E25).
                    crate::r#gen::push_unique(&mut self.m.tmpls[tm as usize].accessor_keys, a);
                    if k.is_none() {
                        self.m.tmpls[tm as usize].has_computed_members = true;
                    }
                } else {
                    let r = self.m.reason("E5 accessor defined on an existing object");
                    self.m.cons(
                        o,
                        Cons::Hard {
                            kind: Hard::E5DefineProperty,
                            reason: r,
                        },
                    );
                }
                if self.sitew_sabotage && birth_tm.is_some() {
                    return self.prim_node(prim::UNDEF);
                }
                if let (true, Some(get)) = (k.is_some(), arg(2)) {
                    self.m.cons(o, Cons::NoGetter { key: a, get });
                }
                for (i, which) in [(2usize, 0u8), (3, 1)] {
                    if let Some(f) = arg(i) {
                        if let Some(tm) = birth_tm {
                            self.m.literal_accessors.insert((f, a, which == 1), tm);
                        }
                        self.m.cons(
                            f,
                            Cons::Accessor {
                                holder: o,
                                key: a,
                                setter: which == 1,
                            },
                        );
                    }
                }
                self.prim_node(prim::UNDEF)
            }
            "js_object_literal_spread" => {
                let (Some(o), Some(s)) = (arg(0), arg(1)) else {
                    return self.extern_fail(name, &args, &spread);
                };
                // CopyDataProperties (ECMA-262 7.3.25): the source's own
                // enumerable keys, key by key (getters run), as the literal
                // built in one expression copies them (`Cons::Spread`). The
                // methods on the source's prototype chain are not copied.
                if let Some(tm) = birth_tm {
                    self.m.tmpls[tm as usize].birth_keys.clear();
                    self.m.tmpls[tm as usize].definite.clear();
                    self.m.tmpls[tm as usize].has_computed_members = true;
                }
                let site = self.store_site(
                    fx.module,
                    fx.f,
                    name.to_string(),
                    birth_tm,
                    birth_tm.is_some(),
                );
                self.m.stores[site as usize].copy_define = true;
                self.m.cons(s, Cons::Spread { into: o, site });
                self.prim_node(prim::UNDEF)
            }
            "js_object_literal_set_prototype" => {
                let (Some(o), Some(p)) = (arg(0), arg(1)) else {
                    return self.extern_fail(name, &args, &spread);
                };
                if birth_tm.is_some() {
                    self.m.cons(o, Cons::ProtoFrom { src: p });
                } else {
                    let r = self.m.reason("E6 __proto__ set");
                    self.m.cons(
                        o,
                        Cons::Hard {
                            kind: Hard::E6SetPrototypeOf,
                            reason: r,
                        },
                    );
                    self.m.cons(o, Cons::ProtoFrom { src: p });
                }
                self.prim_node(prim::UNDEF)
            }
            "js_object_define_getter" | "js_object_define_setter" => {
                let (Some(o), Some(k), Some(f)) = (arg(0), arg(1), arg(2)) else {
                    return self.prim_node(prim::UNDEF);
                };
                let (call, ret) = self.new_call(ThisArg::Node(o), vec![k, f], spread);
                if let Some(k) = lit(1) {
                    let a = self.m.atom(&k);
                    self.m.call_lit.insert(call, a);
                }
                self.m.cons(
                    o,
                    Cons::AnnexBDefine {
                        call,
                        setter: name == "js_object_define_setter",
                    },
                );
                self.m.add_prim(ret, prim::UNDEF);
                ret
            }
            "js_object_define_property" => {
                // E5 on the target.
                let r = self.m.reason("E5 defineProperty");
                if let Some(o) = arg(0) {
                    let star = self.m.atom(crate::STAR_KEY);
                    self.m.define_on.insert((o, star, false));
                    self.m.cons(
                        o,
                        Cons::Hard {
                            kind: Hard::E5DefineProperty,
                            reason: r,
                        },
                    );
                    self.m.cons(o, Cons::TopSink { reason: r });
                }
                for a in args.iter().skip(1).chain(spread.iter()) {
                    self.m.cons(*a, Cons::TopSink { reason: r });
                }
                arg(0).unwrap_or_else(|| self.m.top_src("native call without argument 0"))
            }
            "js_object_lookup_getter" | "js_object_lookup_setter" => {
                let Some(o) = arg(0) else {
                    return self.m.top_val("accessor lookup without a receiver");
                };
                let (call, ret) = self.new_call(ThisArg::Node(o), args[1..].to_vec(), spread);
                if let Some(k) = lit(1) {
                    let a = self.m.atom(&k);
                    self.m.call_lit.insert(call, a);
                }
                self.m.cons(
                    o,
                    Cons::AnnexBLookup {
                        call,
                        setter: name == "js_object_lookup_setter",
                    },
                );
                ret
            }
            "js_tdz_check_binding" | "js_tdz_check_binding_then" => {
                // `perry_hir::tdz_check`: the check evaluates to `undefined`,
                // `check_then` to its value operand; the binding and its name
                // are no value of either.
                match (name, arg(2)) {
                    ("js_tdz_check_binding_then", Some(value)) => value,
                    _ => self.prim_node(prim::UNDEF),
                }
            }
            "js_to_property_key"
            | "js_object_literal_to_property_key"
            | "js_to_numeric"
            | "js_object_to_string"
            | "js_object_has_own"
            | "js_object_property_is_enumerable"
            | "js_process_exit_code_get"
            | "js_process_exit_code_set"
            | "js_weakset_has"
            | "js_weakmap_has"
            | "js_weakset_delete"
            | "js_weakmap_delete"
            | "js_weakset_add" => {
                let r = self.m.reason("ToPrimitive in runtime helper");
                for a in &args {
                    let ext = self.sync_region();
                    self.m.cons(
                        *a,
                        Cons::Implicit {
                            reason: r,
                            proto: Protocol::ToPrimitive,
                            region: ext,
                        },
                    );
                }
                let out = self.tmp("rt-prim");
                self.m.add_prim(out, prim::ALL);
                if name == "js_object_literal_to_property_key"
                    && let Some(k) = arg(0)
                {
                    self.prop_key_of.insert(out, k);
                }
                if name == "js_weakset_add"
                    && let Some(v) = arg(0)
                {
                    self.m.edge(v, out);
                }
                out
            }
            // SetFunctionName for a computed key (`{ [k]: f }`): the runtime
            // names the closure after the key, which
            // `js_object_literal_to_property_key` already converted. It calls
            // nothing, so the function does not escape: the value
            // (argument 1) passes through.
            "js_object_literal_infer_computed_function_name" => {
                let out = self.tmp("rt-name");
                if let Some(v) = arg(1) {
                    self.m.edge(v, out);
                }
                out
            }
            "js_weakmap_set" => {
                let (Some(mp), Some(v)) = (arg(0), arg(2)) else {
                    return self.extern_fail(name, &args, &spread);
                };
                let site = self.store_site(fx.module, fx.f, "weakmap.set".into(), None, false);
                self.m.cons(
                    mp,
                    Cons::Store {
                        key: Key::any(),
                        src: v,
                        site,
                        region: self.region(),
                    },
                );
                mp
            }
            "js_weakmap_get" => {
                let Some(mp) = arg(0) else {
                    return self.extern_fail(name, &args, &spread);
                };
                let out = self.load(mp, Key::any());
                self.m.add_prim(out, prim::UNDEF);
                out
            }
            n if n.starts_with("js_throw_") => {
                let r = self.region();
                for a in &args {
                    self.m.edge(*a, r);
                }
                self.prim_node(prim::UNDEF)
            }
            // `yield*`'s pull (`perry-runtime` `iterator_close.rs`): Call(next,
            // iterator, « value »), or for a sync generator delegate stepped
            // through its intrinsic `next`, the value that result would carry
            // (`value`), read from its record. The kind reads a record control.
            "js_iterator_delegate_step" => {
                let (Some(it), Some(_next), Some(v)) = (arg(0), arg(1), arg(2)) else {
                    return self.extern_fail(name, &args, &spread);
                };
                // `next` was read from `it` once (the captured method): the
                // pull is that method call on `it`, which also runs a
                // generator's step closure (a generator object is its step).
                let nk = Key::Named(self.m.atom("next"));
                let res = self.mcall(it, nk, vec![v], vec![]);
                self.step_done(res);
                let va = self.m.atom("value");
                let raw = self.load(res, Key::Named(va));
                let out = self.tmp("delegate-step");
                self.m.edge(res, out);
                self.m.edge(raw, out);
                out
            }
            // A `yield*` re-yield returns its pull's kind: this step closure
            // may hand back an inner result object (kind 2).
            // A baked module path of an `@entry` program, with the install
            // root put in (`perry-runtime` `install_root.rs`): a fresh string.
            "js_install_path_literal" => self.prim_node(prim::STR),
            "js_iterator_delegate_kind" => {
                self.m.funcs[fx.f as usize].gen_reyields = true;
                self.prim_node(prim::NUM)
            }
            // The runtime calls the delegate's own `throw` / `return` with
            // the value (`perry-runtime` `iterator_close.rs`); a delegate
            // without `throw` is closed through `return` first.
            "js_iterator_delegate_throw" | "js_iterator_delegate_return" => {
                let (Some(it), Some(v)) = (arg(0), arg(1)) else {
                    return self.extern_fail(name, &args, &spread);
                };
                let k = if name == "js_iterator_delegate_throw" {
                    "throw"
                } else {
                    "return"
                };
                let a = self.m.atom(k);
                let out = self.mcall(it, Key::Named(a), vec![v], vec![]);
                self.step_done(out);
                if k == "throw" {
                    let ra = self.m.atom("return");
                    let _ = self.mcall(it, Key::Named(ra), vec![], vec![]);
                }
                self.m.add_prim(out, prim::UNDEF);
                out
            }
            // A module-singleton `{}` (`perry-transform` `prototype_birth.rs`).
            "js_object_literal_prototype_birth" => {
                let (_, t) = self.new_lit_tmpl(fx.module, &[]);
                self.tok_node(t)
            }
            // DEC 255 (hunk 2): the strict existing-global store `NS = v`
            // (`perry-hir` `strict_global_assign_existing_or_throw`) is a
            // store into the global object under that name, as
            // `globalThis.NS = v` is: the same `native_writes[(GlobalThis,
            // NS)]` the namespace call's generic arm reads. The assignment
            // expression evaluates to its RHS.
            "js_global_assign_existing_or_throw" => {
                let (Some(k), Some(v)) = (lit(0), arg(1)) else {
                    return self.extern_fail(name, &args, &spread);
                };
                let t = self.m.tok(TokKind::Builtin(BuiltinNs::GlobalThis));
                let recv = self.tok_node(t);
                // R-DEAD-REGION (C): the global object only once the arm runs.
                let recv = self.live_gate(fx, recv);
                let key = Key::Named(self.m.atom(&k));
                self.store(
                    fx,
                    recv,
                    key,
                    v,
                    name.to_string(),
                    StoreOwner {
                        owner: None,
                        birth: false,
                    },
                );
                v
            }
            // Rule G: an unresolved identifier is `[[Get]](globalThis, NAME)`
            // (`perry-runtime` `error/global_ref.rs`; absent = ReferenceError,
            // `typeof` = "undefined"), as the load `globalThis.NAME` is.
            // Whole-program mode only: in per-unit mode another unit's
            // stores are unseen, so the read stays unknown.
            "js_global_get_or_throw_unresolved" | "js_global_get_optional" => {
                let Some(k) = lit(0) else {
                    return self.extern_fail(name, &args, &spread);
                };
                // Under a rule T5 test (`gen/narrow.rs`): the global object
                // as the test narrowed it.
                let narrowed =
                    self.narrowed_read(fx.module, crate::r#gen::narrow::GLOBAL_LOCAL, None);
                let recv = narrowed.unwrap_or_else(|| {
                    let t = self.m.tok(TokKind::Builtin(BuiltinNs::GlobalThis));
                    self.tok_node(t)
                });
                // R-DEAD-REGION (C): the global object only once the arm runs.
                let recv = self.live_gate(fx, recv);
                let key = Key::Named(self.m.atom(&k));
                self.load(recv, key)
            }
            // A named ESM import of a node module read as a value
            // (`import { performance } from "perf_hooks"`, or a destructured
            // `require` HIR binds the same way): node's builtin ESM export
            // cell holds `module.exports[k]` at load and changes only by
            // `syncBuiltinESMExports()`, which copies `module.exports[k]`. So
            // it holds what key `k` of the module object reads: the realm's
            // declaration, or what the program stored there.
            "js_native_module_named_esm_export_value" => {
                let (Some(module), Some(k)) = (lit(0), lit(1)) else {
                    return self.extern_fail(name, &args, &spread);
                };
                let Some(ns) = crate::builtins::node_module_ns(&module) else {
                    return self.extern_fail(name, &args, &spread);
                };
                let t = self.m.tok(TokKind::Builtin(ns));
                let recv = self.tok_node(t);
                let key = Key::Named(self.m.atom(&k));
                self.load(recv, key)
            }
            "js_vm_module_call" => {
                self.interp_site("E14 node:vm");
                self.extern_fail(name, &args, &spread)
            }
            // `module.createRequire` as a value call: the program's require.
            // Its loader resolves compiled modules, builtins, addons and JSON;
            // it never interprets code (`perry-runtime` `module_require.rs`).
            "js_module_create_require_devirt" => {
                let t = self.m.tok(TokKind::Builtin(BuiltinNs::Require));
                self.tok_node(t)
            }
            // A direct eval (`perry-hir` `lower/dynamic_eval.rs`): its source
            // runs once this body runs; its scope objects and `this` are
            // handed to the interpreter (arguments of the entry).
            "js_eval_in_scope" => {
                self.interp_site("E14 direct eval");
                self.extern_fail(name, &args, &spread)
            }
            _ => self.extern_fail(name, &args, &spread),
        }
    }

    pub(crate) fn extern_fail(&mut self, name: &str, args: &[NodeId], spread: &[NodeId]) -> NodeId {
        let why = format!("argument of unmodeled runtime entry {name}");
        for a in args.iter().chain(spread.iter()) {
            self.send_to_sink(*a, &why);
        }
        self.m
            .top_val(&format!("result of unmodeled runtime entry {name}"))
    }

    /// The literal template born by an object-literal IIFE when the first
    /// argument is that IIFE's parameter.
    fn iife_param_template(&self, fx: &Fx, args: &[NodeId]) -> Option<TmplId> {
        let first = args.first()?;
        let f = self.m.funcs.get(fx.f as usize)?;
        if f.params.first()? != first {
            return None;
        }
        self.iife_birth.get(&(fx.module, f.func_id)).copied()
    }
}

/// The first value of an object-literal IIFE's parameter: `{}`, or the
/// shape-class seed of an exported method literal (`new Shape(undefined,
/// …)`, `perry-hir` `expr_object.rs` `static_shape_seed`).
fn literal_seed(seed: &Expr) -> bool {
    match seed {
        Expr::Object(props) => props.is_empty(),
        Expr::New { args, .. } => args.iter().all(|a| matches!(a, Expr::Undefined)),
        _ => false,
    }
}

/// `stmt` reads the `this` an arrow inherits: `this` or `super`, in it or
/// in a nested arrow. A non-arrow closure has its own `this`. The HIR's
/// `captures_this` says the same for parsed arrows; synthetic arrows set
/// it to false, so the body is the authority.
pub(crate) fn stmt_reads_this(stmt: &Stmt) -> bool {
    perry_hir::walker::stmt_any_expr(stmt, &mut expr_reads_this)
}

pub(crate) fn expr_reads_this(e: &Expr) -> bool {
    match e {
        Expr::This
        | Expr::SuperCall(_, _)
        | Expr::SuperCallSpread(_)
        | Expr::SuperMethodCall { .. }
        | Expr::SuperMethodCallSpread { .. }
        | Expr::SuperPropertyGet { .. }
        | Expr::SuperPropertySet { .. }
        | Expr::ObjectSuperPropertyGet { .. }
        | Expr::ObjectSuperPropertySet { .. }
        | Expr::ObjectSuperMethodCall { .. } => true,
        Expr::Closure {
            is_arrow: false, ..
        } => false,
        Expr::Closure {
            captures_this: true,
            ..
        } => true,
        Expr::Closure { body, .. } => body.iter().any(stmt_reads_this),
        _ => {
            let mut found = false;
            perry_hir::walker::walk_expr_children(e, &mut |c| {
                if !found && expr_reads_this(c) {
                    found = true;
                }
            });
            found
        }
    }
}

/// `new Array(<one argument>)` of the builtin `Array`, the receiver shape of
/// the fused fill (`Gen::call_with`; a spread `new` is `NewDynamicSpread`). A program class or binding named
/// `Array` is no builtin: `new_named` resolves it first and records no
/// `new_array_site`.
/// The node member a handle-free hash call `crypto.__perry*Chain*` stands
/// for (`perry_hir::crypto_chain`), and whether its receiver is the chain
/// state (its first argument) rather than the `crypto` namespace.
fn crypto_chain_member(object: &Expr, property: &str) -> Option<(&'static str, bool)> {
    use perry_hir::crypto_chain::{CHAIN_DIGEST, CHAIN_INIT_HASH, CHAIN_INIT_HMAC, CHAIN_UPDATE};
    if !matches!(object, Expr::NativeModuleRef(m) if m == "crypto") {
        return None;
    }
    Some(match property {
        CHAIN_INIT_HASH => ("createHash", false),
        CHAIN_INIT_HMAC => ("createHmac", false),
        CHAIN_UPDATE => ("update", true),
        CHAIN_DIGEST => ("digest", true),
        _ => return None,
    })
}

impl<'a> Gen<'a> {
    /// Rule CHAIN-IS-CALL: a handle-free hash call is the node call it
    /// replaced. `perry_transform::crypto_hash_chain` (#11516) rewrites
    /// `createHash(a).update(x).digest(e)` (and `createHmac`) before the facts
    /// run, onto `crypto.__perryHashChainInit(a)`, `__perryHashChainUpdate(s,
    /// x)` and `__perryHashChainDigest(s, e)`: the same calls on a hash object
    /// codegen keeps in a stack slot. The realm declares none of those names
    /// on the namespace, so read as members they are undefined and the call
    /// returns nothing: a `string | null` holding a digest then held only
    /// `null`, and its truthiness test was decided false (a presigned S3 URL
    /// signed with a Buffer HMAC key). So Init is `crypto.createHash(..)` /
    /// `crypto.createHmac(..)` on the namespace, and Update / Digest are
    /// `s.update(..)` / `s.digest(..)` on the object `s` holds.
    fn crypto_chain_call(
        &mut self,
        fx: &Fx,
        object: &Expr,
        (member, on_state): (&'static str, bool),
        mut args: Vec<NodeId>,
        spread: Vec<NodeId>,
    ) -> NodeId {
        let recv = if on_state && !args.is_empty() {
            args.remove(0)
        } else {
            self.expr(fx, object)
        };
        let a = self.m.atom(member);
        let (call, ret) = self.new_call(ThisArg::Node(recv), args, spread);
        self.m.named_calls.insert(call, (a, recv));
        let at = self.callee_gate(fx, recv);
        self.m.cons(
            at,
            Cons::MCall {
                key: Key::Named(a),
                call,
            },
        );
        ret
    }
}

fn fused_fill_receiver(object: &Expr) -> bool {
    matches!(object, Expr::New { class_name, args, .. }
        if class_name == "Array" && args.len() == 1)
}
