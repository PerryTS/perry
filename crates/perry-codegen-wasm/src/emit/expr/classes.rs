//! Closures, function references, class instantiation, super, static field/method, enum members, instanceof.
//!
//! Mechanically extracted from emit/expr.rs (#1102 follow-up split).
//! See `mod.rs` for the dispatcher that calls each `try_emit_expr_*`.

use super::*;

/// Built-in Error constructors whose first argument is the message. A user class
/// extending one of them has no compiled parent constructor to call.
const BUILTIN_ERROR_PARENTS: &[&str] = &[
    "Error",
    "TypeError",
    "RangeError",
    "ReferenceError",
    "SyntaxError",
    "EvalError",
    "URIError",
];

/// Built-in constructors whose instances hold internal state (entries, a length, a
/// time value). A user class extending one is instantiated as the built-in object.
const HOST_BASE_PARENTS: &[&str] = &["Map", "Set", "WeakMap", "WeakSet", "Array", "Date"];

impl<'a> FuncEmitCtx<'a> {
    pub(super) fn try_emit_expr_classes(&mut self, func: &mut Function, expr: &Expr) -> bool {
        match expr {
            Expr::Closure {
                func_id,
                params,
                body,
                captures,
                mutable_captures,
                captures_this,
                is_arrow,
                ..
            } => {
                // Compile closure body as a function (it was already registered if it's in module.functions)
                // If not registered, we need to handle it inline
                if let Some(&func_idx) = self.emitter.func_map.get(func_id) {
                    // Function is registered, create closure handle
                    // Use table index, not raw WASM function index
                    let table_idx = self
                        .emitter
                        .func_to_table_idx
                        .get(&func_idx)
                        .copied()
                        .unwrap_or(func_idx);
                    let this = closure_this(*captures_this, *is_arrow, body);
                    self.emit_frame_begin(func, 4);
                    self.emit_store_const(func, 0, table_idx as f64);
                    self.emit_store_const(func, 1, captures.len() as f64);
                    let receives_this = this == ClosureThis::Receiver;
                    self.emit_store_const(func, 2, f64::from(u8::from(receives_this)));
                    self.emit_store_fn_info(func, 3, func_idx);
                    self.emit_memcall(func, "closure_new", 4);
                    // Set captures, then the captured `this` (see compile_closure).
                    let local_map = self.local_map;
                    let cap_locals = captures
                        .iter()
                        .chain(mutable_captures.iter())
                        .map(|id| local_map.get(id).copied());
                    // In a static method, `this` is the class it read on entry.
                    let this_cap = (this == ClosureThis::Captured).then_some(Some(
                        self.this_local.or(self.static_this_local).unwrap_or(0),
                    ));
                    for (i, local) in cap_locals.chain(this_cap).enumerate() {
                        // Duplicate closure handle (it's returned by closure_new)
                        // closure_set_capture(handle, idx, value) -> handle (chaining)
                        func.instruction(&f64_const(i as f64));
                        func.instruction(&Instruction::I64ReinterpretF64);
                        if let Some(local_idx) = local {
                            func.instruction(&Instruction::LocalGet(local_idx));
                        } else {
                            func.instruction(&Instruction::I64Const(TAG_UNDEFINED as i64));
                        }
                        self.emit_frame_begin(func, 3);
                        func.instruction(&Instruction::LocalSet(self.temp_local));
                        self.emit_slot_addr(func, 2);
                        func.instruction(&Instruction::LocalGet(self.temp_local));
                        func.instruction(&Instruction::I64Store(wasm_encoder::MemArg {
                            offset: 0,
                            align: 3,
                            memory_index: 0,
                        }));
                        func.instruction(&Instruction::LocalSet(self.temp_local));
                        self.emit_slot_addr(func, 1);
                        func.instruction(&Instruction::LocalGet(self.temp_local));
                        func.instruction(&Instruction::I64Store(wasm_encoder::MemArg {
                            offset: 0,
                            align: 3,
                            memory_index: 0,
                        }));
                        func.instruction(&Instruction::LocalSet(self.temp_local));
                        self.emit_slot_addr(func, 0);
                        func.instruction(&Instruction::LocalGet(self.temp_local));
                        func.instruction(&Instruction::I64Store(wasm_encoder::MemArg {
                            offset: 0,
                            align: 3,
                            memory_index: 0,
                        }));
                        self.emit_memcall(func, "closure_set_capture", 3);
                    }
                } else {
                    // Inline closure — not in function table, push undefined
                    func.instruction(&Instruction::I64Const(TAG_UNDEFINED as i64));
                }
                let _ = (params, body);
            }
            // A lowered sync generator: the runtime wraps its resume record in a generator.
            Expr::LinkGeneratorPrototype {
                obj,
                is_async: false,
                fixed_state: true,
                ..
            } => {
                let params = match obj.as_ref() {
                    Expr::Closure { params, .. } => params.len(),
                    _ => 2,
                };
                self.emit_frame_begin(func, 2);
                self.emit_store_arg(func, 0, obj);
                self.emit_store_const(func, 1, params as f64);
                self.emit_memcall(func, "generator_new", 2);
            }
            Expr::LinkGeneratorPrototype { obj, .. } => self.emit_expr(func, obj),
            Expr::SetFunctionPrototype {
                func: f,
                proto,
                strict,
            } => {
                self.emit_frame_begin(func, 3);
                self.emit_store_arg(func, 0, f);
                self.emit_store_arg(func, 1, proto);
                self.emit_store_const(func, 2, f64::from(u8::from(*strict)));
                self.emit_memcall(func, "function_set_prototype", 3);
            }
            Expr::FuncRef(id) => {
                if let Some(&func_idx) = self.emitter.func_map.get(id) {
                    // The function's one value (see `function_value`)
                    self.emit_function_value(func, func_idx);
                } else {
                    func.instruction(&Instruction::I64Const(TAG_UNDEFINED as i64));
                }
            }
            Expr::ExternFuncRef { name, .. } if self.emitter.namespace_import(name).is_some() => {
                self.emit_namespace_value(func, name);
            }
            Expr::ExternFuncRef { name, .. } => {
                // Issue #1071: an `ExternFuncRef` used as a value can resolve
                // either to (a) a cross-module function — its one value
                // (`function_value`), or (b) a cross-module exported variable — read
                // the source module's promoted-let global directly. Variables
                // win when both apply (a let with the same name is closer to
                // the user's intent than a like-named function); in practice
                // the lookup tables are disjoint because a HIR symbol can
                // only be one or the other.
                let mod_key = (self.emitter.current_mod_idx, name.clone());
                if let Some(&gidx) = self.emitter.imported_var_globals.get(&mod_key) {
                    func.instruction(&Instruction::GlobalGet(gidx));
                } else if let Some(&func_idx) = self
                    .emitter
                    .imported_func_indices
                    .get(&mod_key)
                    .or_else(|| self.emitter.func_name_map.get(name))
                {
                    // The function's one value, as for FuncRef.
                    // Consumer import table first — bare names collide.
                    self.emit_function_value(func, func_idx);
                } else {
                    func.instruction(&Instruction::I64Const(TAG_UNDEFINED as i64));
                }
            }

            // --- Class instantiation ---
            Expr::New {
                class_name,
                args,
                cap_args_appended,
                ..
            } => {
                // Handle built-in constructors that need native JS objects
                match class_name.as_str() {
                    "RegExp" if !args.is_empty() => {
                        self.emit_expr(func, &args[0]);
                        if args.len() >= 2 {
                            self.emit_expr(func, &args[1]);
                        } else {
                            // Empty flags string
                            let empty_id = self.emitter.string_map.get("").copied().unwrap_or(0);
                            let empty_bits = (STRING_TAG << 48) | (empty_id as u64);
                            func.instruction(&Instruction::I64Const(empty_bits as i64));
                        }
                        self.emit_frame_begin(func, 2);
                        func.instruction(&Instruction::LocalSet(self.temp_local));
                        self.emit_slot_addr(func, 1);
                        func.instruction(&Instruction::LocalGet(self.temp_local));
                        func.instruction(&Instruction::I64Store(wasm_encoder::MemArg {
                            offset: 0,
                            align: 3,
                            memory_index: 0,
                        }));
                        func.instruction(&Instruction::LocalSet(self.temp_local));
                        self.emit_slot_addr(func, 0);
                        func.instruction(&Instruction::LocalGet(self.temp_local));
                        func.instruction(&Instruction::I64Store(wasm_encoder::MemArg {
                            offset: 0,
                            align: 3,
                            memory_index: 0,
                        }));
                        self.emit_memcall(func, "regexp_new", 2);
                        return true;
                    }
                    "Error" => {
                        if let Some(msg) = args.first() {
                            self.emit_expr(func, msg);
                        } else {
                            func.instruction(&Instruction::I64Const(TAG_UNDEFINED as i64));
                        }
                        self.emit_frame_begin(func, 1);
                        func.instruction(&Instruction::LocalSet(self.temp_local));
                        self.emit_slot_addr(func, 0);
                        func.instruction(&Instruction::LocalGet(self.temp_local));
                        func.instruction(&Instruction::I64Store(wasm_encoder::MemArg {
                            offset: 0,
                            align: 3,
                            memory_index: 0,
                        }));
                        self.emit_memcall(func, "error_new", 1);
                        return true;
                    }
                    "Date" => {
                        // Same bridge as `Expr::DateNew`; see date_error.rs.
                        let argc = args.len() as u32;
                        self.emit_frame_begin(func, argc);
                        for (slot, arg) in (0..).zip(args) {
                            self.emit_store_arg(func, slot, arg);
                        }
                        self.emit_memcall(func, "date_new_val", argc);
                        return true;
                    }
                    // `new Array()` / `new Array(n)` / `new Array(a, b, ...)`.
                    // Without this case the constructor fell through to the
                    // generic `class_new` path, which allocates a plain object
                    // — element writes landed as properties but Array.isArray
                    // was false, so `.length` read 0 forever. Mirrors the
                    // native builtin (perry-codegen lower_call/builtin.rs):
                    // no args → empty; one arg → runtime type check (number =
                    // length, ES2015 §22.1.1); ≥2 args → element-list form,
                    // identical to the array literal.
                    "Array" => {
                        if args.is_empty() {
                            self.emit_frame_begin(func, 0);
                            self.emit_memcall(func, "array_new", 0);
                        } else if args.len() == 1 {
                            self.emit_frame_begin(func, 1);
                            self.emit_store_arg(func, 0, &args[0]);
                            self.emit_memcall(func, "array_constructor_single", 1);
                        } else {
                            self.emit_expr(func, &Expr::Array(args.clone(), None));
                        }
                        return true;
                    }
                    "Map" => {
                        self.emit_frame_begin(func, 0);
                        self.emit_memcall(func, "map_new", 0);
                        return true;
                    }
                    // The host's WeakMap, constructed as a bare `new Map` is (see new_dynamic),
                    // its ArrayBuffer and DataView, and a typed array over a buffer
                    // (`new Int32Array(buffer, offset, length)`).
                    name if (matches!(name, "WeakMap" | "ArrayBuffer" | "DataView")
                        || perry_hir::ir::typed_array_kind_for_name(name).is_some())
                        && !self.emitter.user_classes.contains(name) =>
                    {
                        let callee = Expr::PropertyGet {
                            byte_offset: 0,
                            byte_end: 0,
                            object: Box::new(Expr::GlobalGet(0)),
                            property: class_name.clone(),
                        };
                        self.emit_expr(
                            func,
                            &Expr::NewDynamic {
                                callee: Box::new(callee),
                                args: args.clone(),
                                byte_offset: 0,
                                byte_end: 0,
                            },
                        );
                        return true;
                    }
                    "Set" => {
                        if let Some(arg) = args.first() {
                            self.emit_frame_begin(func, 1);
                            self.emit_store_arg(func, 0, arg);
                            self.emit_memcall(func, "set_new_from_array", 1);
                        } else {
                            self.emit_frame_begin(func, 0);
                            self.emit_memcall(func, "set_new", 0);
                        }
                        return true;
                    }
                    "URL" => {
                        if let Some(arg) = args.first() {
                            self.emit_expr(func, arg);
                        } else {
                            func.instruction(&Instruction::I64Const(TAG_UNDEFINED as i64));
                        }
                        self.emit_frame_begin(func, 1);
                        func.instruction(&Instruction::LocalSet(self.temp_local));
                        self.emit_slot_addr(func, 0);
                        func.instruction(&Instruction::LocalGet(self.temp_local));
                        func.instruction(&Instruction::I64Store(wasm_encoder::MemArg {
                            offset: 0,
                            align: 3,
                            memory_index: 0,
                        }));
                        self.emit_memcall(func, "url_parse", 1);
                        return true;
                    }
                    _ => {}
                }

                // User-defined class instantiation
                let class_name_id = self
                    .emitter
                    .string_map
                    .get(class_name.as_str())
                    .copied()
                    .unwrap_or(0);
                let class_bits = (STRING_TAG << 48) | (class_name_id as u64);
                let host_base = self.host_base_parent(class_name);
                self.emit_frame_begin(func, if host_base.is_some() { 3 } else { 2 });
                self.emit_store_const(func, 0, f64::from_bits(class_bits));
                // The constructor slot, so the prototype's `constructor` is the class value.
                let ctor_slot = if self.emitter.user_classes.contains(class_name.as_str()) {
                    self.class_ctor_slot(class_name)
                } else {
                    f64::from_bits(TAG_UNDEFINED)
                };
                self.emit_store_const(func, 1, ctor_slot);
                match host_base {
                    // The instance is the built-in object itself, so it has the internal
                    // state (a Map's entries, an Array's length) the built-in's methods use.
                    Some(base) => {
                        self.emit_store_arg(func, 2, &Expr::String(base.to_string()));
                        self.emit_memcall(func, "class_new_host", 3);
                    }
                    None => self.emit_memcall(func, "class_new", 2),
                }
                let ctor = self
                    .emitter
                    .class_ctor_map
                    .get(class_name.as_str())
                    .copied();
                // An implicit constructor forwards its args to the built-in's; a
                // synthesized one (field initializers only) then takes none.
                let is_error = self.extends_builtin_error(class_name);
                let forwarded = (host_base.is_some() || is_error)
                    && (ctor.is_none()
                        || self
                            .emitter
                            .implicit_ctor_classes
                            .contains(class_name.as_str()));
                if is_error {
                    // An Error's message is "" until a `super(msg)` sets it.
                    let fwd: &[Expr] = if forwarded { args } else { &[] };
                    self.emit_error_super_init(func, fwd);
                } else if forwarded {
                    self.emit_host_super_init(func, args);
                }
                // Call the compiled constructor if it exists
                if let Some(ctor_idx) = ctor {
                    // Stack: [instance_handle]
                    let ctor_args: &[Expr] = if forwarded { &[] } else { args };
                    let ctor_args = self.emitter.with_rest_packed_after_receiver(
                        ctor_idx,
                        ctor_args,
                        *cap_args_appended,
                    );
                    // The trailing capture args are the compiler's own reads.
                    let first_cap = ctor_args.len().saturating_sub(*cap_args_appended as usize);
                    for (i, arg) in ctor_args.iter().enumerate() {
                        if i < first_cap {
                            self.emit_expr(func, arg);
                        } else {
                            self.with_tdz_suppressed(|ctx| ctx.emit_expr(func, arg));
                        }
                    }
                    // Keep the operand stack aligned with the ctor's arity: pad
                    // missing optional args with `undefined`, and drop excess
                    // evaluated args so they don't outlive the `call` and
                    // accumulate on the enclosing block's stack (#183).
                    if let Some(&expected) = self.emitter.func_param_counts.get(&ctor_idx) {
                        let provided = ctor_args.len() + 1;
                        for _ in provided..expected {
                            func.instruction(&Instruction::I64Const(TAG_UNDEFINED as i64));
                        }
                        for _ in expected..provided {
                            func.instruction(&Instruction::Drop);
                        }
                    }
                    func.instruction(&Instruction::Call(ctor_idx));
                    self.emit_exception_guard(func);
                }
                // If no compiled constructor, just leave the instance handle on stack
            }
            Expr::ReflectApply {
                func: target,
                this_arg,
                args,
            } => {
                self.emit_frame_begin(func, 3);
                self.emit_store_arg(func, 0, target);
                self.emit_store_arg(func, 1, this_arg);
                self.emit_store_arg(func, 2, args);
                self.emit_memcall(func, "reflect_apply", 3);
            }
            Expr::NewDynamic { callee, args, .. } => {
                // `new_dynamic` constructs a host constructor and calls a Perry closure.
                self.emit_frame_begin(func, (args.len() + 1) as u32);
                self.emit_store_arg(func, 0, callee);
                for (i, arg) in args.iter().enumerate() {
                    self.emit_store_arg(func, (i + 1) as u32, arg);
                }
                self.emit_memcall(func, "new_dynamic", (args.len() + 1) as u32);
            }
            // In a static method or block, `this` is its class, or the evaluation a
            // static block initializes; a static method read it on entry.
            Expr::This if self.this_local.is_none() && self.static_this_local.is_some() => {
                func.instruction(&Instruction::LocalGet(self.static_this_local.unwrap_or(0)));
            }
            Expr::This if self.this_local.is_none() && self.static_class.is_some() => {
                let class_name = self.static_class.clone().unwrap_or_default();
                let ctor_slot = self.class_ctor_slot(&class_name);
                self.emit_class_bridge(
                    func,
                    "class_static_this",
                    &class_name,
                    &[&Expr::Number(ctor_slot)],
                );
            }
            Expr::This => {
                func.instruction(&Instruction::LocalGet(self.this_local.unwrap_or(0)));
            }
            Expr::SuperCall(args, _) => {
                // Call parent constructor: super(args)
                // this is local 0 in the current constructor
                let mut called = false;
                if let Some(ref current_class) = self.current_class {
                    // Look up parent class name
                    if let Some(parent_name) = self.emitter.class_parent_map.get(current_class) {
                        if let Some(&ctor_idx) = self.emitter.class_ctor_map.get(parent_name) {
                            // A declared constructor's args pass through a parent with only
                            // synthesized constructors to the built-in's. Its own implicit
                            // `super()` then forwards nothing, so the built-in is set up once.
                            let implicit = &self.emitter.implicit_ctor_classes;
                            let forwarded = implicit.contains(parent_name)
                                && !implicit.contains(current_class)
                                && self.has_builtin_base(current_class);
                            // A synthesized constructor's own parameters are already the
                            // parent's, a rest one packed.
                            let passes_params_on =
                                self.emitter.forwarding_ctor_classes.contains(current_class);
                            if forwarded {
                                func.instruction(&Instruction::LocalGet(0));
                                if self.extends_builtin_error(current_class) {
                                    self.emit_error_super_init(func, args);
                                } else {
                                    self.emit_host_super_init(func, args);
                                }
                                func.instruction(&Instruction::Drop);
                            }
                            let ctor_args: &[Expr] = if forwarded { &[] } else { args };
                            let ctor_args = if passes_params_on {
                                std::borrow::Cow::Borrowed(ctor_args)
                            } else {
                                self.emitter
                                    .with_rest_packed_after_receiver(ctor_idx, ctor_args, 0)
                            };
                            // Call parent constructor with this + args
                            func.instruction(&Instruction::LocalGet(0)); // this
                            for arg in ctor_args.iter() {
                                self.emit_expr(func, arg);
                            }
                            if let Some(&expected) = self.emitter.func_param_counts.get(&ctor_idx) {
                                let provided = ctor_args.len() + 1;
                                for _ in provided..expected {
                                    func.instruction(&Instruction::I64Const(TAG_UNDEFINED as i64));
                                }
                                for _ in expected..provided {
                                    func.instruction(&Instruction::Drop);
                                }
                            }
                            func.instruction(&Instruction::Call(ctor_idx));
                            self.emit_exception_guard(func);
                            func.instruction(&Instruction::Drop); // parent ctor returns this, discard
                            called = true;
                        }
                    }
                }
                let error_parent = !called
                    && self
                        .current_class
                        .as_ref()
                        .is_some_and(|c| self.extends_builtin_error(c));
                let host_parent = !called
                    && self
                        .current_class
                        .as_ref()
                        .is_some_and(|c| self.host_base_parent(c).is_some());
                if error_parent {
                    // `super(msg)` into a built-in Error sets this.message.
                    func.instruction(&Instruction::LocalGet(0));
                    self.emit_error_super_init(func, args);
                    func.instruction(&Instruction::Drop);
                } else if host_parent {
                    func.instruction(&Instruction::LocalGet(0));
                    self.emit_host_super_init(func, args);
                    func.instruction(&Instruction::Drop);
                } else if !called {
                    // No parent constructor found, drop args
                    for arg in args {
                        self.emit_expr(func, arg);
                        func.instruction(&Instruction::Drop);
                    }
                }
                func.instruction(&Instruction::I64Const(TAG_UNDEFINED as i64));
            }
            // `super(a, ...xs)`: the argument list is built as the array literal
            // `[a, ...xs]` would be, then the parent's constructor runs on `this` with it,
            // through its table slot since the list's length is known only at run time.
            Expr::SuperCallSpread(args) => {
                let list = Expr::ArraySpread(
                    args.iter()
                        .map(|arg| match arg {
                            CallArg::Expr(e) => ArrayElement::Expr(e.clone()),
                            CallArg::Spread(e) => ArrayElement::Spread(e.clone()),
                        })
                        .collect(),
                );
                let current_class = self.current_class.clone().unwrap_or_default();
                let parent_ctor = self
                    .emitter
                    .class_parent_map
                    .get(&current_class)
                    .and_then(|parent| Some((parent, *self.emitter.class_ctor_map.get(parent)?)));
                if let Some((parent_name, ctor_idx)) = parent_ctor {
                    // As in `Expr::SuperCall`: a parent with only synthesized constructors
                    // hands the arguments to the built-in's, and itself gets none.
                    let implicit = &self.emitter.implicit_ctor_classes;
                    let forwarded = implicit.contains(parent_name)
                        && !implicit.contains(&current_class)
                        && self.has_builtin_base(&current_class);
                    let ctor_args = if forwarded {
                        func.instruction(&Instruction::LocalGet(0));
                        if self.extends_builtin_error(&current_class) {
                            self.emit_error_super_init(func, &[first_element(list)]);
                        } else {
                            self.emit_host_super_init_list(func, &list);
                        }
                        func.instruction(&Instruction::Drop);
                        Expr::Array(Vec::new(), None)
                    } else {
                        list
                    };
                    let slot = self
                        .emitter
                        .func_to_table_idx
                        .get(&ctor_idx)
                        .map_or(-1.0, |&slot| slot as f64);
                    // A derived class holds its parent's captures in parameters of the same
                    // names.
                    let cap_params = &self.emitter.ctor_cap_params;
                    let own = cap_params.get(&current_class);
                    let caps = cap_params
                        .get(parent_name)
                        .into_iter()
                        .flatten()
                        .map(|(name, _)| {
                            own.and_then(|own| own.iter().find(|(n, _)| n == name))
                                .map_or(Expr::Undefined, |&(_, id)| Expr::LocalGet(id))
                        })
                        .collect();
                    let caps = Expr::Array(caps, None);
                    self.emit_frame_begin(func, 4);
                    self.emit_store_arg(func, 0, &Expr::This);
                    self.emit_store_arg(func, 1, &Expr::Number(slot));
                    self.emit_store_arg(func, 2, &ctor_args);
                    self.emit_store_arg(func, 3, &caps);
                    self.emit_memcall(func, "super_call_spread", 4);
                    func.instruction(&Instruction::Drop);
                } else if self.extends_builtin_error(&current_class) {
                    func.instruction(&Instruction::LocalGet(0));
                    self.emit_error_super_init(func, &[first_element(list)]);
                    func.instruction(&Instruction::Drop);
                } else if self.host_base_parent(&current_class).is_some() {
                    func.instruction(&Instruction::LocalGet(0));
                    self.emit_host_super_init_list(func, &list);
                    func.instruction(&Instruction::Drop);
                } else {
                    self.emit_expr(func, &list);
                    func.instruction(&Instruction::Drop);
                }
                func.instruction(&Instruction::I64Const(TAG_UNDEFINED as i64));
            }
            Expr::SuperMethodCall { method, args } => {
                let key = Expr::String(method.clone());
                self.emit_super_method_call(func, &key, &Expr::This, args);
            }
            // A class method's `super.m()` lowers to this form with the class as its
            // home object; its body is compiled with `current_class` set to that class.
            Expr::ObjectSuperMethodCall {
                key,
                receiver,
                args,
                ..
            } if self.current_class.is_some() => {
                self.emit_super_method_call(func, key, receiver, args);
            }
            // A class declared in a function body: each evaluation, the first included,
            // is its own constructor with its own captures. One with computed member
            // names or static initializers is built by `class_eval.rs`.
            Expr::ClassExprFresh {
                template,
                named_statics,
                computed_keys,
                computed_statics,
                static_init_order,
                captured_args,
                definition_steps,
                evaluated_parent,
                ..
            } if named_statics.is_empty()
                && computed_keys.is_empty()
                && computed_statics.is_empty()
                && static_init_order.is_empty()
                && definition_steps.is_empty() =>
            {
                // The surrounding HIR assigns the self-binding (`evaluation_owner`), and
                // the capture refresh after it republishes captures read before then.
                let outer = std::mem::replace(&mut self.tdz_suppressed, true);
                let ctor_slot = self.class_ctor_slot(template);
                let caps = Expr::Array(captured_args.clone(), None);
                let (base, init) = self.builtin_base_init(template);
                let parent = evaluated_parent.as_deref().unwrap_or(&Expr::Undefined);
                self.emit_class_bridge(
                    func,
                    "class_fresh",
                    template,
                    &[
                        &Expr::Number(ctor_slot),
                        &caps,
                        &base,
                        &Expr::Number(init),
                        parent,
                    ],
                );
                self.tdz_suppressed = outer;
            }
            Expr::RefreshClassExprCaptures {
                class_value,
                captures,
                ..
            } => {
                self.emit_frame_begin(func, 2);
                self.with_tdz_suppressed(|ctx| {
                    ctx.emit_store_arg(func, 0, class_value);
                    ctx.emit_store_arg(func, 1, &Expr::Array(captures.clone(), None));
                });
                self.emit_memcall(func, "class_env_refresh", 2);
            }
            Expr::ClassEnvGet {
                class_name, index, ..
            } => {
                let receiver = self.class_env_receiver();
                self.emit_class_bridge(
                    func,
                    "class_env_get",
                    class_name,
                    &[&Expr::Number(*index as f64), &receiver],
                );
            }
            // The constructor's publish of a fresh class expression's capture params
            // is dropped: the evaluation itself publishes them (`class_fresh`).
            Expr::ClassEnvSet {
                value,
                guarded: true,
                publish: true,
                ..
            } => self.emit_expr(func, value),
            Expr::ClassEnvSet {
                class_name,
                index,
                value,
                publish,
                ..
            } => {
                let receiver = self.class_env_receiver();
                self.emit_class_bridge(
                    func,
                    "class_env_set",
                    class_name,
                    &[
                        &Expr::Number(*index as f64),
                        &receiver,
                        value,
                        &Expr::Bool(*publish),
                    ],
                );
            }
            Expr::ClassEnvStamp {
                class_name,
                instance,
                evaluation,
            } => {
                self.emit_class_bridge(func, "class_env_stamp", class_name, &[instance, evaluation])
            }
            Expr::ClassEnvCurrent { class_name } => {
                let receiver = self.class_env_receiver();
                self.emit_class_bridge(func, "class_env_current", class_name, &[&receiver]);
            }
            Expr::RegisterClassCaptures {
                class_name,
                captures,
            } => {
                let caps = Expr::Array(captures.clone(), None);
                self.with_tdz_suppressed(|ctx| {
                    ctx.emit_class_bridge(func, "class_register_captures", class_name, &[&caps])
                });
            }
            Expr::ClassCaptureValue {
                class_name,
                index,
                fallback,
                prefer_fallback,
            } => {
                let fallback = fallback.as_deref().cloned().unwrap_or(Expr::Undefined);
                self.emit_class_bridge(
                    func,
                    "class_capture_value",
                    class_name,
                    &[
                        &Expr::Number(*index as f64),
                        &fallback,
                        &Expr::Bool(*prefer_fallback),
                    ],
                );
            }
            Expr::ClassMethodHome {
                class_name,
                is_static,
            } => {
                self.emit_class_bridge(
                    func,
                    "class_method_home",
                    class_name,
                    &[&Expr::Bool(*is_static)],
                );
            }
            // A literal `extends null` is recorded; any other dynamic heritage keeps the
            // class table's static parent, and a function parent also lends its
            // `prototype` to the class's (`class_extends_value`).
            Expr::RegisterClassParentDynamic {
                class_name,
                parent_expr,
            } => {
                if matches!(parent_expr.as_ref(), Expr::Null) {
                    self.emit_class_bridge(func, "class_extends_null", class_name, &[]);
                } else {
                    self.emit_class_bridge(
                        func,
                        "class_extends_value",
                        class_name,
                        &[parent_expr.as_ref()],
                    );
                }
            }
            Expr::ClassRef(class_name) => {
                let ctor_slot = self.class_ctor_slot(class_name);
                self.emit_class_bridge(func, "class_ref", class_name, &[&Expr::Number(ctor_slot)]);
            }
            Expr::StaticFieldGet {
                class_name,
                field_name,
            } => {
                let ctor_slot = self.class_ctor_slot(class_name);
                self.emit_class_bridge(
                    func,
                    "class_get_static",
                    class_name,
                    &[&Expr::String(field_name.clone()), &Expr::Number(ctor_slot)],
                );
            }
            Expr::StaticFieldSet {
                class_name,
                field_name,
                value,
                ..
            } => {
                // The bridge returns the stored value: the initializer runs once.
                let ctor_slot = self.class_ctor_slot(class_name);
                self.emit_class_bridge(
                    func,
                    "class_set_static",
                    class_name,
                    &[
                        &Expr::String(field_name.clone()),
                        value,
                        &Expr::Number(ctor_slot),
                    ],
                );
            }
            Expr::StaticMethodCall {
                class_name,
                method_name,
                args,
                ..
            } => {
                // Try to call compiled static method directly
                if let Some(statics) = self.emitter.class_static_map.get(class_name.as_str()) {
                    if let Some(&static_idx) = statics.get(method_name.as_str()) {
                        // Direct call to compiled static method (no this param).
                        // Same arity reconciliation as FuncRef/ExternFuncRef arms
                        // (#183): pad-up for missing args, drop-excess for extras.
                        let packed = self.emitter.with_rest_packed(Some(static_idx), args);
                        let args: &[Expr] = &packed;
                        for arg in args {
                            self.emit_expr(func, arg);
                        }
                        if let Some(&expected) = self.emitter.func_param_counts.get(&static_idx) {
                            for _ in args.len()..expected {
                                func.instruction(&Instruction::I64Const(TAG_UNDEFINED as i64));
                            }
                            for _ in expected..args.len() {
                                func.instruction(&Instruction::Drop);
                            }
                        }
                        func.instruction(&Instruction::Call(static_idx));
                        self.emit_exception_guard(func);
                        return true;
                    }
                }
                // Fallback: bridge dispatch via mem_call
                let class_id = self
                    .emitter
                    .string_map
                    .get(class_name.as_str())
                    .copied()
                    .unwrap_or(0);
                let class_bits = (STRING_TAG << 48) | (class_id as u64);
                let method_id = self
                    .emitter
                    .string_map
                    .get(method_name.as_str())
                    .copied()
                    .unwrap_or(0);
                let method_bits = (STRING_TAG << 48) | (method_id as u64);
                // The frame is open before any slot store; the args array is built in
                // frames above it.
                self.emit_frame_begin(func, 3);
                self.emit_store_const(func, 0, f64::from_bits(class_bits)); // slot 0 = class handle
                self.emit_store_const(func, 1, f64::from_bits(method_bits)); // slot 1 = method name
                                                                             // Build args array
                self.emit_frame_begin(func, 0);
                self.emit_memcall(func, "array_new", 0);
                for arg in args {
                    self.emit_frame_begin(func, 2);
                    func.instruction(&Instruction::LocalSet(self.temp_local));
                    self.emit_slot_addr(func, 0);
                    func.instruction(&Instruction::LocalGet(self.temp_local));
                    func.instruction(&Instruction::I64Store(wasm_encoder::MemArg {
                        offset: 0,
                        align: 3,
                        memory_index: 0,
                    }));
                    self.emit_store_arg(func, 1, arg);
                    self.emit_memcall(func, "array_push", 2);
                }
                func.instruction(&Instruction::LocalSet(self.temp_local)); // slot 2 = args array
                self.emit_slot_addr(func, 2);
                func.instruction(&Instruction::LocalGet(self.temp_local));
                func.instruction(&Instruction::I64Store(wasm_encoder::MemArg {
                    offset: 0,
                    align: 3,
                    memory_index: 0,
                }));
                self.emit_memcall(func, "class_call_method", 3);
            }

            // --- Enum members ---
            Expr::EnumMember {
                enum_name,
                member_name,
            } => {
                // Look up resolved value from enum definitions
                let key = (enum_name.clone(), member_name.clone());
                if let Some(resolved) = self.emitter.enum_values.get(&key) {
                    match resolved.clone() {
                        EnumResolvedValue::Number(n) => {
                            func.instruction(&f64_const(n));
                            func.instruction(&Instruction::I64ReinterpretF64);
                        }
                        EnumResolvedValue::String(s) => {
                            let id = self
                                .emitter
                                .string_map
                                .get(s.as_str())
                                .copied()
                                .unwrap_or(0);
                            let bits = (STRING_TAG << 48) | (id as u64);
                            func.instruction(&Instruction::I64Const(bits as i64));
                        }
                    }
                } else if let Ok(n) = member_name.parse::<f64>() {
                    func.instruction(&f64_const(n));
                    func.instruction(&Instruction::I64ReinterpretF64);
                } else {
                    // Fallback: return the member name as a string
                    let id = self
                        .emitter
                        .string_map
                        .get(member_name.as_str())
                        .copied()
                        .unwrap_or(0);
                    let bits = (STRING_TAG << 48) | (id as u64);
                    func.instruction(&Instruction::I64Const(bits as i64));
                }
            }

            // `x instanceof C` with C a value.
            Expr::InstanceOf {
                expr,
                ty,
                ty_expr: Some(ty_expr),
            } if !matches!(**ty_expr, Expr::ClassRef(_)) => {
                let external = Expr::Bool(is_external_value(ty_expr));
                let args = [&**expr, &**ty_expr, &external];
                self.emit_class_bridge(func, "class_instanceof_value", ty, &args);
            }
            // --- InstanceOf ---
            Expr::InstanceOf { expr, ty, .. } => {
                self.emit_expr(func, expr);
                let type_id = self
                    .emitter
                    .string_map
                    .get(ty.as_str())
                    .copied()
                    .unwrap_or(0);
                let type_bits = (STRING_TAG << 48) | (type_id as u64);
                self.emit_frame_begin(func, 2);
                func.instruction(&Instruction::LocalSet(self.temp_local));
                self.emit_slot_addr(func, 0);
                func.instruction(&Instruction::LocalGet(self.temp_local));
                func.instruction(&Instruction::I64Store(wasm_encoder::MemArg {
                    offset: 0,
                    align: 3,
                    memory_index: 0,
                }));
                self.emit_store_const(func, 1, f64::from_bits(type_bits));
                self.emit_memcall_i32(func, "class_instanceof", 2);
                func.instruction(&Instruction::If(wasm_encoder::BlockType::Result(
                    ValType::I64,
                )));
                func.instruction(&Instruction::I64Const(TAG_TRUE as i64));
                func.instruction(&Instruction::Else);
                func.instruction(&Instruction::I64Const(TAG_FALSE as i64));
                func.instruction(&Instruction::End);
            }

            // --- Void ---
            _ => return false,
        }
        true
    }

