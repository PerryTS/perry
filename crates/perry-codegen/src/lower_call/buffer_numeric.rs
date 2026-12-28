//! The fixed-width numeric accessors of a `Buffer` at a site that proves
//! nothing about its receiver: one direct call that checks the receiver, the
//! offset and the value and moves the bytes. What it does not answer
//! (`TAG_HOLE`) takes the site's ordinary call, which finds the member by
//! name and owns every conversion and error.

use perry_hir::Expr;

use super::buffer_intrinsic::classify_buffer_numeric_read;
use crate::expr::FnCtx;
use crate::native_value::BufferEndian;
use crate::runtime_abi::{
    BUFFER_NUMERIC_BIG_ENDIAN, BUFFER_NUMERIC_FLOAT, BUFFER_NUMERIC_SIGNED, BUFFER_NUMERIC_WRITE,
};
use crate::types::{DOUBLE, I32, I64};

/// An accessor by its runtime code.
#[derive(Clone, Copy)]
pub(super) struct Accessor(i32);

/// The join a direct call leaves open while the ordinary call is emitted.
pub(super) struct Answered {
    value: String,
    from: String,
    merge: usize,
}

impl Accessor {
    pub(super) fn of(property: &str, args: &[Expr]) -> Option<Self> {
        let (read, write) = match property.strip_prefix("write") {
            Some(rest) => (format!("read{rest}"), BUFFER_NUMERIC_WRITE),
            None => (property.to_string(), 0),
        };
        let value_args = usize::from(write != 0);
        if !(value_args..=value_args + 1).contains(&args.len()) {
            return None;
        }
        let spec = classify_buffer_numeric_read(&read)?;
        let mut code = spec.width_bytes as i32 | write;
        if matches!(spec.endian, BufferEndian::Big) {
            code |= BUFFER_NUMERIC_BIG_ENDIAN;
        }
        if spec.signed {
            code |= BUFFER_NUMERIC_SIGNED;
        }
        if spec.is_float {
            code |= BUFFER_NUMERIC_FLOAT;
        }
        Some(Accessor(code))
    }

    /// `i1`: the member read on `recv` answers the builtin accessor.
    pub(super) fn emit_plain_test(self, ctx: &mut FnCtx<'_>, recv: &str) -> String {
        let blk = ctx.block();
        let plain = blk.call(I32, "js_buffer_numeric_plain", &[(DOUBLE, recv)]);
        blk.icmp_ne(I32, &plain, "0")
    }

    fn operands(self, args: &[String]) -> (String, String) {
        let undefined = crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
        let arg = |i: usize| args.get(i).unwrap_or(&undefined).clone();
        if self.0 & BUFFER_NUMERIC_WRITE != 0 {
            (arg(0), arg(1))
        } else {
            (undefined.clone(), arg(0))
        }
    }

    /// Emit the direct call; the block after it runs where it did not answer.
    pub(super) fn emit_direct(self, ctx: &mut FnCtx<'_>, recv: &str, args: &[String]) -> Answered {
        let (value, offset) = self.operands(args);
        let code = self.0.to_string();
        let miss = ctx.new_cold_block("bufnum.miss");
        let merge = ctx.new_block("bufnum.merge");
        let (miss_l, merge_l) = (ctx.block_label(miss), ctx.block_label(merge));
        let blk = ctx.block();
        let answer = if self.0 & BUFFER_NUMERIC_WRITE != 0 {
            blk.call(
                DOUBLE,
                "js_buffer_write_direct",
                &[
                    (DOUBLE, recv),
                    (DOUBLE, &value),
                    (DOUBLE, &offset),
                    (I32, &code),
                ],
            )
        } else {
            blk.call(
                DOUBLE,
                "js_buffer_read_direct",
                &[(DOUBLE, recv), (DOUBLE, &offset), (I32, &code)],
            )
        };
        let bits = blk.bitcast_double_to_i64(&answer);
        let missed = blk.icmp_eq(I64, &bits, crate::nanbox::TAG_HOLE_I64);
        blk.cond_br(&missed, &miss_l, &merge_l);
        let from = blk.label.clone();
        ctx.current_block = miss;
        Answered {
            value: answer,
            from,
            merge,
        }
    }

    /// The call of the builtin accessor whatever the member is by now.
    pub(super) fn emit_builtin(self, ctx: &mut FnCtx<'_>, recv: &str, args: &[String]) -> String {
        let direct = self.emit_direct(ctx, recv, args);
        let (value, offset) = self.operands(args);
        let code = self.0.to_string();
        let answer = ctx.block().call(
            DOUBLE,
            "js_buffer_numeric_builtin",
            &[
                (DOUBLE, recv),
                (DOUBLE, &value),
                (DOUBLE, &offset),
                (I32, &code),
            ],
        );
        direct.join(ctx, &answer)
    }
}

impl Answered {
    /// Join the ordinary call's `result` with the direct answer.
    pub(super) fn join(self, ctx: &mut FnCtx<'_>, result: &str) -> String {
        let merge_l = ctx.block_label(self.merge);
        let from = ctx.block().label.clone();
        ctx.block().br(&merge_l);
        ctx.current_block = self.merge;
        ctx.block()
            .phi(DOUBLE, &[(&self.value, &self.from), (result, &from)])
    }
}
