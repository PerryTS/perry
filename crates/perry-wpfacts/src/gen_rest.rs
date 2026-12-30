//! Constraint generation, part 4: the exhaustive remainder of `Expr`.
//!
//! This match has NO wildcard arm. The variants it does not handle itself are
//! or-pattern groups handed to `builtin_objects`, `collections` and
//! `reflection`, whose own matches are `unreachable!` for the other groups'
//! variants; the last group lists the variants `gen_expr::expr` already
//! models, which fail closed if ever routed here. Groups:
//! - primitive-only operations: operands get the protocol touch, the result
//!   is primitive (or a fresh container of primitives);
//! - builtin data structures (arrays, maps, sets, promises …): modeled flows;
//! - everything else fails closed (operands escape, result ⊤).

use crate::r#gen::{Fx, Gen, variant_name};
use crate::gen_expr::properties::stores::StoreOwner;
use crate::model::*;
use perry_hir::{Expr, Stmt};

#[path = "gen/accessor_descriptor.rs"]
mod accessor_descriptor;
mod builtin_objects;
mod collections;
mod nodes;
mod reflection;
mod ui_row;
mod web;

/// `PERRY_PUSH_METHOD_TIERS=0` (`off`, `false`): the native array push
/// (`perry_hir::folded_call::native_array_push`) is an element store with no
/// method call, as codegen then lowers it (no test of the receiver).
use perry_hir::fact_flags::push_method_tiers;

/// `PERRY_ARRAY_METHOD_TIERS=0` (`off`, `false`): `Expr::ArrayPop` is the
/// builtin's own effects with no method call, as codegen then lowers it (the
/// builtin runs whatever `pop` the receiver holds).
use perry_hir::fact_flags::array_method_tiers;

fn kids(e: &Expr) -> Vec<&Expr> {
    let mut v = Vec::new();
    perry_hir::walker::walk_expr_children(e, &mut |c| v.push(c));
    v
}

type NewCallee<'e> = (&'e str, &'e [Expr], Option<usize>, Option<usize>);

