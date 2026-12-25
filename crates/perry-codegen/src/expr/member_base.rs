//! ToObject of a folded member reference's base value.
//!
//! The HIR folds `recv.m(..)`, `recv.p` and `recv.p = v` on a receiver whose
//! STATIC type is a built-in class into a node that calls the class's runtime
//! function (`Expr::DateGetTime`, `Expr::UrlGetHref`, a `NativeMethodCall`
//! with a receiver, ...). The type says nothing about `undefined` and `null`
//! (`let d = new Date(); if (c) d = undefined as any`, an unchecked cast, a
//! parameter), and those runtime functions answer a value for them.
//!
//! GetValue and PutValue of a member reference start with ToObject of the base
//! value, a TypeError for `undefined` and `null` (ECMA-262 6.2.5.5 step 3.a,
//! 6.2.5.6 step 3.a, 7.1.18). This is that step, at the one place every folded
//! node passes through (`lower_expr`), rather than in each lowering:
//!
//! * a call and a read throw before any argument is evaluated (13.3.6.1);
//! * an assignment throws after its value is evaluated (13.15.2);
//! * the receiver is evaluated once: the node's own lowering re-reads it
//!   (`rooting::with_materialized_receiver`).
//!
//! A call the HIR did not fold, on a receiver whose static type is a built-in,
//! is tested here too when an argument could observe the order: the direct
//! lowerings of those calls read the member after the arguments.
//!
//! The Array, Map and Set folds test their receiver's kind themselves, and any
//! other receiver takes the complete call, which throws. They are tested here
//! only when an argument could observe the order.

use anyhow::Result;
use perry_hir::folded_call::{
    callee_site, folded_call, folded_member, receiver_site, FoldedMember, MemberUse, Receiver,
};
use perry_hir::types::Type as HirType;
use perry_hir::Expr;
use std::cell::Cell;

use super::{lower_expr, FnCtx};
use crate::builtin_proto::BuiltinProto;
use crate::nanbox::{TAG_NULL, TAG_UNDEFINED};
use crate::rooting;
use crate::types::{DOUBLE, I32, I64};

// The two values are neighbours: one subtraction and one compare tell both.
const _: () = assert!(TAG_NULL == TAG_UNDEFINED + 1);

thread_local! {
    /// The node whose base is tested and whose own lowering now runs (an
    /// identity, as in `folded_builtin_override`: a node inside it is tested
    /// itself).
    static TESTED_NODE: Cell<usize> = const { Cell::new(0) };
}

struct Tested(usize);

impl Tested {
    fn enter(node: usize) -> Self {
        Tested(TESTED_NODE.with(|t| t.replace(node)))
    }
}

impl Drop for Tested {
    fn drop(&mut self) {
        TESTED_NODE.with(|t| t.set(self.0));
    }
}

/// The member reference whose base `expr` has to test.
fn member_of<'a>(ctx: &FnCtx<'_>, expr: &'a Expr) -> Option<FoldedMember<'a>> {
    if let Some(member) = folded_member(expr) {
        return Some(member);
    }
    let Some(call) = folded_call(expr) else {
        return unfolded_call(ctx, expr);
    };
    let date = super::folded_builtin_override::folded_family(expr) == Some(BuiltinProto::Date);
    // An Array, Map or Set node tests its receiver's kind itself, and any
    // other receiver takes the complete call, whose member read throws, but
    // after the arguments: tested here when they can tell.
    if !date {
        let observing = call
            .args
            .iter()
            .any(|a| super::method_site::args_may_observe_lookup(ctx, std::slice::from_ref(*a)));
        if !observing
            || crate::method_site::array_member_proven(
                ctx,
                receiver_site(&call.receiver),
                call.method,
            )
        {
            return None;
        }
    }
    Some(FoldedMember {
        receiver: call.receiver,
        name: call.method,
        access: MemberUse::Get,
        value: None,
    })
}

/// The base test of `recv.name(..args)`, a call the HIR left as it was: the
/// static type of `recv` selects a direct lowering that runs the arguments
/// first, and one of them could tell. A program class takes the method
/// dispatch, which reads the member first itself.
fn unfolded_call<'a>(ctx: &FnCtx<'_>, expr: &'a Expr) -> Option<FoldedMember<'a>> {
    let Expr::Call { callee, args, .. } = expr else {
        return None;
    };
    let Expr::PropertyGet {
        object, property, ..
    } = callee.as_ref()
    else {
        return None;
    };
    if !super::method_site::args_may_observe_lookup(ctx, args)
        || !built_in_type(ctx, &crate::type_analysis::static_type_of(ctx, object)?)
        || crate::method_site::array_member_proven(ctx, callee_site(callee), property)
    {
        return None;
    }
    Some(FoldedMember {
        receiver: Receiver::Expr(object),
        name: property,
        access: MemberUse::Get,
        value: None,
    })
}

/// `ty` names a value of the realm's own kinds, `undefined` and `null` aside.
fn built_in_type(ctx: &FnCtx<'_>, ty: &HirType) -> bool {
    match ty {
        HirType::Boolean
        | HirType::Number
        | HirType::Int32
        | HirType::BigInt
        | HirType::Symbol
        | HirType::Array(_)
        | HirType::Tuple(_)
        | HirType::Promise(_) => true,
        HirType::Named(name) => !ctx.classes.contains_key(name),
        HirType::Generic { base, .. } => !ctx.classes.contains_key(base),
        HirType::Union(members) => {
            let mut members = members
                .iter()
                .filter(|m| !matches!(m, HirType::Void | HirType::Null))
                .peekable();
            members.peek().is_some() && members.all(|m| built_in_type(ctx, m))
        }
        _ => false,
    }
}

