//! A call through a builtin function value that names its native
//! (`Native::Member`): on a receiver of the member's family it runs the
//! model a call of the member by name on that receiver runs
//! (`builtins::own_method`, `builtins::prim_method`); on any other receiver,
//! or with none, it is the call of an unknown function value it was before.

use crate::builtins;
use crate::builtins::Family;
use crate::model::*;
use crate::solve::Tokens;

impl Model {
    /// A callee that runs per (call, receiver) where a method lookup bound
    /// the call (`BuiltinCallee`), not through `this_to` / `call_args`: a
    /// builtin namespace value, a named native.
    pub(super) fn per_receiver_callee(&self, t: Tok) -> bool {
        matches!(
            self.toks[t as usize],
            TokKind::Builtin(_)
                | TokKind::BuiltinFn(
                    Native::Member { .. }
                        | Native::StackGetter(_)
                        | Native::StackFrameMethod(_)
                        | Native::OnceWrapper(_)
                        | Native::Family(_)
                )
        )
    }

    /// `call` into named native `t` with receiver `this_tok` (else the
    /// call's own `this`). `false`: not a named native, or a receiver its
    /// model does not cover: the caller runs the unknown callee's arm.
    pub(super) fn native_call(&mut self, call: CallId, t: Tok, this_tok: Option<Tok>) -> bool {
        match self.toks[t as usize] {
            TokKind::BuiltinFn(Native::StackGetter(_)) => {
                if self.bind_done.insert((call, t, this_tok.unwrap_or(NO_CTX))) {
                    self.with_native(call, |m, c| builtins::stack_get(m, c, this_tok));
                }
                return true;
            }
            TokKind::BuiltinFn(Native::StackFrameMethod(i)) => {
                builtins::stack_frame_result(self, call, i);
                return true;
            }
            // Rule EE-ONCE: once per call, whatever the receiver.
            TokKind::BuiltinFn(Native::OnceWrapper(i)) => {
                if self.bind_done.insert((call, t, u32::MAX - 11)) {
                    self.with_native(call, |m, c| builtins::once_wrapper_call(m, c, i));
                }
                return true;
            }
            _ => {}
        }
        let TokKind::BuiltinFn(Native::Member { identity, .. }) = self.toks[t as usize] else {
            return false;
        };
        // `node:module.Module.prototype.require` on any receiver
        // (`builtins::module_instance_require`).
        if identity == builtins::MODULE_INSTANCE_REQUIRE {
            if self.bind_done.insert((call, t, this_tok.unwrap_or(NO_CTX))) {
                self.diagnostic_callee(call, t);
                let recv = self.node_l("module-require-this");
                match (this_tok, &self.calls[call as usize].this) {
                    (Some(r), _) | (None, &ThisArg::Tok(r)) => self.add_tok(recv, r),
                    (None, &ThisArg::Node(n)) => self.edge(n, recv),
                    (None, ThisArg::Undef) => {}
                }
                self.with_native(call, |m, c| builtins::module_instance_require(m, c, recv));
            }
            return true;
        }
        // `%AsyncFunction%` and the other kinds' constructors, whatever
        // `this`: dynamic code, as a call of `Function`.
        if builtins::dynamic_function_ctor(self, t) {
            if self.bind_done.insert((call, t, u32::MAX - 7)) {
                self.diagnostic_callee(call, t);
                self.with_native(call, |m, call| {
                    builtins::function_ctor_call(m, call, false);
                    // The runtime's own constructors of these kinds make no
                    // function yet: their call returns `undefined`.
                    let ret = m.calls[call as usize].ret;
                    m.add_prim(ret, prim::UNDEF);
                });
            }
            return true;
        }
        // The Worker global's own native (`builtins::worker_global_call`),
        // whatever `this`.
        if let Some(n) = identity.strip_prefix(builtins::WORKER_GLOBAL_PREFIX) {
            if self.bind_done.insert((call, t, u32::MAX - 7)) {
                self.diagnostic_callee(call, t);
                self.with_native(call, |m, call| builtins::worker_global_call(m, n, call));
            }
            return true;
        }
        // A generator's protocol member or a CreateAsyncFromSyncIterator
        // wrapper's own closure, read as a value and called (the `for
        // await` close: GetMethod(iterator, "return"), then
        // Call(return, iterator)): the wrapper's closure steps the wrapper
        // that holds it, whatever `this`; a generator member runs on each
        // receiver (`builtins::protocol_native_call`). A ⊤ receiver is
        // unknown code's object: the unknown callee's arm.
        if builtins::is_protocol_native(identity) {
            let TokKind::BuiltinFn(Native::Member { holder, .. }) = self.toks[t as usize] else {
                unreachable!("a protocol native is a member native")
            };
            let r = match (holder, this_tok, &self.calls[call as usize].this) {
                (Some(_), _, _) => None,
                (None, Some(r), _) | (None, None, &ThisArg::Tok(r)) => Some(r),
                (None, None, &ThisArg::Node(n)) => {
                    if self.bind_done.insert((call, t, u32::MAX - 5)) {
                        self.cons(n, Cons::NativeThis { call, f: t });
                    }
                    return true;
                }
                (None, None, ThisArg::Undef) => None,
            };
            if r == Some(TOP) {
                return false;
            }
            let key = match (holder, r) {
                (Some(_), _) => u32::MAX - 7,
                (None, Some(r)) => r,
                (None, None) => u32::MAX - 8,
            };
            if self.bind_done.insert((call, t, key)) {
                self.diagnostic_callee(call, t);
                self.with_native(call, |m, call| {
                    builtins::protocol_native_call(m, identity, holder, r, call)
                });
            }
            return true;
        }
        // `module.registerHooks(hooks)`: from then on each dynamic
        // `import()` hands its specifier to the hooks' `resolve`, and the
        // URL it returns, any string, is the specifier the no-match
        // fallback resolves (`js_module_dynamic_import_apply_hooks`). The
        // call itself stays the unknown callee's arm below.
        if identity == "node:module.registerHooks" {
            let n = self.import_hook_url;
            self.add_prim(n, prim::STR);
        }
        // `module.syncBuiltinESMExports()`: every module namespace takes
        // what the module's `default` export holds. It reads no argument and
        // returns undefined; a getter it reads may throw.
        if identity == builtins::SYNC_BUILTIN_ESM_EXPORTS {
            if self.bind_done.insert((call, t, u32::MAX - 7)) {
                self.diagnostic_callee(call, t);
                self.with_native(call, |m, c| {
                    builtins::esm_sync_may_run(m);
                    let (ret, region) = (m.calls[c as usize].ret, m.calls[c as usize].region);
                    m.add_prim(ret, prim::UNDEF);
                    m.raise_top(
                        region,
                        ret,
                        "a getter of a builtin module's exports may throw",
                        None,
                    );
                });
            }
            return true;
        }
        // BUFCALL: a static of the realm's `Buffer` constructor called as a
        // value (`Buffer.allocUnsafe(n)` on a global reference, `const B =
        // Buffer; B.alloc(n)`): the model of the HIR's by-name fold. No
        // static reads `this`: the receiver is handed to no one.
        if let Some(s) = builtins::BufferStatic::of_identity(identity) {
            if self.bind_done.insert((call, t, u32::MAX - 7)) {
                self.diagnostic_callee(call, t);
                self.with_native(call, |m, call| builtins::buffer_static_call(m, s, call));
            }
            return true;
        }
        // A module member whose effects the runtime declares at the body
        // its dispatch arm calls: the declaration runs, whatever `this`.
        if let Some(e) = builtins::declared_member(identity) {
            if self.bind_done.insert((call, t, u32::MAX - 7)) {
                self.diagnostic_callee(call, t);
                self.with_native(call, |m, call| builtins::run_member(m, e, t, call));
            }
            return true;
        }
        // A static of a realm constructor whose effects the runtime
        // declares without naming `this` (`AbortSignal.any`,
        // `Error.prepareStackTrace`): the declaration is what its body does,
        // so it runs, whatever `this`, before the namespace's model, which
        // knows no more of a declared static than its name.
        if let Some(e) = builtins::declared_static(identity) {
            if self.bind_done.insert((call, t, u32::MAX - 7)) {
                self.diagnostic_callee(call, t);
                self.with_native(call, |m, call| builtins::run_function(m, e, call));
            }
            return true;
        }
        if builtins::declared_member_receiver(identity)
            || builtins::declared_static_receiver(identity)
        {
            return self.declared_proto_call(call, t, identity, this_tok);
        }
        if builtins::native_namespace_call(self, t, call, this_tok) {
            return true;
        }
        // A prototype getter whose effects the runtime declares without
        // naming `this` (`Response.prototype.body.<get>`, called on the
        // receiver of the HIR's folded read `res.body`): the declaration
        // runs, whatever the receiver.
        if let Some(e) = builtins::declared_proto_getter(identity) {
            if self.bind_done.insert((call, t, u32::MAX - 7)) {
                self.diagnostic_callee(call, t);
                self.with_native(call, |m, call| builtins::run_function(m, e, call));
            }
            return true;
        }

        // Rule R-GETTER-VALUE: a getter of the realm called as a value runs
        // per receiver token (`builtins::native_getter_call`).
        if let Some(key) = builtins::value_getter_key(identity) {
            let r = match (this_tok, &self.calls[call as usize].this) {
                (Some(r), _) | (None, &ThisArg::Tok(r)) => r,
                (None, &ThisArg::Node(n)) => {
                    if self.bind_done.insert((call, t, u32::MAX - 5)) {
                        self.cons(n, Cons::NativeThis { call, f: t });
                    }
                    return true;
                }
                (None, ThisArg::Undef) => return self.native_no_object_this(call, t, identity),
            };
            // A ⊤ receiver is unknown code's object: the unknown callee's arm.
            if r == TOP {
                return false;
            }
            if self.bind_done.insert((call, t, r)) {
                self.diagnostic_callee(call, t);
                self.with_native(call, |m, call| {
                    builtins::native_getter_call(m, identity, key, Some(r), call)
                });
            }
            return true;
        }
        // The realm's own accessors run per receiver token
        // (`builtins::realm_accessor_call`).
        if builtins::is_realm_accessor(identity) {
            let r = match (this_tok, &self.calls[call as usize].this) {
                (Some(r), _) | (None, &ThisArg::Tok(r)) => r,
                (None, &ThisArg::Node(n)) => {
                    if self.bind_done.insert((call, t, u32::MAX - 5)) {
                        self.cons(n, Cons::NativeThis { call, f: t });
                    }
                    return true;
                }
                (None, ThisArg::Undef) => return self.native_no_object_this(call, t, identity),
            };
            // Rule FB-ONE-RUN (`Model::fb_one_run`): no step branches on
            // the receiver, so the receivers of (call, accessor) are one
            // class: one run, its `this` node fed by each.
            if self.fb_one_run {
                let n = match self.fb_class_recv.get(&(call, t, 0)) {
                    Some(&n) => n,
                    None => {
                        self.diagnostic_callee(call, t);
                        let n = self
                            .with_b(|m| builtins::realm_accessor_run(m, call, true, None))
                            .expect("a run with a receiver has a this node");
                        self.fb_class_recv.insert((call, t, 0), n);
                        n
                    }
                };
                self.with_b(|m| builtins::realm_accessor_recv(m, n, r, call));
                return true;
            }
            if self.bind_done.insert((call, t, r)) {
                self.diagnostic_callee(call, t);
                self.with_b(|m| builtins::realm_accessor_call(m, Some(r), call));
            }
            return true;
        }

        // No family model: a prototype method whose effects the runtime
        // declares without naming `this` runs its declaration, whatever the
        // receiver (`Performance.prototype.toJSON` as JSON's protocol call).
        let Some((fam, what, name)) = builtins::native_model(self, t) else {
            if this_tok.is_none() && matches!(self.calls[call as usize].this, ThisArg::Undef) {
                return self.native_no_object_this(call, t, identity);
            }
            return self.declared_proto_call(call, t, identity, this_tok);
        };
        let key = self.atom(&name.replace("@@", builtins::WK_PREFIX));
        let r = match (this_tok, &self.calls[call as usize].this) {
            (Some(r), _) | (None, &ThisArg::Tok(r)) => r,
            (None, &ThisArg::Node(n)) => {
                // Each value of the receiver node runs on its own.
                if self.bind_done.insert((call, t, u32::MAX - 5)) {
                    self.cons(n, Cons::NativeThis { call, f: t });
                }
                return true;
            }
            (None, ThisArg::Undef) => return self.native_no_object_this(call, t, identity),
        };
        if !builtins::native_receiver(self, fam, what, r) {
            if fam == Family::Str {
                return self.string_this(call, t, r, key);
            }
            if fam == Family::Iterator && r != TOP && builtins::is_iterator_helper_or_self(name) {
                if self.bind_done.insert((call, t, r)) {
                    self.diagnostic_callee(call, t);
                    self.with_native(call, |m, call| {
                        builtins::iterator_helper_call(m, r, name, call);
                    });
                }
                return true;
            }
            if fam == Family::Function && builtins::never_callable(self, r) {
                return self.function_this_not_callable(call, t, r, key);
            }
            if matches!(self.toks[r as usize], TokKind::Proxy(_))
                && Self::proxy_this_model(fam, name)
            {
                if self.bind_done.insert((call, t, r)) {
                    self.diagnostic_callee(call, t);
                    self.with_native(call, |m, call| {
                        builtins::native_prototype_call(m, fam, r, key, call)
                    });
                }
                return true;
            }
            if builtins::no_this_value(self, fam, what, r) {
                return self.this_value_throws(call, t, r);
            }
            if let Some(p) = builtins::primitive_this_prim(fam, r) {
                if self.bind_done.insert((call, t, r)) {
                    self.diagnostic_callee(call, t);
                    self.with_native(call, |m, call| {
                        builtins::converted_method(m, p, Key::Named(key), call)
                    });
                }
                return true;
            }
            return self.declared_proto_call(call, t, identity, Some(r));
        }
        if self.bind_done.insert((call, t, r)) {
            self.diagnostic_callee(call, t);
            self.with_native(call, |m, call| {
                builtins::native_prototype_call(m, fam, r, key, call)
            });
        }
        true
    }

