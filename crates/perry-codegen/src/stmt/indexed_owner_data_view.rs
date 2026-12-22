//! R-REGION-DATA-VIEW: a DataView as a receiver of an indexed-owner region.
//!
//! `dv.getUint32(row + 12, true)` reads `width` bytes at a byte offset. Its
//! offset is an index of the region like any other, whose window must leave
//! room for the whole access: ToIndex (ECMA-262 7.1.22) of the integers the
//! window admits is the identity, and GetViewValue / SetViewValue throw only
//! past the window. The entry admits the receiver as the accessor's own
//! inline arm does (`dataview_intrinsic::admit_cell`): exactly a DataView
//! without own properties under a pristine `%DataView.prototype%`, over a
//! plain owner. The call-free loop can change none of that. Accesses are
//! unaligned, so shared storage keeps the ordinary loop: no LLVM atomic
//! expresses them.
use super::*;
use crate::lower_call::dataview_intrinsic::{admit_cell, view_access, ViewAccess, DATA_VIEW_BRAND};

/// `PERRY_REGION_DATA_VIEW=0` admits no DataView to a region.
fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| super::switch_on("PERRY_REGION_DATA_VIEW"))
}

impl Plan {
    /// `e` as an access of a DataView this region can admit, its receiver and
    /// its index recorded. The caller validates the index and the value.
    pub(super) fn view_access<'a>(
        &mut self,
        ctx: &FnCtx<'_>,
        e: &'a Expr,
        store: bool,
    ) -> Option<ViewAccess<'a>> {
        let a = view_access(e).filter(|a| a.value.is_some() == store)?;
        let id = a.receiver;
        if !enabled()
            || self.body_bindings.contains(&id)
            || self.aliases.contains_key(&id)
            || self.arrays.contains_key(&id)
            || !plain_binding(ctx, id)
            || !a.selected(ctx)
        {
            return None;
        }
        self.data_views.insert(id);
        Some(a)
    }

    /// The admitted read `e` is, if it is one.
    pub(super) fn view_read<'a>(&self, e: &'a Expr) -> Option<ViewAccess<'a>> {
        view_access(e).filter(|a| a.value.is_none() && self.data_views.contains(&a.receiver))
    }

    /// The admitted store `e` is, if it is one, and the value it stores.
    pub(super) fn view_write<'a>(&self, e: &'a Expr) -> Option<(ViewAccess<'a>, &'a Expr)> {
        let a = view_access(e).filter(|a| self.data_views.contains(&a.receiver))?;
        let value = a.value?;
        Some((a, value))
    }
}

pub(super) fn admit(ctx: &mut FnCtx<'_>, id: u32, slow: &str) -> Storage {
    let boxed = boxed_binding(ctx, id);
    let proof = proof_reuse()
        .then(|| {
            crate::expr::u8_buffer_read::byte_view_param_for(
                ctx,
                &Expr::LocalGet(id),
                &boxed,
                &[DATA_VIEW_BRAND],
                Owners::Unshared,
            )
        })
        .flatten();
    let (cell, pristine) = admit_cell(ctx, proof.as_ref(), &boxed, true, slow);
    branch_guard(ctx, &pristine, slow);
    Storage {
        raw: cell.raw,
        owner: cell.owner,
        data: cell.data,
        len: cell.len,
        kind: DATA_VIEW_KIND,
        metadata: String::new(),
        shared: None,
        mem: LaneMem::Plain,
    }
}

fn lane_type(width: u32) -> crate::types::LlvmType {
    match width {
        1 => I8,
        2 => I16,
        4 => I32,
        _ => I64,
    }
}

/// The lane `raw` in the byte order the access names.
fn ordered(ctx: &mut FnCtx<'_>, a: &ViewAccess<'_>, raw: String) -> String {
    if a.width == 1 || a.little == cfg!(target_endian = "little") {
        return raw;
    }
    let ty = lane_type(a.width);
    let swap = format!("llvm.bswap.i{}", a.width * 8);
    ctx.block().call(ty, &swap, &[(ty, &raw)])
}

pub(super) fn load(ctx: &mut FnCtx<'_>, a: &ViewAccess<'_>, ptr: &str, s: &Storage) -> Number {
    let ty = lane_type(a.width);
    let raw = ctx.block().fresh_reg();
    ctx.block().emit_raw(format!(
        "{raw} = load {ty}, ptr {ptr}, align 1{}",
        s.metadata
    ));
    let lane = ordered(ctx, a, raw);
    let blk = ctx.block();
    match a.kind {
        0 | 2 => Number::I(blk.sext(ty, &lane, I32)),
        1 | 3 => Number::U(blk.zext(ty, &lane, I32)),
        4 => Number::I(lane),
        5 => Number::U(lane),
        6 => {
            let f = blk.bitcast_i32_to_float(&lane);
            Number::F(blk.fpext(F32, &f, DOUBLE))
        }
        _ => Number::F(blk.bitcast_i64_to_double(&lane)),
    }
}

pub(super) fn store(
    ctx: &mut FnCtx<'_>,
    a: &ViewAccess<'_>,
    value: &Number,
    ptr: &str,
    s: &Storage,
) {
    let ty = lane_type(a.width);
    let lane = match a.kind {
        6 => {
            let v = value.f64(ctx);
            let f = ctx.block().fptrunc(DOUBLE, &v, F32);
            let lane = ctx.block().fresh_reg();
            ctx.block()
                .emit_raw(format!("{lane} = bitcast float {f} to i32"));
            lane
        }
        7 => {
            let v = value.f64(ctx);
            ctx.block().bitcast_double_to_i64(&v)
        }
        _ => {
            let i = value.i32(ctx);
            if a.width == 4 {
                i
            } else {
                ctx.block().trunc(I32, &i, ty)
            }
        }
    };
    let lane = ordered(ctx, a, lane);
    // GC_STORE_AUDIT(POINTER_FREE): bytes of an admitted DataView's buffer.
    ctx.block().emit_raw(format!(
        "store {ty} {lane}, ptr {ptr}, align 1{}",
        s.metadata
    ));
}
