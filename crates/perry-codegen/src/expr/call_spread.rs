//! CallSpread (function call with spread args).
//!
//! Extracted from `expr/mod.rs` to keep that file under the 2000-line cap.
//! Pure mechanical move — match arm bodies are verbatim copies, called from
//! `lower_expr`'s outer dispatch.
//!
//! # The argument-bundle accumulator (#7664)
//!
//! Six arms here bundle every argument — regular and spread, in source order —
//! into one JS array before dispatching. All six wrote the same loop, and all
//! six held the half-built array in a bare `i64` SSA register across it:
//!
//! ```llvm
//!   %acc  = call i64 @js_array_alloc(i32 0)
//!   %box  = call double @perry_fn_…(…)              ; arbitrary user code
//!   %part = call i64 @js_array_like_to_array(double %box)   ; ALLOCATES
//!   %acc2 = call i64 @js_array_concat(i64 %acc, i64 %part)  ; %acc is stale
//! ```
//!
//! `--statepoints --moving-only` reports that as `unrooted:alloc` — the fresh
//! array is in no safepoint's live bundle, so an evacuating minor inside
//! `js_array_like_to_array` neither marks nor rewrites it and `js_array_concat`
//! reads from-space. It is #7453's shape (a fresh heap value in a raw register
//! across an allocating helper) in the spread lowering rather than the URL one,
//! and it is reachable from `a.splice(1, 0, ...src)`.
//!
//! **The window is never empty here**, which is why the six sites share one
//! helper rather than each answering `operand_protection` separately: an
//! `Expr::CallSpread` has at least one spread argument by construction, and
//! `js_array_like_to_array` allocates unconditionally. So the accumulator is at
//! risk even when every operand is an inert literal — `f(...[1, 2])` is the
//! smallest reproducer, and an operands-only predicate answers `false` for it.
//!
//! [`bundle_args_rooted`] is the whole fix. It is `with_rooted_accumulator`
//! with the two fold steps this lowering needs (`js_array_push_f64` for a
//! regular argument, `js_array_spread_append` — the one spread drain — for a
//! spread source; it was `js_array_like_to_array` + `js_array_concat`), so the
//! accumulator never exists as a register the loop holds across an emission.

use anyhow::Result;
use perry_hir::{CallArg, Expr};

use crate::nanbox::double_literal;
use crate::native_value::MaterializationReason;
use crate::rooting::{self, Arg, Repr};
use crate::type_analysis::receiver_class_name;
use crate::types::{DOUBLE, I32, I64, PTR};

use super::{downgrade_buffer_aliases_in_expr, lower_expr, nanbox_pointer_inline, FnCtx};

/// The expression a call argument carries, whatever its spread-ness.
fn call_arg_expr(a: &CallArg) -> &Expr {
    match a {
        CallArg::Expr(e) | CallArg::Spread(e) => e,
    }
}

/// Bundle `args` into one source-ordered JS array with the accumulator rooted
/// for the whole loop, then hand the finished array to `finish` (#7664).
///
/// `select` decides which arguments participate: the multi-spread marshalling
/// arm folds only the spread sources, every other arm folds all of them.
///
/// `finish` runs BELOW the last collection point and ABOVE the release, so the
/// register it receives is the only one that ever escapes — the same split
/// [`rooting::with_rooted_accumulator`] imposes everywhere else.
///
/// `pub(crate)` since #7803: `NewDynamicSpread` and the dynamic
/// `super.m(...spread)` arm carried their own copies of this loop with the
/// accumulator in a bare register, and `Doc.compile`'s `new F(...args, src)`
/// is how that copy corrupted the heap — `js_array_push_f64` through the
/// pre-move accumulator writes a NaN-boxed string over whatever the recycled
/// from-space bytes now hold. One rooted implementation, no private copies.
pub(crate) fn bundle_args_rooted<'f, R>(
    ctx: &mut FnCtx<'f>,
    args: &[CallArg],
    spread_only: bool,
    finish: impl FnOnce(&mut FnCtx<'f>, &str) -> Result<R>,
) -> Result<R> {
    let acc0 = ctx.block().call(I64, "js_array_alloc", &[(I32, "0")]);
    // One-sided, and `true` in practice at every caller — see the module
    // header. It is still computed rather than hardcoded so that a future arm
    // with no spread source (and therefore no `js_array_like_to_array`) gets
    // the un-rooted IR byte for byte instead of paying for a window it does
    // not have.
    let protect = args.iter().any(|a| matches!(a, CallArg::Spread(_)))
        || rooting::any_operand_may_collect(ctx, args.iter().map(call_arg_expr));
    rooting::with_rooted_accumulator(
        ctx,
        Repr::Ptr,
        &acc0,
        protect,
        |ctx, acc| {
            for a in args {
                match a {
                    CallArg::Expr(e) => {
                        if spread_only {
                            continue;
                        }
                        let v = lower_expr(ctx, e)?;
                        acc.advance(ctx, "js_array_push_f64", &[Arg::Plain(DOUBLE, &v)]);
                    }
                    CallArg::Spread(e) => {
                        // The one spread drain appends in place; `advance`
                        // re-reads the accumulator below it (#7192's shape).
                        let part_box = lower_expr(ctx, e)?;
                        emit_spread_append(ctx, acc, e, &part_box);
                    }
                }
            }
            Ok(())
        },
        finish,
    )
}