    /// Named native `t` (realm identity `identity`) called with `this`
    /// undefined or null, however the call says so: no receiver operand
    /// (`const f = o.m; f()`), or a receiver node that holds the value
    /// (`f.call(undefined)`, `f.apply(null)`, `f.bind(x)()`: `native_this`).
    /// Strict code gets the value as it is (10.2.1.2 is for ordinary
    /// functions only), so the member's own first step decides:
    /// `method_undefined_this` where it is known, the member's declaration
    /// with an empty receiver slot otherwise, and for a getter the steps of a
    /// getter on no receiver. `false`: neither, the unknown callee's arm.
    ///
    /// A getter, and a member without a family model, take a primitive
    /// `this` here too: no arm names what a primitive's slot gives.
    fn native_no_object_this(&mut self, call: CallId, t: Tok, identity: &'static str) -> bool {
        if let Some(key) = builtins::value_getter_key(identity) {
            if self.bind_done.insert((call, t, u32::MAX - 8)) {
                self.diagnostic_callee(call, t);
                self.with_native(call, |m, call| {
                    builtins::native_getter_call(m, identity, key, None, call)
                });
            }
            return true;
        }
        if builtins::is_realm_accessor(identity) {
            if self.bind_done.insert((call, t, u32::MAX - 8)) {
                self.diagnostic_callee(call, t);
                self.with_b(|m| builtins::realm_accessor_call(m, None, call));
            }
            return true;
        }
        let model = builtins::native_model(self, t);
        if let Some((fam, what, name)) = model
            && what.is_none()
            && matches!(
                fam,
                Family::Object
                    | Family::Array
                    | Family::Function
                    | Family::Str
                    | Family::Num
                    | Family::Bool
                    | Family::Sym
                    | Family::BigInt
            )
        {
            return self.method_undefined_this(call, t, fam, name);
        }
        if brand_checked_method(identity) {
            return self.method_undefined_this(call, t, Family::Opaque, "");
        }
        if builtins::declared_proto_method(identity).is_some() {
            return self.declared_proto_call(call, t, identity, None);
        }
        if let Some(e) = builtins::declared_receiver_method(identity) {
            if self.bind_done.insert((call, t, u32::MAX - 8)) {
                self.diagnostic_callee(call, t);
                self.with_native(call, |m, call| builtins::run_function(m, e, call));
            }
            return true;
        }
        // A RegExp or collection member, `Error.prototype.toString`, and
        // `%TypedArray%.from` / `.of` (step 2: IsConstructor(this)) throw.
        if model.is_some_and(|(fam, what, name)| builtins::primitive_this_throws(fam, what, name))
            || builtins::constructs_this(self, t)
        {
            self.diagnostic_callee(call, t);
            return true;
        }
        false
    }

