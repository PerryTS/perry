//! #11910 for the method calls that have no method site: a Proxy receiver,
//! a computed key, a patched builtin-prototype name and the spread forms.
//!
//! ECMA-262 13.3.6.1 reads `recv[key]` BEFORE the arguments, so a getter, a
//! Proxy `get` trap or a nullish receiver's TypeError runs first. When the
//! arguments can observe that order (`args_may_observe_lookup`), the read
//! happens up front through `js_method_prepare`: it
//! performs the spec Get when the read is observable and returns the value,
//! or returns `METHOD_SITE_BY_NAME` for a receiver whose read nothing can
//! observe, which keeps the caller's own by-name dispatch after the
//! arguments. Calls whose arguments cannot observe the order keep the
//! caller's fused lowering byte for byte.

use crate::expr::method_site::CallExits;
use anyhow::Result;
use perry_hir::{CallArg, Expr};

use crate::expr::{FnCtx, lower_expr};
use crate::rooting::{Repr, operand_may_collect, with_rooted_group};
use crate::types::{DOUBLE, I1, I64, PTR};

/// Where the method key comes from.
#[derive(Clone, Copy)]
pub(crate) enum Key<'a> {
    /// A static name (`recv.m(...)`).
    Name(&'a str),
    /// A computed key, lowered after the receiver (`recv[k](...)`).
    Value(&'a Expr),
}

/// The call's arguments.
#[derive(Clone, Copy)]
pub(crate) enum Args<'a> {
    List(&'a [&'a Expr]),
    /// Regular and spread arguments, bundled into one array.
    Spread(&'a [CallArg]),
}

/// What the by-name half is handed: every value re-read below the arguments.
pub(crate) struct Parts {
    pub(crate) recv: String,
    /// The computed key (a `double`) after ToPropertyKey, for [`Key::Value`].
    pub(crate) key: Option<String>,
    /// The argument buffer and its length ([`Args::List`]).
    pub(crate) args_ptr: String,
    pub(crate) argc: String,
    /// The bundled argument array (`i64`, [`Args::Spread`]).
    pub(crate) array: String,
}

/// Can evaluating a spread call's arguments observe when the method is read?
/// A spread of anything but an array runs the iteration protocol (user code),
/// and copying an array reads elements the read (a getter, a Proxy trap) can
/// rewrite through an alias: only a fresh array literal has no alias.
pub(crate) fn spread_args_may_observe_lookup(ctx: &FnCtx<'_>, args: &[CallArg]) -> bool {
    args.iter().any(|a| match a {
        CallArg::Expr(e) => {
            crate::expr::method_site::args_may_observe_lookup(ctx, std::slice::from_ref(e))
        }
        CallArg::Spread(e) => {
            !matches!(e, Expr::Array(..))
                || crate::expr::method_site::args_may_observe_lookup(ctx, std::slice::from_ref(e))
        }
    })
}

/// `js_method_prepare` of a static name on `recv`, before the arguments: the
/// method as a value (a built-in's function too), or a by-name answer
/// (`method_site::emit_by_name_test`).
pub(crate) fn emit_prepare_name(ctx: &mut FnCtx<'_>, recv: &str, name: &str) -> String {
    let id = name_key_bits(ctx, name);
    ctx.block()
        .call(DOUBLE, "js_method_prepare", &[(DOUBLE, recv), (I64, &id)])
}

/// The bits of the key value `name`.
fn name_key_bits(ctx: &mut FnCtx<'_>, name: &str) -> String {
    let key_idx = ctx.strings.intern(name);
    let handle = format!("@{}", ctx.strings.entry(key_idx).handle_global);
    let key = ctx.block().load(DOUBLE, &handle);
    ctx.block().bitcast_double_to_i64(&key)
}

/// The call after the arguments of what [`emit_prepare_name`] read.
pub(crate) fn emit_read_call(
    ctx: &mut FnCtx<'_>,
    method: &str,
    value: &str,
    recv: &str,
    args: &[String],
) -> String {
    let bits = ctx.block().bitcast_double_to_i64(value);
    let named = crate::expr::method_site::emit_by_name_test(ctx.block(), &bits);
    let (args_ptr, argc) = crate::lower_call::emit_method_args_buffer(ctx, args);
    let parts = Parts {
        recv: recv.to_string(),
        key: None,
        args_ptr,
        argc,
        array: "0".to_string(),
    };
    emit_diamond(ctx, &named, value, &parts, |ctx, p| {
        emit_generic_by_name(ctx, method, p)
    })
}