/// `e` constructs an object.
fn constructs(e: &Expr) -> bool {
    matches!(
        e,
        Expr::DateNew(..)
            | Expr::UrlNew { .. }
            | Expr::UrlSearchParamsNew(..)
            | Expr::UrlGetSearchParams(..)
            | Expr::TextDecoderNew { .. }
            | Expr::WeakRefNew(..)
            | Expr::FinalizationRegistryNew(..)
            | Expr::MapNew
            | Expr::MapNewFromArray(..)
            | Expr::SetNew
            | Expr::SetNewFromArray(..)
            | Expr::Array(..)
            | Expr::ArraySpread(..)
            | Expr::New { .. }
            | Expr::NativeModuleRef(..)
    )
}

/// Lower a node that folds a member reference behind the test of its base, or
/// return `None` for every other node. `value_discarded`: the flag the caller
/// took for this node, handed on to its own lowering.
pub(crate) fn try_lower(
    ctx: &mut FnCtx<'_>,
    expr: &Expr,
    value_discarded: bool,
) -> Result<Option<String>> {
    let node = expr as *const Expr as usize;
    if TESTED_NODE.with(Cell::get) == node {
        return Ok(None);
    }
    let Some(member) = member_of(ctx, expr) else {
        return Ok(None);
    };
    let local;
    let receiver: &Expr = match member.receiver {
        Receiver::Expr(receiver) => receiver,
        Receiver::Local(id) => {
            local = Expr::LocalGet(id);
            &local
        }
    };
    if constructs(receiver) {
        return Ok(None);
    }
    let recv = lower_expr(ctx, receiver)?;
    let (bits, ok_idx) = emit_test(ctx, &recv);
    emit_throw(ctx, &recv, &bits, &member)?;
    ctx.current_block = ok_idx;
    let own = |ctx: &mut FnCtx<'_>| -> Result<String> {
        let _tested = Tested::enter(node);
        ctx.discard_this_expr = value_discarded;
        lower_expr(ctx, expr)
    };
    let free_reread = matches!(receiver, Expr::LocalGet(_) | Expr::This);
    if free_reread {
        return own(ctx).map(Some);
    }
    let key = receiver as *const Expr as usize;
    rooting::with_materialized_receiver(ctx, key, &recv, own).map(Some)
}

/// Branch on `recv` being `undefined` or `null`. Leaves the current block on
/// that edge and answers `recv`'s bits and the block of the other one.
fn emit_test(ctx: &mut FnCtx<'_>, recv: &str) -> (String, usize) {
    let throw_idx = ctx.new_cold_block("member_base.nullish");
    let ok_idx = ctx.new_block("member_base.ok");
    let throw_label = ctx.block_label(throw_idx);
    let ok_label = ctx.block_label(ok_idx);
    let blk = ctx.block();
    let bits = blk.bitcast_double_to_i64(recv);
    let from_undefined = blk.sub(I64, &bits, &TAG_UNDEFINED.to_string());
    let nullish = blk.icmp_ult(I64, &from_undefined, "2");
    blk.cond_br(&nullish, &throw_label, &ok_label);
    ctx.current_block = throw_idx;
    (bits, ok_idx)
}

/// The base test of a call `recv.name(..args)` whose lowering reads the
/// member after its arguments, when they could observe that.
pub(crate) fn test_before_observing_args(
    ctx: &mut FnCtx<'_>,
    recv: &str,
    name: &str,
    args: &[Expr],
) {
    if !super::method_site::args_may_observe_lookup(ctx, args) {
        return;
    }
    let (bits, ok_idx) = emit_test(ctx, recv);
    super::wpfacts_access::emit_complete_read_throw(ctx, &bits, name);
    ctx.current_block = ok_idx;
}

/// The TypeError of the member reference on `recv`, `undefined` or `null` on
/// this edge; the block ends in `unreachable`.
fn emit_throw(
    ctx: &mut FnCtx<'_>,
    recv: &str,
    bits: &str,
    member: &FoldedMember<'_>,
) -> Result<()> {
    if member.access == MemberUse::Get {
        super::wpfacts_access::emit_complete_read_throw(ctx, bits, member.name);
        return Ok(());
    }
    let value = match member.value {
        Some(value) => lower_expr(ctx, value)?,
        None => crate::nanbox::double_literal(f64::from_bits(TAG_UNDEFINED)),
    };
    let key_idx = ctx.strings.intern(member.name);
    let key_global = format!("@{}", ctx.strings.entry(key_idx).handle_global);
    let blk = ctx.block();
    let key = blk.load(DOUBLE, &key_global);
    let _ = blk.call(
        DOUBLE,
        "js_put_value_set",
        &[
            (DOUBLE, recv),
            (DOUBLE, &key),
            (DOUBLE, &value),
            (DOUBLE, recv),
            (I32, "1"),
        ],
    );
    blk.unreachable();
    Ok(())
}