    /// A method of `Object.prototype`, `Array.prototype` or a primitive's
    /// prototype called with `this` undefined (a value read off an object
    /// and called bare): `Object.prototype.toString` returns
    /// `"[object Undefined]"` (ECMA-262 20.1.3.6 step 1); every other one
    /// starts with `ToObject(this)` (`valueOf` 20.1.3.7, the Annex B methods
    /// B.2.2, each `Array.prototype` method 23.1.3), `Invoke(this,
    /// "toString")` (`toLocaleString` 20.1.3.5, `GetV`'s ToObject),
    /// `RequireObjectCoercible(this)` or `thisStringValue` (22.1.3) or
    /// `thisNumberValue` / `thisBooleanValue` / `thisSymbolValue` /
    /// `thisBigIntValue` (21.1.3, 20.3.3, 20.4.3, 21.2.3): a TypeError before
    /// any argument is used. `Function.prototype`'s `call`, `apply`, `bind`
    /// and `toString` throw a TypeError first too (IsCallable(this) is false:
    /// 20.2.3.3 step 2, 20.2.3.1 step 2, 20.2.3.2 step 2, 20.2.3.5 step 3);
    /// its `@@hasInstance` is OrdinaryHasInstance, false for a non-callable
    /// `this` (20.2.3.6, 7.3.21 step 1). No argument reaches other code. (The three
    /// receiver-independent `Object.prototype` methods are `ObjectProtoOwn`;
    /// a method whose effects the runtime declares ran as `declared_member`.)
    fn method_undefined_this(&mut self, call: CallId, t: Tok, fam: Family, name: &str) -> bool {
        if self.bind_done.insert((call, t, u32::MAX - 8)) {
            self.diagnostic_callee(call, t);
            if fam == Family::Object && name == "toString" {
                let ret = self.calls[call as usize].ret;
                self.add_prim(ret, prim::STR);
            }
            if fam == Family::Function && name == "@@hasInstance" {
                let ret = self.calls[call as usize].ret;
                self.add_prim(ret, prim::BOOL);
            }
        }
        true
    }

