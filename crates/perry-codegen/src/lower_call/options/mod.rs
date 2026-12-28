//! Options-object lowering: the "look at this options object literal and
//! decide what to do" family.
//!
//! Extracted from `lower_call.rs` (#1099, part of #1097) — pure move,
//! no behavior change. `extract_options_fields` is the shared core
//! extractor (plain `Expr::Object` *or* Phase-3 `__AnonShape_` synthesis);
//! `get_raw_string_ptr` / `build_headers_from_object` are the shared
//! field helpers. The per-native-API option-lowering surfaces live in
//! sub-modules, split by API at clean function boundaries:
//!
//! - `notification.rs` — perry/system `notificationSchedule({...})`
//! - `fetch.rs`         — Web Fetch family (fetch / axios / Headers /
//!                        Request / Response / blob / readable_stream)
//!
//! All three sub-modules + the core helpers are re-exported from the
//! parent `lower_call` module so the existing `super::<name>` /
//! `crate::lower_call::<name>` call sites keep resolving unchanged.

use anyhow::Result;
use perry_hir::Expr;

use crate::expr::{FnCtx, lower_expr};
use crate::rooting::{Repr, with_rooted_group};
use crate::types::{DOUBLE, I64};

mod fetch;
mod fetch_user_value;
mod notification;
pub(in crate::lower_call) use fetch::{lower_fetch_native_method, lower_response_init};
pub(in crate::lower_call) use notification::lower_notification_schedule;

/// Extract a raw string pointer (i64) from a NaN-boxed JSValue via the
/// unified helper. Handles string literals, concat results, and any
/// other expression that produces a NaN-boxed double.
pub(in crate::lower_call) fn get_raw_string_ptr(ctx: &mut FnCtx<'_>, e: &Expr) -> Result<String> {
    let v = lower_expr(ctx, e)?;
    Ok(raw_string_ptr_of(ctx, &v))
}

/// The raw-pointer half of [`get_raw_string_ptr`], for a caller that lowered
/// the string itself. A call with several operands lowers and roots them all
/// FIRST and converts the re-read values here, because the raw address is
/// only valid until the next collection (#11789 sweep).
pub(in crate::lower_call) fn raw_string_ptr_of(ctx: &mut FnCtx<'_>, v: &str) -> String {
    ctx.block()
        .call(I64, "js_get_string_pointer_unified", &[(DOUBLE, v)])
}

/// Build a Headers object from an inline object literal `{ "k": "v", ... }`.
/// Returns the boxed object.
pub(in crate::lower_call) fn build_headers_from_object(
    ctx: &mut FnCtx<'_>,
    props: &[(String, Expr)],
) -> Result<String> {
    with_rooted_group(ctx, 1, |ctx, group| {
        let h = ctx.block().call(DOUBLE, "js_headers_new", &[]);
        let h_root = group.adopt_emitted(ctx, Repr::Boxed, &h, !props.is_empty());
        for (k, vexpr) in props {
            // Both operands reach `js_headers_append` boxed: the value's
            // coercion (a `toString()` is user code) runs there, with the
            // Headers object rooted, never across a raw address (#11789).
            let pair = [Expr::String(k.clone()), vexpr.clone()];
            let (kv, pair_group) = crate::lower_call::lower_call_args_rooted(ctx, &pair)?;
            let h = group.reread_emitted(ctx, h_root);
            ctx.block().call(
                DOUBLE,
                "js_headers_append",
                &[(DOUBLE, &h), (DOUBLE, &kv[0]), (DOUBLE, &kv[1])],
            );
            pair_group.release(ctx);
        }
        Ok(group.reread_emitted(ctx, h_root))
    })
}

/// `object.key`, a read codegen makes (no source position).
fn property_of(object: Expr, key: &str) -> Expr {
    Expr::PropertyGet {
        object: Box::new(object),
        property: key.to_string(),
        byte_offset: 0,
        byte_end: 0,
    }
}

