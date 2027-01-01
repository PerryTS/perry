//! `every`, `some`, `forEach`, `map` and `reduce` of an arrow or function
//! expression, as a loop at the call site that calls its body directly. The
//! runtime's callback path puts several frames between a level of recursion and
//! the next, which wasm's small engine stack cannot afford.
//!
//! The admission is the one the checked entry `js_array_m_<method>1` makes: a
//! live plain Array that reads the unmodified `%Array.prototype%`. A receiver
//! it does not admit (a typed array, a Proxy, a subclass instance, an array
//! with its own method or prototype, a patched prototype) goes to that entry,
//! which performs the real `Get` and call. The callback needs no test: an
//! function literal is callable, and its body and parameter count are known
//! here. The body gets an undefined receiver, which a sloppy function expression
//! coerces itself on entry.
//!
//! The callback can do anything to the array, so an iteration holds no fact
//! about it across the call. It re-reads the array from its root and takes the
//! element from its slot only below the dense prefix P (`ArrayHeader::ek_prefix`),
//! where every slot is an own data element. Everything else is
//! `js_array_callback_element`'s: the head of a grown array, a hole, an index
//! past a shortened length, an accessor, a sparse store, an inherited index.
//! The bound is the length at entry.
//!
//! `map`'s result array and `reduce`'s accumulator live in a root slot, which
//! holds a hole until a `reduce` without an initial value meets its first
//! element. `map`
//! allocates its result only when that cannot run user code
//! (`js_array_map_begin`); otherwise the checked entry does.

use anyhow::Result;
use perry_hir::Expr;

use crate::expr::{FnCtx, nanbox_pointer_inline, unbox_to_i64};
use crate::nanbox::{TAG_FALSE_I64, TAG_HOLE_I64, TAG_TRUE_I64};
use crate::rooting::{self, Arg, Repr, RootedAcc, RootedGroup};
use crate::types::{DOUBLE, I32, I64};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Method {
    Every,
    Some,
    ForEach,
    Map,
    Reduce,
}

impl Method {
    fn entry(self, seeded: bool) -> &'static str {
        match self {
            Method::Every => "js_array_m_every1",
            Method::Some => "js_array_m_some1",
            Method::ForEach => "js_array_m_forEach1",
            Method::Map => "js_array_m_map1",
            Method::Reduce if seeded => "js_array_m_reduce2",
            Method::Reduce => "js_array_m_reduce1",
        }
    }

    /// The value of a call whose loop ran to the end.
    fn exhausted(self) -> &'static str {
        match self {
            Method::Every => TAG_TRUE_I64,
            Method::Some => TAG_FALSE_I64,
            Method::ForEach => crate::nanbox::TAG_UNDEFINED_I64,
            Method::Map | Method::Reduce => unreachable!("answers from its accumulator"),
        }
    }

    /// The callback parameters ahead of the element (`reduce`'s accumulator).
    fn leading(self) -> usize {
        usize::from(self == Method::Reduce)
    }

    fn accumulates(self) -> bool {
        matches!(self, Method::Map | Method::Reduce)
    }
}

/// An inline arrow the loop calls by its body symbol.
struct InlineCallback {
    body: String,
    params: usize,
    /// The body reads no environment: it is called without a function object,
    /// and one is born only for the checked entry.
    captureless: bool,
}

fn inline_callback(ctx: &FnCtx<'_>, method: Method, callback: &Expr) -> Option<InlineCallback> {
    let Expr::Closure {
        func_id,
        params,
        body,
        captures,
        captures_this,
        captures_new_target,
        is_arrow,
        is_async: false,
        is_generator: false,
        ..
    } = callback
    else {
        return None;
    };
    if params.len() > 3 + method.leading()
        || params
            .iter()
            .any(|param| param.is_rest || param.arguments_object.is_some())
    {
        return None;
    }
    // A function expression can name itself, so it always gets its closure.
    let captureless = *is_arrow
        && !*captures_this
        && !*captures_new_target
        && crate::type_analysis::compute_auto_captures(ctx, params, body, captures).is_empty();
    Some(InlineCallback {
        body: crate::symbol_names::closure(ctx.strings.module_prefix(), *func_id),
        params: params.len(),
        captureless,
    })
}

