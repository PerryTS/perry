//! The arm of the class tower for a receiver no compiled class claims.

use crate::expr::FnCtx;
use crate::expr::method_site::SiteLookup;
use crate::lower_call::buffer_numeric::Accessor;
use crate::lower_call::console_promise::{
    SplitCallOperands, emit_native_method_str_dispatch, emit_split_call_half,
};

/// The call on evaluated operands, re-read from their roots.
pub(super) struct Operands<'a> {
    pub(super) recv_box: &'a str,
    pub(super) args: &'a [String],
    pub(super) property: &'a str,
    pub(super) call_byte_offset: u32,
    pub(super) method_id: &'a str,
}

/// The ordinary call, after a Buffer's direct one where the name is an
/// `accessor`. `split` is the member read before the arguments and its value,
/// `plain` the accessor's test made there.
pub(super) fn emit(
    ctx: &mut FnCtx<'_>,
    call: &Operands<'_>,
    split: Option<(SiteLookup, String)>,
    accessor: Option<Accessor>,
    plain: Option<&str>,
) -> String {
    let Some((lookup, value)) = split else {
        let direct = accessor.map(|a| a.emit_direct(ctx, call.recv_box, call.args));
        let other = emit_native_method_str_dispatch(
            ctx,
            call.property,
            call.call_byte_offset,
            call.recv_box,
            call.args,
        );
        return match direct {
            Some(direct) => direct.join(ctx, &other),
            None => other,
        };
    };
    let call_half = |ctx: &mut FnCtx<'_>| {
        emit_split_call_half(
            ctx,
            &lookup,
            SplitCallOperands {
                recv_box: call.recv_box,
                value: &value,
                lowered_args: call.args,
            },
            call.property,
            call.call_byte_offset,
            call.method_id,
        )
    };
    match (accessor, plain) {
        (Some(accessor), Some(plain)) => {
            crate::expr::calls::emit_call_location_at(ctx, call.call_byte_offset);
            accessor.emit_builtin_if(ctx, plain, call.recv_box, call.args, call_half)
        }
        _ => call_half(ctx),
    }
}
