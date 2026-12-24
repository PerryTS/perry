//! The calls a `using` / `await using` declaration lowers to (perry-hir
//! `lower_stmts_using_aware`): `x.__perry_using_check__(isAsync)`,
//! `x.__perry_dispose__()` and `x.__perry_async_dispose__()`. The runtime
//! answers them for a receiver of any kind (`native_call_method/disposal.rs`)
//! and no value has a property of these names, so a site that reads the method
//! first, or picks a builtin's method table by the receiver's class, finds
//! nothing. Only the dispose method of a compiled class keeps the ordinary
//! lowering, which calls it directly.

use anyhow::Result;
use perry_hir::Expr;

use crate::expr::FnCtx;
use crate::types::{DOUBLE, I64, PTR};

pub(super) fn try_lower(
    ctx: &mut FnCtx<'_>,
    callee: &Expr,
    args: &[Expr],
) -> Result<Option<String>> {
    let Expr::PropertyGet {
        object, property, ..
    } = callee
    else {
        return Ok(None);
    };
    match property.as_str() {
        "__perry_using_check__" => {}
        "__perry_dispose__" | "__perry_async_dispose__" => {
            if compiled_class_has_method(ctx, object, property) {
                return Ok(None);
            }
        }
        _ => return Ok(None),
    }
    let operands: Vec<&Expr> = std::iter::once(object.as_ref()).chain(args).collect();
    let result = crate::rooting::with_operands_rooted(ctx, &operands, |ctx, values| {
        let (receiver, values) = values.split_first().expect("the receiver is an operand");
        let args_ptr = if values.is_empty() {
            "null".to_string()
        } else {
            let buffer = ctx.func.alloca_entry_array(DOUBLE, values.len());
            for (i, value) in values.iter().enumerate() {
                let slot = ctx.block().gep(DOUBLE, &buffer, &[(I64, &i.to_string())]);
                ctx.block().store(DOUBLE, value, &slot);
            }
            buffer
        };
        let name = ctx.strings.intern(property);
        let entry = ctx.strings.entry(name);
        let bytes = format!("@{}", entry.bytes_global);
        let len = entry.byte_len.to_string();
        Ok(ctx.block().call(
            DOUBLE,
            "js_native_call_method",
            &[
                (DOUBLE, receiver),
                (PTR, &bytes),
                (I64, &len),
                (PTR, &args_ptr),
                (I64, &values.len().to_string()),
            ],
        ))
    })?;
    Ok(Some(result))
}

fn compiled_class_has_method(ctx: &FnCtx<'_>, receiver: &Expr, method: &str) -> bool {
    let mut name = crate::type_analysis::receiver_class_name(ctx, receiver);
    // A class chain is acyclic; the bound only guards against a malformed one.
    for _ in 0..64 {
        let Some(class) = name.as_deref().and_then(|n| ctx.classes.get(n)) else {
            return false;
        };
        if class.methods.iter().any(|m| m.name == method) {
            return true;
        }
        name = class.extends_name.clone();
    }
    false
}
