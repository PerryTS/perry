//! Object/property/index emission: object literals, spread, get/set/update, keys/values/entries, delete, in.
//!
//! Mechanically extracted from emit/expr.rs (#1102 follow-up split).
//! See `mod.rs` for the dispatcher that calls each `try_emit_expr_*`.

use super::*;

/// The bridge an own-property reflection call or a proxy operation runs, with its
/// arguments in order. WASM and async (JS) bodies call the same one.
pub(in crate::emit) fn reflection_bridge(expr: &Expr) -> Option<(&'static str, Vec<&Expr>)> {
    Some(match expr {
        Expr::ObjectGetOwnPropertyDescriptor(obj, key) => {
            ("object_get_own_property_descriptor", vec![obj, key])
        }
        Expr::ObjectGetOwnPropertyDescriptors(obj) => {
            ("object_get_own_property_descriptors", vec![obj])
        }
        Expr::ObjectGetOwnPropertyNames(obj) => ("object_get_own_property_names", vec![obj]),
        Expr::ObjectGetOwnPropertySymbols(obj) => ("object_get_own_property_symbols", vec![obj]),
        Expr::ObjectHasOwn(obj, key) => ("object_has_own", vec![obj, key]),
        Expr::ReflectHas { target, key } => ("reflect_has", vec![target, key]),
        Expr::ReflectOwnKeys(target) => ("reflect_own_keys", vec![target]),
        Expr::ReflectGetOwnPropertyDescriptor { target, key } => {
            ("reflect_get_own_property_descriptor", vec![target, key])
        }
        Expr::ReflectDefineProperty {
            target,
            key,
            descriptor,
        } => ("reflect_define_property", vec![target, key, descriptor]),
        Expr::ReflectGet {
            target,
            key,
            receiver,
        } => ("reflect_get", vec![target, key, receiver]),
        Expr::ReflectSet {
            target,
            key,
            value,
            receiver,
        } => ("reflect_set", vec![target, key, value, receiver]),
        Expr::ReflectDelete { target, key } => ("reflect_delete_property", vec![target, key]),
        Expr::ReflectIsExtensible(target) => ("reflect_is_extensible", vec![target]),
        Expr::ReflectPreventExtensions(target) => ("reflect_prevent_extensions", vec![target]),
        Expr::ReflectSetPrototypeOf { target, proto } => {
            ("reflect_set_prototype_of", vec![target, proto])
        }
        Expr::ProxyNew { target, handler } => ("proxy_new", vec![target, handler]),
        Expr::ProxyRevocable { target, handler } => ("proxy_revocable", vec![target, handler]),
        Expr::ProxyRevoke(proxy) => ("proxy_revoke", vec![proxy]),
        Expr::ProxyGet { proxy, key } => ("object_get_dynamic", vec![proxy, key]),
        Expr::ProxyHas { proxy, key } => ("reflect_has", vec![proxy, key]),
        Expr::ProxyDelete { proxy, key } => ("proxy_delete", vec![proxy, key]),
        Expr::ProxyApply { proxy, args } => (
            "proxy_apply",
            std::iter::once(&**proxy).chain(args).collect(),
        ),
        Expr::ProxyConstruct { proxy, args } => (
            "proxy_construct",
            std::iter::once(&**proxy).chain(args).collect(),
        ),
        _ => return None,
    })
}