    pub(in crate::emit) fn class_ctor_slot(&self, class_name: &str) -> f64 {
        self.emitter.class_ctor_slot(class_name)
    }

    /// The receiver a class-environment node resolves its evaluation from: `this`
    /// in a member.
    fn class_env_receiver(&self) -> Expr {
        if self.this_local.is_some() {
            Expr::This
        } else {
            Expr::Undefined
        }
    }

    /// Call `bridge(class_name, args...)`.
    pub(in crate::emit) fn emit_class_bridge(
        &mut self,
        func: &mut Function,
        bridge: &str,
        class_name: &str,
        args: &[&Expr],
    ) {
        self.emit_frame_begin(func, args.len() as u32 + 1);
        self.emit_store_const(func, 0, self.class_name_value(class_name));
        for (i, arg) in args.iter().enumerate() {
            self.emit_store_arg(func, i as u32 + 1, arg);
        }
        self.emit_memcall(func, bridge, args.len() as u32 + 1);
    }

    /// Call `bridge(class_name, evaluation, args...)`, `evaluation` being the value on
    /// top of the operand stack.
    pub(in crate::emit) fn emit_class_bridge_on(
        &mut self,
        func: &mut Function,
        bridge: &str,
        class_name: &str,
        args: &[&Expr],
    ) {
        func.instruction(&Instruction::LocalSet(self.temp_store_local));
        self.emit_frame_begin(func, args.len() as u32 + 2);
        self.emit_store_const(func, 0, self.class_name_value(class_name));
        self.emit_slot_addr(func, 1);
        func.instruction(&Instruction::LocalGet(self.temp_store_local));
        func.instruction(&Instruction::I64Store(wasm_encoder::MemArg {
            offset: 0,
            align: 3,
            memory_index: 0,
        }));
        for (i, arg) in args.iter().enumerate() {
            self.emit_store_arg(func, i as u32 + 2, arg);
        }
        self.emit_memcall(func, bridge, args.len() as u32 + 2);
    }

