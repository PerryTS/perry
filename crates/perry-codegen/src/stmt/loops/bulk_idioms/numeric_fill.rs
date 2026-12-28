//! `for (i = 0; i < b; i++) arr[i] = v` lowered to one numeric fill.

use super::*;
use crate::expr::nanbox_pointer_inline;
use crate::types::{DOUBLE, I1, I32, I64};

#[derive(Clone, Copy)]
enum NumericBulkFillValue {
    Const(f64),
    Iota,
}

pub(in crate::stmt::loops) struct NumericBulkFillLoop {
    counter_id: u32,
    array_id: u32,
    bound: perry_hir::Expr,
    value: NumericBulkFillValue,
}

pub(in crate::stmt::loops) fn match_numeric_bulk_fill_loop(
    ctx: &FnCtx<'_>,
    init: Option<&Stmt>,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
) -> Option<NumericBulkFillLoop> {
    let init = init?;
    let (counter_id, init_expr) = match init {
        Stmt::Let { id, init, .. } => (*id, init.as_ref()?),
        _ => return None,
    };
    match init_expr {
        perry_hir::Expr::Integer(0) => {}
        perry_hir::Expr::Number(n) if *n == 0.0 => {}
        _ => return None,
    }
    match update {
        Some(perry_hir::Expr::Update {
            id,
            op: perry_hir::UpdateOp::Increment,
            ..
        }) if *id == counter_id => {}
        _ => return None,
    }
    let bound = match condition? {
        perry_hir::Expr::Compare {
            op: perry_hir::CompareOp::Lt,
            left,
            right,
            ..
        } if matches!(left.as_ref(), perry_hir::Expr::LocalGet(id) if *id == counter_id) => {
            right.as_ref().clone()
        }
        _ => return None,
    };
    let (object, index, value) = match body {
        [
            Stmt::Expr(perry_hir::Expr::IndexSet {
                object,
                index,
                value,
                ..
            }),
        ] => (object, index, value),
        [
            Stmt::Expr(perry_hir::Expr::PutValueSet {
                target,
                key,
                value,
                receiver,
                ..
            }),
        ] if matches!(
            (target.as_ref(), receiver.as_ref()),
            (perry_hir::Expr::LocalGet(a), perry_hir::Expr::LocalGet(b)) if a == b
        ) =>
        {
            (target, key, value)
        }
        _ => return None,
    };
    if !matches!(index.as_ref(), perry_hir::Expr::LocalGet(id) if *id == counter_id) {
        return None;
    }
    let array_id = match object.as_ref() {
        perry_hir::Expr::LocalGet(id) => *id,
        _ => return None,
    };
    let is_numeric_array = matches!(
        ctx.stable_local_type_proof(&array_id),
        Some(perry_hir::types::Type::Array(elem))
            if matches!(elem.as_ref(), perry_hir::types::Type::Number | perry_hir::types::Type::Int32)
    );
    if !is_numeric_array {
        return None;
    }
    let value = match value.as_ref() {
        perry_hir::Expr::LocalGet(id) if *id == counter_id => NumericBulkFillValue::Iota,
        perry_hir::Expr::Integer(n) => NumericBulkFillValue::Const(*n as f64),
        perry_hir::Expr::Number(n) if n.is_finite() => NumericBulkFillValue::Const(*n),
        _ => return None,
    };
    Some(NumericBulkFillLoop {
        counter_id,
        array_id,
        bound,
        value,
    })
}

pub(in crate::stmt::loops) fn lower_numeric_bulk_fill_loop(
    ctx: &mut FnCtx<'_>,
    matched: NumericBulkFillLoop,
) -> Result<bool> {
    let arr_box = lower_expr(ctx, &perry_hir::Expr::LocalGet(matched.array_id))?;
    let arr_handle = {
        let blk = ctx.block();
        let arr_bits = blk.bitcast_double_to_i64(&arr_box);
        blk.and(I64, &arr_bits, crate::nanbox::POINTER_MASK_I64)
    };

    let is_len_bound = matches!(
        &matched.bound,
        perry_hir::Expr::PropertyGet { object, property, .. }
            if property == "length"
                && matches!(object.as_ref(), perry_hir::Expr::LocalGet(id) if *id == matched.array_id)
    );
    let (new_arr, bound_i32) = if is_len_bound {
        let bound_i32 = crate::expr::array_length::emit_array_length_i32(ctx, &arr_handle);
        let new_arr = match matched.value {
            NumericBulkFillValue::Const(value) => {
                let value_lit = crate::nanbox::double_literal(value);
                ctx.block().call(
                    I64,
                    "js_array_fill_f64_const_len_extend",
                    &[(I64, &arr_handle), (DOUBLE, &value_lit)],
                )
            }
            NumericBulkFillValue::Iota => ctx.block().call(
                I64,
                "js_array_fill_f64_iota_len_extend",
                &[(I64, &arr_handle)],
            ),
        };
        (new_arr, bound_i32)
    } else {
        let bound_i32 = match &matched.bound {
            perry_hir::Expr::Integer(n) if *n >= 0 && *n <= u32::MAX as i64 => n.to_string(),
            perry_hir::Expr::Number(n)
                if n.is_finite() && n.fract() == 0.0 && *n >= 0.0 && *n <= u32::MAX as f64 =>
            {
                (*n as u32).to_string()
            }
            perry_hir::Expr::LocalGet(id) if ctx.integer_locals.contains(id) => {
                let bound_d = lower_expr(ctx, &matched.bound)?;
                let raw_i32 = ctx.block().fptosi(DOUBLE, &bound_d, I32);
                let positive = ctx.block().fcmp("ogt", &bound_d, "0.0");
                ctx.block().select(I1, &positive, I32, &raw_i32, "0")
            }
            _ => return Ok(false),
        };
        let new_arr = match matched.value {
            NumericBulkFillValue::Const(value) => {
                let value_lit = crate::nanbox::double_literal(value);
                ctx.block().call(
                    I64,
                    "js_array_fill_f64_const_extend",
                    &[(I64, &arr_handle), (I32, &bound_i32), (DOUBLE, &value_lit)],
                )
            }
            NumericBulkFillValue::Iota => ctx.block().call(
                I64,
                "js_array_fill_f64_iota_extend",
                &[(I64, &arr_handle), (I32, &bound_i32)],
            ),
        };
        (new_arr, bound_i32)
    };
    let new_box = nanbox_pointer_inline(ctx.block(), &new_arr);
    if crate::scope_env::access::write_back_boxed_local(ctx, matched.array_id, &new_box)? {
    } else if let Some(slot) = ctx.locals.get(&matched.array_id).cloned() {
        ctx.block().store(DOUBLE, &new_box, &slot);
    }
    if let Some(counter_slot) = ctx.locals.get(&matched.counter_id).cloned() {
        let bound_d = ctx.block().sitofp(I32, &bound_i32, DOUBLE);
        crate::expr::int_or_miss::store_number(ctx, matched.counter_id, &bound_d, &counter_slot);
    }
    if let Some(i32_slot) = ctx.i32_counter_slots.get(&matched.counter_id).cloned() {
        ctx.block().store(I32, &bound_i32, &i32_slot);
    }
    crate::expr::int64_local::store_int(ctx, matched.counter_id, I32, &bound_i32);
    Ok(true)
}