impl<'a> FuncEmitCtx<'a> {
    pub(super) fn try_emit_expr_objects(&mut self, func: &mut Function, expr: &Expr) -> bool {
        if let Some((bridge, args)) = reflection_bridge(expr) {
            self.emit_frame_begin(func, args.len() as u32);
            for (slot, arg) in args.iter().enumerate() {
                self.emit_store_arg(func, slot as u32, arg);
            }
            self.emit_memcall(func, bridge, args.len() as u32);
            return true;
        }
        match expr {
            // `super[key](args)` in an object-literal method: `home` is the literal, and
            // the lookup starts at its [[Prototype]]. A class method's home is its class.
            // The method is read before the arguments are evaluated, as in `o.m(args)`.
            Expr::ObjectSuperMethodCall {
                home,
                key,
                receiver,
                args,
                ..
            } if self.current_class.is_none() => {
                // Call frame: 0 the callee read below, 1 receiver, 2 key, 3 args.
                self.emit_frame_begin(func, 4);
                self.emit_store_arg(func, 1, receiver);
                self.emit_frame_begin(func, 3);
                self.emit_store_arg(func, 0, home);
                self.emit_store_arg(func, 1, receiver);
                self.emit_store_arg(func, 2, key);
                self.emit_memcall(func, "object_super_get", 3);
                func.instruction(&Instruction::LocalSet(self.temp_store_local));
                self.emit_slot_addr(func, 0);
                func.instruction(&Instruction::LocalGet(self.temp_store_local));
                func.instruction(&Instruction::I64Store(wasm_encoder::MemArg {
                    offset: 0,
                    align: 3,
                    memory_index: 0,
                }));
                // The key names the callee in the TypeError; a computed one is not evaluated twice.
                match key.as_ref() {
                    Expr::String(_) => self.emit_store_arg(func, 2, key),
                    _ => self.emit_store_const(func, 2, f64::from_bits(TAG_UNDEFINED)),
                }
                self.emit_store_arg(func, 3, &Expr::Array(args.clone(), None));
                self.emit_memcall(func, "class_super_call", 4);
            }
            // `super[key]` read; `home` is an object literal or a class method's home.
            Expr::ObjectSuperPropertyGet {
                home,
                key,
                receiver,
            } => {
                self.emit_frame_begin(func, 3);
                self.emit_store_arg(func, 0, home);
                self.emit_store_arg(func, 1, receiver);
                self.emit_store_arg(func, 2, key);
                self.emit_memcall(func, "object_super_get", 3);
            }
            Expr::ObjectCreate(proto, props) => {
                self.emit_frame_begin(func, 2);
                self.emit_store_arg(func, 0, proto);
                match props {
                    Some(props) => self.emit_store_arg(func, 1, props),
                    None => self.emit_store_const(func, 1, f64::from_bits(TAG_UNDEFINED)),
                }
                self.emit_memcall(func, "object_create", 2);
            }
            Expr::ObjectDefineProperty(obj, key, desc) => {
                self.emit_frame_begin(func, 3);
                self.emit_store_arg(func, 0, obj);
                self.emit_store_arg(func, 1, key);
                self.emit_store_arg(func, 2, desc);
                self.emit_memcall(func, "object_define_property", 3);
            }
            Expr::ObjectDefineProperties(obj, props) => {
                self.emit_frame_begin(func, 2);
                self.emit_store_arg(func, 0, obj);
                self.emit_store_arg(func, 1, props);
                self.emit_memcall(func, "object_define_properties", 2);
            }
            Expr::ObjectSetPrototypeOf(obj, proto) => {
                self.emit_frame_begin(func, 2);
                self.emit_store_arg(func, 0, obj);
                self.emit_store_arg(func, 1, proto);
                self.emit_memcall(func, "object_set_prototype_of", 2);
            }
            Expr::ObjectGetPrototypeOf(obj) => {
                self.emit_frame_begin(func, 1);
                self.emit_store_arg(func, 0, obj);
                self.emit_memcall(func, "object_get_prototype_of", 1);
            }
            Expr::ReflectGetPrototypeOf(obj) => {
                self.emit_frame_begin(func, 1);
                self.emit_store_arg(func, 0, obj);
                self.emit_memcall(func, "reflect_get_prototype_of", 1);
            }
            Expr::ObjectIs(a, b) => {
                self.emit_frame_begin(func, 2);
                self.emit_store_arg(func, 0, a);
                self.emit_store_arg(func, 1, b);
                self.emit_memcall(func, "object_is", 2);
            }
            Expr::Object(fields) => {
                self.emit_frame_begin(func, 0);
                self.emit_memcall(func, "object_new", 0);
                // Stack: [handle as i64]
                for (key, val) in fields {
                    // object_set(handle, key, value) returns handle (chaining)
                    let key_id = self
                        .emitter
                        .string_map
                        .get(key.as_str())
                        .copied()
                        .unwrap_or(0);
                    let key_bits = (STRING_TAG << 48) | (key_id as u64);
                    // Save handle from stack to temp_local, then store via emit_slot_addr
                    func.instruction(&Instruction::LocalSet(self.temp_local));
                    self.emit_frame_begin(func, 3);
                    // Store handle to slot 0
                    self.emit_slot_addr(func, 0);
                    func.instruction(&Instruction::LocalGet(self.temp_local));
                    func.instruction(&Instruction::I64Store(wasm_encoder::MemArg {
                        offset: 0,
                        align: 3,
                        memory_index: 0,
                    }));
                    // Store key string to slot 1
                    self.emit_slot_addr(func, 1);
                    func.instruction(&Instruction::I64Const(key_bits as i64));
                    func.instruction(&Instruction::I64Store(wasm_encoder::MemArg {
                        offset: 0,
                        align: 3,
                        memory_index: 0,
                    }));
                    // Store value to slot 2
                    self.emit_store_arg(func, 2, val);
                    self.emit_memcall(func, "object_set", 3);
                }
                // Handle is on stack from last object_set (or object_new if no fields)
            }

            // --- Object spread ---
            Expr::ObjectSpread { parts } => {
                self.emit_frame_begin(func, 0);
                self.emit_memcall(func, "object_new", 0);
                for part in parts {
                    if let ObjectPart::Computed { key, value } = part {
                        // `[key]: value`: key, then value, then the store.
                        self.emit_frame_begin(func, 3);
                        func.instruction(&Instruction::LocalSet(self.temp_local));
                        self.emit_slot_addr(func, 0);
                        func.instruction(&Instruction::LocalGet(self.temp_local));
                        func.instruction(&Instruction::I64Store(wasm_encoder::MemArg {
                            offset: 0,
                            align: 3,
                            memory_index: 0,
                        }));
                        self.emit_store_arg(func, 1, key);
                        self.emit_store_arg(func, 2, value);
                        self.emit_memcall(func, "object_set", 3);
                    } else if let ObjectPart::Define(key, val) = part {
                        let key_id = self
                            .emitter
                            .string_map
                            .get(key.as_str())
                            .copied()
                            .unwrap_or(0);
                        let key_bits = (STRING_TAG << 48) | (key_id as u64);
                        self.emit_frame_begin(func, 3);
                        func.instruction(&Instruction::LocalSet(self.temp_local));
                        self.emit_slot_addr(func, 0);
                        func.instruction(&Instruction::LocalGet(self.temp_local));
                        func.instruction(&Instruction::I64Store(wasm_encoder::MemArg {
                            offset: 0,
                            align: 3,
                            memory_index: 0,
                        }));
                        self.emit_store_const(func, 1, f64::from_bits(key_bits));
                        self.emit_store_arg(func, 2, val);
                        self.emit_memcall(func, "object_set", 3);
                    } else if let ObjectPart::Spread(val) = part {
                        self.emit_frame_begin(func, 2);
                        func.instruction(&Instruction::LocalSet(self.temp_local));
                        self.emit_slot_addr(func, 0);
                        func.instruction(&Instruction::LocalGet(self.temp_local));
                        func.instruction(&Instruction::I64Store(wasm_encoder::MemArg {
                            offset: 0,
                            align: 3,
                            memory_index: 0,
                        }));
                        self.emit_store_arg(func, 1, val);
                        self.emit_memcall(func, "object_assign", 2);
                    }
                }
            }

            Expr::ObjectAssign { target, sources } => {
                self.emit_expr(func, target);
                for source in sources {
                    self.emit_frame_begin(func, 2);
                    func.instruction(&Instruction::LocalSet(self.temp_local));
                    self.emit_slot_addr(func, 0);
                    func.instruction(&Instruction::LocalGet(self.temp_local));
                    func.instruction(&Instruction::I64Store(wasm_encoder::MemArg {
                        offset: 0,
                        align: 3,
                        memory_index: 0,
                    }));
                    self.emit_store_arg(func, 1, source);
                    self.emit_memcall(func, "object_assign", 2);
                }
            }

            Expr::PropertyGet {
                object, property, ..
            } => {
                // Namespace-import member read (`import * as W; W.MEMBER`):
                // the object lowers to ExternFuncRef("W"), which as a value is
                // undefined — resolve the member against the source module's
                // promoted-let global instead (registered under the dotted key
                // in compile.rs). Must run before every other special case,
                // including .length: `W.length` is a module member here, not
                // a string/array length.
                if let Expr::ExternFuncRef { name, .. } = object.as_ref() {
                    if self.emit_namespace_class_member(func, name, property) {
                        return true;
                    }
                    let key = (
                        self.emitter.current_mod_idx,
                        format!("{}.{}", name, property),
                    );
                    if let Some(&gidx) = self.emitter.imported_var_globals.get(&key) {
                        func.instruction(&Instruction::GlobalGet(gidx));
                        return true;
                    }
                    // Member is an exported FUNCTION used as a value
                    // (`const f = W.fn`): wrap in a zero-capture closure,
                    // mirroring the ExternFuncRef value arm in classes.rs.
                    // (Direct calls take the fast path in calls.rs instead.)
                    if let Some(&func_idx) = self.emitter.imported_ns_funcs.get(&key) {
                        self.emit_function_value(func, func_idx);
                        return true;
                    }
                }
                // Unresolved-global members are properties of the host global.
                if let Expr::GlobalGet(id) = object.as_ref() {
                    if !self.emitter.global_map.contains_key(id) {
                        let key_id = self
                            .emitter
                            .string_map
                            .get(property.as_str())
                            .copied()
                            .unwrap_or(0);
                        self.emit_frame_begin(func, 1);
                        self.emit_store_const(
                            func,
                            0,
                            f64::from_bits((STRING_TAG << 48) | (key_id as u64)),
                        );
                        self.emit_memcall(func, "global_property", 1);
                        return true;
                    }
                }
                // Special case: .length uses string_len which handles both strings and arrays
                if property == "length" {
                    self.emit_frame_begin(func, 1);
                    self.emit_store_arg(func, 0, object);
                    self.emit_memcall(func, "string_len", 1);
                    return true;
                }
                self.emit_expr(func, object);
                let key_id = self
                    .emitter
                    .string_map
                    .get(property.as_str())
                    .copied()
                    .unwrap_or(0);
                let key_bits = (STRING_TAG << 48) | (key_id as u64);
                // Use class_get_field (works for both plain objects and class instances)
                self.emit_frame_begin(func, 2);
                func.instruction(&Instruction::LocalSet(self.temp_local));
                self.emit_slot_addr(func, 0);
                func.instruction(&Instruction::LocalGet(self.temp_local));
                func.instruction(&Instruction::I64Store(wasm_encoder::MemArg {
                    offset: 0,
                    align: 3,
                    memory_index: 0,
                }));
                self.emit_store_const(func, 1, f64::from_bits(key_bits));
                self.emit_memcall(func, "class_get_field", 2);
            }
            Expr::PropertySet {
                object,
                property,
                value,
                ..
            } => {
                self.emit_expr(func, object);
                let key_id = self
                    .emitter
                    .string_map
                    .get(property.as_str())
                    .copied()
                    .unwrap_or(0);
                let key_bits = (STRING_TAG << 48) | (key_id as u64);
                // Use class_set_field (works for both plain objects and class instances)
                self.emit_frame_begin(func, 3);
                func.instruction(&Instruction::LocalSet(self.temp_local));
                self.emit_slot_addr(func, 0);
                func.instruction(&Instruction::LocalGet(self.temp_local));
                func.instruction(&Instruction::I64Store(wasm_encoder::MemArg {
                    offset: 0,
                    align: 3,
                    memory_index: 0,
                }));
                self.emit_store_const(func, 1, f64::from_bits(key_bits));
                self.emit_store_arg(func, 2, value);
                self.emit_memcall_void(func, "class_set_field", 3);
                // class_set_field is void; push the object back for chaining
                self.emit_expr(func, object);
            }
            Expr::PropertyUpdate {
                object,
                property,
                op,
                prefix,
                ..
            } => {
                let key_id = self
                    .emitter
                    .string_map
                    .get(property.as_str())
                    .copied()
                    .unwrap_or(0);
                let key_bits = (STRING_TAG << 48) | (key_id as u64);
                self.emit_frame_begin(func, 3);
                self.emit_store_arg(func, 0, object);
                self.emit_store_const(func, 1, f64::from_bits(key_bits));
                self.emit_member_update(func, "class_get_field", "class_set_field", op, *prefix);
            }

            Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } => {
                self.emit_frame_begin(func, 2);
                self.emit_store_arg(func, 0, object);
                self.emit_store_arg(func, 1, index);
                self.emit_memcall(func, "object_get_dynamic", 2);
            }
            Expr::IndexSet {
                object,
                index,
                value,
                ..
            } => {
                self.emit_frame_begin(func, 3);
                self.emit_store_arg(func, 0, object);
                self.emit_store_arg(func, 1, index);
                // Preserve assignment-expression semantics by returning the
                // assigned value after the dynamic write.  Keep the current
                // object -> index -> value evaluation order, but save the
                // value in a temp local so the void bridge call can consume the
                // frame without losing the expression result.
                self.emit_expr(func, value);
                func.instruction(&Instruction::LocalSet(self.temp_store_local));
                self.emit_slot_addr(func, 2);
                func.instruction(&Instruction::LocalGet(self.temp_store_local));
                func.instruction(&Instruction::I64Store(wasm_encoder::MemArg {
                    offset: 0,
                    align: 3,
                    memory_index: 0,
                }));
                self.emit_memcall_void(func, "object_set_dynamic", 3);
                func.instruction(&Instruction::LocalGet(self.temp_store_local));
            }
            // #5016: assignment PutValue for property/index references
            // (`obj.prop = v` / `obj[i] = v`). The HIR lowers BOTH member-write
            // forms to `PutValueSet`; without this arm it fell through to the
            // `_ => TAG_UNDEFINED` catch-all and the write was silently dropped
            // — module-level array element mutation (the recommended mutable
            // state pattern) appeared immutable on the web/wasm target.
            //
            // Mirror the pre-`PutValueSet` lowering split so behavior matches
            // the still-handled `PropertySet`/`IndexSet` arms: a string-literal
            // key (`obj.prop = v`) routes through `class_set_field` so class
            // getters/setters still fire; any other key (`obj[i] = v`) routes
            // through `object_set_dynamic`. Both return the assigned RHS value
            // to preserve assignment-expression semantics.
            Expr::PutValueSet {
                target, key, value, ..
            } => {
                if let Expr::String(property) = key.as_ref() {
                    let key_id = self
                        .emitter
                        .string_map
                        .get(property.as_str())
                        .copied()
                        .unwrap_or(0);
                    let key_bits = (STRING_TAG << 48) | (key_id as u64);
                    self.emit_frame_begin(func, 3);
                    self.emit_store_arg(func, 0, target);
                    self.emit_store_const(func, 1, f64::from_bits(key_bits));
                    self.emit_expr(func, value);
                    func.instruction(&Instruction::LocalSet(self.temp_store_local));
                    self.emit_slot_addr(func, 2);
                    func.instruction(&Instruction::LocalGet(self.temp_store_local));
                    func.instruction(&Instruction::I64Store(wasm_encoder::MemArg {
                        offset: 0,
                        align: 3,
                        memory_index: 0,
                    }));
                    self.emit_memcall_void(func, "class_set_field", 3);
                    func.instruction(&Instruction::LocalGet(self.temp_store_local));
                } else {
                    self.emit_frame_begin(func, 3);
                    self.emit_store_arg(func, 0, target);
                    self.emit_store_arg(func, 1, key);
                    self.emit_expr(func, value);
                    func.instruction(&Instruction::LocalSet(self.temp_store_local));
                    self.emit_slot_addr(func, 2);
                    func.instruction(&Instruction::LocalGet(self.temp_store_local));
                    func.instruction(&Instruction::I64Store(wasm_encoder::MemArg {
                        offset: 0,
                        align: 3,
                        memory_index: 0,
                    }));
                    self.emit_memcall_void(func, "object_set_dynamic", 3);
                    func.instruction(&Instruction::LocalGet(self.temp_store_local));
                }
            }
            Expr::IndexUpdate {
                object,
                index,
                op,
                prefix,
                ..
            } => {
                self.emit_frame_begin(func, 3);
                self.emit_store_arg(func, 0, object);
                self.emit_store_arg(func, 1, index);
                self.emit_member_update(
                    func,
                    "object_get_dynamic",
                    "object_set_dynamic",
                    op,
                    *prefix,
                );
            }

            // `for (k in o)` walks the snapshot this returns (see `lower/stmt_loops.rs`).
            Expr::ForInKeys(obj) => {
                self.emit_frame_begin(func, 1);
                self.emit_store_arg(func, 0, obj);
                self.emit_memcall(func, "for_in_keys", 1);
            }
            Expr::ObjectKeys(obj) => {
                self.emit_frame_begin(func, 1);
                self.emit_store_arg(func, 0, obj);
                self.emit_memcall(func, "object_keys", 1);
            }
            Expr::ObjectValues(obj) => {
                self.emit_frame_begin(func, 1);
                self.emit_store_arg(func, 0, obj);
                self.emit_memcall(func, "object_values", 1);
            }
            Expr::ObjectEntries(obj) => {
                self.emit_frame_begin(func, 1);
                self.emit_store_arg(func, 0, obj);
                self.emit_memcall(func, "object_entries", 1);
            }
            Expr::ObjectRest {
                object,
                exclude_keys,
                computed_keys,
            } => {
                let keys = exclude_keys
                    .iter()
                    .cloned()
                    .map(Expr::String)
                    .chain(computed_keys.iter().cloned())
                    .collect();
                self.emit_frame_begin(func, 2);
                self.emit_store_arg(func, 0, object);
                self.emit_store_arg(func, 1, &Expr::Array(keys, None));
                self.emit_memcall(func, "object_rest", 2);
            }
            Expr::Delete(expr) => match expr.as_ref() {
                Expr::PropertyGet {
                    object, property, ..
                } => {
                    self.emit_expr(func, object);
                    let key_id = self
                        .emitter
                        .string_map
                        .get(property.as_str())
                        .copied()
                        .unwrap_or(0);
                    let key_bits = (STRING_TAG << 48) | (key_id as u64);
                    self.emit_frame_begin(func, 2);
                    func.instruction(&Instruction::LocalSet(self.temp_local));
                    self.emit_slot_addr(func, 0);
                    func.instruction(&Instruction::LocalGet(self.temp_local));
                    func.instruction(&Instruction::I64Store(wasm_encoder::MemArg {
                        offset: 0,
                        align: 3,
                        memory_index: 0,
                    }));
                    self.emit_store_const(func, 1, f64::from_bits(key_bits));
                    self.emit_memcall_void(func, "object_delete", 2);
                    func.instruction(&Instruction::I64Const(TAG_TRUE as i64));
                }
                Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } => {
                    self.emit_frame_begin(func, 2);
                    self.emit_store_arg(func, 0, object);
                    self.emit_store_arg(func, 1, index);
                    self.emit_memcall_void(func, "object_delete_dynamic", 2);
                    func.instruction(&Instruction::I64Const(TAG_TRUE as i64));
                }
                _ => {
                    func.instruction(&Instruction::I64Const(TAG_TRUE as i64));
                }
            },
            Expr::ObjectCoerce(val) => {
                self.emit_frame_begin(func, 1);
                self.emit_store_arg(func, 0, val);
                self.emit_memcall(func, "object_coerce", 1);
            }
            Expr::SymbolFor(key) => {
                self.emit_frame_begin(func, 1);
                self.emit_store_arg(func, 0, key);
                self.emit_memcall(func, "symbol_for", 1);
            }
            Expr::WellKnownSymbol(name) => {
                self.emit_frame_begin(func, 1);
                self.emit_store_arg(func, 0, &Expr::String(name.to_string()));
                self.emit_memcall(func, "symbol_well_known", 1);
            }
            Expr::SymbolNew(desc) => {
                let argc = desc.is_some() as u32;
                self.emit_frame_begin(func, argc);
                if let Some(desc) = desc {
                    self.emit_store_arg(func, 0, desc);
                }
                self.emit_memcall(func, "symbol_new", argc);
            }
            Expr::SymbolKeyFor(sym) => {
                self.emit_frame_begin(func, 1);
                self.emit_store_arg(func, 0, sym);
                self.emit_memcall(func, "symbol_key_for", 1);
            }
            Expr::In { property, object } => {
                // JS evaluates the property before the object.
                let (object, bridge) = match object.as_ref() {
                    Expr::ObjectCoerce(inner) => (inner.as_ref(), "object_coerce_has_property"),
                    other => (other, "object_has_property"),
                };
                self.emit_frame_begin(func, 2);
                self.emit_store_arg(func, 1, property);
                self.emit_store_arg(func, 0, object);
                self.emit_memcall_i32(func, bridge, 2);
                // Convert i32 to NaN-boxed boolean
                func.instruction(&Instruction::If(wasm_encoder::BlockType::Result(
                    ValType::I64,
                )));
                func.instruction(&Instruction::I64Const(TAG_TRUE as i64));
                func.instruction(&Instruction::Else);
                func.instruction(&Instruction::I64Const(TAG_FALSE as i64));
                func.instruction(&Instruction::End);
            }