/// Lower a folded `every` / `some` / `forEach` node whose callback is an
/// function literal, or return `None`.
pub(crate) fn try_lower(ctx: &mut FnCtx<'_>, expr: &Expr) -> Result<Option<String>> {
    let (method, array, callback, initial) = match expr {
        Expr::ArrayEvery { array, callback } => (Method::Every, array, callback, None),
        Expr::ArraySome { array, callback } => (Method::Some, array, callback, None),
        Expr::ArrayForEach { array, callback } => (Method::ForEach, array, callback, None),
        Expr::ArrayMap { array, callback } => (Method::Map, array, callback, None),
        Expr::ArrayReduce {
            array,
            callback,
            initial,
        } => (Method::Reduce, array, callback, initial.as_deref()),
        _ => return Ok(None),
    };
    let Some(arrow) = inline_callback(ctx, method, callback) else {
        return Ok(None);
    };
    // The loop tests the receiver below its operands: a seed that runs code
    // could replace `reduce` after the program read it.
    if initial.is_some_and(|seed| {
        crate::expr::method_site::args_may_observe_lookup(ctx, std::slice::from_ref(seed))
    }) {
        return Ok(None);
    }
    lower(ctx, method, array, callback, initial, &arrow).map(Some)
}

fn lower(
    ctx: &mut FnCtx<'_>,
    method: Method,
    array: &Expr,
    callback: &Expr,
    initial: Option<&Expr>,
    arrow: &InlineCallback,
) -> Result<String> {
    rooting::with_rooted_group(ctx, 3, |ctx, group| {
        let arr_idx = group.lower(ctx, array, true)?;
        let cb_idx = match arrow.captureless {
            true => None,
            false => Some(group.lower(ctx, callback, true)?),
        };
        let init_idx = match initial {
            Some(initial) => Some(group.lower(ctx, initial, true)?),
            None => None,
        };
        // `map` holds its result array here, `reduce` its accumulator.
        let (repr, seed) = match init_idx {
            Some(init_idx) => (Repr::Boxed, group.reread(ctx, init_idx)?),
            None if method == Method::Reduce => {
                let hole = ctx.block().bitcast_i64_to_double(TAG_HOLE_I64);
                (Repr::Boxed, hole)
            }
            None => (Repr::Ptr, "0".to_string()),
        };
        let _in_loop = crate::verify_facts::in_loop(ctx.func);
        let out = std::cell::OnceCell::<String>::new();
        rooting::with_rooted_accumulator(
            ctx,
            repr,
            &seed,
            method.accumulates(),
            |ctx, acc| {
                let value = emit_loop(
                    ctx,
                    group,
                    acc,
                    method,
                    callback,
                    LoopRoots {
                        arr_idx,
                        cb_idx,
                        init_idx,
                    },
                    arrow,
                )?;
                out.set(value).expect("built once");
                Ok(())
            },
            |_, _| Ok(out.get().expect("built").clone()),
        )
    })
}

/// The rooted operands of the loop.
#[derive(Clone, Copy)]
pub(crate) struct LoopRoots {
    pub(crate) arr_idx: usize,
    pub(crate) cb_idx: Option<usize>,
    pub(crate) init_idx: Option<usize>,
}