/// What a value of a bound option literal is when a call reads it, the
/// object's own value being at `at`: a constant stays (no code computes it),
/// a nested literal keeps its keys, each read at its own path, a const local
/// bound to an option literal is read as that local, and any other value is
/// the read of `at`.
fn option_value_at(ctx: &FnCtx<'_>, value: &Expr, at: Expr) -> Expr {
    match value {
        Expr::String(_)
        | Expr::Number(_)
        | Expr::Integer(_)
        | Expr::Bool(_)
        | Expr::Null
        | Expr::Undefined => value.clone(),
        Expr::LocalGet(id) if matches!(ctx.option_object_locals.get(id), Some(Some(_))) => {
            value.clone()
        }
        Expr::Object(props) => Expr::Object(
            props
                .iter()
                .map(|(key, v)| {
                    (
                        key.clone(),
                        option_value_at(ctx, v, property_of(at.clone(), key)),
                    )
                })
                .collect(),
        ),
        Expr::Array(elems, layout) => Expr::Array(
            elems
                .iter()
                .enumerate()
                .map(|(i, v)| {
                    let at = Expr::IndexGet {
                        object: Box::new(at.clone()),
                        index: Box::new(Expr::Integer(i as i64)),
                        byte_offset: 0,
                        byte_end: 0,
                        element_offset: 0,
                    };
                    option_value_at(ctx, v, at)
                })
                .collect(),
            layout.clone(),
        ),
        Expr::New {
            class_name, args, ..
        } if class_name.starts_with("__AnonShape_") => {
            let params = ctx
                .classes
                .get(class_name)
                .and_then(|c| c.constructor.as_ref())
                .filter(|k| k.params.len() == args.len())
                .map(|k| k.params.iter().map(|p| p.name.clone()).collect::<Vec<_>>());
            match params {
                Some(names) => Expr::Object(
                    names
                        .iter()
                        .zip(args.iter())
                        .map(|(key, v)| {
                            (
                                key.clone(),
                                option_value_at(ctx, v, property_of(at.clone(), key)),
                            )
                        })
                        .collect(),
                ),
                None => at,
            }
        }
        _ => at,
    }
}

/// `extract_options_fields` for a call that also reads a config at run time:
/// the keys and values of a literal codegen sees (`Some`), else `None`, and
/// the caller reads the value by [`with_config_reads`]. A bound option
/// literal code may write before the call is `None`: its compile-time keys
/// and values may not be the object's at the call.
pub(crate) fn extract_literal_options(ctx: &FnCtx<'_>, e: &Expr) -> Option<Vec<(String, Expr)>> {
    extract_options_fields(ctx, e)
}

/// [[Get]](`obj`, `key`) (ECMA-262 7.3.2) of a config value at run time: a
/// getter runs and the prototype chain is walked. A value that is no object
/// (undefined, null, a primitive) reads `undefined`, as an absent config.
pub(crate) fn config_get(ctx: &mut FnCtx<'_>, obj: &str, key: &str) -> String {
    let key_idx = ctx.strings.intern(key);
    let key_global = format!("@{}", ctx.strings.entry(key_idx).handle_global);
    let blk = ctx.block();
    let key_box = blk.load(DOUBLE, &key_global);
    let key_bits = blk.bitcast_double_to_i64(&key_box);
    let key_raw = blk.and(I64, &key_bits, crate::nanbox::POINTER_MASK_I64);
    blk.call(
        DOUBLE,
        "js_object_get_field_by_name_boxed",
        &[(DOUBLE, obj), (I64, &key_raw)],
    )
}

