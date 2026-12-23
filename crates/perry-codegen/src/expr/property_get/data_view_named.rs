//! `byteLength`, `byteOffset` and `buffer` of a DataView, answered from the
//! view's cell: the header test the accessor methods use, then one load.
//!
//! ECMA-262 25.3.4.1-3: the three are `%DataView.prototype%` accessors.
//! `buffer` answers [[ViewedArrayBuffer]]; `byteLength` and `byteOffset`
//! throw a TypeError when the buffer is detached or the view is out of
//! bounds, else answer the view's extent (GetViewByteLength) and
//! [[ByteOffset]].
//!
//! The read is inline where the receiver is selected as a DataView by its
//! declared type (`dataview_intrinsic::declared_data_view`). The selection is
//! never trusted: the cell admits the value at every read, exactly as for
//! `dv.getUint32` (`dataview_intrinsic::admit_cell`, module docs steps 1-2):
//!
//! 1. a heap pointer whose header names a fixed-length DataView view of a
//!    plain ArrayBuffer owner: neither resizable nor detached, neither shared
//!    nor a native arena. Such a view is in bounds and its length word is its
//!    byte length, its aux word its byte offset (a DataView that owns its
//!    store has offset 0);
//! 2. no property bag (no own `byteLength` and no recorded `[[Prototype]]`,
//!    which also turns away every subclass instance) and no shadow bit on
//!    `%DataView.prototype%` (never written, defined, deleted or relinked by
//!    the program), so the read reaches the intrinsic getter;
//! 3. (`buffer`) the owner is an ArrayBuffer cell itself, which is the value
//!    the getter answers (`ensure_buffer_ab_alias`); any other owner (a typed
//!    array's own store) takes the runtime, which creates or finds the alias.
//!
//! A never-reassigned DataView parameter whose loops read these holds the
//! entry proof (R-RECV-ONCE): the cell is resolved once per entry and after a
//! call. Every value that fails a test, a detached or resizable buffer
//! included, takes the complete property read on the evaluated receiver, so
//! the TypeErrors and every user getter keep their own path.

use super::*;

/// The names this arm answers.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum DataViewNamed {
    ByteLength,
    ByteOffset,
    Buffer,
}

impl DataViewNamed {
    pub(crate) fn of(name: &str) -> Option<Self> {
        Some(match name {
            "byteLength" => Self::ByteLength,
            "byteOffset" => Self::ByteOffset,
            "buffer" => Self::Buffer,
            _ => return None,
        })
    }
}

/// Lower `object.<property>` when `object` is declared a DataView and the
/// property is one of [`DataViewNamed`]; `Ok(None)` otherwise (nothing
/// emitted).
pub(crate) fn try_lower(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    property: &str,
    byte_offset: u32,
) -> Result<Option<String>> {
    let Some(which) = DataViewNamed::of(property) else {
        return Ok(None);
    };
    if ctx.disable_buffer_fast_path
        || !crate::lower_call::dataview_intrinsic::declared_data_view(ctx, object)
    {
        return Ok(None);
    }
    let recv = lower_expr(ctx, object)?;
    crate::expr::calls::emit_call_location_at(ctx, byte_offset);
    let slow = ctx.new_cold_block("dvnamed.slow");
    let hit = ctx.new_block("dvnamed.hit");
    let done = ctx.new_block("dvnamed.done");
    let slow_l = ctx.block_label(slow);
    let hit_l = ctx.block_label(hit);
    let done_l = ctx.block_label(done);
    let proof = crate::expr::u8_buffer_read::byte_view_param_for(
        ctx,
        object,
        &recv,
        &[crate::lower_call::dataview_intrinsic::DATA_VIEW_BRAND],
        crate::expr::byte_cell::Owners::Unshared,
    );
    let (cell, unbagged) = crate::lower_call::dataview_intrinsic::admit_cell(
        ctx,
        proof.as_ref(),
        &recv,
        true,
        &slow_l,
    );
    let blk = ctx.block();
    let admitted = match which {
        DataViewNamed::Buffer => {
            let owner_word = crate::expr::byte_cell::header_word(blk, &cell.owner);
            let owner_type = blk.and(I64, &owner_word, "255");
            let array_buffer = blk.icmp_eq(
                I64,
                &owner_type,
                &crate::runtime_abi::GC_TYPE_BUFFER_ARRAY_BUFFER.to_string(),
            );
            blk.and(I1, &unbagged, &array_buffer)
        }
        DataViewNamed::ByteLength | DataViewNamed::ByteOffset => unbagged,
    };
    blk.cond_br(&admitted, &hit_l, &slow_l);

    ctx.current_block = hit;
    let blk = ctx.block();
    let fast = match which {
        DataViewNamed::ByteLength => blk.uitofp(I32, &cell.len, DOUBLE),
        DataViewNamed::ByteOffset => {
            let word = crate::expr::byte_cell::header_word(blk, &cell.raw);
            let view_bit = blk.and(I64, &word, &crate::runtime_abi::BYTES_TYPE_VIEW.to_string());
            let is_view = blk.icmp_ne(I64, &view_bit, "0");
            let aux_addr = blk.add(I64, &cell.raw, &crate::runtime_abi::BYTES_AUX.to_string());
            let aux_ptr = blk.inttoptr(I64, &aux_addr);
            let aux = blk.load(I32, &aux_ptr);
            let offset = blk.select(I1, &is_view, I32, &aux, "0");
            blk.uitofp(I32, &offset, DOUBLE)
        }
        DataViewNamed::Buffer => {
            crate::expr::nanbox_inline::nanbox_pointer_inline(blk, &cell.owner)
        }
    };
    let fast_end = ctx.block().label.clone();
    ctx.block().br(&done_l);

    ctx.current_block = slow;
    let slow_value = generic_dispatch::lower_property_site_tail(ctx, property, None, recv)?;
    let slow_end = ctx.block().label.clone();
    ctx.block().br(&done_l);

    ctx.current_block = done;
    Ok(Some(ctx.block().phi(
        DOUBLE,
        &[(&fast, &fast_end), (&slow_value, &slow_end)],
    )))
}