fn emit_generic_by_name(ctx: &mut FnCtx<'_>, method: &str, p: &Parts) -> String {
    use crate::builtin_proto::{GenericRead, emit_generic_call_buffer};
    let args = (p.args_ptr.as_str(), p.argc.as_str());
    emit_generic_call_buffer(ctx, GenericRead::Receiver, &p.recv, method, args)
}

/// The generic arm of a guarded built-in call, `receiver.method(args)` by the
/// shared runtime helper (`builtin_proto::emit_generic_call`): each operand is
/// rooted across the next, and the method is read before arguments that can
/// observe it.
pub(crate) fn lower_generic(
    ctx: &mut FnCtx<'_>,
    receiver: &Expr,
    method: &str,
    args: &[&Expr],
    call_byte_offset: u32,
) -> Result<String> {
    use crate::builtin_proto::{GenericRead, emit_generic_call};
    use crate::expr::calls::emit_call_location_at;
    let observing = args.iter().any(|arg| {
        crate::expr::method_site::args_may_observe_lookup(ctx, std::slice::from_ref(*arg))
    });
    if observing {
        let (key, args) = (Key::Name(method), Args::List(args));
        return lower(ctx, receiver, key, args, |ctx, p| {
            emit_call_location_at(ctx, call_byte_offset);
            emit_generic_by_name(ctx, method, p)
        });
    }
    let mut operands: Vec<&Expr> = Vec::with_capacity(args.len() + 1);
    operands.push(receiver);
    operands.extend(args.iter().copied());
    crate::rooting::with_operands_rooted(ctx, &operands, |ctx, values| {
        let (recv, args) = values.split_first().expect("the receiver is operand 0");
        emit_call_location_at(ctx, call_byte_offset);
        Ok(emit_generic_call(
            ctx,
            GenericRead::Receiver,
            recv,
            method,
            args,
        ))
    })
}