fn emit_loop<'a>(
    ctx: &mut FnCtx<'_>,
    group: &mut RootedGroup<'a>,
    acc: &mut RootedAcc,
    method: Method,
    callback: &'a Expr,
    LoopRoots {
        arr_idx,
        cb_idx,
        init_idx,
    }: LoopRoots,
    arrow: &InlineCallback,
) -> Result<String> {
    let arr_box = group.reread(ctx, arr_idx)?;

    let entry_idx = ctx.new_block("arrcb.entry");
    let head_idx = ctx.new_block("arrcb.head");
    let body_idx = ctx.new_block("arrcb.body");
    let prefix_idx = ctx.new_block("arrcb.prefix");
    let slot_idx = ctx.new_block("arrcb.slot");
    let cold_idx = ctx.new_cold_block("arrcb.cold");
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

    // Where the loop hands an accumulator to the merge.
    let done_idx = method.accumulates().then(|| ctx.new_block("arrcb.done"));
    let exit_l = done_idx.map_or_else(|| merge_l.clone(), |idx| ctx.block_label(idx));

    ctx.current_block = entry_idx;
    if method == Method::Map {
        let alloc_idx = ctx.new_block("arrcb.alloc");
        let alloc_l = ctx.block_label(alloc_idx);
        let raw = unbox_to_i64(ctx.block(), &arr_box);
        let result = ctx.block().call(I64, "js_array_map_begin", &[(I64, &raw)]);
        let declined = ctx.block().icmp_eq(I64, &result, "0");
        acc.store(ctx, result);
        ctx.block().cond_br(&declined, &checked_l, &alloc_l);
        ctx.current_block = alloc_idx;
    }
    let arr_box = group.reread(ctx, arr_idx)?;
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
        let exhausted =
            (!method.accumulates()).then(|| blk.bitcast_i64_to_double(method.exhausted()));
        blk.cond_br(&more, &body_l, &exit_l);
        (i, exhausted)
    };

    ctx.current_block = body_idx;
    let arr_now = group.reread(ctx, arr_idx)?;
    let raw = {
        let blk = ctx.block();
        let raw = unbox_to_i64(blk, &arr_now);
        let typed = crate::expr::index_get::guarded_array::emit_array_guard_word_live(blk, &raw);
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
    let element_params = arrow.params.saturating_sub(method.leading());
    let live = match element_params {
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
    if method == Method::Reduce && init_idx.is_none() {
        let seed_idx = ctx.new_block("arrcb.seed");
        let fold_idx = ctx.new_block("arrcb.fold");
        let seed_l = ctx.block_label(seed_idx);
        let fold_l = ctx.block_label(fold_idx);
        let current = acc.read(ctx);
        let blk = ctx.block();
        let bits = blk.bitcast_double_to_i64(&current);
        let unseeded = blk.icmp_eq(I64, &bits, TAG_HOLE_I64);
        blk.cond_br(&unseeded, &seed_l, &fold_l);
        ctx.current_block = seed_idx;
        acc.store(ctx, element.clone());
        ctx.block().br(&next_l);
        ctx.current_block = fold_idx;
    }
    let mut args = Vec::with_capacity(4);
    if method == Method::Reduce {
        args.push(acc.read(ctx));
    }
    args.push(element);
    if element_params >= 2 {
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
    let stopped = match method {
        Method::Map => {
            acc.call_void(
                ctx,
                "js_array_map_put",
                &[Arg::Plain(I32, &i), Arg::Plain(DOUBLE, &result)],
            );
            ctx.block().br(&next_l);
            None
        }
        Method::Reduce => {
            acc.store(ctx, result);
            ctx.block().br(&next_l);
            None
        }
        _ => emit_decision(ctx, method, &result, &next_l, &merge_l),
    };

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
    let init_box = match init_idx {
        Some(init_idx) => Some(group.reread(ctx, init_idx)?),
        None => None,
    };
    let mut operands = vec![(DOUBLE, arr_box.as_str()), (DOUBLE, callback_box.as_str())];
    operands.extend(init_box.as_deref().map(|init| (DOUBLE, init)));
    let checked = ctx
        .block()
        .call(DOUBLE, method.entry(init_idx.is_some()), &operands);
    let checked_end = ctx.block().label.clone();
    ctx.block().br(&merge_l);

    let (exhausted, exhausted_end) = match done_idx {
        Some(done_idx) => {
            ctx.current_block = done_idx;
            let value = match method {
                Method::Map => acc.call(ctx, DOUBLE, "js_array_map_end", &[]),
                Method::Reduce if init_idx.is_some() => acc.read(ctx),
                Method::Reduce => acc.call(ctx, DOUBLE, "js_array_reduce_end", &[]),
                _ => unreachable!("only map and reduce have a done block"),
            };
            let end = ctx.block().label.clone();
            ctx.block().br(&merge_l);
            (value, end)
        }
        None => (exhausted.expect("a fixed answer"), head_l.clone()),
    };

    ctx.current_block = merge_idx;
    let mut values = vec![
        (exhausted.as_str(), exhausted_end.as_str()),
        (checked.as_str(), checked_end.as_str()),
    ];
    if let Some((value, label)) = &stopped {
        values.push((value.as_str(), label.as_str()));
    }
    Ok(ctx.block().phi(DOUBLE, &values))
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
        Method::Map | Method::Reduce => unreachable!("no early exit"),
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
