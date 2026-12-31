//! The members of a `Buffer` that readers of binary data call per value, at a
//! site that proves nothing about its receiver: the numeric accessors, a decode
//! of a range (`toString(encoding, start, end)`, `utf8Slice(start, end)`) and
//! `subarray`. One direct call checks the receiver and the operands and does
//! the work. What it does not answer (`TAG_HOLE`) takes the site's ordinary
//! call, which finds the member by name and owns every conversion and error.

use perry_hir::Expr;

use super::buffer_intrinsic::classify_buffer_numeric_read;
use crate::expr::FnCtx;
use crate::native_value::BufferEndian;
use crate::runtime_abi::{
    BUFFER_MEMBER_SUBARRAY, BUFFER_MEMBER_TO_STRING, BUFFER_NUMERIC_BIG_ENDIAN,
    BUFFER_NUMERIC_FLOAT, BUFFER_NUMERIC_SIGNED, BUFFER_NUMERIC_VARIABLE, BUFFER_NUMERIC_WIDTH,
    BUFFER_NUMERIC_WRITE,
};
use crate::types::{DOUBLE, I32, I64, LlvmType};

/// The width of the accessors whose value is a BigInt, unless it is a float.
const BUFFER_NUMERIC_BIGINT: i32 = 8;

/// A member by its runtime code.
#[derive(Clone, Copy)]
pub(in crate::lower_call) enum Accessor {
    Number(i32),
    /// An encoding tag, `BUFFER_MEMBER_TO_STRING` or `BUFFER_MEMBER_SUBARRAY`.
    Member(i32),
}

/// The join a direct call leaves open while the ordinary call is emitted.
pub(in crate::lower_call) struct Answered {
    value: String,
    from: String,
    merge: usize,
}

/// `BigInt64BE`, `UintLE` and the other names `classify_buffer_numeric_read`
/// leaves out, by width and code; `width` is the literal `byteLength`.
fn unclassified(rest: &str, width: Option<i64>) -> Option<i32> {
    let (kind, order) = match (rest.strip_suffix("BE"), rest.strip_suffix("LE")) {
        (Some(kind), _) => (kind, BUFFER_NUMERIC_BIG_ENDIAN),
        (_, Some(kind)) => (kind, 0),
        _ => return None,
    };
    let signed = match kind {
        "BigInt64" | "Int" => BUFFER_NUMERIC_SIGNED,
        "BigUInt64" | "BigUint64" | "UInt" | "Uint" => 0,
        _ => return None,
    };
    let sized = match (kind.starts_with("Big"), width) {
        (true, None) => 8,
        (false, Some(n @ 1..=6)) => n as i32 | BUFFER_NUMERIC_VARIABLE,
        _ => return None,
    };
    Some(sized | order | signed)
}

fn number_code(property: &str, args: &[Expr]) -> Option<i32> {
    let (rest, write) = match property.strip_prefix("write") {
        Some(rest) => (rest, BUFFER_NUMERIC_WRITE),
        None => (property.strip_prefix("read")?, 0),
    };
    let value_args = usize::from(write != 0);
    if args.len() == value_args + 2
        && let Expr::Integer(width) = args[value_args + 1]
    {
        return unclassified(rest, Some(width)).map(|code| code | write);
    }
    if !(value_args..=value_args + 1).contains(&args.len()) {
        return None;
    }
    let Some(spec) = classify_buffer_numeric_read(&format!("read{rest}")) else {
        return unclassified(rest, None).map(|code| code | write);
    };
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
    Some(code)
}

/// `toString` counts only with a range: with fewer arguments it is every
/// value's method. `slice` belongs to strings and arrays first
/// (`builtin_proto::BUILTIN_METHODS`).
fn member_code(property: &str, argc: usize) -> Option<i32> {
    let tag = match property {
        "toString" => return (2..=3).contains(&argc).then_some(BUFFER_MEMBER_TO_STRING),
        "subarray" => return (argc <= 2).then_some(BUFFER_MEMBER_SUBARRAY),
        "utf8Slice" => 0,
        "hexSlice" => 1,
        "base64Slice" => 2,
        "base64urlSlice" => 3,
        "latin1Slice" => 4,
        "asciiSlice" => 5,
        "ucs2Slice" => 6,
        _ => return None,
    };
    (argc <= 2).then_some(tag)
}

impl Accessor {
    pub(in crate::lower_call) fn of(property: &str, args: &[Expr]) -> Option<Self> {
        if let Some(code) = member_code(property, args.len()) {
            return Some(Accessor::Member(code));
        }
        number_code(property, args).map(Accessor::Number)
    }

    /// `i1`: the member read on `recv` answers the builtin.
    pub(in crate::lower_call) fn emit_plain_test(self, ctx: &mut FnCtx<'_>, recv: &str) -> String {
        let blk = ctx.block();
        let plain = blk.call(I32, "js_buffer_numeric_plain", &[(DOUBLE, recv)]);
        blk.icmp_ne(I32, &plain, "0")
    }