impl<'a> Gen<'a> {
    /// An accessor descriptor literal (`accessor_descriptor`): its class, its
    /// constructor arguments, and which of them its own `get` and `set` are
    /// (a literal shape's constructor stores parameter i under its key).
    fn accessor_literal<'e>(&self, mi: u32, d: &'e Expr) -> Option<NewCallee<'e>> {
        let Expr::New {
            class_name, args, ..
        } = d
        else {
            return None;
        };
        if !self.accessor_descriptor(mi, d)
            || args.iter().any(|a| matches!(a, Expr::LiteralChunks(_)))
        {
            return None;
        }
        let module = self.modules[mi as usize].1;
        let ctor = module
            .classes
            .iter()
            .find(|c| &c.name == class_name)?
            .constructor
            .as_ref()?;
        let arg = |key: &str| {
            ctor.body.iter().find_map(|s| match s {
                Stmt::Expr(Expr::PropertySet {
                    object,
                    property,
                    value,
                    ..
                }) if matches!(object.as_ref(), Expr::This) && property == key => {
                    match value.as_ref() {
                        Expr::LocalGet(p) => ctor.params.iter().position(|q| q.id == *p),
                        _ => None,
                    }
                }
                _ => None,
            })
        };
        Some((class_name, args, arg("get"), arg("set")))
    }

    /// Notes a local that is bound to the home object of a class element. The
    /// binding is an ordinary value; what tells it from the home parameter of
    /// an object-literal method, which no expression here writes, is that it
    /// is bound at all.
    pub(crate) fn note_class_home(&mut self, mi: u32, id: u32, value: &Expr) {
        if matches!(
            value,
            Expr::ClassMethodHome { .. } | Expr::This | Expr::LocalGet(_)
        ) {
            self.class_homes.insert((mi, id));
        }
    }

    /// Whether `home` is the home object of a class element, not the home
    /// parameter of an object-literal method.
    pub(crate) fn is_class_home(&self, fx: &Fx, home: &Expr) -> bool {
        match home {
            Expr::LocalGet(id) => self.class_homes.contains(&(fx.module, *id)),
            Expr::ClassMethodHome { .. } | Expr::This => true,
            _ => false,
        }
    }

    /// A call of `super[key]` in a method of the class `home` holds, on
    /// `receiver`, with the evaluated arguments `args` and `spread`.
    pub(crate) fn object_super_call(
        &mut self,
        fx: &Fx,
        home: &Expr,
        key: &Expr,
        receiver: &Expr,
        args: Vec<NodeId>,
        spread: Vec<NodeId>,
    ) -> NodeId {
        let k = self.super_key(fx, key);
        let r = self.expr(fx, receiver);
        let (call, ret) = self.new_call(ThisArg::Node(r), args, spread);
        let homes = self.expr(fx, home);
        self.super_access(homes, r, k, ChainAct::Call(call));
        ret
    }

    /// The value of builtin module `m` (`require(m)`, a namespace import
    /// of it, HIR's `NativeModuleRef`): the namespace object the realm
    /// declares. `process` (HIR also names it `process.namespace`) is the
    /// global process object (node: `require("process") ===
    /// globalThis.process`). node:module's `_cache` reads the program's
    /// require cache (`loads.rs`). None: no realm declaration names the
    /// module.
    pub(crate) fn builtin_module_value(&mut self, m: &str) -> Option<NodeId> {
        let name = m.strip_prefix("node:").unwrap_or(m);
        let name = if name == "process.namespace" {
            "process"
        } else {
            name
        };
        let t = crate::builtins::builtin_module_tok(&mut self.m, name)?;
        Some(self.tok_node(t))
    }

    pub(crate) fn expr_rest(&mut self, fx: &Fx, e: &Expr) -> NodeId {
        let mi = fx.module;
        // A folded builtin-method node is the call it folds: the compiled
        // code runs an own or inherited user method of that name, and the
        // builtin's own effects are its declaration (perry_hir::folded_call).
        if let Some(call) = perry_hir::folded_call::folded_call(e) {
            return self.folded_call(fx, e, &call);
        }
        match e {
            Expr::NativeModuleRef(m) => match self.builtin_module_value(m) {
                Some(n) => n,
                None => self.m.top_val(&format!("native module ref {m}")),
            },
            Expr::NativeMethodCall {
                module,
                object,
                method,
                args,
                ..
            } => {
                if let Some(result) =
                    self.native_language_member_call(fx, module, method, object.as_deref(), args)
                {
                    return result;
                }
                let o = object.as_ref().map(|o| self.expr(fx, o));
                // A native step writes its own value binding (the
                // `LocalSet(value, iteratorStepOutput())` among its
                // arguments): that write reads this step's output only.
                let outer = (module == "__perry_runtime" && method == "iteratorStep").then(|| {
                    let n = self.tmp("iterout");
                    self.step_out.replace(n)
                });
                let a: Vec<NodeId> = args.iter().map(|x| self.expr(fx, x)).collect();
                let m0 = module.strip_prefix("node:").unwrap_or(module);
                // R-HOSTREPORT: `process.on(event, listener)` lowers here (the
                // HIR's receiver-less `NativeMethodCall` on module `process`).
                // The runtime calls the listener with what it reports as
                // uncaught and with the process events
                // (`process_listener_registered`). C5: an emitter method of
                // the process object runs the EventEmitter contract with the
                // process object as the emitter, as the call of the member's
                // value does (`process_emitter_call`).
                let mut process_ret = None;
                if object.is_none() && m0 == "process" {
                    let on = matches!(
                        method.as_str(),
                        "on" | "once" | "addListener" | "prependListener" | "prependOnceListener"
                    );
                    let (call, ret) = self.new_call(ThisArg::Undef, a.clone(), vec![]);
                    if let Some(key) = args.first().and_then(|e| self.const_property_key(mi, e)) {
                        let key = self.m.atom(&key);
                        self.m.call_lit.insert(call, key);
                    }
                    if method == "getBuiltinModule"
                        && let Some(Expr::String(specifier)) = args.first()
                        && crate::builtins::builtin_resolver_result(&mut self.m, specifier, ret)
                    {
                        process_ret = Some(ret);
                    }
                    if on {
                        crate::builtins::process_listener_registered(&mut self.m, call);
                    }
                    if crate::builtins::process_emitter_call(&mut self.m, method, call) {
                        process_ret = Some(ret);
                    }
                }
                let key = if m0 == "array"
                    && matches!(method.as_str(), "push_single" | "push_field_single")
                {
                    "push"
                } else {
                    method
                };
                let guarded_push = module == "array"
                    && o.is_some()
                    && (method == "push_field_single"
                        || (matches!(method.as_str(), "push_single" | "push")
                            && push_method_tiers()
                            && !self
                                .push_fill
                                .pushes
                                .contains_key(&(e as *const Expr as usize))));
                // A guarded push publishes its one route at folded_site below.
                if !guarded_push || perry_hir::folded_call::native_array_push(e).is_none() {
                    self.member_op(mi, e, key, o, o.is_none().then_some(m0), false);
                }
                if module == "__perry_borrowed_proof" {
                    self.prim_node(prim::BOOL)
                } else if let Some(r) = process_ret {
                    r
                } else if module == "__perry_runtime" {
                    let r = self.runtime_glue(fx, method, o, a, args);
                    if let Some(p) = outer {
                        self.step_out = p;
                    }
                    r
                } else if m0 == "module" && method == "createRequire" && object.is_none() {
                    let t = self.m.tok(TokKind::Builtin(BuiltinNs::Require));
                    self.tok_node(t)
                } else if let (true, Some(o)) = (
                    matches!(
                        module.as_str(),
                        "readable_stream" | "readable_stream_reader"
                    ),
                    o,
                ) {
                    // The HIR's dispatch of a member of a stream or reader it
                    // tracked (`s.getReader()`, `r.read()`, `s.locked`): the
                    // member access itself (node: a lookup on the receiver's
                    // chain), which the realm's stream families declare. A
                    // getter (`locked`, `closed`) is a read of the key.
                    let key = Key::Named(self.m.atom(method));
                    if matches!(method.as_str(), "locked" | "closed") && a.is_empty() {
                        self.load(o, key)
                    } else {
                        self.mcall(o, key, a, vec![])
                    }
                } else if let (true, Some(o)) = (
                    module == "array"
                        && (method == "push_field_single"
                            || (matches!(method.as_str(), "push_single" | "push")
                                && push_method_tiers()
                                && !self
                                    .push_fill
                                    .pushes
                                    .contains_key(&(e as *const Expr as usize)))),
                    o,
                ) {
                    // `push_field_single` checks the receiver and runs its own
                    // `push` otherwise, which is the method call itself. So
                    // does the native push arm (`perry_hir::folded_call::
                    // native_array_push`), a fill push of a push-filled birth
                    // excepted: its Array has no other holder yet.
                    let push = self.m.atom("push");
                    self.list_push(o, Some(a.len() as u32));
                    if let Some(call) = perry_hir::folded_call::native_array_push(e) {
                        self.folded_site(fx, "NativeMethodCall", &call.receiver, push, o);
                    }
                    self.mcall(o, Key::Named(push), a, vec![])
                } else if module == "array" && matches!(method.as_str(), "push_single" | "push") {
                    // The array push the HIR folds for a receiver it proved an
                    // array (`this.items.push(x)`): the arguments are its new
                    // elements, as `Expr::ArrayPush` stores them; the result
                    // is the new length. The grown array's write-back into its
                    // holder stores the same array.
                    match o {
                        Some(o) => {
                            self.list_push(o, Some(a.len() as u32));
                            // A fill push (`push_fills`): its site is marked
                            // before the store exists (the solve is online).
                            let fill = self
                                .push_fill
                                .pushes
                                .get(&(e as *const Expr as usize))
                                .copied();
                            for v in a {
                                match fill {
                                    Some(fill) => self.fill_push(fx, e, o, v, fill),
                                    None => self.elem_store(fx, o, v, "push"),
                                }
                            }
                        }
                        None => {
                            for v in a {
                                self.send_to_sink(v, "argument of native module array.push");
                            }
                        }
                    }
                    self.prim_node(prim::NUM)
                } else if let Some(recv) =
                    o.filter(|_| perry_hir::folded_call::native_receiver_dispatch(module, method))
                {
                    // A folded receiver method codegen lowers to the runtime
                    // dispatch on the receiver value (an fs method no stream
                    // arm lowers, any async_hooks instance method) is that
                    // dispatch: the method call `recv.method(..args)`
                    // (`js_native_call_method_nullsafe`). The dispatch
                    // returns 0 for a nullish receiver (no TypeError), the
                    // length of a String for `length` without arguments, and
                    // undefined where the member it resolves is no callee.
                    // (Its host-handle property read takes a handle-band
                    // pointer, which no object token is.)
                    let key = Key::Named(self.m.atom(method));
                    let ret = self.mcall(recv, key, a, vec![]);
                    let num = self.prim_node(prim::NUM);
                    self.m.cons(
                        recv,
                        Cons::Guard {
                            test: guard::NULLISH,
                            from: num,
                            dst: ret,
                        },
                    );
                    if args.is_empty() && method == "length" {
                        self.m.cons(
                            recv,
                            Cons::Guard {
                                test: guard::BOXED_STR,
                                from: num,
                                dst: ret,
                            },
                        );
                    }
                    let member = self.load(recv, key);
                    let undef = self.prim_node(prim::UNDEF);
                    self.m.cons(
                        member,
                        Cons::Guard {
                            test: guard::NOT_CALLABLE,
                            from: undef,
                            dst: ret,
                        },
                    );
                    ret
                } else if let Some(ctor) = object
                    .is_none()
                    .then(|| self.native_construct_fold(module, method))
                    .flatten()
                {
                    // The HIR's fold of `new <module>.<method>(..args)`:
                    // `new` of the realm constructor itself, whatever the
                    // program stored under the name (codegen calls its
                    // runtime function directly). The construct runs what
                    // the constructor's declaration says (`construct`).
                    let callee = self.tok_node(ctor);
                    let (call, ret) = self.new_call(ThisArg::Undef, a, vec![]);
                    let at = self.callee_gate(fx, callee);
                    self.m.cons(at, Cons::New { call });
                    ret
                } else if let Some(t) = object
                    .is_none()
                    .then(|| self.namespace_member_callee(m0, method))
                    .flatten()
                {
                    // A member the HIR calls directly (`import { createHook }
                    // from "async_hooks"`) whose call the solver models by
                    // its token: the call of that native value, as a call
                    // through the namespace member runs.
                    let callee = self.tok_node(t);
                    let (call, ret) = self.new_call(ThisArg::Undef, a, vec![]);
                    let at = self.callee_gate(fx, callee);
                    self.m.cons(at, Cons::Call { call });
                    ret
                } else if let Some((recv, t)) = o.zip(
                    args.is_empty()
                        .then(|| self.native_getter_callee(module, method))
                        .flatten(),
                ) {
                    // The HIR's fold of the read `recv.k` of a realm data
                    // getter (`res.body` on a Response): codegen calls the
                    // getter's runtime body on the receiver, whatever the
                    // program stored under the key. The call runs the
                    // getter's declaration with the receiver as `this`: the
                    // receiver reaches what that names, no unknown code.
                    let callee = self.tok_node(t);
                    let (call, ret) = self.new_call(ThisArg::Node(recv), vec![], vec![]);
                    let at = self.callee_gate(fx, callee);
                    self.m.cons(at, Cons::Call { call });
                    ret
                } else if let Some((recv, t)) = o.zip(
                    object
                        .is_some()
                        .then(|| self.native_method_callee(module, method))
                        .flatten(),
                ) {
                    // The HIR's fold of the call `recv.k(..)` of a realm body
                    // method (`res.arrayBuffer()` on a Response): codegen
                    // calls the method's runtime body on the receiver,
                    // whatever the program stored under the key (it lowers
                    // no argument: the arguments' own effects are a
                    // superset). The call runs the method's declaration with
                    // the receiver as `this`.
                    let callee = self.tok_node(t);
                    let (call, ret) = self.new_call(ThisArg::Node(recv), a, vec![]);
                    let at = self.callee_gate(fx, callee);
                    self.m.cons(at, Cons::Call { call });
                    ret
                } else {
                    if module == "vm" || module == "node:vm" {
                        self.interp_site("E14 node:vm");
                    }
                    if module == "perry/ui"
                        && let Some(r) = self.ui_row_call(fx, o, method, args, &a)
                    {
                        return r;
                    }
                    let why = format!("argument of native module {module}.{method}");
                    for n in o.into_iter().chain(a.iter().copied()) {
                        self.send_to_sink(n, &why);
                    }
                    self.native_success_result(module, object.is_some(), method, args, &a)
                }
            }
            Expr::PrivateLexicalBrand(x) | Expr::PrivateLexicalBrandPush(x) => {
                let _ = self.expr(fx, x);
                self.prim_node(prim::UNDEF | prim::BOOL)
            }
            Expr::PrivateLexicalBrandPop => self.prim_node(prim::UNDEF),
            Expr::ThisProvenClass(_) => self.prim_node(prim::BOOL),
            Expr::PrivateBrandCheck { object, .. } => {
                let _ = self.expr(fx, object);
                self.prim_node(prim::BOOL)
            }
            // The guard returns its receiver or throws (a receiver without
            // the brand, any primitive among them): its value is the
            // receiver's, nothing more.
            Expr::PrivateGuard { object, .. } => {
                let o = self.expr(fx, object);
                let out = self.tmp("privguard");
                self.m.edge(o, out);
                out
            }
            Expr::ClassMethodHome { is_static, .. } => match fx.class {
                Some(tm) => {
                    let t = if *is_static {
                        self.m.tok(TokKind::ClassObj(tm))
                    } else {
                        self.m.tok(TokKind::Proto(tm))
                    };
                    self.tok_node(t)
                }
                None => self.fail_closed(fx, e, "class method home outside a class"),
            },
            Expr::ObjectSuperPropertyGet {
                home,
                key,
                receiver,
            } => match self.is_class_home(fx, home) {
                true => {
                    let k = self.super_key(fx, key);
                    let r = self.expr(fx, receiver);
                    let dst = self.tmp("super.get");
                    let homes = self.expr(fx, home);
                    self.super_access(homes, r, k, ChainAct::Load(dst, self.region()));
                    dst
                }
                false => self.fail_closed(fx, e, "object-literal super"),
            },
            Expr::ObjectSuperPropertySet {
                home,
                key,
                value,
                receiver,
            } => match self.is_class_home(fx, home) {
                true => {
                    let k = self.super_key(fx, key);
                    let r = self.expr(fx, receiver);
                    let v = self.expr(fx, value);
                    self.store(
                        fx,
                        r,
                        k,
                        v,
                        "super.x=".into(),
                        StoreOwner {
                            owner: None,
                            birth: false,
                        },
                    );
                    let homes = self.expr(fx, home);
                    self.super_access(homes, r, k, ChainAct::Store(v, self.region()));
                    v
                }
                false => self.fail_closed(fx, e, "object-literal super"),
            },
            Expr::ObjectSuperMethodCall {
                home,
                key,
                receiver,
                args,
                ..
            } => match self.is_class_home(fx, home) {
                true => {
                    let a = self.evaluate_all(fx, args);
                    self.object_super_call(fx, home, key, receiver, a, Vec::new())
                }
                false => self.fail_closed(fx, e, "object-literal super"),
            },
            Expr::EnvGet(_) | Expr::EnvGetDynamic(_) => self.prim_kids(
                fx,
                e,
                prim::STR | prim::UNDEF,
                "process.env key",
                Protocol::ToPrimitive,
            ),
            Expr::ProcessArgv => {
                let n = self.m.node_l("process.argv");
                self.m.own(n);
                let argv = self.m.atom("argv");
                // The realm declares `process.argv` a host array of strings
                // (os.rs `process.argv`, `elements = string`); the manifest
                // check (`RealmManifest::validate_namespace_values`) fails
                // the build otherwise.
                let Some(&(_, a, _)) = self.m.process_arrays.iter().find(|a| a.0 == argv) else {
                    unreachable!("process.argv: the realm declares it a host string array")
                };
                self.m.edge(a, n);
                n
            }
            // `process.env`: the one object the realm declares (`values =
            // string`, `Model::process_arrays`), or what the program stored
            // as `process.env`.
            Expr::ProcessEnv
                if self
                    .m
                    .process_arrays
                    .iter()
                    .any(|a| self.m.atoms[a.0 as usize] == "env") =>
            {
                let n = self.m.node_l("process.env");
                self.m.own(n);
                let a = self
                    .m
                    .process_arrays
                    .iter()
                    .find(|a| self.m.atoms[a.0 as usize] == "env")
                    .expect("guarded")
                    .1;
                self.m.edge(a, n);
                n
            }
            // `os.userInfo({ encoding: "buffer" })`: an ordinary object whose
            // text fields are Buffers (Node lib/os.js; perry-runtime os.rs
            // `js_os_user_info_impl(true)`), `shell` null where the system
            // has none, `uid` and `gid` Numbers.
            Expr::OsUserInfoBuffer => {
                let (info, n) = self.bobj(fx.module, "Object()");
                for key in ["username", "homedir", "shell"] {
                    let (text, held) = self.bobj(fx.module, "Buffer");
                    let bytes = self.m.field_any(text);
                    self.m.add_prim(bytes, prim::NUM);
                    let name = self.m.atom(key);
                    let field = self.m.field(info, name);
                    self.m.edge(held, field);
                    if key == "shell" {
                        self.m.add_prim(field, prim::NULL);
                    }
                }
                for key in ["uid", "gid"] {
                    let key = self.m.atom(key);
                    let field = self.m.field(info, key);
                    self.m.add_prim(field, prim::NUM);
                }
                n
            }
            Expr::ProcessEnv
            | Expr::ProcessMemoryUsage
            | Expr::ProcessVersions
            | Expr::ProcessHrtime(..)
            | Expr::ProcessThreadCpuUsage(..)
            | Expr::ProcessCpuUsage(..)
            | Expr::ProcessResourceUsage
            | Expr::ProcessActiveResourcesInfo
            | Expr::PathParse(..)
            | Expr::OsCpus
            | Expr::OsNetworkInterfaces
            | Expr::OsUserInfo
            | Expr::OsLoadavg
            | Expr::RegExpExecGroups
            | Expr::TaggedTemplateStrings { .. }
            | Expr::TemplateRaw(..) => {
                // These read elements or dispatch through `@@split` /
                // `@@match`.
                let proto = match e {
                    // path.parse(p) ToString's its argument (validated as a
                    // string).
                    Expr::PathParse(..) => Protocol::ToPrimitive,
                    _ => Protocol::Any,
                };
                // The cooked strings of a tagged template are read, not coerced.
                if let Expr::TaggedTemplateStrings { cooked, .. } = e {
                    for k in cooked {
                        let _ = self.expr(fx, k);
                    }
                    // GetTemplateObject (13.2.8.4): an Array of the cooked
                    // Strings whose `raw` is an Array of the raw ones.
                    return self.primbox_kids_none(fx, "primitive container builtin", true);
                }
                // An Array of records with a `times` record; a record of
                // Arrays of records.
                let nested = matches!(e, Expr::OsCpus | Expr::OsNetworkInterfaces);
                self.primbox_kids(fx, e, "primitive container builtin", proto, nested)
            }
            // EnumerateObjectProperties (14.7.5.9): the own keys of the
            // subject and of each object on its chain, the next one
            // O.[[GetPrototypeOf]]() (`Model::proto_chain`). Only a Proxy
            // there runs code: its `ownKeys`, `getOwnPropertyDescriptor`
            // and `getPrototypeOf` traps, whether the body reads or not.
            Expr::ForInKeys(o) => {
                let v = self.expr(fx, o);
                let links = self.m.proto_chain(v);
                self.m.for_in_links.insert(links);
                let reason = self.m.reason("primitive container builtin");
                let region = self.sync_region();
                for n in [v, links] {
                    self.m.cons(
                        n,
                        Cons::Implicit {
                            reason,
                            proto: Protocol::OwnKeys,
                            region,
                        },
                    );
                }
                self.primbox_kids_none(fx, "primitive container builtin", false)
            }
            // The calls they lower (`builtins` Object.keys, Reflect.ownKeys):
            // a fresh Array of the operand's own keys, no primitive.
            Expr::ObjectKeys(..)
            | Expr::ObjectGetOwnPropertyNames(..)
            | Expr::ObjectGetOwnPropertySymbols(..)
            | Expr::ReflectOwnKeys(..) => {
                let ks = kids(e);
                let r = self.m.reason("primitive container builtin");
                let mut ops = Vec::with_capacity(ks.len());
                for o in &ks {
                    let v = self.expr(fx, o);
                    let ext = self.sync_region();
                    self.m.cons(
                        v,
                        Cons::Implicit {
                            reason: r,
                            proto: Protocol::OwnKeys,
                            region: ext,
                        },
                    );
                    ops.push(v);
                }
                // A fresh Array of the keys (CreateArrayFromList, ECMA-262
                // 7.3.18): an ordinary Array, its elements the keys, no other
                // own property (rule RP2, `Model::ordinary_arrays`).
                let fa = self.tmp("ownkeys");
                // ECMA-262 20.1.2.18 / 20.1.2.10: Strings; 20.1.2.11:
                // Symbols; 28.1.11 Reflect.ownKeys: both. Rule PK:
                // getOwnPropertyNames gives the operand's own names; rule
                // EK: Object.keys its own enumerable String keys (7.3.23
                // EnumerableOwnProperties, the keys `Object.entries` gives).
                match (e, ops.first()) {
                    (Expr::ObjectGetOwnPropertyNames(..), Some(&o)) => {
                        self.m.cons(o, Cons::OwnNames { dst: fa });
                    }
                    (Expr::ObjectKeys(..), Some(&o)) => self.m.cons(o, Cons::OwnKeys { dst: fa }),
                    (Expr::ObjectGetOwnPropertySymbols(..), _) => self.m.add_prim(fa, prim::SYMBOL),
                    // P-PROTOKEY: its Strings are reflective keys.
                    (Expr::ReflectOwnKeys(..), _) => {
                        self.m.add_prim(fa, prim::SYMBOL);
                        let set = self.m.reflective_key_strs();
                        self.m.add_s(fa, &[], prim::STR, set);
                    }
                    _ => self.m.add_prim(fa, prim::STR),
                }

                self.new_ordinary_arr_from(mi, "keys", &[fa])
            }
            Expr::NamespacePatched(_) => self.prim_node(prim::BOOL),
            Expr::GlobalThisExpr => {
                let t = self.m.tok(TokKind::Builtin(BuiltinNs::GlobalThis));
                self.tok_node(t)
            }
            Expr::ProcessStdin | Expr::ProcessStdout | Expr::ProcessStderr => {
                let ns = match e {
                    Expr::ProcessStdin => BuiltinNs::Stdin,
                    Expr::ProcessStdout => BuiltinNs::Stdout,
                    _ => BuiltinNs::Stderr,
                };
                let t = self.m.tok(TokKind::Builtin(ns));
                self.tok_node(t)
            }
            Expr::ProcessNextTick { callback, args } => {
                let cb = self.expr(fx, callback);
                let a: Vec<NodeId> = args.iter().map(|x| self.expr(fx, x)).collect();
                let _ = self.callback(cb, a);
                self.prim_node(prim::UNDEF)
            }
            Expr::QueueMicrotask(cb) => {
                let c = self.expr(fx, cb);
                let _ = self.callback(c, vec![]);
                self.prim_node(prim::UNDEF)
            }
            Expr::ProcessOn { event, handler }
            | Expr::ProcessOnce { event, handler }
            | Expr::ProcessStdinOn { event, handler }
            | Expr::ProcessStdinRemoveListener { event, handler }
            | Expr::ProcessStdoutOn { event, handler } => {
                let ev = self.expr(fx, event);
                let h = self.expr(fx, handler);
                if matches!(e, Expr::ProcessOn { .. } | Expr::ProcessOnce { .. }) {
                    // R-PROCLISTEN, as for `process.on` lowered as a call
                    // (R-TOP-HOLDS G3): the runtime calls the listener with
                    // what it emits for the event, every event's for a name
                    // that is not constant.
                    let (call, _) = self.new_call(ThisArg::Undef, vec![ev, h], vec![]);
                    if let Some(key) = self.const_property_key(mi, event) {
                        let key = self.m.atom(&key);
                        self.m.call_lit.insert(call, key);
                    }
                    crate::builtins::process_listener_registered(&mut self.m, call);
                } else {
                    // R-TOP-HOLDS: the runtime calls it with what its stdio
                    // stream makes.
                    let ns = if matches!(e, Expr::ProcessStdoutOn { .. }) {
                        BuiltinNs::Stdout
                    } else {
                        BuiltinNs::Stdin
                    };
                    let t = self.m.tok(TokKind::Builtin(ns));
                    let b = crate::family_reach::tok_bound(&self.m, t);
                    crate::family_reach::top_origin(&mut self.m, b, std::panic::Location::caller());
                    let r = self
                        .m
                        .reason("process event handler (called by the runtime)");
                    self.m.family_reach.top_call_reasons.insert(r);
                    self.send_to_sink(h, "process event handler (called by the runtime)");
                }
                match e {
                    // perry-runtime os/os_process_emitter.rs
                    // `register_process_listener`: every path returns
                    // `process_namespace_value()`, the process object.
                    Expr::ProcessOn { .. } | Expr::ProcessOnce { .. } => {
                        let t = self.m.tok(TokKind::Builtin(BuiltinNs::Process));
                        self.tok_node(t)
                    }
                    // perry-codegen misc_methods.rs: `js_readline_stdin_on`
                    // is void; the expression is `undefined`.
                    Expr::ProcessStdinOn { .. } => self.prim_node(prim::UNDEF),
                    // perry-runtime tty.rs `js_process_stdout_on`: returns
                    // `js_process_stdout()`: `process.stdout`, or `undefined`
                    // while no os hook is installed (os_hook_slots.rs).
                    Expr::ProcessStdoutOn { .. } => {
                        let t = self.m.tok(TokKind::Builtin(BuiltinNs::Stdout));
                        let n = self.tok_node(t);
                        self.m.add_prim(n, prim::UNDEF);
                        n
                    }
                    _ => self.stdin_readline_handle(),
                }
            }
            Expr::ProcessStdinLifecycle(_) => self.stdin_readline_handle(),
            Expr::ProcessStdinSetRawMode(enabled) => {
                // The native consumes ToBoolean(enabled).
                self.expr(fx, enabled);
                self.stdin_readline_handle()
            }
            Expr::ProcessUptime
            | Expr::ProcessCwd
            | Expr::ProcessPid
            | Expr::ProcessPpid
            | Expr::ProcessVersion
            | Expr::ProcessHrtimeBigint
            | Expr::ProcessChdir(..)
            | Expr::ProcessKill { .. }
            | Expr::ProcessExit(..)
            | Expr::ProcessAbort
            | Expr::ProcessUmask(..)
            | Expr::ProcessAvailableMemory
            | Expr::ProcessConstrainedMemory
            | Expr::ProcessPosixCredential(..)
            | Expr::ProcessTitle
            | Expr::ProcessSetTitle(..)
            | Expr::ProcessStdinIsTTY
            | Expr::ProcessStdoutIsTTY
            | Expr::ProcessStderrIsTTY
            | Expr::ProcessStdoutColumns
            | Expr::ProcessStdoutRows
            | Expr::TtyIsAtty(..)
            | Expr::PathJoin(..)
            | Expr::PathDirname(..)
            | Expr::PathBasename(..)
            | Expr::PathBasenameExt(..)
            | Expr::PathExtname(..)
            | Expr::PathResolve(..)
            | Expr::PathIsAbsolute(..)
            | Expr::PathRelative(..)
            | Expr::PathNormalize(..)
            | Expr::PathSep
            | Expr::PathDelimiter
            | Expr::PathToNamespacedPath(..)
            | Expr::PathMatchesGlob(..)
            | Expr::PathResolveJoin(..)
            | Expr::PathWin32Join(..)
            | Expr::SymbolKeyFor(..)
            | Expr::SymbolDescription(..)
            | Expr::RegExpEscape(..)
            | Expr::SymbolToString(..)
            | Expr::RegExpExecIndex
            | Expr::JsonIsRawJson(..)
            | Expr::PerformanceNow
            | Expr::IterResultGetDone
            | Expr::CryptoRandomUUID
            | Expr::CryptoRandomUUIDv7
            | Expr::CryptoSha256(..)
            | Expr::CryptoMd5(..)
            | Expr::OsPlatform
            | Expr::OsArch
            | Expr::OsHostname
            | Expr::OsHomedir
            | Expr::OsTmpdir
            | Expr::OsTotalmem
            | Expr::OsFreemem
            | Expr::OsUptime
            | Expr::OsType
            | Expr::OsRelease
            | Expr::OsEOL
            | Expr::OsDevNull
            | Expr::OsAvailableParallelism
            | Expr::OsEndianness
            | Expr::OsMachine
            | Expr::OsVersion
            | Expr::BufferIsEncoding(..)
            | Expr::PodLayoutSizeOf { .. }
            | Expr::PodLayoutAlignOf { .. }
            | Expr::PodLayoutOffsetOf { .. }
            | Expr::ChildProcessGetProcessStatus(..)
            | Expr::ChildProcessKillProcess(..)
            | Expr::StringAt { .. }
            | Expr::StringCodePointAt { .. }
            | Expr::ArrayIterationPatched
            | Expr::ImportMetaUrl(..) => {
                // These operations only convert an object operand to a primitive
                // (the lowering ToString's / ToNumber's it, or the runtime reads
                // an internal slot): ToPrimitive (`@@toPrimitive`, else
                // `valueOf` / `toString`) runs on it; no other key is read and
                // no function found under some key is called back.
                self.prim_kids(
                    fx,
                    e,
                    prim::ALL,
                    "primitive builtin operand",
                    Protocol::ToPrimitive,
                )
            }
            // Rule SYMKEY-VAL: `Symbol.for(key)` is a Symbol (ECMA-262
            // 20.4.2.2: ToString(key), then the registry's Symbol for that
            // String, made if absent), and a well-known symbol is one; the
            // operand is converted as above, and the result is no String.
            Expr::SymbolFor(..) | Expr::WellKnownSymbol(..) => self.symbol_kids(fx, e),
            // `Symbol(d)` is a Symbol (ECMA-262 20.4.1.1: ToString of `d`
            // unless undefined).
            // Rule PXINV: [[IsExtensible]] of the operand (20.1.2.16,
            // 28.1.10), and for isFrozen / isSealed TestIntegrityLevel
            // (7.3.16): [[OwnPropertyKeys]] and [[GetOwnProperty]] of each
            // key. A primitive operand answers without any (Reflect's
            // throws a TypeError); nothing is converted.
            Expr::ObjectIsFrozen(x)
            | Expr::ObjectIsSealed(x)
            | Expr::ObjectIsExtensible(x)
            | Expr::ReflectIsExtensible(x) => {
                let o = self.expr(fx, x);
                let integrity = matches!(e, Expr::ObjectIsFrozen(..) | Expr::ObjectIsSealed(..));
                crate::builtins::is_extensible_ops(&mut self.m, o, integrity);
                self.prim_node(prim::BOOL)
            }
            Expr::SymbolNew(..) => self.symbol_kids(fx, e),
            // `atob` / `btoa` (HTML base64 utilities: a DOMString, ToString
            // of the operand), `String.fromCharCode` / `fromCodePoint`
            // (22.1.2.1, 22.1.2.2: ToNumber of each operand): a String.
            Expr::Atob(..)
            | Expr::Btoa(..)
            | Expr::StringFromCharCode(..)
            | Expr::StringFromCodePoint(..) => self.prim_kids(
                fx,
                e,
                prim::STR,
                "primitive builtin operand",
                Protocol::ToPrimitive,
            ),
            // `String.raw` (22.1.2.4): `string_methods::string_raw`, a String.
            Expr::StringRaw {
                call_site,
                substitutions,
            } => {
                let template = self.expr(fx, call_site);
                let subs = self.tmp("String.raw-substitution");
                for x in substitutions {
                    let v = self.expr(fx, x);
                    self.m.edge(v, subs);
                }
                crate::builtins::string_methods::string_raw(&mut self.m, template, subs);
                let out = self.tmp("primop");
                self.m.add_prim(out, prim::STR);
                out
            }
            // R-BYTES-OPERAND: the path is `Any`'s; the data is a
            // `BytesOperand` (a byte view's bytes copied natively).
            Expr::FsWriteFileSync(path, data) | Expr::FsAppendFileSync(path, data) => {
                let data_proto = if self.m.bytes_operand_off {
                    Protocol::Any
                } else {
                    Protocol::BytesOperand
                };
                self.prim_op_each(
                    fx,
                    &[(&**path, Protocol::Any), (&**data, data_proto)],
                    prim::ALL,
                    "primitive builtin operand",
                )
            }
            // A spread `fromCharCode` iterates its operand: a String.
            Expr::StringFromCharCodeSpread(..) => {
                self.prim_kids(fx, e, prim::STR, "primitive builtin operand", Protocol::Any)
            }
            Expr::PathFormat(..)
            | Expr::PathWin32 { .. }
            | Expr::FsReadFileSync(..)
            | Expr::FileURLToPath(..)
            | Expr::BufferIsBuffer(..)
            | Expr::BufferByteLength { .. }
            | Expr::BufferToString { .. }
            | Expr::BufferCopy { .. }
            | Expr::BufferWrite { .. }
            | Expr::BufferFill { .. }
            | Expr::BufferEquals { .. }
            | Expr::MapSize(..)
            | Expr::ProxyRevoke(..)
            | Expr::WebAssemblyValidate(..) => {
                // The runtime reads named keys or elements of these operands
                // (`raw`, a path object's parts, a file URL, an Error, a
                // spread's elements) or takes a buffer; each is its own model.
                self.prim_kids(fx, e, prim::ALL, "primitive builtin operand", Protocol::Any)
            }
            Expr::FsExistsSync(path)
            | Expr::FsMkdirSync(path)
            | Expr::FsUnlinkSync(path)
            | Expr::FsRmRecursive(path) => {
                // A path operand is read as node's getValidatedPath reads it
                // (a string or a Buffer as is, a file URL by its named keys,
                // else ERR_INVALID_ARG_TYPE): the member's effects, declared
                // at the runtime body its dispatch arm calls (`path(arg(0))`),
                // run on it. The HIR variant is that member's call.
                let member = match e {
                    Expr::FsMkdirSync(..) => "node:fs.mkdirSync",
                    Expr::FsUnlinkSync(..) => "node:fs.unlinkSync",
                    Expr::FsRmRecursive(..) => "node:fs.rmSync",
                    _ => "node:fs.existsSync",
                };
                self.declared_member_call(fx, member, &[path])
                    .expect("an fs path member is declared at its runtime body")
            }
            // `crypto.randomBytes(size)` the HIR names directly: codegen calls
            // `js_crypto_random_bytes_buffer`, the body of the member's
            // one-argument form, whose effects are declared at the runtime
            // body its dispatch arm calls. The HIR variant is that member's
            // call.
            Expr::CryptoRandomBytes(size) => self
                .declared_member_call(fx, "node:crypto.randomBytes", &[size])
                .expect("crypto.randomBytes is declared at its runtime body"),
            // `process.emitWarning(w, ..)` the HIR names directly: a call of
            // that member, whose effects the runtime declares at its body.
            Expr::ProcessEmitWarning(args) => {
                let args: Vec<&Expr> = args.iter().collect();
                self.declared_member_call(fx, "node:process.emitWarning", &args)
                    .expect("process.emitWarning is declared at its runtime body")
            }
            Expr::MapClear(map) => {
                let recv = self.expr(fx, map);
                let name = self.m.atom("clear");
                self.mcall(recv, Key::Named(name), Vec::new(), Vec::new())
            }
            Expr::EncodeURI(..)
            | Expr::DecodeURI(..)
            | Expr::EncodeURIComponent(..)
            | Expr::DecodeURIComponent(..) => {
                // URI helpers only coerce their operand to a string; unrelated
                // members are neither read nor called (builtins/globals.rs).
                self.prim_kids(
                    fx,
                    e,
                    prim::STR,
                    "URI operand ToString",
                    Protocol::ToPrimitive,
                )
            }
            Expr::DateValueOf(..) => self.receiver_method(fx, e, "valueOf"),
            Expr::DateToString(..) => self.receiver_method(fx, e, "toString"),
            // Static Date conversions do not read a receiver. parse
            // ToString's one operand; UTC ToNumber's at most 7 components.
            Expr::DateNow => self.prim_node(prim::NUM),
            Expr::DateParse(x) => self.prim_op(
                fx,
                &[x],
                prim::NUM,
                "ToString of Date.parse text",
                Protocol::ToPrimitive,
            ),
            Expr::DateUtc(xs) => self.prim_op(
                fx,
                &xs.iter().take(7).collect::<Vec<_>>(),
                prim::NUM,
                "ToNumber of Date.UTC component",
                Protocol::ToPrimitive,
            ),
            // Set clear retains/calls no operand; size reads an internal slot.
            Expr::SetClear(..) => self.receiver_method(fx, e, "clear"),
            Expr::SetSize(x) => {
                let recv = self.expr(fx, x);
                let a = self.m.atom("size");
                self.load(recv, Key::Named(a))
            }
            // A Math function with an integer rule: the Number result's
            // interval (`model::range`).
            Expr::MathAbs(x) => self.math_range(fx, crate::model::RangeOp::Abs, &[x.as_ref()]),
            Expr::MathFloor(x) | Expr::MathCeil(x) | Expr::MathRound(x) | Expr::MathTrunc(x) => {
                self.math_range(fx, crate::model::RangeOp::Integral, &[x.as_ref()])
            }
            Expr::MathSign(x) => self.math_range(fx, crate::model::RangeOp::Sign, &[x.as_ref()]),
            Expr::MathClz32(x) => self.math_range(fx, crate::model::RangeOp::Clz32, &[x.as_ref()]),
            Expr::MathImul(a, b) => {
                self.math_range(fx, crate::model::RangeOp::Imul, &[a.as_ref(), b.as_ref()])
            }
            Expr::MathMin(xs) if !xs.is_empty() => {
                let xs: Vec<&Expr> = xs.iter().collect();
                self.math_range(fx, crate::model::RangeOp::Min, &xs)
            }
            Expr::MathMax(xs) if !xs.is_empty() => {
                let xs: Vec<&Expr> = xs.iter().collect();
                self.math_range(fx, crate::model::RangeOp::Max, &xs)
            }
            // Every Math function returns a Number (ECMA-262 Math).
            Expr::MathSqrt(..)
            | Expr::MathLog(..)
            | Expr::MathLog2(..)
            | Expr::MathLog10(..)
            | Expr::MathPow(..)
            | Expr::MathMin(..)
            | Expr::MathMax(..)
            | Expr::MathRandom
            | Expr::MathSin(..)
            | Expr::MathCos(..)
            | Expr::MathTan(..)
            | Expr::MathAsin(..)
            | Expr::MathAcos(..)
            | Expr::MathAtan(..)
            | Expr::MathAtan2(..)
            | Expr::MathCbrt(..)
            | Expr::MathHypot(..)
            | Expr::MathFround(..)
            | Expr::MathF16round(..)
            | Expr::MathExpm1(..)
            | Expr::MathLog1p(..)
            | Expr::MathSinh(..)
            | Expr::MathCosh(..)
            | Expr::MathTanh(..)
            | Expr::MathAsinh(..)
            | Expr::MathAcosh(..)
            | Expr::MathAtanh(..)
            | Expr::MathExp(..) => self.prim_kids(
                fx,
                e,
                prim::NUM,
                "primitive builtin operand",
                Protocol::ToPrimitive,
            ),
            // The global conversions and predicates: the operation fixes the
            // kind of its result (ECMA-262; the HIR operation's contract).
            // `Number(x)`: its interval follows the operand's Numbers and
            // one-unit Strings (`RangeOp::ToNumber`).
            Expr::NumberCoerce(x) if self.guard_ranges => {
                let r = self.m.reason("ToNumber of a Number() operand");
                let v = self.expr(fx, x);
                let ext = self.sync_region();
                self.m.cons(
                    v,
                    Cons::Implicit {
                        reason: r,
                        proto: Protocol::ToPrimitive,
                        region: ext,
                    },
                );
                let out = self.tmp("primop");
                self.range_rule(crate::model::RangeOp::ToNumber, v, None, out);
                self.m.add_prim(out, prim::NUM);
                out
            }
            Expr::ParseInt { .. } | Expr::ParseFloat(..) | Expr::NumberCoerce(..) => self
                .prim_kids(
                    fx,
                    e,
                    prim::NUM,
                    "primitive builtin operand",
                    Protocol::ToPrimitive,
                ),
            // The spread is iterated, then each element is ToNumber'd.
            Expr::MathMinSpread(s) | Expr::MathMaxSpread(s) => {
                let s = self.expr(fx, s);
                let it = self.iterate(s);
                let r = self.m.reason("ToNumber of a spread Math operand");
                let ext = self.sync_region();
                self.m.cons(
                    it,
                    Cons::Implicit {
                        reason: r,
                        proto: Protocol::ToPrimitive,
                        region: ext,
                    },
                );
                self.prim_node(prim::NUM)
            }
            Expr::BigIntCoerce(..) => self.prim_kids(
                fx,
                e,
                prim::BIGINT,
                "primitive builtin operand",
                Protocol::ToPrimitive,
            ),
            // A template substitution `${ x }` (ECMA-262 13.2.8.6: ToString,
            // 7.1.17): a String is itself, a Number its text, an object its
            // ToPrimitive (hint string) result's ToString, a Symbol throws.
            // Its Strings are those of `"" + x` (13.15.3, rule M3,
            // `plus_strs`): the same for every primitive; for an object
            // `"" + x` (hint default) holds every text hint string gives
            // (`excl_parts`: any string, or a NativeFunction text whose
            // valueOf / toString the program does not write). So
            // `x '${ key }'` over constant keys is constants.
            Expr::TemplateStringCoerce(x) => {
                // R-KEY-CONCAT: a template part of a key sum is one too
                // (`"" + x`), and so is its direct sum operand.
                let key = self.take_key_sum(e);
                self.key_sum = Self::key_sum_of(key, x);
                let v = self.expr(fx, x);
                self.key_sum = 0;
                let r = self.m.reason("primitive builtin operand");
                let ext = self.sync_region();
                self.m.cons(
                    v,
                    Cons::Implicit {
                        reason: r,
                        proto: Protocol::ToPrimitive,
                        region: ext,
                    },
                );
                let empty = self.str_literal("");
                let out = self.tmp("template-str");
                let (nl, nr) = (self.tmp("plus-num"), self.tmp("plus-num"));
                self.m.cons(
                    empty,
                    Cons::Plus {
                        nested: [false, Self::concat_operand(x)],
                        key,
                        str: out,
                        num: nl,
                        other: v,
                        right: false,
                    },
                );
                self.m.cons(
                    v,
                    Cons::Plus {
                        nested: [false, Self::concat_operand(x)],
                        key,
                        str: out,
                        num: nr,
                        other: empty,
                        right: true,
                    },
                );
                out
            }
            // Rule STRING-CALL, ECMA-262 22.1.1.1 `String(value)`: a Symbol
            // is its SymbolDescriptiveString (20.4.3.3.1, "Symbol(" + its
            // description + ")"), every other value ToString(value) (7.1.17,
            // hint string): the text of a template substitution of it
            // (above; a Number its canonical numeric text, 6.1.6.1.20). So
            // `o[String(n)]` names only the keys `o[n]` names.
            // `PERRY_FACTS_STRING_CALL=0` (sabotage): any String.
            Expr::StringCoerce(x) if string_call_exact() => {
                let v = self.expr(fx, x);
                let r = self.m.reason("primitive builtin operand");
                let ext = self.sync_region();
                self.m.cons(
                    v,
                    Cons::Implicit {
                        reason: r,
                        proto: Protocol::ToPrimitive,
                        region: ext,
                    },
                );
                let empty = self.str_literal("");
                let out = self.tmp("string-call");
                let (nl, nr) = (self.tmp("plus-num"), self.tmp("plus-num"));
                self.m.cons(
                    empty,
                    Cons::Plus {
                        nested: [false; 2],
                        key: false,
                        str: out,
                        num: nl,
                        other: v,
                        right: false,
                    },
                );
                self.m.cons(
                    v,
                    Cons::Plus {
                        nested: [false; 2],
                        key: false,
                        str: out,
                        num: nr,
                        other: empty,
                        right: true,
                    },
                );
                // A Symbol (or a BigInt, whose text the pair already spells):
                // a String that begins "Symbol(".
                let sym = self.tmp("symbol-text");
                let pa = self.m.prefix_atom("Symbol(");
                let set = self.m.str_set(&[pa]);
                self.m.add_s(sym, &[], prim::STR, set);
                self.m.cons(
                    v,
                    Cons::Guard {
                        test: guard::BOXED_OTHER,
                        from: sym,
                        dst: out,
                    },
                );
                out
            }
            Expr::StringCoerce(..) => self.prim_kids(
                fx,
                e,
                prim::STR,
                "primitive builtin operand",
                Protocol::ToPrimitive,
            ),
            // `Object.is(a, b)` is SameValue (ECMA-262 20.1.2.14, 7.2.10):
            // it compares the operands as they are, by identity for objects,
            // and converts nothing (no ToPrimitive, no valueOf/toString).
            Expr::ObjectIs(a, b) => {
                for o in [a, b] {
                    let v = self.expr(fx, o);
                    self.m.identity(v, IdentityRoute::ObjectIs);
                }
                self.prim_node(prim::BOOL)
            }
            // The predicates that convert nothing: `Array.isArray` reads only
            // the operand's kind (ECMA-262 23.1.2.2, 7.2.2 IsArray: a Proxy's
            // target, no trap), `Object.is` compares (20.1.2.13 SameValue),
            // `Boolean` is ToBoolean (7.1.2, no call), the `Number.is*`
            // predicates test the operand's type (21.1.2.2-21.1.2.5) and the
            // undefined-or-NaN test compares. No key is read on an object
            // operand and nothing is called on it.
            Expr::ArrayIsArray(..)
            | Expr::BooleanCoerce(..)
            | Expr::NumberIsNaN(..)
            | Expr::NumberIsFinite(..)
            | Expr::NumberIsInteger(..)
            | Expr::NumberIsSafeInteger(..) => {
                for k in kids(e) {
                    self.expr(fx, k);
                }
                self.prim_node(prim::BOOL)
            }
            // `isNaN` / `isFinite` ToNumber their operand (19.2.2, 19.2.3);
            // `Object.hasOwn` and `Reflect.has` ToPropertyKey their key.
            Expr::ObjectHasOwn(o, k) => {
                let r = self.m.reason("primitive builtin operand");
                let on = self.expr(fx, o);
                let kn = self.expr(fx, k);
                for n in [on, kn] {
                    let ext = self.sync_region();
                    self.m.cons(
                        n,
                        Cons::Implicit {
                            reason: r,
                            proto: Protocol::ToPrimitive,
                            region: ext,
                        },
                    );
                }
                // [[GetOwnProperty]] of the key: a Proxy's trap runs.
                let (key, idx) = match k.as_ref() {
                    Expr::String(s) => (Key::Named(self.m.atom(s)), NO_NODE),
                    _ => (Key::any(), kn),
                };
                self.m.cons(on, Cons::OwnProp { key, idx });
                self.prim_node(prim::BOOL)
            }
            Expr::IsNaN(..) | Expr::IsFinite(..) | Expr::ReflectHas { .. } => self.prim_kids(
                fx,
                e,
                prim::BOOL,
                "primitive builtin operand",
                Protocol::ToPrimitive,
            ),

            Expr::WeakRefNew { .. }
            | Expr::WeakRefDeref { .. }
            | Expr::FinalizationRegistryNew { .. }
            | Expr::FinalizationRegistryRegister { .. }
            | Expr::FinalizationRegistryUnregister { .. }
            | Expr::ObjectDefineProperty { .. }
            | Expr::ReflectDefineProperty { .. }
            | Expr::ObjectDefineProperties { .. }
            | Expr::ObjectGetOwnPropertyDescriptor { .. }
            | Expr::ReflectGetOwnPropertyDescriptor { .. }
            | Expr::ObjectGetOwnPropertyDescriptors { .. }
            | Expr::ObjectCreate { .. }
            | Expr::ObjectFreeze { .. }
            | Expr::ObjectSeal { .. }
            | Expr::ObjectPreventExtensions { .. }
            | Expr::ReflectPreventExtensions { .. }
            | Expr::ObjectGetPrototypeOf { .. }
            | Expr::ReflectGetPrototypeOf { .. }
            | Expr::ObjectSetPrototypeOf { .. }
            | Expr::ReflectSetPrototypeOf { .. }
            | Expr::JsonParse { .. }
            | Expr::JsonParseTyped { .. }
            | Expr::JsonRawJson { .. }
            | Expr::JsonParseReviver { .. }
            | Expr::JsonParseWithReviver { .. }
            | Expr::JsonStringify { .. }
            | Expr::JsonStringifyFull { .. }
            | Expr::JsonStringifyPretty { .. }
            | Expr::WebAssemblyCompile { .. }
            | Expr::WebAssemblyModuleNew { .. }
            | Expr::WebAssemblyModuleExports { .. }
            | Expr::WebAssemblyModuleImports { .. }
            | Expr::WebAssemblyModuleCustomSections { .. }
            | Expr::WebAssemblyInstantiate { .. }
            | Expr::WebAssemblyCallExport { .. }
            | Expr::TextEncoderNew
            | Expr::TextDecoderNew { .. }
            | Expr::TextEncoderEncode { .. }
            | Expr::TextEncoderEncodeInto { .. }
            | Expr::TextDecoderDecode { .. }
            | Expr::TextDecoderEncoding { .. }
            | Expr::TextDecoderFatal { .. }
            | Expr::TextDecoderIgnoreBom { .. }
            | Expr::UrlInstanceToString { .. }
            | Expr::UrlInstanceToJSON { .. }
            | Expr::UrlSearchParamsGet { .. }
            | Expr::UrlSearchParamsGetAll { .. }
            | Expr::UrlSearchParamsHas { .. }
            | Expr::UrlSearchParamsSet { .. }
            | Expr::UrlSearchParamsAppend { .. }
            | Expr::UrlSearchParamsDelete { .. }
            | Expr::UrlSearchParamsToString { .. }
            | Expr::UrlSearchParamsSort { .. }
            | Expr::UrlSearchParamsEntries { .. }
            | Expr::UrlSearchParamsKeys { .. }
            | Expr::UrlSearchParamsValues { .. }
            | Expr::UrlSearchParamsForEach { .. }
            | Expr::UrlSearchParamsMissingArgs { .. }
            | Expr::UrlGetHref { .. }
            | Expr::UrlGetPathname { .. }
            | Expr::UrlGetProtocol { .. }
            | Expr::UrlGetHost { .. }
            | Expr::UrlGetHostname { .. }
            | Expr::UrlGetPort { .. }
            | Expr::UrlGetSearch { .. }
            | Expr::UrlGetHash { .. }
            | Expr::UrlGetOrigin { .. }
            | Expr::UrlGetSearchParams { .. }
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
            | Expr::UrlSearchParamsNew { .. }
            | Expr::UrlPatternNew { .. }
            | Expr::UrlParse { .. }
            | Expr::UrlParseWithBase { .. }
            | Expr::UrlCanParse { .. }
            | Expr::UrlCanParseWithBase { .. }
            | Expr::BufferFrom { .. }
            | Expr::BufferAlloc { .. }
            | Expr::BufferAllocUnsafe { .. }
            | Expr::FsReadFileBinary { .. }
            | Expr::Uint8ArrayNew { .. }
            | Expr::Uint8ArrayFrom { .. }
            | Expr::TypedArrayNew { .. }
            | Expr::BufferFromArrayBuffer { .. }
            | Expr::BufferSlice { .. }
            | Expr::BufferConcat { .. }
            | Expr::BufferConcatWithLength { .. }
            | Expr::StructuredClone { .. }
            | Expr::LinkGeneratorPrototype { .. }
            | Expr::IterResultSet { .. }
            | Expr::IterResultGetValue
            | Expr::AsyncStepChain { .. }
            | Expr::AsyncStepResumeNow { .. }
            | Expr::AsyncStepDeclined { .. }
            | Expr::AwaitSite { .. }
            | Expr::AsyncStepAdmitted { .. }
            | Expr::AsyncStepDone { .. }
            | Expr::CurrentStepClosure
            | Expr::AsyncFirstCall { .. }
            | Expr::AsyncGenResume { .. }
            | Expr::WebCryptoDigest { .. }
            | Expr::WebCryptoImportKey { .. }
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
            | Expr::NativeArenaAlloc { .. }
            | Expr::NativeArenaView { .. }
            | Expr::NativePodView { .. }
            | Expr::NativeArenaDispose { .. }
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
            | Expr::StaticPluginResolve { .. }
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
            | Expr::ReflectDefineMetadata { .. }
            | Expr::ReflectGetMetadata { .. }
            | Expr::ReflectGetOwnMetadata { .. }
            | Expr::ReflectHasMetadata { .. }
            | Expr::ReflectHasOwnMetadata { .. }
            | Expr::ReflectGetMetadataKeys { .. }
            | Expr::ReflectGetOwnMetadataKeys { .. }
            | Expr::ReflectDeleteMetadata { .. }
            | Expr::WorkerNew { .. }
            | Expr::BoxedPrimitiveNew { .. }
            | Expr::DateNew { .. }
            | Expr::RegExp { .. }
            | Expr::RegExpDynamic { .. }
            | Expr::ErrorNew { .. }
            | Expr::TypeErrorNew { .. }
            | Expr::RangeErrorNew { .. }
            | Expr::ReferenceErrorNew { .. }
            | Expr::SyntaxErrorNew { .. }
            | Expr::ErrorNewWithCause { .. }
            | Expr::ErrorNewWithOptions { .. }
            | Expr::AggregateErrorNew { .. }
            | Expr::ErrorMessage { .. }
            | Expr::StringReplace { .. }
            | Expr::StringSplit { .. }
            | Expr::StringMatch { .. }
            | Expr::StringMatchAll { .. } => self.expr_rest_builtin_objects(fx, e),
            // Handled before the match: a folded call is its method call.
            Expr::ArrayAt { .. }
            | Expr::ArrayCopyWithin { .. }
            | Expr::ArrayEntries { .. }
            | Expr::ArrayEvery { .. }
            | Expr::ArrayFilter { .. }
            | Expr::ArrayFind { .. }
            | Expr::ArrayFindIndex { .. }
            | Expr::ArrayFindLast { .. }
            | Expr::ArrayFindLastIndex { .. }
            | Expr::ArrayFlat { .. }
            | Expr::ArrayFlatMap { .. }
            | Expr::ArrayForEach { .. }
            | Expr::ArrayIncludes { .. }
            | Expr::ArrayIndexOf { .. }
            | Expr::ArrayJoin { .. }
            | Expr::ArrayKeys { .. }
            | Expr::ArrayLastIndexOf { .. }
            | Expr::ArrayMap { .. }
            | Expr::ArrayPush { .. }
            | Expr::ArrayReduce { .. }
            | Expr::ArrayReduceRight { .. }
            | Expr::ArrayShift { .. }
            | Expr::ArraySlice { .. }
            | Expr::ArraySome { .. }
            | Expr::ArraySort { .. }
            | Expr::ArraySplice { .. }
            | Expr::ArrayToReversed { .. }
            | Expr::ArrayToSorted { .. }
            | Expr::ArrayToSpliced { .. }
            | Expr::ArrayUnshift { .. }
            | Expr::ArrayValues { .. }
            | Expr::ArrayWith { .. }
            | Expr::DateGetDate { .. }
            | Expr::DateGetDay { .. }
            | Expr::DateGetFullYear { .. }
            | Expr::DateGetHours { .. }
            | Expr::DateGetMilliseconds { .. }
            | Expr::DateGetMinutes { .. }
            | Expr::DateGetMonth { .. }
            | Expr::DateGetSeconds { .. }
            | Expr::DateGetTime { .. }
            | Expr::DateGetTimezoneOffset { .. }
            | Expr::DateGetUtcDate { .. }
            | Expr::DateGetUtcDay { .. }
            | Expr::DateGetUtcFullYear { .. }
            | Expr::DateGetUtcHours { .. }
            | Expr::DateGetUtcMilliseconds { .. }
            | Expr::DateGetUtcMinutes { .. }
            | Expr::DateGetUtcMonth { .. }
            | Expr::DateGetUtcSeconds { .. }
            | Expr::DateSetDate { .. }
            | Expr::DateSetFullYear { .. }
            | Expr::DateSetHours { .. }
            | Expr::DateSetMilliseconds { .. }
            | Expr::DateSetMinutes { .. }
            | Expr::DateSetMonth { .. }
            | Expr::DateSetSeconds { .. }
            | Expr::DateSetTime { .. }
            | Expr::DateSetUtcDate { .. }
            | Expr::DateSetUtcFullYear { .. }
            | Expr::DateSetUtcHours { .. }
            | Expr::DateSetUtcMilliseconds { .. }
            | Expr::DateSetUtcMinutes { .. }
            | Expr::DateSetUtcMonth { .. }
            | Expr::DateSetUtcSeconds { .. }
            | Expr::DateToDateString { .. }
            | Expr::DateToISOString { .. }
            | Expr::DateToJSON { .. }
            | Expr::DateToLocaleDateString { .. }
            | Expr::DateToLocaleString { .. }
            | Expr::DateToLocaleTimeString { .. }
            | Expr::DateToTimeString { .. }
            | Expr::DateToUTCString { .. }
            | Expr::MapDelete { .. }
            | Expr::MapGet { .. }
            | Expr::MapHas { .. }
            | Expr::MapSet { .. }
            | Expr::SetAdd { .. }
            | Expr::SetDelete { .. }
            | Expr::SetHas { .. } => {
                unreachable!(
                    "internal compiler error: expr_rest: a folded call (perry_hir::folded_call)"
                )
            }
            Expr::ArrayPushSpread { .. }
            | Expr::ArrayPop { .. }
            | Expr::ArrayReverseValue { .. }
            | Expr::ArrayCopyWithinValue { .. }
            | Expr::ArrayLikeMethod { .. }
            | Expr::MapNew
            | Expr::SetNew
            | Expr::MapNewFromArray { .. }
            | Expr::SetNewFromArray { .. }
            | Expr::MapEntries { .. }
            | Expr::MapKeys { .. }
            | Expr::MapValues { .. }
            | Expr::SetValues { .. }
            | Expr::ObjectFromEntries { .. }
            | Expr::ObjectValues { .. }
            | Expr::ObjectEntries { .. }
            | Expr::ObjectGroupBy { .. }
            | Expr::MapGroupBy { .. }
            | Expr::ArrayFrom { .. }
            | Expr::IteratorToArray { .. }
            | Expr::ForOfToArray { .. }
            | Expr::ForAwaitToArray { .. }
            | Expr::ArrayFromArrayLikeHoley { .. }
            | Expr::ArrayFromMapped { .. }
            | Expr::IteratorFrom { .. }
            | Expr::GetIterator { .. }
            | Expr::GetAsyncIterator { .. }
            | Expr::ObjectCoerce { .. } => self.expr_rest_collections(fx, e),
            Expr::ProxyNew { .. }
            | Expr::ProxyGet { .. }
            | Expr::ProxySet { .. }
            | Expr::ProxyHas { .. }
            | Expr::ProxyDelete { .. }
            | Expr::ProxyApply { .. }
            | Expr::ProxyConstruct { .. }
            | Expr::ProxyRevocable { .. }
            | Expr::ReflectGet { .. }
            | Expr::ReflectSet { .. }
            | Expr::ReflectDelete { .. }
            | Expr::ReflectApply { .. }
            | Expr::ReflectConstruct { .. }
            | Expr::DynamicImport { .. }
            | Expr::Undefined
            | Expr::Null
            | Expr::Bool { .. }
            | Expr::Number { .. }
            | Expr::Integer { .. }
            | Expr::BigInt { .. }
            | Expr::String { .. }
            | Expr::WtfString { .. }
            | Expr::I18nString { .. }
            | Expr::LocalGet { .. }
            | Expr::LocalSet { .. }
            | Expr::ScopedTemp { .. }
            | Expr::GlobalGet { .. }
            | Expr::GlobalSet { .. }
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
            | Expr::SuperCallSpread { .. }
            | Expr::FuncRef { .. }
            | Expr::ExternFuncRef { .. }
            | Expr::PropertyGet { .. }
            | Expr::PropertySet { .. }
            | Expr::PropertyUpdate { .. }
            | Expr::BufferLength { .. }
            | Expr::Uint8ArrayLength { .. }
            | Expr::BufferIndexGet { .. }
            | Expr::Uint8ArrayGet { .. }
            | Expr::IndexGet { .. }
            | Expr::RegionOut { .. }
            | Expr::BufferIndexSet { .. }
            | Expr::Uint8ArraySet { .. }
            | Expr::IndexSet { .. }
            | Expr::IndexUpdate { .. }
            | Expr::Object { .. }
            | Expr::ObjectSpread { .. }
            | Expr::ObjectAssign { .. }
            | Expr::LiteralChunks { .. }
            | Expr::LiteralChunkObject
            | Expr::LiteralSlotInit { .. }
            | Expr::Array { .. }
            | Expr::ArraySpread { .. }
            | Expr::Conditional { .. }
            | Expr::TypeOf { .. }
            | Expr::Void { .. }
            | Expr::InstanceOf { .. }
            | Expr::In { .. }
            | Expr::Await { .. }
            | Expr::Yield { .. }
            | Expr::New { .. }
            | Expr::NewDynamic { .. }
            | Expr::NewDynamicSpread { .. }
            | Expr::NewTarget
            | Expr::ClassRef { .. }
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
            | Expr::SuperCall { .. }
            | Expr::SuperMethodCall { .. }
            | Expr::SuperMethodCallSpread { .. }
            | Expr::SuperPropertyGet { .. }
            | Expr::SuperPropertySet { .. }
            | Expr::ModuleTopThis
            | Expr::Sequence { .. }
            | Expr::Delete { .. }
            | Expr::Closure { .. }
            | Expr::ObjectRest { .. }
            | Expr::PutValueSet { .. } => self.expr_rest_reflection(fx, e),
        }
    }
}

/// Rule STRING-CALL on (`PERRY_FACTS_STRING_CALL=0` turns it off: sabotage).
fn string_call_exact() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_STRING_CALL").as_deref() != Ok("0"))
}
