//! `arr.every(arrow)`, `arr.some(arrow)` and `arr.forEach(arrow)` as a loop at
//! the call site that calls the arrow's body directly.
//!
//! The admission is the one the checked entry `js_array_m_<method>1` makes: a
//! live plain Array that reads the unmodified `%Array.prototype%`. A receiver
//! it does not admit (a typed array, a Proxy, a subclass instance, an array
//! with its own method or prototype, a patched prototype) goes to that entry,
//! which performs the real `Get` and call. The callback needs no test: an
//! arrow literal is callable, and its body and parameter count are known here.
//!
//! The callback can do anything to the array, so an iteration holds no fact
//! about it across the call. It re-reads the array from its root and takes the
//! element from its slot only below the dense prefix P (`ArrayHeader::ek_prefix`),
//! where every slot is an own data element. Everything else is
//! `js_array_callback_element`'s: the head of a grown array, a hole, an index
//! past a shortened length, an accessor, a sparse store, an inherited index.
//! The bound is the length at entry.

use anyhow::Result;
use perry_hir::Expr;

use crate::expr::{nanbox_pointer_inline, unbox_to_i64, FnCtx};
use crate::nanbox::{TAG_FALSE_I64, TAG_HOLE_I64, TAG_TRUE_I64};
use crate::rooting;
use crate::types::{DOUBLE, I32, I64};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Method {
    Every,
    Some,
    ForEach,
}

impl Method {
    fn entry(self) -> &'static str {
        match self {
            Method::Every => "js_array_m_every1",
            Method::Some => "js_array_m_some1",
            Method::ForEach => "js_array_m_forEach1",
        }
    }

    /// The value of a call whose loop ran to the end.
    fn exhausted(self) -> &'static str {
        match self {
            Method::Every => TAG_TRUE_I64,
            Method::Some => TAG_FALSE_I64,
            Method::ForEach => crate::nanbox::TAG_UNDEFINED_I64,
        }
    }
}

/// An inline arrow the loop calls by its body symbol.
struct InlineArrow {
    body: String,
    params: usize,
    /// The body reads no environment: it is called without a function object,
    /// and one is born only for the checked entry.
    captureless: bool,
}

fn inline_arrow(ctx: &FnCtx<'_>, callback: &Expr) -> Option<InlineArrow> {
    let Expr::Closure {
        func_id,
        params,
        body,
        captures,
        captures_this,
        captures_new_target,
        is_arrow: true,
        is_async: false,
        is_generator: false,
        ..
    } = callback
    else {
        return None;
    };
    if params.len() > 3
        || params
            .iter()
            .any(|param| param.is_rest || param.arguments_object.is_some())
    {
        return None;
    }
    let captureless = !*captures_this
        && !*captures_new_target
        && crate::type_analysis::compute_auto_captures(ctx, params, body, captures).is_empty();
    Some(InlineArrow {
        body: crate::symbol_names::closure(ctx.strings.module_prefix(), *func_id),
        params: params.len(),
        captureless,
    })
}

/// Lower a folded `every` / `some` / `forEach` node whose callback is an
/// inline arrow, or return `None`.
pub(crate) fn try_lower(ctx: &mut FnCtx<'_>, expr: &Expr) -> Result<Option<String>> {
    let (method, array, callback) = match expr {
        Expr::ArrayEvery { array, callback } => (Method::Every, array, callback),
        Expr::ArraySome { array, callback } => (Method::Some, array, callback),
        Expr::ArrayForEach { array, callback } => (Method::ForEach, array, callback),
        _ => return Ok(None),
    };
    let Some(arrow) = inline_arrow(ctx, callback) else {
        return Ok(None);
    };
    lower(ctx, method, array, callback, &arrow).map(Some)
}

