//! Private names (`#x`): the guarded member accesses and `#x in obj`.
//!
//! HIR names a private member by a per-class storage key
//! (`perry_hir::private_names`) and wraps its receiver in `Expr::PrivateGuard`.
//! The web target keeps a class's private elements under their source names
//! (`#x`), as its class definitions register them, so a member read through a
//! guard is named by the guard's `field_name`. WASM and async (JS) bodies share
//! both helpers.

use super::*;

/// The name the web target keeps instance private field or method `name` (`#x`) of
/// class `class_name` under: `#x@Class`, so a subclass that declares its own `#x` has
/// its own element. `__hasPrivate` and `__privateSourceName` in `wasm_runtime.js` spell
/// it the same way. A static element is a property of its class value, already one
/// per class, and keeps its source name.
pub(in crate::emit) fn private_instance_key(name: &str, class_name: &str) -> String {
    format!("{name}@{class_name}")
}

/// Whether class method `name` is a private method (`#m`). A private name is `#` and an
/// identifier, so a public method whose computed key starts with `#` but is no identifier
/// (`["#x@y"]() {}`) keeps its key.
pub(in crate::emit) fn is_private_method_name(name: &str) -> bool {
    name.strip_prefix('#').is_some_and(|id| {
        !id.is_empty()
            && id
                .chars()
                .all(|c| c == '_' || c == '$' || c.is_alphanumeric())
    })
}

/// The name a private-name guard's member is stored under: `private_instance_key`
/// for an instance element, the source name for a static one (`op` bit 2).
pub(in crate::emit) fn private_stored_name(guard: &Expr) -> Option<String> {
    match guard {
        Expr::PrivateGuard {
            field_name,
            class_name,
            op,
            ..
        } if op & 2 == 0 => Some(private_instance_key(field_name, class_name)),
        Expr::PrivateGuard { field_name, .. } => Some(field_name.clone()),
        _ => None,
    }
}

/// The same member access named by its stored name (`private_stored_name`), when
/// `expr` is a member access, destructuring target or method call whose receiver is
/// a private-name guard.
pub(in crate::emit) fn private_member_by_source_name(expr: &Expr) -> Option<Expr> {
    fn source_name(object: &Expr, property: &str) -> Option<String> {
        private_stored_name(object).filter(|name| name != property)
    }
    // The guarded property, found by reference: almost every expression emitted passes
    // through here, and cloning each one's subtree at every level of the recursive
    // emission would copy a deep expression quadratically.
    let (object, property) = match expr {
        Expr::PropertyGet {
            object, property, ..
        }
        | Expr::PropertySet {
            object, property, ..
        }
        | Expr::PropertyUpdate {
            object, property, ..
        } => (object.as_ref(), property),
        // A destructuring target (`[this.#x] = xs`).
        Expr::PutValueSet { target, key, .. } => match key.as_ref() {
            Expr::String(property) => (target.as_ref(), property),
            _ => return None,
        },
        Expr::Call { callee, .. } | Expr::CallSpread { callee, .. } => match callee.as_ref() {
            Expr::PropertyGet {
                object, property, ..
            } => (object.as_ref(), property),
            _ => return None,
        },
        _ => return None,
    };
    let name = source_name(object, property)?;
    let mut renamed = expr.clone();
    match &mut renamed {
        Expr::PropertyGet { property, .. }
        | Expr::PropertySet { property, .. }
        | Expr::PropertyUpdate { property, .. } => *property = name,
        Expr::PutValueSet { key, .. } => **key = Expr::String(name),
        Expr::Call { callee, .. } | Expr::CallSpread { callee, .. } => {
            if let Expr::PropertyGet { property, .. } = callee.as_mut() {
                *property = name;
            }
        }
        _ => {}
    }
    Some(renamed)
}

/// A read, write or update (`++`, `--`) of a private accessor (`get #x()`, `set #x(v)`),
/// which the web target keeps out of the prototype's properties: the bridge that runs it,
/// with the guarded receiver, the source name, the declaring class, 2 for a static
/// accessor or 0, and a written value, or an update's step (1 or -1) and whether it is
/// a prefix update.
pub(in crate::emit) fn private_accessor_bridge(expr: &Expr) -> Option<(&'static str, Vec<Expr>)> {
    // The receiver decides first, so a member that is no private accessor clones nothing.
    let (bridge, object) = match expr {
        Expr::PropertyGet { object, .. } => ("private_get", object),
        Expr::PropertySet { object, .. } | Expr::PutValueSet { target: object, .. } => {
            ("private_set", object)
        }
        Expr::PropertyUpdate { object, .. } => ("private_update", object),
        _ => return None,
    };
    let Expr::PrivateGuard {
        class_name,
        field_name,
        kind: 2..=4,
        op,
        ..
    } = object.as_ref()
    else {
        return None;
    };
    let mut args = vec![
        object.as_ref().clone(),
        Expr::String(field_name.clone()),
        Expr::String(class_name.clone()),
        Expr::Number(f64::from(op & 2)),
    ];
    match expr {
        Expr::PropertySet { value, .. } | Expr::PutValueSet { value, .. } => {
            args.push(value.as_ref().clone());
        }
        Expr::PropertyUpdate { op, prefix, .. } => {
            let step = if matches!(op, BinaryOp::Sub) {
                -1.0
            } else {
                1.0
            };
            args.extend([Expr::Number(step), Expr::Bool(*prefix)]);
        }
        _ => {}
    }
    Some((bridge, args))
}