    /// The direct entry and its operands behind the receiver.
    fn direct_call(self, args: &[String]) -> (&'static str, Vec<(LlvmType, String)>) {
        let undefined = crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
        let arg = |i: usize| (DOUBLE, args.get(i).unwrap_or(&undefined).clone());
        match self {
            Accessor::Number(code) => {
                let write = code & BUFFER_NUMERIC_WRITE != 0;
                let big =
                    code & (BUFFER_NUMERIC_WIDTH | BUFFER_NUMERIC_FLOAT) == BUFFER_NUMERIC_BIGINT;
                let entry = match (write, big) {
                    (false, false) => "js_buffer_read_direct",
                    (false, true) => "js_buffer_read_big_direct",
                    (true, false) => "js_buffer_write_direct",
                    (true, true) => "js_buffer_write_big_direct",
                };
                let mut operands = vec![arg(0)];
                if write {
                    operands.push(arg(1));
                }
                operands.push((I32, code.to_string()));
                (entry, operands)
            }
            Accessor::Member(BUFFER_MEMBER_SUBARRAY) => {
                ("js_buffer_view_direct", vec![arg(0), arg(1)])
            }
            Accessor::Member(BUFFER_MEMBER_TO_STRING) => (
                "js_buffer_text_direct",
                vec![
                    arg(0),
                    arg(1),
                    arg(2),
                    (I32, BUFFER_MEMBER_TO_STRING.to_string()),
                ],
            ),
            Accessor::Member(tag) => (
                "js_buffer_text_direct",
                vec![
                    (DOUBLE, undefined.clone()),
                    arg(0),
                    arg(1),
                    (I32, tag.to_string()),
                ],
            ),
        }
    }

    /// Emit the direct call; the block after it runs where it did not answer.
    pub(in crate::lower_call) fn emit_direct(
        self,
        ctx: &mut FnCtx<'_>,
        recv: &str,
        args: &[String],
    ) -> Answered {
        let (entry, operands) = self.direct_call(args);
        let miss = ctx.new_cold_block("bufnum.miss");
        let merge = ctx.new_block("bufnum.merge");
        let (miss_l, merge_l) = (ctx.block_label(miss), ctx.block_label(merge));
        let blk = ctx.block();
        let mut all = vec![(DOUBLE, recv)];
        all.extend(operands.iter().map(|(ty, v)| (*ty, v.as_str())));
        let answer = blk.call(DOUBLE, entry, &all);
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

    /// The call half of a split site: the builtin where `plain`, the test
    /// before the arguments, held, and `call_half` elsewhere.
    pub(in crate::lower_call) fn emit_builtin_if(
        self,
        ctx: &mut FnCtx<'_>,
        plain: &str,
        recv: &str,
        args: &[String],
        call_half: impl FnOnce(&mut FnCtx<'_>) -> String,
    ) -> String {
        let builtin = ctx.new_block("bufnum.plain");
        let other = ctx.new_block("bufnum.other");
        let merge = ctx.new_block("bufnum.read_merge");
        let builtin_l = ctx.block_label(builtin);
        let other_l = ctx.block_label(other);
        let merge_l = ctx.block_label(merge);
        ctx.block().cond_br(plain, &builtin_l, &other_l);
        ctx.current_block = builtin;
        let r = self.emit_builtin(ctx, recv, args);
        let r_from = ctx.block().label.clone();
        ctx.block().br(&merge_l);
        ctx.current_block = other;
        let o = call_half(ctx);
        let o_from = ctx.block().label.clone();
        ctx.block().br(&merge_l);
        ctx.current_block = merge;
        ctx.block().phi(DOUBLE, &[(&r, &r_from), (&o, &o_from)])
    }

    /// The call of the builtin whatever the member is by now.
    fn emit_builtin(self, ctx: &mut FnCtx<'_>, recv: &str, args: &[String]) -> String {
        let direct = self.emit_direct(ctx, recv, args);
        let undefined = crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
        let arg = |i: usize| args.get(i).unwrap_or(&undefined).as_str();
        let blk = ctx.block();
        let answer = match self {
            Accessor::Number(code) => {
                let (value, offset) = if code & BUFFER_NUMERIC_WRITE != 0 {
                    (arg(0), arg(1))
                } else {
                    (undefined.as_str(), arg(0))
                };
                blk.call(
                    DOUBLE,
                    "js_buffer_numeric_builtin",
                    &[
                        (DOUBLE, recv),
                        (DOUBLE, value),
                        (DOUBLE, offset),
                        (I32, &code.to_string()),
                    ],
                )
            }
            Accessor::Member(code) => blk.call(
                DOUBLE,
                "js_buffer_member_builtin",
                &[
                    (DOUBLE, recv),
                    (DOUBLE, arg(0)),
                    (DOUBLE, arg(1)),
                    (DOUBLE, arg(2)),
                    (I32, &code.to_string()),
                    (I32, &args.len().to_string()),
                ],
            ),
        };
        direct.join(ctx, &answer)
    }
}

impl Answered {
    /// Join the ordinary call's `result` with the direct answer.
    pub(in crate::lower_call) fn join(self, ctx: &mut FnCtx<'_>, result: &str) -> String {
        let merge_l = ctx.block_label(self.merge);
        let from = ctx.block().label.clone();
        ctx.block().br(&merge_l);
        ctx.current_block = self.merge;
        ctx.block()
            .phi(DOUBLE, &[(&self.value, &self.from), (result, &from)])
    }
}