fn lower(
    ctx: &mut FnCtx<'_>,
    method: Method,
    array: &Expr,
    callback: &Expr,
    arrow: &InlineArrow,
) -> Result<String> {
    rooting::with_rooted_group(ctx, 2, |ctx, group| {
        let arr_idx = group.lower(ctx, array, true)?;
        let cb_idx = match arrow.captureless {
            true => None,
            false => Some(group.lower(ctx, callback, true)?),
        };
        let arr_box = group.reread(ctx, arr_idx)?;

        let entry_idx = ctx.new_block("arrcb.entry");
        let head_idx = ctx.new_block("arrcb.head");
        let body_idx = ctx.new_block("arrcb.body");
        let prefix_idx = ctx.new_block("arrcb.prefix");
        let slot_idx = ctx.new_block("arrcb.slot");
        let cold_idx = ctx.new_block("arrcb.cold");
        let present_idx = ctx.new_block("arrcb.present");
        let call_idx = ctx.new_block("arrcb.call");
        let next_idx = ctx.new_block("arrcb.next");
        let checked_idx = ctx.new_block("arrcb.checked");
        let merge_idx = ctx.new_block("arrcb.merge");
        let head_l = ctx.block_label(head_idx);
        let body_l = ctx.block_label(body_idx);
        let prefix_l = ctx.block_label(prefix_idx);
        let slot_l = ctx.block_label(slot_idx);
        let cold_l = ctx.block_label(cold_idx);
        let present_l = ctx.block_label(present_idx);
        let call_l = ctx.block_label(call_idx);
        let next_l = ctx.block_label(next_idx);
        let merge_l = ctx.block_label(merge_idx);
        let entry_l = ctx.block_label(entry_idx);
        let checked_l = ctx.block_label(checked_idx);
        let counter = ctx.func.alloca_entry(I32);

        crate::expr::array_proto_guard::emit_plain_array_method_branch(
            ctx, &arr_box, &entry_l, &checked_l,
        );

        ctx.current_block = entry_idx;
        let bound = {
            let blk = ctx.block();
            let raw = unbox_to_i64(blk, &arr_box);
            let len_ptr = blk.inttoptr(I64, &raw);
            let bound = blk.load(I32, &len_ptr);
            blk.store(I32, "0", &counter);
            blk.br(&head_l);
            bound
        };

        ctx.current_block = head_idx;
        let (i, exhausted) = {
            let blk = ctx.block();
            let i = blk.load(I32, &counter);
            let more = blk.icmp_ult(I32, &i, &bound);
            let exhausted = blk.bitcast_i64_to_double(method.exhausted());
            blk.cond_br(&more, &body_l, &merge_l);
            (i, exhausted)
        };

        ctx.current_block = body_idx;
        let arr_now = group.reread(ctx, arr_idx)?;
        let raw = {
            let blk = ctx.block();
            let raw = unbox_to_i64(blk, &arr_now);
            let typed =
                crate::expr::index_get::guarded_array::emit_array_guard_word_live(blk, &raw);
            blk.cond_br(&typed, &prefix_l, &cold_l);
            raw
        };
        ctx.current_block = prefix_idx;
        {
            let blk = ctx.block();
            let prefix = blk.array_ek_prefix(&raw);
            let in_prefix = blk.icmp_ult(I32, &i, &prefix);
            blk.cond_br(&in_prefix, &slot_l, &cold_l);
        }
        ctx.current_block = slot_idx;
        let slot_value = {
            let blk = ctx.block();
            let i64_i = blk.zext(I32, &i, I64);
            let byte_offset = blk.shl(I64, &i64_i, "3");
            let elements_addr = blk.array_elements_addr(&raw);
            let elem_addr = blk.add(I64, &elements_addr, &byte_offset);
            let elem_ptr = blk.inttoptr(I64, &elem_addr);
            let value = blk.load(DOUBLE, &elem_ptr);
            blk.br(&call_l);
            value
        };
        ctx.current_block = cold_idx;
        let cold_value = {
            let blk = ctx.block();
            let value = blk.call(
                DOUBLE,
                "js_array_callback_element",
                &[(I64, &raw), (I32, &i)],
            );
            let bits = blk.bitcast_double_to_i64(&value);
            let absent = blk.icmp_eq(I64, &bits, TAG_HOLE_I64);
            blk.cond_br(&absent, &next_l, &present_l);
            value
        };
        // The element's read may have run an accessor, which may have moved or
        // grown the array the third argument names.
        ctx.current_block = present_idx;
        let live = match arrow.params {
            0..=2 => None,
            _ => {
                let arr_now = group.reread(ctx, arr_idx)?;
                let blk = ctx.block();
                let raw = unbox_to_i64(blk, &arr_now);
                Some(blk.call(I64, "js_array_live_head", &[(I64, &raw)]))
            }
        };
        ctx.block().br(&call_l);

        ctx.current_block = call_idx;
        let element = ctx
            .block()
            .phi(DOUBLE, &[(&slot_value, &slot_l), (&cold_value, &present_l)]);
        let receiver = live.map(|live| {
            ctx.block()
                .phi(I64, &[(&raw, &slot_l), (&live, &present_l)])
        });
        let callee = match cb_idx {
            Some(cb_idx) => {
                let closure = group.reread(ctx, cb_idx)?;
                unbox_to_i64(ctx.block(), &closure)
            }
            None => "0".to_string(),
        };
        let mut args = vec![element];
        if arrow.params >= 2 {
            args.push(ctx.block().uitofp(I32, &i, DOUBLE));
        }
        if let Some(receiver) = receiver {
            args.push(nanbox_pointer_inline(ctx.block(), &receiver));
        }
        // An arrow never reads the receiver parameter.
        let result = crate::expr::body_call::emit_js_body_call(
            ctx.block(),
            crate::expr::body_call::JsBody::Symbol(&arrow.body),
            &callee,
            crate::expr::body_call::JS_THIS_UNDEFINED,
            &args,
        );
        let stopped = emit_decision(ctx, method, &result, &next_l, &merge_l);

        ctx.current_block = next_idx;
        {
            let blk = ctx.block();
            let i = blk.load(I32, &counter);
            let inc = blk.add(I32, &i, "1");
            blk.store(I32, &inc, &counter);
            blk.br(&head_l);
        }

        ctx.current_block = checked_idx;
        let callback_box = match cb_idx {
            Some(cb_idx) => group.reread(ctx, cb_idx)?,
            None => crate::expr::lower_expr(ctx, callback)?,
        };
        let arr_box = group.reread(ctx, arr_idx)?;
        let checked = ctx.block().call(
            DOUBLE,
            method.entry(),
            &[(DOUBLE, &arr_box), (DOUBLE, &callback_box)],
        );
        let checked_end = ctx.block().label.clone();
        ctx.block().br(&merge_l);

        ctx.current_block = merge_idx;
        let mut values = vec![
            (exhausted.as_str(), head_l.as_str()),
            (checked.as_str(), checked_end.as_str()),
        ];
        if let Some((value, label)) = &stopped {
            values.push((value.as_str(), label.as_str()));
        }
        Ok(ctx.block().phi(DOUBLE, &values))
    })
}