/// Append spread operand `operand` (its value `part_box`) to the rooted
/// argument accumulator: `js_array_spread_append`, the complete drain. When
/// the operand is an instance of a known class whose `[Symbol.iterator]` is a
/// declared generator member (`proto_constants::iterator_member_site`), the
/// site first proves the member from the receiver's family layout and the
/// static prototype shapes, calls the generator body's entry itself and drains
/// that iterator (`js_array_spread_append_iterator`); a miss takes the
/// complete drain.
pub(crate) fn emit_spread_append(
    ctx: &mut FnCtx<'_>,
    acc: &mut rooting::RootedAcc,
    operand: &Expr,
    part_box: &str,
) {
    if crate::codegen::arguments::is_elided_arguments_spread(ctx, operand) {
        crate::codegen::arguments::emit_elided_arguments_spread_append(ctx, acc, part_box);
        return;
    }
    let site = acc
        .is_rooted()
        .then(|| crate::proto_constants::iterator_member_site(ctx, operand))
        .flatten();
    let Some(site) = site else {
        acc.advance(
            ctx,
            "js_array_spread_append",
            &[Arg::Plain(DOUBLE, part_box)],
        );
        return;
    };
    let slow = ctx.new_block("spreaditer.generic");
    let merge = ctx.new_block("spreaditer.merge");
    let slow_l = ctx.block_label(slow);
    let merge_l = ctx.block_label(merge);
    let iter = crate::proto_constants::emit_iterator_call(ctx, part_box, &site, &slow_l);
    acc.advance(
        ctx,
        "js_array_spread_append_iterator",
        &[Arg::Plain(DOUBLE, &iter)],
    );
    ctx.block().br(&merge_l);
    ctx.current_block = slow;
    acc.advance(
        ctx,
        "js_array_spread_append",
        &[Arg::Plain(DOUBLE, part_box)],
    );
    ctx.block().br(&merge_l);
    ctx.current_block = merge;
}

/// G8, the closure-callee arm's single spread source: the handle
/// `js_closure_call_apply_with_spread` copies its spread arguments from.
fn emit_elided_arguments_spread_handle(ctx: &mut FnCtx<'_>, bundle: &str) -> String {
    use crate::codegen::arguments::{emit_elided_arguments_object, emit_elided_spread_admitted};
    let Some(admitted) = emit_elided_spread_admitted(ctx, bundle) else {
        return super::unbox_to_i64(ctx.block(), bundle);
    };
    let fast = ctx.new_block("argspread.copy");
    let slow = ctx.new_block("argspread.walk");
    let merge = ctx.new_block("argspread.merge");
    let fast_l = ctx.block_label(fast);
    let slow_l = ctx.block_label(slow);
    let merge_l = ctx.block_label(merge);
    ctx.block().cond_br(&admitted, &fast_l, &slow_l);
    ctx.current_block = fast;
    let copied = super::unbox_to_i64(ctx.block(), bundle);
    let fast_end = ctx.block().label.clone();
    ctx.block().br(&merge_l);
    ctx.current_block = slow;
    let obj = emit_elided_arguments_object(ctx, bundle);
    let walked = ctx
        .block()
        .call(I64, "js_array_like_to_array", &[(DOUBLE, &obj)]);
    let slow_end = ctx.block().label.clone();
    ctx.block().br(&merge_l);
    ctx.current_block = merge;
    ctx.block()
        .phi(I64, &[(&copied, &fast_end), (&walked, &slow_end)])
}

pub(crate) fn lower(ctx: &mut FnCtx<'_>, expr: &Expr) -> Result<String> {
    let text = match expr {
        Expr::CallSpread { callee_text, .. } => callee_text.clone(),
        _ => None,
    };
    let enclosing_text = ctx.strings.replace_pending_callee_text(text);
    let value = lower_call_spread(ctx, expr);
    ctx.strings.replace_pending_callee_text(enclosing_text);
    value
}