    /// A prototype method called on a receiver its family model does not
    /// cover (`Performance.prototype.now` on `performance`, a host object
    /// with no family), when the runtime declares what a call does without
    /// naming `this`: the declaration runs, whatever the receiver (one of
    /// another brand throws before any of it: the declaration is a
    /// superset). `false`: no such declaration, the unknown callee's arm.
    ///
    /// A declaration that names `this` (`EventTarget.prototype.addEventListener`
    /// keeps its listener in an internal slot of the receiver) runs per
    /// receiver token `this_tok` (else the call's own `this`; each value of
    /// a receiver node on its own, `Cons::NativeThis`). A ⊤ receiver is
    /// unknown code's object: the unknown callee's arm. With `this`
    /// undefined (`native_no_object_this`) the receiver slot holds nothing (a
    /// receiver of another brand throws a realm TypeError before any of it: a
    /// superset).
    pub(crate) fn declared_proto_call(
        &mut self,
        call: CallId,
        t: Tok,
        identity: &'static str,
        this_tok: Option<Tok>,
    ) -> bool {
        if let Some(e) = builtins::declared_proto_method(identity) {
            if self.bind_done.insert((call, t, u32::MAX - 7)) {
                self.diagnostic_callee(call, t);
                self.with_native(call, |m, call| builtins::run_function(m, e, call));
            }
            return true;
        }
        let Some(e) = builtins::declared_receiver_method(identity) else {
            return false;
        };
        let r = match (this_tok, &self.calls[call as usize].this) {
            (Some(r), _) | (None, &ThisArg::Tok(r)) => r,
            (None, &ThisArg::Node(n)) => {
                if self.bind_done.insert((call, t, u32::MAX - 5)) {
                    self.cons(n, Cons::NativeThis { call, f: t });
                }
                return true;
            }
            (None, ThisArg::Undef) => return self.native_no_object_this(call, t, identity),
        };
        if r == TOP {
            return false;
        }
        // Rule EE-BORN: a realm-born emitter runs the C5 contract, not the
        // declared steps on a program `_events` map (`builtins::ee_born_member`).
        let born = builtins::ee_born_member(self, identity, r);
        if self.bind_done.insert((call, t, r)) {
            self.diagnostic_callee(call, t);
            self.with_native(call, |m, call| match born {
                Some(name) => builtins::ee_born_call(m, e, name, r, call),
                // A module function that names `this` (`node:events.init`)
                // runs per receiver: its stores on `this` are that
                // receiver's (rule EE-STORE pairs the map it makes).
                None if builtins::declared_static_receiver(identity) => {
                    builtins::run_receiver(m, e, r, call)
                }
                None => builtins::run_native(m, e, r, call),
            });
        }
        true
    }