/// Branch on the callback's result: to `next_l` to go on, or through a block
/// that carries the call's value to `merge_l`. The two boolean boxes decide
/// inline; `js_is_truthy` answers for any other value.
fn emit_decision(
    ctx: &mut FnCtx<'_>,
    method: Method,
    result: &str,
    next_l: &str,
    merge_l: &str,
) -> Option<(String, String)> {
    let (stop_bits, go_bits) = match method {
        Method::ForEach => {
            ctx.block().br(next_l);
            return None;
        }
        Method::Every => (TAG_FALSE_I64, TAG_TRUE_I64),
        Method::Some => (TAG_TRUE_I64, TAG_FALSE_I64),
    };
    let other_idx = ctx.new_block("arrcb.other");
    let truthy_idx = ctx.new_block("arrcb.truthy");
    let stop_idx = ctx.new_block("arrcb.stop");
    let other_l = ctx.block_label(other_idx);
    let truthy_l = ctx.block_label(truthy_idx);
    let stop_l = ctx.block_label(stop_idx);

    let blk = ctx.block();
    let bits = blk.bitcast_double_to_i64(result);
    let goes_on = blk.icmp_eq(I64, &bits, go_bits);
    blk.cond_br(&goes_on, next_l, &other_l);

    ctx.current_block = other_idx;
    let blk = ctx.block();
    let stops = blk.icmp_eq(I64, &bits, stop_bits);
    blk.cond_br(&stops, &stop_l, &truthy_l);

    ctx.current_block = truthy_idx;
    let blk = ctx.block();
    let truthy = blk.call(I32, "js_is_truthy", &[(DOUBLE, result)]);
    let truthy = blk.icmp_ne(I32, &truthy, "0");
    match method {
        Method::Every => blk.cond_br(&truthy, next_l, &stop_l),
        _ => blk.cond_br(&truthy, &stop_l, next_l),
    }

    ctx.current_block = stop_idx;
    let blk = ctx.block();
    let value = blk.bitcast_i64_to_double(stop_bits);
    blk.br(merge_l);
    Some((value, stop_l))
}