/// Lower `object[key](args)` with the method read before the arguments; the
/// read is answered by `js_method_prepare` and `by_name` emits the
/// caller's own dispatch for the receivers whose read is not observable.
pub(crate) fn lower<'f>(
    ctx: &mut FnCtx<'f>,
    object: &Expr,
    key: Key<'_>,
    args: Args<'_>,
    by_name: impl FnOnce(&mut FnCtx<'f>, &Parts) -> String,
) -> Result<String> {
    let list_len = match args {
        Args::List(a) => a.len(),
        Args::Spread(_) => 0,
    };
    with_rooted_group(ctx, 4 + list_len, |ctx, group| {
        // The receiver is live across the read (which can run a getter) and
        // every argument; the key across the read and the arguments.
        let recv_i = group.lower(ctx, object, true)?;
        let key_i = match key {
            Key::Value(e) => Some(group.lower(ctx, e, true)?),
            Key::Name(_) => None,
        };
        // A computed key: GetValue (ECMA-262 6.2.5.5) first throws for a
        // nullish receiver, then performs ToPropertyKey, both before the
        // [[Get]] and the arguments. `js_method_key` answers the key that the
        // read and the by-name half both use, so a key's `Symbol.toPrimitive`
        // or `toString` runs exactly once, here.
        let key_root = match key {
            Key::Value(_) => {
                let recv = group.reread(ctx, recv_i)?;
                let key_box = group.reread(ctx, key_i.expect("computed key"))?;
                let property_key = ctx.block().call(
                    DOUBLE,
                    "js_method_key",
                    &[(DOUBLE, &recv), (DOUBLE, &key_box)],
                );
                Some(group.adopt_emitted(ctx, Repr::Boxed, &property_key, true))
            }
            Key::Name(_) => None,
        };
        let recv = group.reread(ctx, recv_i)?;
        let id = match key {
            // As a key value, the read answers a built-in's function too: the
            // by-name half would look the name up again. A spread keeps the
            // built-in's own entry.
            Key::Name(name) if matches!(args, Args::List(_)) => name_key_bits(ctx, name),
            Key::Name(name) => {
                let key_idx = ctx.strings.intern(name);
                let dispatch_global = ctx.strings.static_dispatch_global(key_idx);
                crate::strings::emit_static_dispatch_id(ctx.block(), &dispatch_global)
            }
            Key::Value(_) => {
                let key_box = group.reread_emitted(ctx, key_root.expect("computed key"));
                ctx.block().bitcast_double_to_i64(&key_box)
            }
        };
        let (named, value) = {
            let blk = ctx.block();
            let r = blk.call(DOUBLE, "js_method_prepare", &[(DOUBLE, &recv), (I64, &id)]);
            let bits = blk.bitcast_double_to_i64(&r);
            // Either by-name answer (`BY_NAME` or `BY_NAME_DIRECT`).
            let either = blk.or(I64, &bits, "2");
            let named = blk.icmp_eq(
                I64,
                &either,
                &crate::runtime_abi::METHOD_SITE_BY_NAME_DIRECT.to_string(),
            );
            // The marker is not a JS value: root `undefined` in its place.
            let undefined = crate::nanbox::TAG_UNDEFINED.to_string();
            let vbits = blk.select(I1, &named, I64, &undefined, &bits);
            (named, blk.bitcast_i64_to_double(&vbits))
        };
        let collects = match args {
            Args::List(a) => a.iter().any(|e| operand_may_collect(ctx, e)),
            Args::Spread(_) => true,
        };
        let value_root = group.adopt_emitted(ctx, Repr::Boxed, &value, collects);
        match args {
            Args::List(list) => {
                let collects: Vec<bool> =
                    list.iter().map(|a| operand_may_collect(ctx, a)).collect();
                let mut idx = Vec::with_capacity(list.len());
                for (i, a) in list.iter().enumerate() {
                    idx.push(group.lower(ctx, a, collects[i + 1..].iter().any(|&c| c))?);
                }
                let recv = group.reread(ctx, recv_i)?;
                let key = key_root.map(|k| group.reread_emitted(ctx, k));
                let value = group.reread_emitted(ctx, value_root);
                let mut vals = Vec::with_capacity(idx.len());
                for i in idx {
                    vals.push(group.reread(ctx, i)?);
                }
                let (args_ptr, argc) = crate::lower_call::emit_method_args_buffer(ctx, &vals);
                let parts = Parts {
                    recv,
                    key,
                    args_ptr,
                    argc,
                    array: "0".to_string(),
                };
                Ok(emit_diamond(ctx, &named, &value, &parts, by_name))
            }
            Args::Spread(list) => {
                crate::expr::call_spread::bundle_args_rooted(ctx, list, false, |ctx, acc| {
                    let recv = group.reread(ctx, recv_i)?;
                    let key = key_root.map(|k| group.reread_emitted(ctx, k));
                    let value = group.reread_emitted(ctx, value_root);
                    let parts = Parts {
                        recv,
                        key,
                        args_ptr: "null".to_string(),
                        argc: "0".to_string(),
                        array: acc.to_string(),
                    };
                    Ok(emit_diamond(ctx, &named, &value, &parts, by_name))
                })
            }
        }
    })
}

/// `named ? by_name(parts) : call value with this = recv`.
fn emit_diamond<'f>(
    ctx: &mut FnCtx<'f>,
    named: &str,
    value: &str,
    parts: &Parts,
    by_name: impl FnOnce(&mut FnCtx<'f>, &Parts) -> String,
) -> String {
    let named_idx = ctx.new_block("lookup_first.by_name");
    let value_idx = ctx.new_block("lookup_first.value");
    let merge_idx = ctx.new_block("lookup_first.merge");
    let named_l = ctx.block_label(named_idx);
    let value_l = ctx.block_label(value_idx);
    let merge_l = ctx.block_label(merge_idx);
    ctx.block().cond_br(named, &named_l, &value_l);
    ctx.current_block = named_idx;
    let r_named = by_name(ctx, parts);
    let named_end = ctx.block().label.clone();
    ctx.block().br(&merge_l);
    ctx.current_block = value_idx;
    let r_value = if parts.array != "0" {
        crate::lower_call::call_naming_callee(
            ctx,
            "js_method_call_value_apply",
            &[(DOUBLE, value), (DOUBLE, &parts.recv), (I64, &parts.array)],
        )
    } else {
        crate::lower_call::call_naming_callee(
            ctx,
            "js_method_call_value",
            &[
                (DOUBLE, value),
                (DOUBLE, &parts.recv),
                (PTR, &parts.args_ptr),
                (I64, &parts.argc),
            ],
        )
    };
    let value_end = ctx.block().label.clone();
    ctx.block().br(&merge_l);
    ctx.current_block = merge_idx;
    ctx.block()
        .phi(DOUBLE, &[(&r_named, &named_end), (&r_value, &value_end)])
}