    /// A `Number`, `Boolean`, `Symbol` or `BigInt` prototype method called
    /// with a receiver `r` that is no wrapper of any kind
    /// (`builtins::no_this_value`): each starts with `thisNumberValue(this)`
    /// / `thisBooleanValue` / `thisSymbolValue` / `thisBigIntValue` (ECMA-262
    /// 21.1.3, 20.3.3, 20.4.3, 21.2.3), which reads an internal slot `r`
    /// lacks and throws a TypeError before any argument is used: `r` reaches
    /// no code. So does a `%TypedArray%.prototype` method called with a
    /// receiver that is no typed array (ValidateTypedArray, 23.2.4.4).
    /// So does a `Map`, `Set`, `WeakMap` or `WeakSet` prototype method
    /// called with a receiver that has no slot of its kind (rule COLLTHIS,
    /// RequireInternalSlot: `builtins::no_this_value`).
    fn this_value_throws(&mut self, call: CallId, t: Tok, r: Tok) -> bool {
        // FB-RECV: nothing here depends on the receiver.
        let r = if self.fb_recv { FB_RECV } else { r };
        if self.bind_done.insert((call, t, r)) {
            self.diagnostic_callee(call, t);
        }
        true
    }

    /// A `Function.prototype` method called with a receiver `r` that is no
    /// function (`builtins::never_callable`), the method a value: an object
    /// field holding `Function.prototype.call` called as the object's
    /// method, `Function.prototype.call.call(o)`. `call`, `apply`, `bind`
    /// and `toString` throw a TypeError before they read `this` or an
    /// argument (ECMA-262 20.2.3.3 step 2, 20.2.3.1 step 2, 20.2.3.2 step 2,
    /// 20.2.3.5 step 3); `@@hasInstance` is OrdinaryHasInstance, false for a
    /// non-callable `this` (20.2.3.6, 7.3.21 step 1): the member's model.
    /// Nothing reaches unknown code.
    fn function_this_not_callable(&mut self, call: CallId, t: Tok, r: Tok, key: Atom) -> bool {
        // FB-RECV: only `@@hasInstance` reads the receiver.
        let wk = self.atoms[key as usize].starts_with(builtins::WK_PREFIX);
        let k = if self.fb_recv && !wk { FB_RECV } else { r };
        if self.bind_done.insert((call, t, k)) {
            self.diagnostic_callee(call, t);
            if self.atoms[key as usize].starts_with(builtins::WK_PREFIX) {
                self.with_b(|m| builtins::native_prototype_call(m, Family::Function, r, key, call));
            }
        }
        true
    }

    /// A native (family `fam`, member `name`) whose model holds for a Proxy
    /// `this` (`function_method`), so the receiver rules hand it the Proxy
    /// (`native_call`; `Cons::NativeThis` in `proxy_apply`). Only these
    /// `Function.prototype` methods: `toString` tests IsCallable only, fixed at
    /// ProxyCreate from the target (ECMA-262 20.2.3.5 steps 2-4, 10.5.15
    /// step 7): a String, else the realm's TypeError; no trap runs (the
    /// runtime's `function_prototype_to_string_thunk`: `proxy_wraps_callable`).
    /// `call` and `apply` are Call(func, thisArg, args) after IsCallable
    /// (20.2.3.3, 20.2.3.1): the Proxy's [[Call]] (`call_tok`, rule PXAPPLY:
    /// the apply trap or the forward once the target is callable), else the
    /// TypeError. `@@hasInstance` is OrdinaryHasInstance (20.2.3.6, 7.3.22):
    /// false on a non-callable `this`, else the Proxy's [[Get]] of
    /// `prototype` (its `get` trap) and the walk of the argument's chain.
    /// Not `bind` (BoundFunctionCreate's [[GetPrototypeOf]], HasOwnProperty
    /// and Get of `length`/`name` run the traps: no model yet).
    pub(super) fn proxy_this_model(fam: Family, name: &str) -> bool {
        fam == Family::Function && matches!(name, "call" | "apply" | "toString" | "@@hasInstance")
    }