/// The by-name apply call of `recv.method(...args)`: the entry that takes the
/// call's callee text when it has one, for the not-a-function TypeError.
pub(crate) fn emit_method_apply_by_id(
    ctx: &mut FnCtx<'_>,
    recv: &str,
    method_id: &str,
    array: &str,
) -> String {
    let text = ctx.strings.pending_callee_text_operand();
    if text == "null" {
        return ctx.block().call(
            DOUBLE,
            "js_native_call_method_apply_by_id",
            &[(DOUBLE, recv), (I64, method_id), (I64, array)],
        );
    }
    ctx.block().call(
        DOUBLE,
        "js_native_call_method_apply_by_id_text",
        &[(DOUBLE, recv), (I64, method_id), (I64, array), (PTR, &text)],
    )
}

fn lower_call_spread(ctx: &mut FnCtx<'_>, expr: &Expr) -> Result<String> {
    match expr {
        Expr::CallSpread {
            callee,
            args,
            byte_offset,
            ..
        } => {
            if let Expr::ObjectSuperPropertyGet { receiver, .. } = callee.as_ref() {
                return rooting::with_rooted_group(ctx, 2, |ctx, group| {
                    let recv = group.lower(ctx, receiver, true)?;
                    let function = group.lower(ctx, callee, true)?;
                    bundle_args_rooted(ctx, args, false, |ctx, array| {
                        let function = group.reread(ctx, function)?;
                        let receiver = group.reread(ctx, recv)?;
                        Ok(ctx.block().call(
                            DOUBLE,
                            "js_method_call_value_apply",
                            &[(DOUBLE, &function), (DOUBLE, &receiver), (I64, array)],
                        ))
                    })
                });
            }

            if let Expr::PropertyGet {
                object, property, ..
            } = callee.as_ref()
            {
                if let [CallArg::Expr(receiver), CallArg::Spread(list)] = args.as_slice() {
                    if property == "call"
                        && matches!(crate::type_analysis::static_type_of(ctx, list),
                        Some(perry_hir::types::Type::Named(name)) if name == "__perry_arguments_object")
                        && super::method_site::method_site_enabled(ctx, property, 2)
                    {
                        let bundle =
                            crate::codegen::arguments::is_elided_arguments_spread(ctx, list);
                        return rooting::with_rooted_group(ctx, 4, |ctx, group| {
                            let target = group.lower(ctx, object, true)?;
                            let target_value = group.reread(ctx, target)?;
                            let key = ctx.strings.intern(property);
                            let global = ctx.strings.static_dispatch_global(key);
                            let method_id =
                                crate::strings::emit_static_dispatch_id(ctx.block(), &global);
                            let lookup = super::method_site::emit_method_site_lookup(
                                ctx,
                                property,
                                &target_value,
                                &method_id,
                                &[],
                            );
                            let method = group.adopt_emitted(ctx, Repr::Boxed, &lookup.value, true);
                            let receiver = group.lower(ctx, receiver, true)?;
                            let list = group.lower(ctx, list, true)?;
                            let target = group.reread(ctx, target)?;
                            let method = group.reread_emitted(ctx, method);
                            let receiver = group.reread(ctx, receiver)?;
                            let list = group.reread(ctx, list)?;
                            // G8: an elided binding's operand is its bundle.
                            let helper = if bundle {
                                "js_arguments_bundle_call_spread"
                            } else {
                                "js_arguments_call_spread"
                            };
                            Ok(ctx.block().call(
                                DOUBLE,
                                helper,
                                &[
                                    (DOUBLE, &method),
                                    (DOUBLE, &target),
                                    (I64, &method_id),
                                    (DOUBLE, &receiver),
                                    (DOUBLE, &list),
                                ],
                            ))
                        });
                    }
                }
            }
            let spread_count = args
                .iter()
                .filter(|a| matches!(a, CallArg::Spread(_)))
                .count();
            let regular_count = args
                .iter()
                .filter(|a| matches!(a, CallArg::Expr(_)))
                .count();
            downgrade_buffer_aliases_in_expr(ctx, callee, MaterializationReason::UnknownCallEscape);
            for arg in args {
                match arg {
                    CallArg::Expr(expr) | CallArg::Spread(expr) => {
                        downgrade_buffer_aliases_in_expr(
                            ctx,
                            expr,
                            MaterializationReason::UnknownCallEscape,
                        )
                    }
                }
            }

            // console.log(...arr) / .info / .warn / .error / .debug — bundle
            // every regular arg + every spread source into a single array,
            // then dispatch to js_console_{log,warn,error}_spread. Without
            // this, the generic closure-spread path below treats `console.log`
            // as a closure value and js_closure_call_apply_with_spread fails
            // to dispatch (issue #407). Mirrors the multi-arg console.* path
            // in the Expr::Call codegen at lower_call.rs.
            if let Expr::PropertyGet {
                object, property, ..
            } = callee.as_ref()
            {
                if matches!(object.as_ref(), Expr::GlobalGet(_))
                    && matches!(
                        property.as_str(),
                        "log" | "info" | "warn" | "error" | "debug"
                    )
                {
                    if !crate::builtin_proto::console_intrinsic_proven(ctx, callee) {
                        // The real call: `globalThis.console.<m>(...args)`.
                        let real = Expr::CallSpread {
                            byte_offset: 0,
                            byte_end: 0,
                            callee: Box::new(Expr::property_get_unsited(
                                Box::new(Expr::property_get_unsited(
                                    Box::new(Expr::GlobalThisExpr),
                                    "console".to_string(),
                                )),
                                property.clone(),
                            )),
                            args: args.to_vec(),
                            type_args: Vec::new(),
                            callee_text: None,
                        };
                        return lower_expr(ctx, &real);
                    }
                    let runtime_fn = match property.as_str() {
                        "info" => "js_console_info_spread",
                        "debug" => "js_console_debug_spread",
                        "warn" => "js_console_warn_spread",
                        "error" => "js_console_error_spread",
                        _ => "js_console_log_spread",
                    };
                    return bundle_args_rooted(ctx, args, false, |ctx, acc| {
                        ctx.block().call_void(runtime_fn, &[(I64, acc)]);
                        Ok(double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)))
                    });
                }
            }

            // THR2: `f(...args)` on a module function is the plain call with
            // the spread argument producer (`dynamic_dispatch_spread.rs`): the
            // parameters come from the admitted source or from the drain's
            // fresh vector, and a rest or `arguments` array is never the
            // caller's source.
            if let Expr::FuncRef(fid) = callee.as_ref() {
                if let (Some(fname), Some((declared, has_rest, _, synthetic_is_rest))) = (
                    ctx.func_names.get(fid).cloned(),
                    ctx.func_signatures.get(fid).copied(),
                ) {
                    // `(fixed, rest, arguments)`, the plain call's ABI
                    // (`lower_call/func_ref.rs`): the fixed parameters, then
                    // the `...rest` array, then the synthetic `arguments`.
                    let abi = match (ctx.func_synthetic_arguments.contains(fid), has_rest) {
                        (false, false) => Some((declared, false, false)),
                        (false, true) => Some((declared.saturating_sub(1), true, false)),
                        (true, true) if synthetic_is_rest => {
                            Some((declared.saturating_sub(1), false, true))
                        }
                        (true, true) => Some((declared.saturating_sub(2), true, true)),
                        (true, false) => None,
                    };
                    if let Some((fixed, rest, arguments)) = abi {
                        return crate::lower_call::property_get::lower_function_spread_call(
                            ctx, &fname, args, fixed, rest, arguments,
                        );
                    }
                }
            }

            // Method-call shape `recv.method(...args)` on an any-typed receiver
            // (refs #421, hono blocker): without this arm, the closure-callee
            // path below evaluates `recv.method` via `js_object_get_field_by_name`
            // which returns undefined for class-prototype methods on dynamically
            // typed receivers, and `js_closure_call_apply_with_spread` then
            // silently no-ops. SmartRouter.match's inner `router.add(...routes[i])`
            // hit exactly this — the inner router never received the route
            // entries, so match returned empty `[[],[]]` even though the outer
            // SmartRouter had the routes in #routes. Bundle every arg (regular
            // + spread) into a single JS array, then dispatch through the new
            // `js_native_call_method_apply` runtime helper which materialises
            // the array into a temp buffer and forwards to `js_native_call_method`.
            //
            // Skip the same callee shapes the regular-Call path skips: GlobalGet
            // (e.g. `console.log` — handled by the spread-bundling arm above),
            // NativeModuleRef (dedicated codegen elsewhere), and ExternFuncRef
            // (the previous `FuncRef` arm catches the FuncRef case; ExternFuncRef
            // here means a top-level imported function reference, not a method).
            if let Expr::PropertyGet {
                object, property, ..
            } = callee.as_ref()
            {
                // #7191: imported values need method dispatch, while imported
                // namespace/function exports normally use the value path below.
                // #11175: call/apply/bind are shared, unbound prototype methods.
                // Their spread calls must retain the function receiver, including
                // an imported function. The old value
                // fallback only worked while these properties were bound wrappers.
                let function_method = matches!(property.as_str(), "call" | "apply" | "bind");
                let mut skip = matches!(
                    object.as_ref(),
                    Expr::GlobalGet(_) | Expr::NativeModuleRef(_)
                ) || (!function_method
                    && matches!(object.as_ref(), Expr::ExternFuncRef { name, .. }
                            if !ctx.imported_vars.contains(name.as_str())));
                // `recv.prop(...args)` where `prop` is an instance ACCESSOR
                // (`get prop()`) is NOT a method call: it must READ the accessor
                // (running the getter, which yields a function) and CALL that
                // function with the spread args. The method-apply path below
                // dispatches `prop` by name via `js_native_call_method`, which
                // looks up a same-named METHOD and throws "prop is not a
                // function" for an accessor. Skip it so the closure-callee path
                // lowers the callee `PropertyGet{recv, prop}` (invoking the
                // getter) and applies the spread to its result. Refs test262
                // language/arguments-object cls-*-spread-operator getter calls.
                if !skip {
                    if let Some(cls) = receiver_class_name(ctx, object) {
                        let mut cur = Some(cls);
                        while let Some(c) = cur {
                            let Some(ci) = ctx.classes.get(&c) else {
                                break;
                            };
                            if ci.getters.iter().any(|(n, _)| n == property) {
                                skip = true;
                                break;
                            }
                            cur = ci.extends_name.clone();
                        }
                    }
                }
                // #11394: a method the program writes onto a builtin
                // prototype is looked up before the short/native forms bind it.
                if !skip
                    && crate::lower_call::property_get::patched_proto::guards(ctx, object, property)
                {
                    return crate::lower_call::property_get::patched_proto::lower_spread(
                        ctx, object, property, args,
                    );
                }
                if !skip {
                    // THR2: the plain call's dispatch, method selected before
                    // the arguments, with the spread argument producer.
                    if let Some(result) =
                        crate::lower_call::property_get::try_lower_instance_method_spread_call(
                            ctx,
                            object,
                            property,
                            args,
                            *byte_offset,
                            callee,
                        )?
                    {
                        return Ok(result);
                    }
                    // #11910: the method is read before arguments that can
                    // observe it.
                    let observes =
                        crate::lower_call::lookup_first::spread_args_may_observe_lookup(ctx, args);
                    if observes {
                        use crate::lower_call::lookup_first::{lower, Args, Key};
                        return lower(
                            ctx,
                            object,
                            Key::Name(property),
                            Args::Spread(args),
                            |ctx, p| {
                                let key_idx = ctx.strings.intern(property);
                                let dispatch_global = ctx.strings.static_dispatch_global(key_idx);
                                let method_id = crate::strings::emit_static_dispatch_id(
                                    ctx.block(),
                                    &dispatch_global,
                                );
                                emit_method_apply_by_id(ctx, &p.recv, &method_id, &p.array)
                            },
                        );
                    }
                    let recv_box = lower_expr(ctx, object)?;
                    // Argument bundling allocates. Keep the receiver in a
                    // mutable root and reload it below those allocations.
                    let mut receiver_group = crate::rooting::open_rooted_group(1);
                    let receiver_root = receiver_group.adopt(ctx, object, &recv_box, true);
                    let result = bundle_args_rooted(ctx, args, false, |ctx, acc| {
                        let recv_box = receiver_group.reread(ctx, receiver_root)?;
                        let key_idx = ctx.strings.intern(property);
                        let dispatch_global = ctx.strings.static_dispatch_global(key_idx);
                        // Pure: `ptrtoint` + `or`, no collection point between
                        // the accumulator's final read and the dispatch.
                        let method_id =
                            crate::strings::emit_static_dispatch_id(ctx.block(), &dispatch_global);
                        Ok(emit_method_apply_by_id(ctx, &recv_box, &method_id, acc))
                    });
                    receiver_group.release(ctx);
                    return result;
                }
            }

            // Computed-member method call with spread: `recv[key](...args)`.
            // The literal `recv.method(...args)` shape is handled by the
            // PropertyGet arm above; the computed sibling lowers to a
            // `Call`/`CallSpread` with an `IndexGet` callee. Without this arm it
            // fell through to the closure-callee path below, which lowers
            // `recv[key]` to a bare method VALUE and calls it with no `this` —
            // so the method observed `this` = a field-less prototype stub
            // (missing instance data fields AND inherited methods). This is the
            // spread counterpart of the non-spread `js_native_call_method_{str_key,
            // value}` routing in `lower_call/early_branches.rs`. Bundle every
            // regular + spread arg into one array, then dispatch through
            // `js_native_call_method_value_apply`, which resolves the method by
            // the runtime key and binds `this = recv`. Skip a numeric index on a
            // non-class receiver (`arr[i](...)` array-element call), mirroring
            // the non-spread path, so element-call semantics are unchanged.
            if let Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } =
                callee.as_ref()
            {
                let object_is_class_ref = matches!(object.as_ref(), Expr::ClassRef(_))
                    || matches!(object.as_ref(), Expr::ExternFuncRef { name, .. }
                        if !ctx.imported_vars.contains(name) && !ctx.namespace_imports.contains(name)
                            && ctx.class_ids.contains_key(name));
                if !(crate::type_analysis::is_numeric_expr(ctx, index) && !object_is_class_ref) {
                    // #11910: the method is read before arguments that can
                    // observe it.
                    if crate::lower_call::lookup_first::spread_args_may_observe_lookup(ctx, args) {
                        use crate::lower_call::lookup_first::{lower, Args, Key};
                        return lower(
                            ctx,
                            object,
                            Key::Value(index),
                            Args::Spread(args),
                            |ctx, p| {
                                let key = p.key.as_deref().expect("computed key");
                                ctx.block().call(
                                    DOUBLE,
                                    "js_native_call_method_value_apply",
                                    &[(DOUBLE, &p.recv), (DOUBLE, key), (I64, &p.array)],
                                )
                            },
                        );
                    }
                    let rooted_operands: [&perry_hir::Expr; 2] = [object, index];
                    let (rooted_values, rooted_group) =
                        crate::lower_call::lower_operand_list_rooted(ctx, &rooted_operands)?;
                    let recv_box = rooted_values[0].clone();
                    let key_box = rooted_values[1].clone();
                    // Same second window as the `PropertyGet` arm above:
                    // `recv_box` and `key_box` are unrooted across the bundle.
                    // #7640, not this change.
                    let rooted_result = bundle_args_rooted(ctx, args, false, |ctx, acc| {
                        Ok(ctx.block().call(
                            DOUBLE,
                            "js_native_call_method_value_apply",
                            &[(DOUBLE, &recv_box), (DOUBLE, &key_box), (I64, acc)],
                        ))
                    });
                    rooted_group.release(ctx);
                    return rooted_result;
                }
            }

            // #6475: `ns.fn(...spread)` where `ns` is a namespace import and
            // `fn` is a REST function export (effect's
            // `Schema.Union(...Array.from(...))`). The regular-call path routes
            // through `try_lower_namespace_member_call`, which resolves the
            // export's `perry_fn_<src>__fn` symbol directly. The spread path
            // instead fell to `lower_expr(callee)` below, which resolves
            // `ns.fn` as a VALUE — and `property_get`'s bare-name `class_ids`
            // lookup returns a same-named CLASS ref for the collision
            // `Schema.Union` (a Union CLASS exists in an unrelated module),
            // baking it as the spread callee → "value is not a function". A
            // rest function's `perry_fn` symbol takes its trailing args as a
            // single bundled array, so bundle the whole spread into that rest
            // slot and call the symbol directly, exactly as the regular path
            // does for `fixed_count == 0`. Gated on a known rest-function
            // export, so class members and non-rest shapes are untouched.
            if let Expr::PropertyGet {
                object, property, ..
            } = callee.as_ref()
            {
                if let Expr::ExternFuncRef { name: ns_name, .. } = object.as_ref() {
                    let scoped_func_key = crate::namespace_member_func_key(ns_name, property);
                    let scoped_declared_count = ctx
                        .imported_func_param_counts
                        .get(&scoped_func_key)
                        .copied();
                    let declared_count = scoped_declared_count
                        .or_else(|| ctx.imported_func_param_counts.get(property).copied())
                        .unwrap_or(1);
                    let has_rest = if scoped_declared_count.is_some() {
                        ctx.imported_func_has_rest.contains(&scoped_func_key)
                    } else {
                        ctx.imported_func_has_rest.contains(property)
                    };
                    // #10197: a `let`/`const`-bound export (`export const
                    // mergeAll = (...ctxs) => …`) has no callable
                    // `perry_fn_<src>__<name>` — that symbol is its zero-arg
                    // VALUE getter — so bundling the spread into it returns
                    // the closure instead of calling it (effect's
                    // `Context.mergeAll(...contexts)` in `Layer.mergeAll`).
                    // Mirror `try_lower_namespace_member_call`: vars take the
                    // closure-callee path below, which reads the value and
                    // applies the spread through
                    // `js_closure_call_apply_with_spread`.
                    let is_var = ctx
                        .imported_vars
                        .contains(&crate::namespace_member_var_key(ns_name, property));
                    if ctx.namespace_imports.contains(ns_name)
                        && crate::expr::property_get::cjs_interop_exports_receiver(
                            ctx, ns_name, property,
                        )
                        .is_none()
                        && has_rest
                        && declared_count == 1
                        && !is_var
                    {
                        let source_prefix_opt = ctx
                            .namespace_member_prefixes
                            .get(&(ns_name.clone(), property.clone()))
                            .cloned()
                            .or_else(|| ctx.import_function_prefixes.get(property).cloned());
                        if let Some(source_prefix) = source_prefix_opt {
                            let origin_suffix = crate::expr::import_origin_suffix_ns(
                                ctx.import_function_origin_names,
                                ctx.namespace_member_origin_names,
                                ns_name,
                                property,
                            );
                            let symbol =
                                crate::symbol_names::function(&source_prefix, &origin_suffix);
                            // Bundle every arg (regular + spread) into the single
                            // rest array, in source order.
                            ctx.pending_declares
                                .push((symbol.clone(), DOUBLE, vec![DOUBLE]));
                            return bundle_args_rooted(ctx, args, false, |ctx, acc| {
                                // `nanbox_pointer_inline` is an `or` with the
                                // POINTER_TAG constant — pure, so the final read
                                // above it still dominates the call.
                                let rest_box = nanbox_pointer_inline(ctx.block(), acc);
                                Ok(ctx.block().call(DOUBLE, &symbol, &[(DOUBLE, &rest_box)]))
                            });
                        }
                    }
                }
            }

            // Closure callee path: `cb(reg0, reg1, ..., ...spread)` where
            // `cb` is a closure value (not a known FuncRef). We lower the
            // callee to its NaN-boxed value, marshal regular args into a
            // function-entry-allocated stack buffer, fold spread sources
            // into a single array (concat when multiple), then call
            // `js_closure_call_apply_with_spread`. This is what makes
            // patterns like `archetype.forEachWithComponents(types, cb)`
            // → `cb(entity, ...components)` actually invoke the user
            // callback (issue #412).
            //
            // The signature must match `runtime_decls.rs`:
            //   fn(closure_box: f64, regs_ptr: ptr, reg_count: i64,
            //      spread_arr_handle: i64) -> f64
            // #7803: the callee outlives everything below it — the register
            // buffer stores, `js_array_like_to_array` on the spread source, and
            // `bundle_args_rooted`'s concat — all of which allocate. Held in a
            // bare register it is in no statepoint live bundle, so the closure
            // this helper is handed is a pre-move address; the dependency-scale
            // corpus reports 16 of exactly this shape
            // (`unrooted:alloc -> js_array_like_to_array`, sinking into
            // `js_closure_call_apply_with_spread`).
            //
            // `open_rooted_group` rather than `with_rooted_group`: the release
            // has to sit below the consuming call, which is past the end of the
            // spread/regs marshalling block rather than inside it.
            //
            // #8159: `true` stays, and for the reason `NewDynamicSpread` gives
            // — a spread call reaches `js_array_like_to_array` on its spread
            // source unconditionally, so the window allocates in every
            // instance of this arm. Nothing to narrow, as opposed to nothing
            // narrowed.
            let mut callee_group = crate::rooting::open_rooted_group(1);
            let cb_box = lower_expr(ctx, callee)?;
            let cb_root = callee_group.adopt(ctx, callee, &cb_box, true);

            // `js_closure_call_apply_with_spread` appends the spread array
            // AFTER the register args, which silently reorders interleaved
            // calls like `f(5, ...[6,7,8], 9)` → `[5, 9, 6, 7, 8]`. Detect a
            // regular arg appearing *after* a spread and, in that case, build a
            // single source-ordered array and pass everything through the
            // spread channel (regs = none) so positional order is preserved
            // (spec ArgumentListEvaluation). The split path stays for the
            // common `f(a, b, ...c)` shape (regs strictly before spreads).
            let first_spread = args.iter().position(|a| matches!(a, CallArg::Spread(_)));
            let interleaved = first_spread
                .map(|fs| args[fs + 1..].iter().any(|a| matches!(a, CallArg::Expr(_))))
                .unwrap_or(false);

            let (regs_ptr, regs_len, spread_handle) = if interleaved {
                // Build one array containing every arg in source order, then
                // apply it as the entire argument list.
                //
                // The escaped register is safe HERE and only here: the accumulator's
                // final read is the last emission before
                // `js_closure_call_apply_with_spread`, which is the consuming call
                // itself, so no collection point separates them. Anything inserted
                // between this `if` and that call has to root the handle again.
                let acc_handle =
                    bundle_args_rooted(ctx, args, false, |_ctx, acc| Ok(acc.to_string()))?;
                ("null".to_string(), "0".to_string(), acc_handle)
            } else {
                // Regular args are evaluated first, in source order, and each
                // is rooted across the ones after it AND across the spread
                // marshalling below (the spread source is user code, and
                // `js_array_like_to_array` / the concat allocate). They are
                // stored into the stack buffer from the re-read, below the
                // spread handle's last emission (#11789 sweep: they used to be
                // stored where they were lowered, so the buffer held pre-move
                // addresses).
                let mut regs_group = crate::rooting::open_rooted_group(regular_count);
                let mut regs_roots: Vec<usize> = Vec::with_capacity(regular_count);
                for a in args {
                    if let CallArg::Expr(e) = a {
                        regs_roots.push(regs_group.lower(ctx, e, true)?);
                    }
                }

                // Marshal spread sources. 0 → "0" handle; 1 → unbox the one
                // array; multiple → concat onto a fresh array.
                let spread_handle = if spread_count == 0 {
                    "0".to_string()
                } else if spread_count == 1 {
                    let spread_expr = args
                        .iter()
                        .find_map(|a| match a {
                            CallArg::Spread(e) => Some(e),
                            _ => None,
                        })
                        .expect("spread_count == 1 guarantees one Spread");
                    let arr_box = lower_expr(ctx, spread_expr)?;
                    if crate::codegen::arguments::is_elided_arguments_spread(ctx, spread_expr) {
                        // G8: the bundle itself when the walk is the element
                        // copy (the helper below copies the elements out),
                        // else the drain over the rebuilt Arguments object.
                        emit_elided_arguments_spread_handle(ctx, &arr_box)
                    } else {
                        let blk = ctx.block();
                        blk.call(I64, "js_array_like_to_array", &[(DOUBLE, &arr_box)])
                    }
                } else {
                    // Concat all spread sources into a fresh array. Same
                    // escaped-register argument as the interleaved arm above:
                    // the consuming call is the next emission.
                    bundle_args_rooted(ctx, args, true, |_ctx, acc| Ok(acc.to_string()))?
                };
                // Marshal the regular args into a stack buffer (or null/0 if none).
                let (regs_ptr, regs_len) = if regular_count == 0 {
                    ("null".to_string(), "0".to_string())
                } else {
                    let buf_reg = ctx.func.alloca_entry_array(DOUBLE, regular_count);
                    for (idx, root) in regs_roots.iter().enumerate() {
                        let v = regs_group.reread(ctx, *root)?;
                        let slot = ctx
                            .block()
                            .gep(DOUBLE, &buf_reg, &[(I64, &format!("{}", idx))]);
                        ctx.block().store(DOUBLE, &v, &slot);
                    }
                    let ptr_reg = ctx.block().next_reg();
                    ctx.block().emit_raw(format!(
                        "{} = getelementptr [{} x double], ptr {}, i64 0, i64 0",
                        ptr_reg, regular_count, buf_reg
                    ));
                    (ptr_reg, regular_count.to_string())
                };
                regs_group.release(ctx);
                (regs_ptr, regs_len, spread_handle)
            };

            // Re-read below every allocation above: the slot is a mutable root
            // an evacuating cycle rewrites in place.
            let cb_box = callee_group.reread(ctx, cb_root)?;
            let result = crate::lower_call::call_naming_callee(
                ctx,
                "js_closure_call_apply_with_spread",
                &[
                    (DOUBLE, &cb_box),
                    // `f(...xs)`: a plain call.
                    (I64, crate::expr::body_call::JS_THIS_UNDEFINED),
                    (crate::types::PTR, &regs_ptr),
                    (I64, &regs_len),
                    (I64, &spread_handle),
                ],
            );
            // After the call: the helper allocates while it reads the slot.
            callee_group.release(ctx);
            Ok(result)
        }

        // -------- Math.fround --------
        _ => unreachable!("expr/mod.rs dispatched a variant not handled by this submodule"),
    }
}

#[cfg(test)]
#[path = "call_spread_iterator_tests.rs"]
mod call_spread_iterator_tests;