    /// `class_name` as the string value a class bridge takes.
    fn class_name_value(&self, class_name: &str) -> f64 {
        let class_id = self
            .emitter
            .string_map
            .get(class_name)
            .copied()
            .unwrap_or(0);
        f64::from_bits((STRING_TAG << 48) | (class_id as u64))
    }
}

impl<'a> FuncEmitCtx<'a> {
    /// `super[key](args)` in a method of `current_class`: the lookup starts at that
    /// class's parent, not at the receiver's class, and `receiver` stays `this`.
    /// As in `o.m(args)`, the property is read before the arguments are evaluated.
    fn emit_super_method_call(
        &mut self,
        func: &mut Function,
        key: &Expr,
        receiver: &Expr,
        args: &[Expr],
    ) {
        let class_id = self
            .current_class
            .as_ref()
            .and_then(|name| self.emitter.string_map.get(name.as_str()))
            .copied()
            .unwrap_or(0);
        let class_bits = (STRING_TAG << 48) | (class_id as u64);
        let store = Instruction::I64Store(wasm_encoder::MemArg {
            offset: 0,
            align: 3,
            memory_index: 0,
        });
        // Call frame: 0 the callee read below, 1 receiver, 2 key, 3 args.
        self.emit_frame_begin(func, 4);
        self.emit_store_arg(func, 1, receiver);
        self.emit_frame_begin(func, 3);
        self.emit_store_arg(func, 0, receiver);
        self.emit_store_const(func, 1, f64::from_bits(class_bits));
        self.emit_store_arg(func, 2, key);
        self.emit_memcall(func, "class_super_get", 3);
        func.instruction(&Instruction::LocalSet(self.temp_store_local));
        self.emit_slot_addr(func, 0);
        func.instruction(&Instruction::LocalGet(self.temp_store_local));
        func.instruction(&store);
        // The key names the callee in the TypeError; a computed one is not evaluated twice.
        match key {
            Expr::String(_) => self.emit_store_arg(func, 2, key),
            _ => self.emit_store_const(func, 2, f64::from_bits(TAG_UNDEFINED)),
        }
        self.emit_store_arg(func, 3, &Expr::Array(args.to_vec(), None));
        self.emit_memcall(func, "class_super_call", 4);
    }
}