    /// A `String.prototype` method called with a receiver `r` of another
    /// kind (`String.prototype.replace.call(o, ...)`): the method starts with
    /// `ToString(RequireObjectCoercible(this))` (ES 22.1.3), which runs `r`'s
    /// own ToPrimitive and nothing else on it; the rest is the method on that
    /// string. `r` is not handed to unknown code. (`toString` and `valueOf`
    /// throw on such an `r` instead: the model is a superset of that.)
    /// An unknown `r` (⊤) is no exception: its ToPrimitive is its own code,
    /// which receives nothing but `r` and may throw anything (an operation
    /// on ⊤); the arguments still go only where the method sends them, and
    /// the result is the string method's.
    fn string_this(&mut self, call: CallId, t: Tok, r: Tok, key: Atom) -> bool {
        // FB-RECV: ToString(this) is the same for every String method: it
        // runs once per (call, receiver); the method's body once per
        // (call, method), as F3 has it. Each receiver that reaches the call
        // is still converted; no fact of the precise solve changes.
        if self.fb_recv && r != TOP {
            if self.bind_done.insert((call, FB_RECV, r)) {
                let why = self.reason("ToString(this) of a String.prototype method");
                self.implicit(r, why, Protocol::ToPrimitive, self.thrown);
            }
            if self.bind_done.insert((call, t, u32::MAX - 9)) {
                self.diagnostic_callee(call, t);
                self.with_native(call, |m, call| {
                    builtins::converted_method(m, prim::STR, Key::Named(key), call)
                });
            }
            return true;
        }
        if self.bind_done.insert((call, t, r)) {
            self.diagnostic_callee(call, t);
            if r == TOP {
                let c = &self.calls[call as usize];
                let (region, ret) = (c.region, c.ret);
                self.raise_top(
                    region,
                    ret,
                    "unknown code may throw in the region (an operation on ⊤)",
                    Some(crate::family_reach::TopBound::Propagated),
                );
            }
            let why = self.reason("ToString(this) of a String.prototype method");
            self.implicit(r, why, Protocol::ToPrimitive, self.thrown);
            // F3: what the method does with ToString(this) is a string,
            // whichever receiver it came from: its body runs once per
            // (call, function), not once per receiver token.
            if self.bind_done.insert((call, t, u32::MAX - 9)) {
                self.with_native(call, |m, call| {
                    builtins::converted_method(m, prim::STR, Key::Named(key), call)
                });
            }
        }
        true
    }

    /// `Cons::ProtoKey` for receiver `t` (`E.prototype.key`): builtin
    /// namespace `F` reads its intrinsic prototype, whose own method `key`
    /// is final (DEC 250: a store there is refused), so the read is that
    /// native (`builtins::proto_own_native`); any other value, or a key
    /// the prototype does not hold as a final method, is the two reads.
    pub(super) fn proto_key(&mut self, t: Tok, key: Atom, dst: NodeId) {
        if let TokKind::Builtin(ns) = self.toks[t as usize] {
            if let Some(n) = builtins::proto_own_native(self, ns, key, dst) {
                let f = self.tok(TokKind::BuiltinFn(n));
                self.add_tok(dst, f);
                return;
            }
        }
        let r = self.proto_key_relay(key, dst);
        let pa = self.atom("prototype");
        self.load_from(t, t, Key::Named(pa), r);
    }

    /// The prototypes node of `Cons::ProtoKey` into `dst`: it loads `key`
    /// into `dst` (one per `dst`, in `dst`'s frame).
    pub(super) fn proto_key_relay(&mut self, key: Atom, dst: NodeId) -> NodeId {
        if let Some(&r) = self.proto_key_relays.get(&dst) {
            return r;
        }
        let r = self.node_l("protokey-protos");
        self.nodes[r as usize].frame = self.nodes[dst as usize].frame;
        self.nodes[r as usize].obs = self.nodes[dst as usize].obs;
        self.proto_key_relays.insert(dst, r);
        self.cons(
            r,
            Cons::Load {
                key: Key::Named(key),
                dst,
                region: self.read_region(),
            },
        );
        r
    }

