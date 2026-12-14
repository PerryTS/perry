//! R-LIT-ACCESSOR: an object literal with accessors, all under static keys,
//! is born once with its final key list instead of key by key.
//!
//! HIR lowers every literal with a `get`/`set` to the source-ordered builder
//! `(o => { let v = e; js_object_literal_define(o, "k", v); …;
//! js_object_define_accessor(o, "x", get, set); …; return o })({})`, which
//! wpfacts and the layout families read as it is. Each definition there is a
//! dynamic key-add (and an accessor one attribute transition too). When every
//! key of the builder is a static, distinct, non-index ASCII key (a getter and
//! a setter of one key make one accessor), nothing reads `o` before it is
//! returned, and no value depends on the builder's own frame, the call is the
//! literal: the object is born with its keys in source order, the accessors'
//! attributes included (`js_object_alloc_literal_key_attrs`), and its slots
//! are filled by position as the values run in source order. A data slot is a
//! plain store; an accessor slot gets its pair, each closure bound to the
//! object as `js_object_define_accessor` binds it
//! (`js_object_literal_store_accessor`). Any other builder keeps its call.

use anyhow::Result;
use perry_hir::{Expr, Stmt};

use super::{lower_expr, nanbox_pointer_inline, FnCtx};
use crate::layout_desc::create_families::mentions;
use crate::rooting::{self, Arg, Repr};
use crate::types::{DOUBLE, I32, I64, PTR};

enum Op<'a> {
    /// Data key at this position, with its value.
    Data(u32, &'a Expr),
    /// One accessor definition at this position: a getter and a setter
    /// (each a closure or `undefined`).
    Accessor(u32, &'a Expr, &'a Expr),
}

struct Plan<'a> {
    keys: Vec<String>,
    kinds: Vec<u8>,
    ops: Vec<Op<'a>>,
}

/// A key the fresh list holds in source position: integer-like keys order
/// before the others in a literal, `__proto__` sets the prototype.
fn plain_key(key: &str) -> bool {
    crate::layout_desc::key_is_atom(key)
        && key.is_ascii()
        && key != "__proto__"
        && !key.as_bytes()[0].is_ascii_digit()
}

/// A value whose meaning is the builder's own frame, not the literal's.
fn frame_dependent(e: &Expr) -> bool {
    if matches!(
        e,
        Expr::NewTarget
            | Expr::Await(..)
            | Expr::Yield { .. }
            | Expr::SuperCall(..)
            | Expr::SuperCallSpread(..)
            | Expr::SuperMethodCall { .. }
            | Expr::SuperMethodCallSpread { .. }
            | Expr::SuperPropertyGet { .. }
            | Expr::SuperPropertySet { .. }
    ) {
        return true;
    }
    let mut found = false;
    perry_hir::walker::walk_expr_children(e, &mut |c| found = found || frame_dependent(c));
    found
}