/// `list[0]`.
fn first_element(list: Expr) -> Expr {
    Expr::IndexGet {
        object: Box::new(list),
        index: Box::new(Expr::Number(0.0)),
        byte_offset: 0,
        byte_end: 0,
        element_offset: 0,
    }
}

/// Whether `expr` reads a module's export or a global, which may have no value on this
/// target where Node has one.
pub(in crate::emit) fn is_external_value(expr: &Expr) -> bool {
    match expr {
        Expr::ExternFuncRef { .. } | Expr::NativeModuleRef(_) | Expr::GlobalGet(_) => true,
        Expr::PropertyGet { object, .. } => is_external_value(object),
        Expr::Call { callee, .. } => matches!(&**callee, Expr::ExternFuncRef { .. }),
        _ => false,
    }
}

impl WasmModuleEmitter {
    /// Whether `class_name`'s chain of user classes ends at a built-in Error.
    pub(in crate::emit) fn extends_builtin_error(&self, class_name: &str) -> bool {
        let mut name = class_name;
        while let Some(parent) = self.class_parent_map.get(name) {
            if !self.user_classes.contains(parent) {
                return BUILTIN_ERROR_PARENTS.contains(&parent.as_str());
            }
            name = parent;
        }
        false
    }

    /// The built-in at the end of `class_name`'s chain of user classes, when it is one
    /// whose instances carry internal state that a plain object lacks.
    pub(in crate::emit) fn host_base_parent(&self, class_name: &str) -> Option<&'static str> {
        let mut name = class_name;
        while let Some(parent) = self.class_parent_map.get(name) {
            if !self.user_classes.contains(parent) {
                return HOST_BASE_PARENTS
                    .iter()
                    .copied()
                    .find(|base| *base == parent.as_str());
            }
            name = parent;
        }
        None
    }

    /// What `new` on an evaluation of `class_name` does for a built-in parent, as the
    /// `Expr::New` arm does for a declared class: the host base the instance is made
    /// from (or `undefined`), and the `init` bits of `__classCtor` (1: the implicit
    /// constructor forwards its args to the host base, 2: the parent is an Error,
    /// 4: that Error takes the forwarded message).
    pub(in crate::emit) fn builtin_base_init(&self, class_name: &str) -> (Expr, f64) {
        let ctor = self.class_ctor_map.get(class_name);
        let implicit = ctor.is_none() || self.implicit_ctor_classes.contains(class_name);
        let host = self.host_base_parent(class_name);
        let mut init = 0u8;
        if host.is_some() && implicit {
            init |= 1;
        }
        if self.extends_builtin_error(class_name) {
            init |= if implicit { 2 | 4 } else { 2 };
        }
        let base = host.map_or(Expr::Undefined, |h| Expr::String(h.to_string()));
        (base, f64::from(init))
    }
}

