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

use crate::expr::{lower_expr, FnCtx};
use crate::rooting::{with_rooted_group, Repr};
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
            // Both operands reach `js_headers_set` boxed: the value's
            // coercion (a `toString()` is user code) runs there, with the
            // Headers object rooted, never across a raw address (#11789).
            let pair = [Expr::String(k.clone()), vexpr.clone()];
            let (kv, pair_group) = crate::lower_call::lower_call_args_rooted(ctx, &pair)?;
            let h = group.reread_emitted(ctx, h_root);
            ctx.block().call(
                DOUBLE,
                "js_headers_set",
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
                .map(|(key, v)| (key.clone(), option_value_at(ctx, v, property_of(at.clone(), key))))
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
                        .map(|(key, v)| (key.clone(), option_value_at(ctx, v, property_of(at.clone(), key))))
                        .collect(),
                ),
                None => at,
            }
        }
        _ => at,
    }
}

/// `extract_options_fields` for a call that reads only a literal (no run-time
/// read of an options object): a bound option literal code may write before
/// the call is refused, as its compile-time keys and values may not be the
/// object's at the call.
pub(crate) fn extract_literal_options(
    ctx: &FnCtx<'_>,
    e: &Expr,
    call: &str,
) -> Result<Option<Vec<(String, Expr)>>> {
    if let Expr::LocalGet(id) = e {
        if matches!(ctx.option_object_locals.get(id), Some(None)) {
            anyhow::bail!(
                "{call}: the options object is written after its literal, and this call reads \
                 its options when it compiles: pass the literal at the call, or do not write \
                 the object"
            );
        }
    }
    Ok(extract_options_fields(ctx, e))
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
        Expr::LocalGet(id) => {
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
