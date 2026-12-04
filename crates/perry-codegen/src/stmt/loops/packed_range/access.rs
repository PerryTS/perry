//! Recording the index window each Array access of a range loop reads or writes.

use super::*;

/// The one affine-index admissibility test shared by the range matcher, the
/// read lowering, and the accumulator walk. If any of the three drifts, the
/// clone can contain a read the others assumed away (#9259's cascade shape),
/// so they all call this.
pub(in crate::stmt) fn affine_leaf_admissible(
    ctx: &FnCtx<'_>,
    index: &perry_hir::Expr,
    counter_id: u32,
) -> bool {
    let leaf_ok = |id: u32| -> bool {
        ctx.integer_locals.contains(&id)
            && ctx.i32_counter_slots.contains_key(&id)
            && !ctx.boxed_vars.contains(&id)
            && !ctx.closure_captures.contains_key(&id)
    };
    packed_f64_range_loop_index_is_affine_with(index, counter_id, &leaf_ok)
        && expr_mentions_local(index, counter_id)
        && crate::expr::affine_index_fits_i64(index)
}

pub(super) fn packed_f64_range_loop_index_is_affine_with(
    index: &perry_hir::Expr,
    counter_id: u32,
    leaf_ok: &dyn Fn(u32) -> bool,
) -> bool {
    use perry_hir::{BinaryOp, Expr};
    match index {
        Expr::Integer(v) => i32::try_from(*v).is_ok(),
        Expr::Number(n) => {
            n.fract() == 0.0 && *n >= f64::from(i32::MIN) && *n <= f64::from(i32::MAX)
        }
        Expr::LocalGet(id) => *id == counter_id || leaf_ok(*id),
        // Only the operators whose i64 recomputation is exact. `Div`/`Mod`/
        // shifts are excluded: they are not wrong here so much as unproven,
        // and admitting a shape the lowering then declines would emit a helper
        // call and cost the whole clone (the #9259 cascade).
        Expr::Binary {
            op: BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul,
            left,
            right,
            ..
        } => {
            packed_f64_range_loop_index_is_affine_with(left, counter_id, leaf_ok)
                && packed_f64_range_loop_index_is_affine_with(right, counter_id, leaf_ok)
        }
        _ => false,
    }
}

/// Record an affine (window-less) access. Unlike the counter/static recorders
/// this widens nothing: there is no window to merge, and the entry guard will
/// prove the receiver rather than a range.
pub(super) fn record_packed_f64_range_affine_access(
    accesses: &mut std::collections::BTreeMap<u32, PackedF64RangeArrayAccess>,
    array_id: u32,
    index: &perry_hir::Expr,
) {
    let entry = accesses
        .entry(array_id)
        .or_insert(PackedF64RangeArrayAccess {
            array_id,
            counter: None,
            stat: None,
            affine: false,
            affine_exprs: Vec::new(),
            written: false,
        });
    entry.affine = true;
    entry.affine_exprs.push(index.clone());
}

pub(super) fn record_packed_f64_range_access(
    accesses: &mut std::collections::BTreeMap<u32, PackedF64RangeArrayAccess>,
    array_id: u32,
    offset: i32,
    written: bool,
) {
    let entry = accesses
        .entry(array_id)
        .or_insert(PackedF64RangeArrayAccess {
            array_id,
            counter: None,
            stat: None,
            affine: false,
            affine_exprs: Vec::new(),
            written,
        });
    entry.counter = Some(match entry.counter {
        None => (offset, offset),
        Some((min, max)) => (min.min(offset), max.max(offset)),
    });
    entry.written |= written;
}

/// Record a masked STORE's static window: same merge as the read recorder,
/// but the access is marked written so the matcher tail applies the written
/// eligibility set and the lowering knows the window is mutated.
pub(super) fn record_packed_f64_range_static_store(
    accesses: &mut std::collections::BTreeMap<u32, PackedF64RangeArrayAccess>,
    array_id: u32,
    lo: i64,
    hi: i64,
) {
    record_packed_f64_range_static_access(accesses, array_id, lo, hi);
    if let Some(entry) = accesses.get_mut(&array_id) {
        entry.written = true;
    }
}

pub(in crate::stmt) fn record_packed_f64_range_static_access(
    accesses: &mut std::collections::BTreeMap<u32, PackedF64RangeArrayAccess>,
    array_id: u32,
    lo: i64,
    hi: i64,
) {
    let entry = accesses
        .entry(array_id)
        .or_insert(PackedF64RangeArrayAccess {
            array_id,
            counter: None,
            stat: None,
            affine: false,
            affine_exprs: Vec::new(),
            written: false,
        });
    entry.stat = Some(match entry.stat {
        None => (lo, hi),
        Some((cur_lo, cur_hi)) => (cur_lo.min(lo), cur_hi.max(hi)),
    });
}

/// `i` → 0, `i + c` / `c + i` → c, `i - c` → -c, with |result| ≤ 64.
pub(super) fn packed_f64_range_loop_index_offset(
    index: &perry_hir::Expr,
    counter_id: u32,
) -> Option<i32> {
    use perry_hir::{BinaryOp, Expr};
    let offset = match index {
        Expr::LocalGet(id) if *id == counter_id => Some(0i64),
        Expr::Binary {
            op, left, right, ..
        } if matches!(op, BinaryOp::Add | BinaryOp::Sub) => match (left.as_ref(), right.as_ref()) {
            (Expr::LocalGet(id), Expr::Integer(c)) if *id == counter_id => {
                if matches!(op, BinaryOp::Sub) {
                    c.checked_neg()
                } else {
                    Some(*c)
                }
            }
            (Expr::Integer(c), Expr::LocalGet(id))
                if *id == counter_id && matches!(op, BinaryOp::Add) =>
            {
                Some(*c)
            }
            _ => None,
        },
        _ => None,
    }?;
    if offset.unsigned_abs() > PACKED_F64_RANGE_LOOP_MAX_OFFSET as u64 {
        return None;
    }
    i32::try_from(offset).ok()
}