    /// `Cons::NativeThis`: the receiver values of `call` into named native
    /// `f`. A primitive of the member's family runs the primitive's method;
    /// `undefined` / `null` do what the member does with no receiver
    /// (`native_no_object_this`: `Object.prototype.toString` and
    /// `Function.prototype[@@hasInstance]` return, 20.1.3.6 steps 1-2 and
    /// 20.2.3.6; most others throw).
    ///
    /// Another primitive on a primitive family's method runs no program
    /// code: a `String.prototype` method starts with `ToString(this)` (ES
    /// 22.1.3), which for a number, boolean or bigint is the realm's own
    /// conversion, so the method runs on a string (`string_this` minus the
    /// ToPrimitive; `toString` / `valueOf` throw instead: a superset); on a
    /// symbol it throws. A `Number`, `Boolean`, `Symbol` or `BigInt` method
    /// starts with `thisNumberValue(this)` (and the like), which throws on a
    /// foreign primitive: no callee, nothing escapes. So does each `RegExp`,
    /// `Map`, `Set`, `WeakMap` and `WeakSet` member, and `Error.prototype.toString`
    /// (rules PRIMBRAND, ERRSTR-PRIM, `builtins::primitive_this_throws`). On any other family's
    /// method (generic `ToObject(this)`) the primitive is an unknown
    /// callee's call.
    pub(super) fn native_this(&mut self, call: CallId, f: Tok, toks: Tokens<'_>, prim: u16) {
        // Rule R-FAM: each member of a family summary on these receivers.
        if let TokKind::BuiltinFn(Native::Family(_)) = self.toks[f as usize] {
            for m in builtins::family_member_toks(self, f) {
                self.native_this(call, m, toks, prim);
            }
            return;
        }
        if prim != 0
            && matches!(
                self.toks[f as usize],
                TokKind::BuiltinFn(Native::StackGetter(_) | Native::StackFrameMethod(_))
            )
        {
            self.call_tok(call, f, None);
        }
        for &r in toks {
            self.call_tok(call, f, Some(r));
        }
        if let TokKind::Builtin(BuiltinNs::ObjectProtoMethod) = self.toks[f as usize] {
            if prim != 0 {
                self.with_b(|m| builtins::object_proto_method_prims(m, prim, call));
            }
            return;
        }
        let TokKind::BuiltinFn(Native::Member { identity, holder }) = self.toks[f as usize] else {
            return;
        };
        // A generator's protocol member on a primitive `this`
        // (`next.call(undefined)`, `.call(null)`, `.call(1)`): no generator,
        // the brand check fails (`builtins::protocol_call_undefined_this`).
        // A wrapper's closure steps its holder whatever `this` (`call_tok`).
        if prim != 0 && holder.is_none() && builtins::is_protocol_identity(identity) {
            if self.bind_done.insert((call, f, u32::MAX - 8)) {
                self.diagnostic_callee(call, f);
                self.with_native(call, |m, call| {
                    builtins::protocol_call_undefined_this(m, identity, call)
                });
            }
            return;
        }
        let model = builtins::native_model(self, f);
        let nullish = match model {
            Some(_) => prim & (prim::UNDEF | prim::NULL),
            None => prim,
        };
        if nullish != 0
            && !self.native_no_object_this(call, f, identity)
            && self.bind_done.insert((call, f, u32::MAX - 2))
        {
            self.unknown_callee_args(call, f, false);
        }
        let Some((fam, what, name)) = model else {
            return;
        };
        let key = self.atom(&name.replace("@@", builtins::WK_PREFIX));
        let own = prim & builtins::native_prims(fam);
        if own != 0 {
            self.with_native(call, |m, call| {
                builtins::prim_method(m, own, Key::Named(key), call)
            });
        }
        let foreign = prim & !own & !(prim::UNDEF | prim::NULL);
        if foreign == 0 {
            return;
        }
        if fam == Family::Object {
            // `Object.prototype`'s Annex B accessor methods (B.2.2.2-5) with
            // a primitive `this`, the method a value (`o.m =
            // Object.prototype.__lookupGetter__`, then `o.m.call(1, k)`): the
            // native that runs is the one the name finds on the primitive's
            // chain (no primitive prototype has an own member of these
            // names), so the call is the primitive's call by name.
            // `__defineGetter__` / `__defineSetter__` call no argument and
            // keep none: the runtime (`object_ops/accessors.rs`
            // `define_accessor_annexb`) throws a TypeError for a non-callable
            // function, then `js_object_define_property` throws on a
            // non-object `this` (`define_property.rs:161`); ECMA-262 defines
            // on the discarded wrapper (7.1.18). `__lookupGetter__` /
            // `__lookupSetter__` walk the primitive's chain
            // (`accessors.rs` `lookup_accessor_annexb`, B.2.2.4/5):
            // `annexb_lookup_prim`.
            let n: &str = &*name;
            if matches!(
                n,
                "__defineGetter__" | "__defineSetter__" | "__lookupGetter__" | "__lookupSetter__"
            ) {
                let setter = n == "__lookupSetter__";
                let lookup = n.starts_with("__lookup");
                let mut b = foreign;
                while b != 0 {
                    let k = b & b.wrapping_neg();
                    b &= !k;
                    if self.bind_done.insert((call, f, u32::MAX - 16 - k as u32)) {
                        self.diagnostic_callee(call, f);
                        if lookup {
                            self.with_native(call, |m, call| {
                                builtins::annexb_lookup_prim(m, k, call, setter)
                            });
                        }
                    }
                }
                return;
            }
        }
        // A `Function.prototype` method on a primitive `this` (never
        // callable) calls nothing and hands nothing on: `apply` / `bind` /
        // `call` / `toString` throw a TypeError before they read an argument
        // (ECMA-262 20.2.3.1-3, 20.2.3.5; perry-runtime native_call_method/
        // common_methods.rs `dispatch_function_proto_method` ->
        // `throw_fn_proto_not_callable`, array_error.rs
        // `function_prototype_to_string_thunk` -> `throw_object_type_error`);
        // `@@hasInstance` is OrdinaryHasInstance, `false` for a non-callable
        // C (7.3.21 step 1; instanceof.rs `ordinary_has_instance`).
        if fam == Family::Function {
            if &*name == "@@hasInstance" {
                let ret = self.calls[call as usize].ret;
                self.add_prim(ret, prim::FALSE);
            }
            return;
        }
        // Rules PRIMBRAND, ERRSTR-PRIM: a RegExp or collection member, and
        // `Error.prototype.toString`, reject a primitive
        // `this` first (`builtins::primitive_this_throws`).
        if builtins::primitive_this_throws(fam, what, &name) {
            self.diagnostic_callee(call, f);
            return;
        }
        if builtins::native_prims(fam) == 0 {
            // A generic `Array.prototype` method ToObject's its `this`
            // (ECMA-262 23.1.3, 7.1.18): a string, number, boolean, symbol
            // or bigint share runs the method on that share's own wrapper
            // object (`array_method_on_prim`). So does each `Object.prototype`
            // method but `toLocaleString`: `valueOf` (20.1.3.7) and the Annex B
            // accessor methods (B.2.2.2-5) begin with ToObject(this),
            // `toString` (20.1.3.6) with it after `undefined` / `null`,
            // `hasOwnProperty` / `propertyIsEnumerable` (20.1.3.2, 20.1.3.4)
            // with it after ToPropertyKey of the key, `isPrototypeOf`
            // (20.1.3.3) with it after a non-object argument answered false;
            // the wrapper is new, so the order is not observable.
            // `toLocaleString` (20.1.3.5) is Invoke(this, "toString"): the
            // primitive itself is the callee's `this`, no wrapper. Every other
            // family's stays an unknown callee's call.
            let boxed = if fam == Family::Array
                || (fam == Family::Object && builtins::object_proto_method_to_object(name))
            {
                foreign & builtins::ARRAY_BOXED_PRIMS
            } else {
                0
            };
            let mut b = boxed;
            while b != 0 {
                let k = b & b.wrapping_neg();
                b &= !k;
                if self.bind_done.insert((call, f, u32::MAX - 16 - k as u32)) {
                    self.with_native(call, |m, call| {
                        builtins::method_on_prim(m, fam, k, key, call)
                    });
                }
            }
            // `Object.prototype.toLocaleString` is Invoke(this, "toString")
            // (20.1.3.5): GetV reads `toString` off the primitive's own
            // prototype chain and calls it with the primitive as `this`
            // (`prim_method`, as a read of `toString` on that value).
            let mut local = 0;
            if fam == Family::Object && name == "toLocaleString" {
                local = foreign & !boxed & builtins::ARRAY_BOXED_PRIMS;
                if local != 0 && self.bind_done.insert((call, f, u32::MAX - 6)) {
                    let ts = self.atom("toString");
                    self.with_native(call, |m, call| {
                        builtins::prim_method(m, local, Key::Named(ts), call)
                    });
                }
            }
            if foreign & !boxed & !local != 0 && self.bind_done.insert((call, f, u32::MAX - 2)) {
                self.unknown_callee_args(call, f, false);
            }
        } else if fam == Family::Str
            && foreign & (prim::NUM | prim::BOOL | prim::BIGINT) != 0
            && self.bind_done.insert((call, f, u32::MAX - 6))
        {
            self.diagnostic_callee(call, f);
            self.with_native(call, |m, call| {
                builtins::converted_method(m, prim::STR, Key::Named(key), call)
            });
        }
    }
}

/// FB-RECV's `bind_done` key: in the token position, a binding of the call
/// that is the same for every receiver (`this_value_throws`); in the
/// callee position, what the call does with one receiver whatever String
/// method runs (`string_this`). No token has this index.
pub(crate) const FB_RECV: Tok = u32::MAX - 100;

/// A method of an ECMAScript prototype whose every method first checks its
/// receiver's internal slot: `%TypedArray%.prototype` (ValidateTypedArray,
/// ECMA-262 23.2.4.4), `Uint8Array.prototype`'s base64/hex methods
/// (ValidateUint8Array), `ArrayBuffer`, `SharedArrayBuffer` and `DataView`
/// prototypes (RequireInternalSlot, 25.1.6, 25.2.5, 25.3.4). Called with
/// `this` undefined it throws a TypeError before it reads an argument.
fn brand_checked_method(identity: &str) -> bool {
    [
        "%TypedArray%.prototype.",
        "Uint8Array.prototype.",
        "ArrayBuffer.prototype.",
        "SharedArrayBuffer.prototype.",
        "DataView.prototype.",
    ]
    .iter()
    .any(|p| identity.strip_prefix(p).is_some_and(|k| k != "constructor"))
}