impl FuncEmitCtx<'_> {
    fn extends_builtin_error(&self, class_name: &str) -> bool {
        self.emitter.extends_builtin_error(class_name)
    }

    fn host_base_parent(&self, class_name: &str) -> Option<&'static str> {
        self.emitter.host_base_parent(class_name)
    }

    /// Whether `super(...)` up `class_name`'s chain of user classes ends at a built-in
    /// that takes its arguments.
    fn has_builtin_base(&self, class_name: &str) -> bool {
        self.extends_builtin_error(class_name) || self.host_base_parent(class_name).is_some()
    }

    pub(in crate::emit) fn builtin_base_init(&self, class_name: &str) -> (Expr, f64) {
        self.emitter.builtin_base_init(class_name)
    }

    /// Stack: [instance] -> [instance], with the built-in's constructor applied to
    /// `args` on the instance, as `super(...args)` does.
    fn emit_host_super_init(&mut self, func: &mut Function, args: &[Expr]) {
        self.emit_host_super_init_list(func, &Expr::Array(args.to_vec(), None));
    }

    /// `emit_host_super_init` with the argument list as one array-valued expression.
    fn emit_host_super_init_list(&mut self, func: &mut Function, list: &Expr) {
        self.emit_frame_begin(func, 2);
        func.instruction(&Instruction::LocalSet(self.temp_local));
        self.emit_slot_addr(func, 0);
        func.instruction(&Instruction::LocalGet(self.temp_local));
        func.instruction(&Instruction::I64Store(wasm_encoder::MemArg {
            offset: 0,
            align: 3,
            memory_index: 0,
        }));
        self.emit_store_arg(func, 1, list);
        self.emit_memcall(func, "host_super_init", 2);
    }

    /// Stack: [instance] -> [instance], with the instance's message set from `args[0]`
    /// as the Error constructor sets it. Every arg is evaluated before the message is
    /// converted; the rest (the options bag) only for their effects.
    fn emit_error_super_init(&mut self, func: &mut Function, args: &[Expr]) {
        self.emit_frame_begin(func, 2);
        func.instruction(&Instruction::LocalSet(self.temp_local));
        self.emit_slot_addr(func, 0);
        func.instruction(&Instruction::LocalGet(self.temp_local));
        func.instruction(&Instruction::I64Store(wasm_encoder::MemArg {
            offset: 0,
            align: 3,
            memory_index: 0,
        }));
        match args.first() {
            Some(msg) => self.emit_store_arg(func, 1, msg),
            None => self.emit_store_const(func, 1, f64::from_bits(TAG_UNDEFINED)),
        }
        for arg in args.iter().skip(1) {
            self.emit_expr(func, arg);
            func.instruction(&Instruction::Drop);
        }
        self.emit_memcall(func, "error_super_init", 2);
    }
}
