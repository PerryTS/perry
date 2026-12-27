//! The reads of a class's captured variables from the hidden fields of the
//! instance a method runs on (`object/class_registry/borrowed_method.rs`).

use anyhow::Result;
use perry_hir::Expr;

use crate::nanbox::double_literal;
use crate::types::{DOUBLE, I32, I64};

use super::{FnCtx, lower_expr};

pub(crate) const BORROWED_METHOD_ARMED: &str = "PERRY_BORROWED_METHOD_ARMED";

/// Whether `expr` reads a captured variable from a field of `this`.
pub(crate) fn is_instance_capture(expr: &Expr) -> bool {
    matches!(expr, Expr::ClassCaptureValue { fallback: Some(field), .. }
        if matches!(field.as_ref(), Expr::PropertyGet { object, .. }
            if matches!(object.as_ref(), Expr::This)))
}

/// The field of the receiver, unless the running call named another
/// evaluation as the method's own: then that evaluation's capture.
pub(crate) fn lower(ctx: &mut FnCtx<'_>, expr: &Expr) -> Result<String> {
    let Expr::ClassCaptureValue {
        class_name,
        index,
        fallback: Some(field),
        ..
    } = expr
    else {
        unreachable!("the caller matched an instance capture");
    };
    let Some(cid) = ctx.class_ids.get(class_name).map(u32::to_string) else {
        return lower_expr(ctx, field);
    };
    let index = index.to_string();
    let this = match ctx.this_stack.last().cloned() {
        Some(slot) => ctx.block().load(DOUBLE, &slot),
        None => double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)),
    };
    let check_idx = ctx.new_cold_block("borrowed.check");
    let own_idx = ctx.new_block("borrowed.no");
    let other_idx = ctx.new_cold_block("borrowed.yes");
    let undefined_idx = ctx.new_cold_block("borrowed.undefined");
    let undefined_field = ctx.block_label(undefined_idx);
    let done_idx = ctx.new_block("borrowed.done");
    let check = ctx.block_label(check_idx);
    let own = ctx.block_label(own_idx);
    let other = ctx.block_label(other_idx);
    let done = ctx.block_label(done_idx);
    let armed = ctx.block().load(I32, &format!("@{BORROWED_METHOD_ARMED}"));
    let none = ctx.block().icmp_eq(I32, &armed, "0");
    ctx.block().cond_br(&none, &own, &check);

    ctx.current_block = check_idx;
    let reads = ctx.block().call(
        I32,
        "js_borrowed_method_reads",
        &[(I32, &cid), (DOUBLE, &this)],
    );
    let no = ctx.block().icmp_eq(I32, &reads, "0");
    ctx.block().cond_br(&no, &own, &other);

    ctx.current_block = own_idx;
    let own_value = lower_expr(ctx, field)?;
    let own_end = ctx.block().label.clone();
    let bits = ctx.block().bitcast_double_to_i64(&own_value);
    let undefined = (crate::nanbox::TAG_UNDEFINED as i64).to_string();
    let early = ctx.block().icmp_eq(I64, &bits, &undefined);
    ctx.block().cond_br(&early, &undefined_field, &done);

    // A method that a parent constructor calls runs before the field is set.
    ctx.current_block = undefined_idx;
    let early_value = ctx.block().call(
        DOUBLE,
        "js_param_or_class_capture_value",
        &[(DOUBLE, &own_value), (I32, &cid), (I32, &index)],
    );
    let early_end = ctx.block().label.clone();
    ctx.block().br(&done);

    ctx.current_block = other_idx;
    let other_value = ctx.block().call(
        DOUBLE,
        "js_borrowed_method_capture",
        &[(I32, &cid), (I32, &index)],
    );
    let other_end = ctx.block().label.clone();
    ctx.block().br(&done);

    ctx.current_block = done_idx;
    Ok(ctx.block().phi(
        DOUBLE,
        &[
            (&own_value, &own_end),
            (&early_value, &early_end),
            (&other_value, &other_end),
        ],
    ))
}