            _ => return false,
        }
        true
    }

    /// `++`/`--` on a member whose base and key already sit in slots 0 and 1 of
    /// an open three-slot frame. Base and key are evaluated once, so the read
    /// and the write hit the same object; the getter's frame copies them from
    /// the open frame, whose memory outlives any nested call, because the fixed
    /// temp locals do not survive the expressions that produced them. Slot 2
    /// carries the updated value to `setter`; the result is the updated value
    /// for prefix and the old one for postfix. The old value goes through
    /// `number_coerce` first, so `null`, booleans and strings update as numbers
    /// instead of as NaN-box bits.
    fn emit_member_update(
        &mut self,
        func: &mut Function,
        getter: &str,
        setter: &str,
        op: &BinaryOp,
        prefix: bool,
    ) {
        let outer = self.current_frame_size;
        self.emit_frame_begin(func, 2);
        for slot in 0..2 {
            self.emit_slot_addr(func, slot);
            func.instruction(&Instruction::GlobalGet(self.emitter.nan_temp_global));
            func.instruction(&Instruction::I32Const(((2 + outer - slot) * 8) as i32));
            func.instruction(&Instruction::I32Sub);
            func.instruction(&Instruction::I64Load(wasm_encoder::MemArg {
                offset: 0,
                align: 3,
                memory_index: 0,
            }));
            func.instruction(&Instruction::I64Store(wasm_encoder::MemArg {
                offset: 0,
                align: 3,
                memory_index: 0,
            }));
        }
        self.emit_memcall(func, getter, 2);
        func.instruction(&Instruction::LocalSet(self.temp_local));
        self.emit_frame_begin(func, 1);
        self.emit_slot_addr(func, 0);
        func.instruction(&Instruction::LocalGet(self.temp_local));
        func.instruction(&Instruction::I64Store(wasm_encoder::MemArg {
            offset: 0,
            align: 3,
            memory_index: 0,
        }));
        self.emit_memcall(func, "number_coerce", 1);
        func.instruction(&Instruction::LocalTee(self.temp_local));
        func.instruction(&Instruction::F64ReinterpretI64);
        func.instruction(&f64_const(1.0));
        func.instruction(&match op {
            BinaryOp::Sub => Instruction::F64Sub,
            _ => Instruction::F64Add,
        });
        func.instruction(&Instruction::I64ReinterpretF64);
        func.instruction(&Instruction::LocalSet(self.temp_result_local));
        self.emit_slot_addr(func, 2);
        func.instruction(&Instruction::LocalGet(self.temp_result_local));
        func.instruction(&Instruction::I64Store(wasm_encoder::MemArg {
            offset: 0,
            align: 3,
            memory_index: 0,
        }));
        self.emit_memcall_void(func, setter, 3);
        func.instruction(&Instruction::LocalGet(if prefix {
            self.temp_result_local
        } else {
            self.temp_local
        }));
    }
}