fn plan<'a>(callee: &'a Expr, args: &'a [Expr]) -> Option<Plan<'a>> {
    let Expr::Closure {
        params,
        body,
        is_async: false,
        is_generator: false,
        ..
    } = callee
    else {
        return None;
    };
    if params.len() != 1
        || params[0].default.is_some()
        || !matches!(args, [Expr::Object(props)] if props.is_empty())
    {
        return None;
    }
    let o = params[0].id;
    let (last, defs) = body.split_last()?;
    if !matches!(last, Stmt::Return(Some(Expr::LocalGet(x)), _) if *x == o) {
        return None;
    }
    let mut plan = Plan {
        keys: Vec::new(),
        kinds: Vec::new(),
        ops: Vec::new(),
    };
    // The value temporary the next definition reads.
    let mut pending: Option<(u32, &Expr)> = None;
    let mut temps: Vec<u32> = Vec::new();
    for stmt in defs {
        match stmt {
            Stmt::Let {
                id,
                mutable: false,
                init: Some(init),
                ..
            } if pending.is_none() && !mentions(init, o) && !frame_dependent(init) => {
                temps.push(*id);
                pending = Some((*id, init));
            }
            Stmt::Expr(Expr::Call { callee, args, .. }) => {
                let Expr::ExternFuncRef { name, .. } = callee.as_ref() else {
                    return None;
                };
                match (name.as_str(), args.as_slice()) {
                    (
                        "js_object_literal_define",
                        [Expr::LocalGet(t), Expr::String(k), Expr::LocalGet(v)],
                    ) if *t == o => {
                        let (id, value) = pending.take()?;
                        if id != *v || !plain_key(k) || plan.keys.contains(k) {
                            return None;
                        }
                        plan.ops.push(Op::Data(plan.keys.len() as u32, value));
                        plan.keys.push(k.clone());
                        plan.kinds.push(b'd');
                    }
                    (
                        "js_object_define_accessor",
                        [Expr::LocalGet(t), Expr::String(k), get, set],
                    ) if *t == o && pending.is_none() => {
                        let half = |e: &Expr| match e {
                            Expr::Undefined => Some(false),
                            Expr::Closure { .. } if !mentions(e, o) && !frame_dependent(e) => {
                                Some(true)
                            }
                            _ => None,
                        };
                        let (has_get, has_set) = (half(get)?, half(set)?);
                        if !plain_key(k) || has_get == has_set {
                            return None;
                        }
                        let pos = match plan.keys.iter().position(|x| x == k) {
                            // The other half of an accessor already defined:
                            // one accessor, at the first definition's position.
                            Some(pos) => {
                                let kind = &mut plan.kinds[pos];
                                *kind = match (*kind, has_get) {
                                    (b's', true) | (b'g', false) => b'b',
                                    _ => return None,
                                };
                                pos
                            }
                            None => {
                                plan.keys.push(k.clone());
                                plan.kinds.push(if has_get { b'g' } else { b's' });
                                plan.keys.len() - 1
                            }
                        };
                        plan.ops.push(Op::Accessor(pos as u32, get, set));
                    }
                    _ => return None,
                }
            }
            _ => return None,
        }
    }
    if pending.is_some() || !plan.kinds.iter().any(|&k| k != b'd') {
        return None;
    }
    // A value temporary is read only by its definition.
    if plan.ops.iter().any(|op| match op {
        Op::Data(_, v) => temps.iter().any(|t| mentions(v, *t)),
        Op::Accessor(_, g, s) => temps.iter().any(|t| mentions(g, *t) || mentions(s, *t)),
    }) {
        return None;
    }
    Some(plan)
}

/// Lower `callee(args)` as the literal it builds, when it is one (module doc).
pub(crate) fn try_lower(
    ctx: &mut FnCtx<'_>,
    callee: &Expr,
    args: &[Expr],
) -> Result<Option<String>> {
    let Some(plan) = plan(callee, args) else {
        return Ok(None);
    };
    let mut packed = String::new();
    for key in &plan.keys {
        packed.push_str(key);
        packed.push('\0');
    }
    let keys_idx = ctx.strings.intern(&packed);
    let keys_entry = ctx.strings.entry(keys_idx);
    let keys_global = format!("@{}", keys_entry.bytes_global);
    let keys_len = keys_entry.byte_len.to_string();
    let kinds = String::from_utf8(plan.kinds.clone()).expect("ASCII kinds");
    let kinds_idx = ctx.strings.intern(&kinds);
    let kinds_global = format!("@{}", ctx.strings.entry(kinds_idx).bytes_global);
    let count = plan.keys.len().to_string();
    let handle = ctx.block().call(
        I64,
        "js_object_alloc_literal_key_attrs",
        &[
            (PTR, &keys_global),
            (I32, &keys_len),
            (PTR, &kinds_global),
            (I32, &count),
        ],
    );
    let value = rooting::with_rooted_accumulator(
        ctx,
        Repr::Ptr,
        &handle,
        true,
        |ctx, obj| {
            for op in &plan.ops {
                match op {
                    Op::Data(pos, value) => {
                        let v = lower_expr(ctx, value)?;
                        let bits = ctx.block().bitcast_double_to_i64(&v);
                        obj.call_void(
                            ctx,
                            "js_object_set_field",
                            &[Arg::Plain(I32, &pos.to_string()), Arg::Plain(I64, &bits)],
                        );
                    }
                    Op::Accessor(pos, get, set) => {
                        // One half is `undefined`: nothing runs between the two.
                        let g = lower_expr(ctx, get)?;
                        let s = lower_expr(ctx, set)?;
                        obj.call_void(
                            ctx,
                            "js_object_literal_store_accessor",
                            &[
                                Arg::Plain(I32, &pos.to_string()),
                                Arg::Plain(DOUBLE, &g),
                                Arg::Plain(DOUBLE, &s),
                            ],
                        );
                    }
                }
            }
            Ok(())
        },
        |ctx, obj| Ok(nanbox_pointer_inline(ctx.block(), obj)),
    )?;
    Ok(Some(value))
}

#[cfg(test)]
#[path = "accessor_literal_tests.rs"]
mod tests;
