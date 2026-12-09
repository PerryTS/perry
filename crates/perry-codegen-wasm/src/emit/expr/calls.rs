//! Generic function calls (Expr::Call) including method-call sugar.
//!
//! Mechanically extracted from emit/expr.rs (#1102 follow-up split).
//! See `mod.rs` for the dispatcher that calls each `try_emit_expr_*`.

use super::*;

impl<'a> FuncEmitCtx<'a> {
    pub(super) fn try_emit_expr_calls(&mut self, func: &mut Function, expr: &Expr) -> bool {
        match expr {
            Expr::Call {
                callee,
                args,
                byte_offset,
                ..
            } => {
                // A direct callee's rest parameter receives its arguments as one array.
                let direct_idx = match callee.as_ref() {
                    Expr::FuncRef(id) => self.emitter.func_map.get(id).copied(),
                    Expr::ExternFuncRef { name, .. } => self
                        .emitter
                        .imported_func_indices
                        .get(&(self.emitter.current_mod_idx, name.clone()))
                        .or_else(|| self.emitter.func_name_map.get(name))
                        .copied(),
                    _ => None,
                };
                let packed = self.emitter.with_rest_packed(direct_idx, args);
                let args: &[Expr] = &packed;
                // Check for method call patterns: obj.method(args)
                if let Expr::PropertyGet {
                    object, property, ..
                } = callee.as_ref()
                {
                    // Namespace-import member call (`import * as W from "./mod";
                    // W.fn(args)`): resolve to a DIRECT wasm call of the source
                    // module's function — the same lowering `fn(args)` gets via
                    // a named import. Without this the callee fell through to
                    // the class-dispatch fallback with an undefined receiver
                    // and silently returned undefined (never executing fn).
                    if let Expr::ExternFuncRef { name, .. } = object.as_ref() {
                        let key = (
                            self.emitter.current_mod_idx,
                            format!("{}.{}", name, property),
                        );
                        if let Some(&idx) =
                            self.emitter.imported_ns_funcs.get(&key).copied().as_ref()
                        {
                            let packed = self.emitter.with_rest_packed(Some(idx), args);
                            let args: &[Expr] = &packed;
                            for arg in args {
                                self.emit_expr(func, arg);
                            }
                            // Pad-up / drop-excess — see the FuncRef arm below (#183).
                            if let Some(&expected) = self.emitter.func_param_counts.get(&idx) {
                                for _ in args.len()..expected {
                                    func.instruction(&Instruction::I64Const(TAG_UNDEFINED as i64));
                                }
                                for _ in expected..args.len() {
                                    func.instruction(&Instruction::Drop);
                                }
                            }
                            func.instruction(&Instruction::Call(idx));
                            self.emit_exception_guard(func);
                            if self.emitter.void_funcs.contains(&idx) {
                                func.instruction(&Instruction::I64Const(TAG_UNDEFINED as i64));
                            }
                            return true;
                        }
                    }
                    // console.log/warn/error
                    if let Expr::GlobalGet(_) = object.as_ref() {
                        match property.as_str() {
                            "log" => {
                                self.emit_console_call(func, "console_log", args);
                                return true;
                            }
                            "warn" => {
                                self.emit_console_call(func, "console_warn", args);
                                return true;
                            }
                            "error" => {
                                self.emit_console_call(func, "console_error", args);
                                return true;
                            }
                            _ => {}
                        }
                    }
                    // `C.m(args)` names a static method directly, as `StaticMethodCall`
                    // does; a tagged template (`` C.m`x` ``) reaches here in this shape.
                    if let Expr::ClassRef(class_name) = object.as_ref() {
                        let is_static = self
                            .emitter
                            .class_static_map
                            .get(class_name.as_str())
                            .is_some_and(|statics| statics.contains_key(property.as_str()));
                        if is_static {
                            self.emit_expr(
                                func,
                                &Expr::StaticMethodCall {
                                    byte_offset: *byte_offset,
                                    class_name: class_name.clone(),
                                    method_name: property.clone(),
                                    args: args.to_vec(),
                                },
                            );
                            return true;
                        }
                    }
                    // String/Array method calls: expr.method(args)
                    if self.emit_method_call(func, object, property, args) {
                        return true;
                    }

                    // Fallback: class/UI method dispatch via mem_call with stack-based buffer.
                    {
                        let method_name = property.as_str();
                        let global_receiver = matches!(object.as_ref(), Expr::GlobalGet(id)
                            if !self.emitter.global_map.contains_key(id));
                        if global_receiver {
                            // The host global is independent of its mutable globalThis property.
                            self.emit_frame_begin(func, 0);
                            self.emit_memcall(func, "global_receiver", 0);
                            func.instruction(&Instruction::LocalSet(self.temp_store_local));
                        }
                        self.emit_frame_begin(func, (args.len() + 1) as u32);
                        if global_receiver {
                            self.emit_slot_addr(func, 0);
                            func.instruction(&Instruction::LocalGet(self.temp_store_local));
                            func.instruction(&Instruction::I64Store(wasm_encoder::MemArg {
                                offset: 0,
                                align: 3,
                                memory_index: 0,
                            }));
                        } else {
                            self.emit_store_arg(func, 0, object);
                        }
                        for (i, arg) in args.iter().enumerate() {
                            self.emit_store_arg(func, (i + 1) as u32, arg);
                        }
                        self.emit_memcall(func, method_name, (args.len() + 1) as u32);
                        return true;
                    }
                }

                // `obj[key](args)`: read the method before evaluating arguments so side effects
                // in arguments cannot replace the callee, and keep `obj` as its receiver. The
                // runtime holds the method between the two calls under the address of the
                // outer frame's slot 0 (passed as a number), not as a handle.
                if let Expr::IndexGet { object, index, .. } = callee.as_ref() {
                    let mem = wasm_encoder::MemArg {
                        offset: 0,
                        align: 3,
                        memory_index: 0,
                    };
                    let sp = self.emitter.nan_temp_global;
                    self.emit_frame_begin(func, 2);
                    self.emit_frame_begin(func, 3);
                    // Inner slot 0 = the outer frame's slot 0 address, as an f64 number.
                    self.emit_slot_addr(func, 0);
                    func.instruction(&Instruction::GlobalGet(sp));
                    func.instruction(&Instruction::I32Const((3 + 2) * 8));
                    func.instruction(&Instruction::I32Sub);
                    func.instruction(&Instruction::F64ConvertI32U);
                    func.instruction(&Instruction::I64ReinterpretF64);
                    func.instruction(&Instruction::I64Store(mem));
                    self.emit_store_arg(func, 1, object);
                    self.emit_store_arg(func, 2, index);
                    self.emit_memcall(func, "method_ref_at", 3);
                    func.instruction(&Instruction::Drop);
                    self.emit_slot_addr(func, 0);
                    self.emit_slot_addr(func, 0);
                    func.instruction(&Instruction::F64ConvertI32U);
                    func.instruction(&Instruction::I64ReinterpretF64);
                    func.instruction(&Instruction::I64Store(mem));
                    self.emit_store_arg(func, 1, &Expr::Array(args.to_vec(), None));
                    self.emit_memcall(func, "method_ref_at_call", 2);
                    return true;
                }

                // Built-in timer globals (setTimeout/setInterval/clearTimeout/
                // clearInterval). These resolve to `Expr::ExternFuncRef` with no
                // entry in `func_name_map`, so without this intercept they fall
                // through to the ExternFuncRef arm below, which drops the args and
                // pushes `undefined` — the timer is never scheduled and the
                // callback never fires (#1323). Route them through the mem_call
                // bridge to `__memDispatch.set_timeout` / `set_interval` /
                // `clear_timeout` / `clear_interval` in wasm_runtime.js, mirroring
                // how fetch/closure_call dispatch. The set_* bridges take
                // (closure, delay) and return the timer id; the clear_* bridges
                // take (id). Trailing setTimeout(fn, delay, ...args) extras are
                // dropped (Node passes them to the callback — out of scope here).
                // #11826: a module-level TDZ `check_then` yields its value;
                // the plain check and the throw fall through to the unknown-
                // extern arm (args dropped, `undefined`).
                if let Expr::ExternFuncRef { name, .. } = callee.as_ref() {
                    // ToPropertyKey of a computed member name.
                    if matches!(
                        name.as_str(),
                        "js_to_property_key" | "js_object_literal_to_property_key"
                    ) && args.len() == 1
                    {
                        self.emit_frame_begin(func, 1);
                        self.emit_store_arg(func, 0, &args[0]);
                        self.emit_memcall(func, "to_property_key", 1);
                        return true;
                    }
                    if name == perry_hir::tdz_check::TDZ_CHECK_THEN {
                        if let Some(value) = args.get(2) {
                            self.emit_expr(func, value);
                        } else {
                            func.instruction(&Instruction::I64Const(TAG_UNDEFINED as i64));
                        }
                        return true;
                    }
                }
                if let Expr::ExternFuncRef { name, .. } = callee.as_ref() {
                    let timer = match name.as_str() {
                        "setTimeout" => Some(("set_timeout", 2u32)),
                        "setInterval" => Some(("set_interval", 2u32)),
                        "clearTimeout" => Some(("clear_timeout", 1u32)),
                        "clearInterval" => Some(("clear_interval", 1u32)),
                        // A literal that needs its own builder (a computed key, `__proto__`,
                        // a method using `super`) defines its keys and prototype through these.
                        "js_object_literal_define" | "js_object_literal_set_computed" => {
                            Some(("object_literal_define", 3u32))
                        }
                        "js_object_define_accessor" => {
                            Some(("object_literal_define_accessor", 4u32))
                        }
                        "js_object_literal_set_prototype" => {
                            Some(("object_literal_set_prototype", 2u32))
                        }
                        // The Set/Map `for...of` fast path's cursor (`map_set_delete_safe_for_of`
                        // in perry-hir).
                        "js_set_cursor_next" | "js_map_cursor_next" => {
                            Some(("collection_cursor_next", 3u32))
                        }
                        "js_set_compaction_epoch" | "js_map_compaction_epoch" => {
                            Some(("collection_cursor_epoch", 1u32))
                        }
                        // Emitted around that loop by `stmt::collection_cursor_release`.
                        "js_collection_cursor_release" => Some(("collection_cursor_release", 3u32)),
                        _ => None,
                    };
                    if let Some((bridge, arity)) = timer {
                        self.emit_frame_begin(func, arity);
                        for slot in 0..arity {
                            match args.get(slot as usize) {
                                Some(arg) => self.emit_store_arg(func, slot, arg),
                                None => {
                                    // Pad missing arg (e.g. setTimeout(fn)) with undefined.
                                    self.emit_slot_addr(func, slot);
                                    func.instruction(&Instruction::I64Const(TAG_UNDEFINED as i64));
                                    func.instruction(&Instruction::I64Store(
                                        wasm_encoder::MemArg {
                                            offset: 0,
                                            align: 3,
                                            memory_index: 0,
                                        },
                                    ));
                                }
                            }
                        }
                        // emit_memcall leaves the i64 result (timer id for set_*,
                        // NaN-boxed undefined for clear_*) on the stack, satisfying
                        // the call expression's value requirement.
                        self.emit_memcall(func, bridge, arity);
                        return true;
                    }
                }

                // A direct call takes its arguments on the operand stack. The dynamic arm
                // below evaluates them once, into its bridge frame.
                if matches!(
                    callee.as_ref(),
                    Expr::FuncRef(_) | Expr::ExternFuncRef { .. }
                ) {
                    for arg in args {
                        self.emit_expr(func, arg);
                    }
                }
                // Call the function — resolve target and pad missing optional args with undefined
                match callee.as_ref() {
                    Expr::FuncRef(id) => {
                        if let Some(&idx) = self.emitter.func_map.get(id) {
                            // Reconcile source arg count with callee arity. JS semantics
                            // allow a call to pass any number of args, but WASM `call`
                            // consumes exactly the declared param count. Pad up with
                            // `undefined` for missing optional args and drop excess
                            // evaluated args from the top of the operand stack, which
                            // would otherwise accumulate past the call and trip the
                            // validator at the enclosing `end` (#183).
                            if let Some(&expected) = self.emitter.func_param_counts.get(&idx) {
                                for _ in args.len()..expected {
                                    func.instruction(&Instruction::I64Const(TAG_UNDEFINED as i64));
                                }
                                for _ in expected..args.len() {
                                    func.instruction(&Instruction::Drop);
                                }
                            }
                            func.instruction(&Instruction::Call(idx));
                            self.emit_exception_guard(func);
                            // Void functions don't push a return value; push undefined
                            // so the caller always has a value on the stack.
                            if self.emitter.void_funcs.contains(&idx) {
                                func.instruction(&Instruction::I64Const(TAG_UNDEFINED as i64));
                            }
                        } else {
                            // Unknown function — push undefined
                            for _ in args {
                                func.instruction(&Instruction::Drop);
                            }
                            func.instruction(&Instruction::I64Const(TAG_UNDEFINED as i64));
                        }
                    }
                    Expr::ExternFuncRef {
                        name, return_type, ..
                    } => {
                        // Cross-module or FFI function call. The consumer's
                        // own import table wins (resolved through re-export
                        // chains); the whole-program name map is only a
                        // fallback, since its bare-name keys collide across
                        // modules. See FuncRef arm above for why both pad-up
                        // and drop-excess are required (#183).
                        let consumer_key = (self.emitter.current_mod_idx, name.clone());
                        if let Some(&idx) = self
                            .emitter
                            .imported_func_indices
                            .get(&consumer_key)
                            .or_else(|| self.emitter.func_name_map.get(name))
                        {
                            if let Some(&expected) = self.emitter.func_param_counts.get(&idx) {
                                for _ in args.len()..expected {
                                    func.instruction(&Instruction::I64Const(TAG_UNDEFINED as i64));
                                }
                                for _ in expected..args.len() {
                                    func.instruction(&Instruction::Drop);
                                }
                            }
                            func.instruction(&Instruction::Call(idx));
                            self.emit_exception_guard(func);
                            // Void functions don't push a return value, but call
                            // expressions always need a value on the stack. Push undefined.
                            if matches!(return_type, perry_hir::types::Type::Void)
                                || self.emitter.void_funcs.contains(&idx)
                            {
                                func.instruction(&Instruction::I64Const(TAG_UNDEFINED as i64));
                            }
                        } else {
                            for _ in args {
                                func.instruction(&Instruction::Drop);
                            }
                            func.instruction(&Instruction::I64Const(TAG_UNDEFINED as i64));
                        }
                    }
                    // `p.m(args)` on a proxy binding: the receiver is the proxy, and its
                    // `get` trap runs before the arguments are evaluated.
                    Expr::ProxyGet { proxy, key } => {
                        self.emit_method_ref_call(
                            func,
                            proxy,
                            key,
                            &Expr::Array(args.to_vec(), None),
                        );
                    }
                    _ => {
                        // Dynamic call via closure bridge: callee, then args, via mem_call
                        // for Firefox NaN safety.
                        self.emit_frame_begin(func, (args.len() + 1) as u32);
                        self.emit_store_arg(func, 0, callee);
                        for (i, arg) in args.iter().enumerate() {
                            self.emit_store_arg(func, (i + 1) as u32, arg);
                        }
                        match args.len() {
                            0 => {
                                self.emit_memcall(func, "closure_call_0", 1);
                            }
                            1 => {
                                self.emit_memcall(func, "closure_call_1", 2);
                            }
                            2 => {
                                self.emit_memcall(func, "closure_call_2", 3);
                            }
                            3 => {
                                self.emit_memcall(func, "closure_call_3", 4);
                            }
                            n => {
                                self.emit_memcall(func, "closure_call_n", n as u32 + 1);
                            }
                        }
                    }
                }
            }

            // `f(a, ...xs)` / `o.m(a, ...xs)`: the argument list is built as the array
            // literal `[a, ...xs]` would be, then applied by the host.
            Expr::CallSpread { callee, args, .. } => {
                let list = Expr::ArraySpread(
                    args.iter()
                        .map(|arg| match arg {
                            CallArg::Expr(e) => ArrayElement::Expr(e.clone()),
                            CallArg::Spread(e) => ArrayElement::Spread(e.clone()),
                        })
                        .collect(),
                );
                // `p.m(...args)` reads `m` before evaluating the spread arguments.
                if let Expr::ProxyGet { proxy, key } = callee.as_ref() {
                    self.emit_method_ref_call(func, proxy, key, &list);
                    return true;
                }
                // A namespace import's function is called as the value `W.f` reads.
                let ns_func = |object: &Expr, property: &str| {
                    matches!(object, Expr::ExternFuncRef { name, .. }
                        if self.emitter.imported_ns_funcs.contains_key(
                            &(self.emitter.current_mod_idx, format!("{name}.{property}"))))
                };
                let member = match callee.as_ref() {
                    Expr::PropertyGet {
                        object, property, ..
                    } if !ns_func(object, property) => Some((
                        object,
                        Expr::String(property.clone()),
                        Some(property.as_str()),
                    )),
                    Expr::IndexGet { object, index, .. } => Some((object, (**index).clone(), None)),
                    _ => None,
                };
                if let Some((object, name, property)) = member {
                    // HIR keeps `console.<m>` collapsed onto the unresolved global.
                    let unresolved_global = matches!(object.as_ref(), Expr::GlobalGet(id)
                        if !self.emitter.global_map.contains_key(id));
                    if unresolved_global
                        && matches!(property, Some("log" | "info" | "warn" | "error" | "debug"))
                    {
                        self.emit_frame_begin(func, 2);
                        self.emit_store_arg(func, 0, &name);
                        self.emit_store_arg(func, 1, &list);
                        self.emit_memcall(func, "console_call_spread", 2);
                        return true;
                    }
                    if unresolved_global {
                        self.emit_frame_begin(func, 0);
                        self.emit_memcall(func, "global_receiver", 0);
                        func.instruction(&Instruction::LocalSet(self.temp_store_local));
                    }
                    self.emit_frame_begin(func, 3);
                    if unresolved_global {
                        self.emit_slot_addr(func, 0);
                        func.instruction(&Instruction::LocalGet(self.temp_store_local));
                        func.instruction(&Instruction::I64Store(wasm_encoder::MemArg {
                            offset: 0,
                            align: 3,
                            memory_index: 0,
                        }));
                    } else {
                        self.emit_store_arg(func, 0, object);
                    }
                    self.emit_store_arg(func, 1, &name);
                    self.emit_store_arg(func, 2, &list);
                    self.emit_memcall(func, "method_call_spread", 3);
                } else {
                    self.emit_frame_begin(func, 2);
                    self.emit_store_arg(func, 0, callee);
                    self.emit_store_arg(func, 1, &list);
                    self.emit_memcall(func, "closure_call_spread", 2);
                }
            }

            _ => return false,
        }
        true
    }

    /// Reads `object[key]` via `method_ref`, then evaluates `args` and invokes via
    /// `method_ref_call`, preserving callee-before-arguments evaluation order.
    fn emit_method_ref_call(
        &mut self,
        func: &mut Function,
        object: &Expr,
        key: &Expr,
        args: &Expr,
    ) {
        self.emit_frame_begin(func, 2);
        self.emit_frame_begin(func, 2);
        self.emit_store_arg(func, 0, object);
        self.emit_store_arg(func, 1, key);
        self.emit_memcall(func, "method_ref", 2);
        func.instruction(&Instruction::LocalSet(self.temp_store_local));
        self.emit_slot_addr(func, 0);
        func.instruction(&Instruction::LocalGet(self.temp_store_local));
        func.instruction(&Instruction::I64Store(wasm_encoder::MemArg {
            offset: 0,
            align: 3,
            memory_index: 0,
        }));
        self.emit_store_arg(func, 1, args);
        self.emit_memcall(func, "method_ref_call", 2);
    }
}