/// The bridge a private-name guard or brand check runs: its receiver, then the
/// source name, the declaring class and `kind * 4 + op` (`op` 0 read, 1 write,
/// plus 2 for a static member; a brand check passes op 0 or 2).
pub(in crate::emit) fn private_bridge(expr: &Expr) -> Option<(&'static str, &Expr, [Expr; 3])> {
    let (bridge, object, field_name, class_name, code) = match expr {
        Expr::PrivateGuard {
            class_name,
            field_name,
            kind,
            op,
            object,
            ..
        } => (
            "private_guard",
            object,
            field_name,
            class_name,
            kind * 4 + op,
        ),
        Expr::PrivateBrandCheck {
            class_name,
            field_name,
            kind,
            is_static,
            object,
            ..
        } => (
            "private_brand_check",
            object,
            field_name,
            class_name,
            kind * 4 + 2 * u8::from(*is_static),
        ),
        _ => return None,
    };
    let literals = [
        Expr::String(field_name.clone()),
        Expr::String(class_name.clone()),
        Expr::Number(f64::from(code)),
    ];
    Some((bridge, object.as_ref(), literals))
}

/// A call (`this.#f(args)`, `this.#f(...args)`) whose callee reads a private accessor:
/// returns the four `private_method_ref` operands (guarded receiver, source name,
/// declaring class, static flag) and the call arguments.
pub(in crate::emit) fn private_accessor_call(expr: &Expr) -> Option<([Expr; 4], Vec<CallArg>)> {
    // The callee decides first, so an ordinary call clones none of its arguments.
    let callee = match expr {
        Expr::Call { callee, .. } | Expr::CallSpread { callee, .. } => callee.as_ref(),
        _ => return None,
    };
    let Expr::PropertyGet { object, .. } = callee else {
        return None;
    };
    let Expr::PrivateGuard {
        class_name,
        field_name,
        kind: 2..=4,
        op,
        ..
    } = object.as_ref()
    else {
        return None;
    };
    let guard_args = [
        object.as_ref().clone(),
        Expr::String(field_name.clone()),
        Expr::String(class_name.clone()),
        Expr::Number(f64::from(op & 2)),
    ];
    let call_args = match expr {
        Expr::Call { args, .. } => args.iter().cloned().map(CallArg::Expr).collect(),
        Expr::CallSpread { args, .. } => args.clone(),
        _ => return None,
    };
    Some((guard_args, call_args))
}

impl<'a> FuncEmitCtx<'a> {
    pub(super) fn try_emit_expr_private_names(&mut self, func: &mut Function, expr: &Expr) -> bool {
        if let Some((guard_args, call_args)) = private_accessor_call(expr) {
            self.emit_frame_begin(func, 2);
            self.emit_frame_begin(func, 4);
            for (slot, arg) in guard_args.iter().enumerate() {
                self.emit_store_arg(func, slot as u32, arg);
            }
            self.emit_memcall(func, "private_method_ref", 4);
            func.instruction(&Instruction::LocalSet(self.temp_store_local));
            self.emit_slot_addr(func, 0);
            func.instruction(&Instruction::LocalGet(self.temp_store_local));
            func.instruction(&Instruction::I64Store(wasm_encoder::MemArg {
                offset: 0,
                align: 3,
                memory_index: 0,
            }));
            let list = Expr::ArraySpread(
                call_args
                    .into_iter()
                    .map(|arg| match arg {
                        CallArg::Expr(e) => ArrayElement::Expr(e),
                        CallArg::Spread(e) => ArrayElement::Spread(e),
                    })
                    .collect(),
            );
            self.emit_store_arg(func, 1, &list);
            self.emit_memcall(func, "method_ref_call", 2);
            return true;
        }
        if let Some((bridge, args)) = private_accessor_bridge(expr) {
            self.emit_frame_begin(func, args.len() as u32);
            for (slot, arg) in args.iter().enumerate() {
                self.emit_store_arg(func, slot as u32, arg);
            }
            self.emit_memcall(func, bridge, args.len() as u32);
            return true;
        }
        if let Some(renamed) = private_member_by_source_name(expr) {
            self.emit_expr(func, &renamed);
            return true;
        }
        let Some((bridge, object, literals)) = private_bridge(expr) else {
            return false;
        };
        self.emit_frame_begin(func, 4);
        self.emit_store_arg(func, 0, object);
        for (slot, literal) in literals.iter().enumerate() {
            self.emit_store_arg(func, slot as u32 + 1, literal);
        }
        self.emit_memcall(func, bridge, 4);
        true
    }
}