/// A config that is no literal codegen sees, read at run time: `config` is
/// evaluated once, then each of `keys` is read from it by [`config_get`], in
/// this order (the order the API reads them). `body` gets one read per key,
/// a scoped temp holding the value (`undefined` for an absent key); the
/// config and every value stay rooted across the reads after them and across
/// `body`.
pub(crate) fn with_config_reads<R>(
    ctx: &mut FnCtx<'_>,
    config: &Expr,
    keys: &[&str],
    body: impl FnOnce(&mut FnCtx<'_>, &[Expr]) -> Result<R>,
) -> Result<R> {
    let value = lower_expr(ctx, config)?;
    crate::rooting::with_scoped_values(ctx, &[(value.as_str(), None)], |ctx, obj| {
        config_reads_of(ctx, &obj[0], keys, body)
    })
}

/// [`with_config_reads`] for a config already bound to `obj` (a scoped temp).
pub(crate) fn config_reads_of<R>(
    ctx: &mut FnCtx<'_>,
    obj: &Expr,
    keys: &[&str],
    body: impl FnOnce(&mut FnCtx<'_>, &[Expr]) -> Result<R>,
) -> Result<R> {
    let reads: Vec<(usize, &str)> = keys.iter().map(|k| (0, *k)).collect();
    config_reads_multi(ctx, std::slice::from_ref(obj), &reads, body)
}

/// [`config_reads_of`] over several configs (scoped temps) whose reads
/// interleave: each read is (index into `objs`, key), done in this order.
pub(crate) fn config_reads_multi<R>(
    ctx: &mut FnCtx<'_>,
    objs: &[Expr],
    reads: &[(usize, &str)],
    body: impl FnOnce(&mut FnCtx<'_>, &[Expr]) -> Result<R>,
) -> Result<R> {
    let mut group = crate::rooting::open_rooted_group(reads.len());
    let mut roots = Vec::with_capacity(reads.len());
    for (i, key) in reads {
        let o = lower_expr(ctx, &objs[*i])?;
        let v = config_get(ctx, &o, key);
        roots.push(group.adopt_emitted(ctx, Repr::Boxed, &v, true));
    }
    let values: Vec<String> = roots
        .into_iter()
        .map(|r| group.reread_emitted(ctx, r))
        .collect();
    let scoped: Vec<(&str, Option<perry_hir::types::Type>)> =
        values.iter().map(|v| (v.as_str(), None)).collect();
    let result = crate::rooting::with_scoped_values(ctx, &scoped, body);
    group.release(ctx);
    result
}

/// `value !== undefined` as an i1: a run-time config's key is present.
pub(crate) fn config_defined(ctx: &mut FnCtx<'_>, value: &Expr) -> Result<String> {
    let v = lower_expr(ctx, value)?;
    let blk = ctx.block();
    let bits = blk.bitcast_double_to_i64(&v);
    Ok(blk.icmp_ne(I64, &bits, crate::nanbox::TAG_UNDEFINED_I64))
}

/// `typeof value === ty` as an i1 (the ToBoolean of the comparison).
pub(crate) fn config_typeof_is(ctx: &mut FnCtx<'_>, value: &Expr, ty: &str) -> Result<String> {
    let test = Expr::Compare {
        op: perry_hir::CompareOp::Eq,
        left: Box::new(Expr::TypeOf(Box::new(value.clone()))),
        right: Box::new(Expr::String(ty.to_string())),
        byte_offset: 0,
    };
    Ok(crate::lower_conditional::lower_expr_with_truthy(ctx, &test)?.1)
}

/// Run `f` only when `value` (a run-time config read) is not `undefined`:
/// an absent key and an `undefined` one are alike, as for a WebIDL
/// dictionary member.
pub(crate) fn if_config_defined(
    ctx: &mut FnCtx<'_>,
    value: &Expr,
    f: impl FnOnce(&mut FnCtx<'_>) -> Result<()>,
) -> Result<()> {
    let cond = config_defined(ctx, value)?;
    branch_values(
        ctx,
        &cond,
        &[],
        |ctx| f(ctx).map(|()| Vec::new()),
        |_| Ok(Vec::new()),
    )?;
    Ok(())
}

/// `cond ? then : else` over codegen: each arm emits its own code and gives
/// one value per entry of `tys`, merged by a phi each.
pub(crate) fn branch_values(
    ctx: &mut FnCtx<'_>,
    cond: &str,
    tys: &[crate::types::LlvmType],
    then_f: impl FnOnce(&mut FnCtx<'_>) -> Result<Vec<String>>,
    else_f: impl FnOnce(&mut FnCtx<'_>) -> Result<Vec<String>>,
) -> Result<Vec<String>> {
    let then_idx = ctx.new_block("config.then");
    let else_idx = ctx.new_block("config.else");
    let merge_idx = ctx.new_block("config.merge");
    let then_l = ctx.block_label(then_idx);
    let else_l = ctx.block_label(else_idx);
    let merge_l = ctx.block_label(merge_idx);
    ctx.block().cond_br(cond, &then_l, &else_l);
    ctx.current_block = then_idx;
    let then_v = then_f(ctx)?;
    let then_end = ctx.block().label.clone();
    ctx.block().br(&merge_l);
    ctx.current_block = else_idx;
    let else_v = else_f(ctx)?;
    let else_end = ctx.block().label.clone();
    ctx.block().br(&merge_l);
    ctx.current_block = merge_idx;
    Ok(tys
        .iter()
        .enumerate()
        .map(|(i, ty)| {
            ctx.block()
                .phi(*ty, &[(&then_v[i], &then_end), (&else_v[i], &else_end)])
        })
        .collect())
}

/// `value === undefined ? default : value` (a number default for a run-time
/// config read).
pub(crate) fn config_or(ctx: &mut FnCtx<'_>, value: &Expr, default: &str) -> Result<String> {
    let v = lower_expr(ctx, value)?;
    let blk = ctx.block();
    let bits = blk.bitcast_double_to_i64(&v);
    let undef = blk.icmp_eq(I64, &bits, crate::nanbox::TAG_UNDEFINED_I64);
    Ok(blk.select(crate::types::I1, &undef, DOUBLE, default, &v))
}

/// Phase 3 compat: extract `{key: value, ...}` pairs from an options
/// argument in a form that works whether the options literal reached us
/// as a plain `Expr::Object(props)` (pre-Phase-3 / spread/dynamic shapes)
/// or as an `Expr::New { class_name: "__AnonShape_N", args }` (Phase 3's
/// closed-shape synthesis path). For the anon-class form, `ctx.classes`
/// carries the class with its synthesized constructor — we pair each
/// constructor param name with its positional arg to recover the literal's
/// (key, value) view.
///
/// Returns `None` when the expression is neither shape — callers should
/// fall through to whatever they did before when the 2nd arg wasn't an
/// inline object.
pub(crate) fn extract_options_fields(ctx: &FnCtx<'_>, e: &Expr) -> Option<Vec<(String, Expr)>> {
    match e {
        Expr::Object(props) => Some(props.clone()),
        // A const local bound to an option literal no code writes before the
        // call (`collectors::option_stable_bindings`): the object exists, so
        // a key is read from it when the call reads it. Re-lowering the
        // literal's value expressions here would run them a second time. A
        // bound literal code may write is no literal here.
        // Nor is one whose read can throw: its constant values name no read.
        Expr::LocalGet(id) if !crate::expr::tdz_module_check::read_can_throw(ctx, *id) => {
            let props = ctx.option_object_locals.get(id)?.as_ref()?;
            Some(
                props
                    .iter()
                    .map(|(key, value)| {
                        let at = property_of(Expr::LocalGet(*id), key);
                        (key.clone(), option_value_at(ctx, value, at))
                    })
                    .collect(),
            )
        }
        Expr::New {
            class_name, args, ..
        } if class_name.starts_with("__AnonShape_") => {
            let class = ctx.classes.get(class_name)?;
            let ctor = class.constructor.as_ref()?;
            if ctor.params.len() != args.len() {
                return None;
            }
            let pairs: Vec<(String, Expr)> = ctor
                .params
                .iter()
                .zip(args.iter())
                .map(|(param, arg)| (param.name.clone(), arg.clone()))
                .collect();
            Some(pairs)
        }
        _ => None,
    }
}
