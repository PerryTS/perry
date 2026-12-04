//! Private names (`#x`): the guarded member accesses and `#x in obj`.
//!
//! HIR names a private member by a per-class storage key
//! (`perry_hir::private_names`) and wraps its receiver in `Expr::PrivateGuard`.
//! The web target keeps a class's private elements under their source names
//! (`#x`), as its class definitions register them, so a member read through a
//! guard is named by the guard's `field_name`. WASM and async (JS) bodies share
//! both helpers.

use super::*;

/// The same member access named by its source name (`#x`), when `expr` is a
/// member access, destructuring target or method call whose receiver is a
/// private-name guard.
pub(in crate::emit) fn private_member_by_source_name(expr: &Expr) -> Option<Expr> {
    fn source_name(object: &Expr, property: &str) -> Option<String> {
        match object {
            Expr::PrivateGuard { field_name, .. } if field_name != property => {
                Some(field_name.clone())
            }
            _ => None,
        }
    }
    let mut renamed = expr.clone();
    match &mut renamed {
        Expr::PropertyGet {
            object, property, ..
        }
        | Expr::PropertySet {
            object, property, ..
        }
        | Expr::PropertyUpdate {
            object, property, ..
        } => *property = source_name(object, property)?,
        // A destructuring target (`[this.#x] = xs`).
        Expr::PutValueSet { target, key, .. } => match key.as_mut() {
            Expr::String(property) => *property = source_name(target, property)?,
            _ => return None,
        },
        Expr::Call { callee, .. } | Expr::CallSpread { callee, .. } => match callee.as_mut() {
            Expr::PropertyGet {
                object, property, ..
            } => *property = source_name(object, property)?,
            _ => return None,
        },
        _ => return None,
    }
    Some(renamed)
}

/// A read, write or update (`++`, `--`) of a private accessor (`get #x()`, `set #x(v)`),
/// which the web target keeps out of the prototype's properties: the bridge that runs it,
/// with the guarded receiver, the source name, the declaring class, 2 for a static
/// accessor or 0, and a written value, or an update's step (1 or -1) and whether it is
/// a prefix update.
pub(in crate::emit) fn private_accessor_bridge(expr: &Expr) -> Option<(&'static str, Vec<Expr>)> {
    let (bridge, object, operands) = match expr {
        Expr::PropertyGet { object, .. } => ("private_get", object, vec![]),
        Expr::PropertySet { object, value, .. }
        | Expr::PutValueSet {
            target: object,
            value,
            ..
        } => ("private_set", object, vec![value.as_ref().clone()]),
        Expr::PropertyUpdate {
            object, op, prefix, ..
        } => {
            let step = if matches!(op, BinaryOp::Sub) {
                -1.0
            } else {
                1.0
            };
            let operands = vec![Expr::Number(step), Expr::Bool(*prefix)];
            ("private_update", object, operands)
        }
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
    args.extend(operands);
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

impl<'a> FuncEmitCtx<'a> {
    pub(super) fn try_emit_expr_private_names(&mut self, func: &mut Function, expr: &Expr) -> bool {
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