/// Is `read` (the member an optional call's guard tests) the same reference
/// as the call's `callee`, with a base and a key that evaluate to the same
/// value twice?
fn same_reference(read: &Expr, callee: &Expr) -> bool {
    let same = |a: &Expr, b: &Expr| match (a, b) {
        (Expr::LocalGet(a), Expr::LocalGet(b)) => a == b,
        (Expr::This, Expr::This) => true,
        (Expr::String(a), Expr::String(b)) => a == b,
        (Expr::Integer(a), Expr::Integer(b)) => a == b,
        (Expr::Number(a), Expr::Number(b)) => a.to_bits() == b.to_bits(),
        (Expr::WellKnownSymbol(a), Expr::WellKnownSymbol(b)) => a == b,
        _ => false,
    };
    match (read, callee) {
        (
            Expr::PropertyGet {
                object: a,
                property: p,
                ..
            },
            Expr::PropertyGet {
                object: b,
                property: q,
                ..
            },
        ) => p == q && same(a, b),
        (
            Expr::IndexGet {
                object: a,
                index: i,
                ..
            },
            Expr::IndexGet {
                object: b,
                index: j,
                ..
            },
        ) => same(a, b) && same(i, j),
        _ => false,
    }
}

/// `callee == null ? undefined : callee(args)`, the optional-chain lowering of
/// `callee?.(args)` on a member: the call, and the rest of the chain it is
/// bound for. Its guard's read is the call's own method read, not a second one.
pub(crate) fn optional_member_call<'e>(
    condition: &Expr,
    then_expr: &Expr,
    else_expr: &'e Expr,
) -> Option<(&'e Expr, Option<(perry_hir::types::LocalId, &'e Expr)>)> {
    let (call, continuation) = match else_expr {
        Expr::ScopedTemp { id, value, body } => (value.as_ref(), Some((*id, body.as_ref()))),
        other => (other, None),
    };
    let (Expr::Call { callee, .. } | Expr::CallSpread { callee, .. }) = call else {
        return None;
    };
    let guards = matches!(then_expr, Expr::Undefined)
        && matches!(condition, Expr::Compare { op: perry_hir::CompareOp::LooseEq, left, right, .. }
            if matches!(right.as_ref(), Expr::Null) && same_reference(left, callee));
    guards.then_some((call, continuation))
}

