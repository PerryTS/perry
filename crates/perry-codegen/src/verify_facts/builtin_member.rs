//! Check mode of a call the facts prove runs a built-in member's own body
//! (`native_member_calls`): the runtime reads the member where the call would.

use super::{Fact, consumed, site_arg};
use crate::expr::FnCtx;
use crate::types::{DOUBLE, I64, PTR};

/// The call takes the intrinsic of `<ns>.<member>`: `value` is its callee's
/// value, or `undefined` where the call reads the member itself.
pub(crate) fn builtin_member(ctx: &mut FnCtx<'_>, value: &str, ns: &str, member: &str) {
    let Some(family) = crate::runtime_abi::builtin_namespace_family(ns) else {
        return;
    };
    witness(
        ctx,
        value,
        &family.to_string(),
        member,
        &format!("{ns}.{member}"),
    );
}

/// The call takes the native body of the built-in method `member` its
/// receiver `recv` inherits.
pub(crate) fn builtin_method(ctx: &mut FnCtx<'_>, recv: &str, member: &str) {
    witness(ctx, recv, "-1", member, &format!(".{member}"));
}

/// [`builtin_method`] of a call that keeps its receiver, a local, out of
/// registers (a proven byte view).
pub(crate) fn builtin_method_of_local(
    ctx: &mut FnCtx<'_>,
    object: &perry_hir::Expr,
    member: &str,
) -> anyhow::Result<()> {
    if super::enabled() && matches!(object, perry_hir::Expr::LocalGet(_)) {
        let recv = crate::expr::lower_expr(ctx, object)?;
        builtin_method(ctx, &recv, member);
    }
    Ok(())
}

fn witness(ctx: &mut FnCtx<'_>, value: &str, family: &str, member: &str, what: &str) {
    if !super::enabled() {
        return;
    }
    consumed(
        Fact::NativeMember,
        || serde_json::json!({ "key": member, "site": "built-in member call" }),
    );
    let what = format!("the member {what} called here is the realm's own");
    let site = site_arg(ctx, &what, Fact::NativeMember, &[]);
    let idx = ctx.strings.intern(member);
    let text = format!("@{}", ctx.strings.entry(idx).bytes_global);
    let len = member.len().to_string();
    let site_len = site.len.clone().unwrap_or_else(|| "0".to_string());
    ctx.block().call_void(
        "perry_verify_facts_builtin_member",
        &[
            (DOUBLE, value),
            (I64, family),
            (PTR, &text),
            (I64, &len),
            (I64, &site.pointer),
            (I64, &site_len),
        ],
    );
}