/// `recv[key]?.(args)`, `recv[key]?.(...args)` and `recv.m?.(...args)` as the
/// optional-chain lowering builds them: `recv[key] == null ? undefined :
/// recv[key](args)`. ECMA-262 13.3.9.1 reads the member once: the guard's read
/// is the value tested, and the one called with `recv` as `this` after the
/// arguments. `recv.m?.(args)` has its own method site. `call` and `condition`
/// are what [`optional_member_call`] recognised.
pub(crate) fn try_lower_optional(
    ctx: &mut FnCtx<'_>,
    condition: &Expr,
    call: &Expr,
    continuation: Option<(perry_hir::types::LocalId, &Expr)>,
) -> Result<Option<String>> {
    let listed: Vec<&Expr>;
    let (callee, args, byte_offset) = match call {
        Expr::Call {
            callee,
            args,
            byte_offset,
            ..
        } if matches!(callee.as_ref(), Expr::IndexGet { .. }) => {
            listed = args.iter().collect();
            (callee, Args::List(&listed), *byte_offset)
        }
        Expr::CallSpread {
            callee,
            args,
            byte_offset,
            ..
        } => (callee, Args::Spread(args), *byte_offset),
        _ => return Ok(None),
    };
    let Expr::Compare { left: read, .. } = condition else {
        return Ok(None);
    };
    let (Expr::PropertyGet { object, .. } | Expr::IndexGet { object, .. }) = callee.as_ref() else {
        return Ok(None);
    };
    let list: &[&Expr] = match args {
        Args::List(a) => a,
        Args::Spread(_) => &[],
    };
    with_rooted_group(ctx, 2 + list.len(), |ctx, group| {
        // The read can run a getter, the arguments anything.
        let recv_i = group.lower(ctx, object, true)?;
        let value = lower_expr(ctx, read)?;
        let value_root = group.adopt_emitted(ctx, Repr::Boxed, &value, true);
        let undef_idx = ctx.new_block("optread.short");
        let call_idx = ctx.new_block("optread.call");
        let merge_idx = ctx.new_block("optread.merge");
        let undef_l = ctx.block_label(undef_idx);
        let call_l = ctx.block_label(call_idx);
        let merge_l = ctx.block_label(merge_idx);
        {
            let blk = ctx.block();
            let bits = blk.bitcast_double_to_i64(&value);
            let undef = blk.icmp_eq(I64, &bits, &crate::nanbox::TAG_UNDEFINED.to_string());
            let null = blk.icmp_eq(I64, &bits, &crate::nanbox::TAG_NULL.to_string());
            let short = blk.or(I1, &undef, &null);
            blk.cond_br(&short, &undef_l, &call_l);
        }
        ctx.current_block = call_idx;
        let r = match args {
            Args::List(list) => {
                let mut idx = Vec::with_capacity(list.len());
                for (i, a) in list.iter().enumerate() {
                    let collects = list[i + 1..].iter().any(|e| operand_may_collect(ctx, e));
                    idx.push(group.lower(ctx, a, collects)?);
                }
                let recv = group.reread(ctx, recv_i)?;
                let value = group.reread_emitted(ctx, value_root);
                let mut vals = Vec::with_capacity(idx.len());
                for i in idx {
                    vals.push(group.reread(ctx, i)?);
                }
                crate::expr::calls::emit_call_location_at(ctx, byte_offset);
                emit_read_value_call(ctx, &value, &recv, &vals)
            }
            Args::Spread(list) => {
                crate::expr::call_spread::bundle_args_rooted(ctx, list, false, |ctx, acc| {
                    let recv = group.reread(ctx, recv_i)?;
                    let value = group.reread_emitted(ctx, value_root);
                    crate::expr::calls::emit_call_location_at(ctx, byte_offset);
                    Ok(crate::lower_call::call_naming_callee(
                        ctx,
                        "js_method_call_value_apply",
                        &[(DOUBLE, &value), (DOUBLE, &recv), (I64, acc)],
                    ))
                })?
            }
        };
        // The rest of the chain runs on the live path.
        let r = match continuation {
            Some((id, body)) => crate::rooting::lower_scoped_body(ctx, id, &r, body)?,
            None => r,
        };
        let call_end = ctx.block().label.clone();
        ctx.block().br(&merge_l);
        ctx.current_block = undef_idx;
        ctx.block().br(&merge_l);
        ctx.current_block = merge_idx;
        let undefined = crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
        Ok(ctx
            .block()
            .phi(DOUBLE, &[(&r, &call_end), (&undefined, &undef_l)]))
    })
    .map(Some)
}

/// Call the value an optional call's guard read, with `recv` as `this`: a plain
/// function directly, any other value (a built-in, a bound `this`, a value that
/// is not callable) through the runtime's value call.
fn emit_read_value_call(ctx: &mut FnCtx<'_>, value: &str, recv: &str, args: &[String]) -> String {
    let merge_idx = ctx.new_block("optread.called");
    let merge_l = ctx.block_label(merge_idx);
    let mut results: Vec<(String, String)> = Vec::new();
    if crate::expr::method_site::keyed_method_site_enabled(ctx, args.len()) {
        let other_idx = ctx.new_block("optread.other");
        let other_l = ctx.block_label(other_idx);
        let bits = ctx.block().bitcast_double_to_i64(value);
        crate::expr::method_site::emit_function_value_call(
            ctx,
            &bits,
            recv,
            args,
            &[],
            CallExits {
                decline_l: &other_l,
                merge_l: &merge_l,
            },
            &mut results,
        );
        ctx.current_block = other_idx;
    }
    let (args_ptr, argc) = crate::lower_call::emit_method_args_buffer(ctx, args);
    let r = crate::lower_call::call_naming_callee(
        ctx,
        "js_method_call_value",
        &[
            (DOUBLE, value),
            (DOUBLE, recv),
            (PTR, &args_ptr),
            (I64, &argc),
        ],
    );
    results.push((r, ctx.block().label.clone()));
    ctx.block().br(&merge_l);
    ctx.current_block = merge_idx;
    let incoming: Vec<(&str, &str)> = results
        .iter()
        .map(|(v, l)| (v.as_str(), l.as_str()))
        .collect();
    ctx.block().phi(DOUBLE, &incoming)
}
