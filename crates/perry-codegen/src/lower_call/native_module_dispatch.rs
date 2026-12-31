//! `NATIVE_MODULE_TABLE` lookup + the generic
//! `lower_native_module_dispatch` driver that emits a call into a
//! native-stdlib runtime symbol from a `NativeModSig` row.

use crate::expr::record_value::ValueRecord;
use anyhow::Result;
use perry_hir::Expr;
use perry_hir::folded_call::{NativeRowMember, NativeRowReceiver};
use perry_hir::folded_call::{native_row_member, native_row_receiver};

use crate::expr::{FnCtx, nanbox_string_inline, unbox_cell_or_zero};
use crate::nanbox::double_literal;
use crate::native_value::{
    LoweredValue, MaterializationReason, materialize_native_handle_to_js_value,
    materialize_promise_boundary_to_js_value,
};
use crate::rooting::Repr;
use crate::types::{DOUBLE, I1, I32, I64, PTR};

use super::{NATIVE_MODULE_TABLE, NativeArgKind, NativeModSig, NativeRetKind};

/// The table module a call-site module name dispatches through.
fn normalized_table_module(module: &str) -> &str {
    // Mirror the well-known aliasing here so call-site lookups find the
    // right runtime fns regardless of which alias the user imported from.
    match module {
        "sys" => "util",
        // #6563: @lydell/node-pty is an API-identical fork of node-pty
        // (opencode imports the fork, kimi-code the original); both route to
        // the one runtime pty implementation.
        "@lydell/node-pty" => "node-pty",
        // #11211: `perry/container-compose` is the internal specifier for the
        // same compose surface `perry/compose` exposes (stdlib_features.rs
        // maps both to the `container` feature); share its rows.
        "perry/container-compose" => "perry/compose",
        m => m,
    }
}

/// The runtime symbol [`native_module_lookup`] selects, for the HIR provider
/// pass (`crate::providers`): the same choice lowering makes for the call.
pub(crate) fn native_lookup_runtime(
    module: &str,
    has_receiver: bool,
    method: &str,
    class_name: Option<&str>,
) -> Option<&'static str> {
    native_module_lookup(module, has_receiver, method, class_name).map(|sig| sig.runtime)
}

/// Look up a native module method in the static dispatch table.
/// Entries with `class_filter: Some("Pool")` only match when
/// `class_name == Some("Pool")`; entries with `class_filter: None`
/// match any class_name. More-specific entries (with class_filter)
/// are checked first. Provider admission is checked after table selection so
/// an unavailable known method is a compile error, not a by-name fallback.
#[allow(private_interfaces)]
pub fn native_module_lookup(
    module: &str,
    has_receiver: bool,
    method: &str,
    class_name: Option<&str>,
) -> Option<&'static NativeModSig> {
    let normalized = normalized_table_module(module);
    // First pass: look for an exact class_filter match.
    let exact = NATIVE_MODULE_TABLE.iter().find(|sig| {
        sig.module == normalized
            && sig.has_receiver == has_receiver
            && sig.method == method
            && sig.class_filter.is_some()
            && sig.class_filter == class_name
    });
    if exact.is_some() {
        return exact;
    }
    // Second pass: generic (class_filter == None) entries.
    NATIVE_MODULE_TABLE.iter().find(|sig| {
        sig.module == normalized
            && sig.has_receiver == has_receiver
            && sig.method == method
            && sig.class_filter.is_none()
    })
}

pub(crate) fn validate_native_module_provider(
    routing: &crate::native_routing::NativeRouting,
    sig: &NativeModSig,
) -> Result<()> {
    match routing
        .unprovided_symbol_diagnostic(sig.runtime, Some(&format!("{}.{}", sig.module, sig.method)))
    {
        Some(message) => Err(anyhow::anyhow!(message)),
        None => Ok(()),
    }
}

/// Lower a native module call through the dispatch table.
/// For receiver-less calls, `recv` should be None.
/// For instance method calls, `recv` is the receiver expression: it is
/// evaluated first and rooted across every argument with the arguments
/// themselves (#11789 sweep), and its handle is unboxed from the re-read.
#[allow(private_interfaces)]
pub fn lower_native_module_dispatch(
    ctx: &mut FnCtx<'_>,
    sig: &NativeModSig,
    recv: Option<&Expr>,
    args: &[Expr],
) -> Result<String> {
    crate::native_routing::with_program_routing(|routing| {
        validate_native_module_provider(routing, sig)
    })?;

    // Native-table calls used to lower arguments into bare SSA registers one
    // at a time. If a later argument allocated or called user code, an earlier
    // object/closure could move before the FFI call (for example
    // `https.createServer(options, common.mustCall(handler))`), leaving the
    // runtime with a valid-looking pointer to an evacuated `{}`. Root the
    // complete operand window and coerce only the post-window re-reads.
    //
    // #11789 sweep: the receiver is the first operand of the same window — an
    // instance method's receiver was unboxed to a raw handle BEFORE the
    // arguments were lowered, so `conn.query(String(x), work())` kept a bare
    // handle across `work`. And a `VarArgsAsArray` tail allocates its array
    // AFTER the re-read, so every operand's window is "collects" there.
    let operands: Vec<&Expr> = recv.into_iter().chain(args.iter()).collect();
    let has_receiver = recv.is_some();
    let packs_varargs = sig.args.contains(&NativeArgKind::VarArgsAsArray);
    // #11830: coercing a `StrPtr` argument (`js_value_to_str_ptr_for_ffi`)
    // materialises a short string or `JSON.stringify`s an object, so it
    // allocates and can run a user `toJSON` / `toString`. Doing it argument by
    // argument left every earlier raw pointer one collection from stale. Each
    // such operand is therefore coerced, in order, into its own rooted slot
    // first, and the raw pointers are read back in one pass after the last
    // coercion. A string literal is already a heap string and keeps the
    // in-place conversion.
    let first_arg = usize::from(has_receiver);
    let packed_from = sig
        .args
        .iter()
        .position(|k| *k == NativeArgKind::VarArgsAsArray)
        .unwrap_or(usize::MAX);
    let coerces: Vec<bool> = operands
        .iter()
        .enumerate()
        .map(|(o, e)| {
            o >= first_arg
                && o - first_arg < packed_from
                && sig.args.get(o - first_arg) == Some(&NativeArgKind::StrPtr)
                && !matches!(e, Expr::String(_))
        })
        .collect();
    let body = |ctx: &mut FnCtx<'_>, all_values: &[String]| -> Result<String> {
        // Build the LLVM arg list: receiver handle (if any) + coerced args.
        let mut llvm_args: Vec<(crate::types::LlvmType, String)> = Vec::new();
        let mut arg_types: Vec<crate::types::LlvmType> = Vec::new();

        // Receiver handle
        let rooted_args = if has_receiver {
            let handle = unbox_cell_or_zero(ctx.block(), &all_values[0]);
            llvm_args.push((I64, handle));
            arg_types.push(I64);
            &all_values[1..]
        } else {
            all_values
        };

        // Coerce each arg per the sig's coercion rules.
        // If more args are passed than the sig declares, pass extras as F64.
        let mut i = 0;
        while i < args.len() {
            let kind = sig.args.get(i).copied().unwrap_or(NativeArgKind::F64);
            if kind == NativeArgKind::VarArgsAsArray {
                // Pack args[i..] into a freshly allocated JS array and pass a
                // single i64 ArrayHeader pointer. VarArgsAsArray must be the
                // last entry in `sig.args`, so any further declared kinds
                // would be unreachable — break after consuming.
                let remaining = &rooted_args[i..];
                let cap = (remaining.len() as u32).to_string();
                let mut arr = ctx.block().call(I64, "js_array_alloc", &[(I32, &cap)]);
                for v in remaining {
                    let blk = ctx.block();
                    arr = blk.call(I64, "js_array_push_f64", &[(I64, &arr), (DOUBLE, v)]);
                }
                llvm_args.push((I64, arr));
                arg_types.push(I64);
                i = args.len();
                break;
            }
            let lowered = rooted_args[i].clone();
            match kind {
                NativeArgKind::F64 | NativeArgKind::F64OrHole => {
                    llvm_args.push((DOUBLE, lowered));
                    arg_types.push(DOUBLE);
                }
                // Already coerced to a rooted raw pointer (see `coerces`).
                NativeArgKind::StrPtr if coerces[first_arg + i] => {
                    llvm_args.push((I64, lowered));
                    arg_types.push(I64);
                }
                NativeArgKind::StrPtr => {
                    let blk = ctx.block();
                    let ptr = blk.call(I64, "js_value_to_str_ptr_for_ffi", &[(DOUBLE, &lowered)]);
                    llvm_args.push((I64, ptr));
                    arg_types.push(I64);
                }
                NativeArgKind::PtrI64 => {
                    // A value of another type is passed as a missing one.
                    let blk = ctx.block();
                    let bits = blk.bitcast_double_to_i64(&lowered);
                    let tag = blk.lshr(I64, &bits, "48");
                    let object = blk.icmp_eq(I64, &tag, crate::nanbox::POINTER_TAG_TOP16_I64);
                    let handle = blk.icmp_eq(I64, &tag, crate::nanbox::HANDLE_TAG_TOP16_I64);
                    let is_reference = blk.or(crate::types::I1, &object, &handle);
                    let address = blk.and(I64, &bits, crate::nanbox::POINTER_MASK_I64);
                    let checked = blk.select(crate::types::I1, &is_reference, I64, &address, "0");
                    llvm_args.push((I64, checked));
                    arg_types.push(I64);
                }
                NativeArgKind::JsvalI64 => {
                    // Bitcast the NaN-boxed f64 to i64 without unboxing —
                    // the callee will interpret the raw bits.
                    let blk = ctx.block();
                    let bits = blk.bitcast_double_to_i64(&lowered);
                    llvm_args.push((I64, bits));
                    arg_types.push(I64);
                }
                NativeArgKind::VarArgsAsArray => unreachable!("handled above"),
            }
            i += 1;
        }
        // If fewer args than sig expects, pad with undefined / 0 / empty-array.
        for kind in sig.args.iter().skip(i) {
            match kind {
                NativeArgKind::F64 => {
                    llvm_args.push((
                        DOUBLE,
                        double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)),
                    ));
                    arg_types.push(DOUBLE);
                }
                NativeArgKind::F64OrHole => {
                    let hole = double_literal(f64::from_bits(crate::nanbox::TAG_HOLE));
                    llvm_args.push((DOUBLE, hole));
                    arg_types.push(DOUBLE);
                }
                NativeArgKind::StrPtr | NativeArgKind::PtrI64 => {
                    llvm_args.push((I64, "0".to_string()));
                    arg_types.push(I64);
                }
                NativeArgKind::JsvalI64 => {
                    // A missing NA_JSV arg is JS `undefined`, not numeric 0.
                    // NA_JSV slots carry the *raw NaN-box bits* as i64, so a
                    // padded `0` would be read back as the f64 `0.0` (a number)
                    // — issue #1852: `socket.end()` with no args then
                    // stringified `0` and wrote a spurious "0" byte before FIN.
                    // Pad with the TAG_UNDEFINED bit pattern so the callee's
                    // value-probe sees `undefined`.
                    llvm_args.push((I64, (crate::nanbox::TAG_UNDEFINED as i64).to_string()));
                    arg_types.push(I64);
                }
                NativeArgKind::VarArgsAsArray => {
                    // No user args at this position — pass an empty array.
                    let arr = ctx.block().call(I64, "js_array_alloc", &[(I32, "0")]);
                    llvm_args.push((I64, arr));
                    arg_types.push(I64);
                }
            }
        }
        // `findPackageJSON()` distinguishes a missing first argument from an
        // explicitly supplied `undefined`, although both otherwise lower to the
        // same NaN-box value. Preserve the source call arity for the runtime.
        if sig.runtime == "js_module_find_package_json" {
            llvm_args.push((DOUBLE, double_literal(args.len() as f64)));
            arg_types.push(DOUBLE);
        }

        let thread_launch = matches!(
            sig.runtime,
            "js_thread_spawn" | "js_thread_parallel_map" | "js_thread_parallel_filter"
        );
        if thread_launch
            && crate::codegen::thread_guard::enabled(
                ctx.program_has_thread_agents,
                ctx.target_triple,
            )
        {
            use crate::codegen::thread_guard::{program_walker, walker};
            let program = program_walker(ctx.strings.thread_literal_callback_prefix());
            let module = walker(ctx.strings.module_prefix());
            let address = |f: &str| format!("ptrtoint (ptr @{f} to i64)");
            let args = [(I64, address(&program)), (I64, address(&module))];
            for f in [program, module] {
                ctx.pending_declares.push((f, crate::types::VOID, vec![]));
            }
            let args = args.each_ref().map(|(ty, value)| (*ty, value.as_str()));
            ctx.block().call_void("js_thread_agent_slots", &args);
        }
        let runtime = if thread_launch {
            let prepare = format!(
                "__perry_prepare_thread_strings_{}",
                ctx.strings.thread_literal_callback_prefix()
            );
            ctx.pending_declares
                .push((prepare.clone(), crate::types::VOID, vec![]));
            llvm_args.push((I64, format!("ptrtoint (ptr @{} to i64)", prepare)));
            arg_types.push(I64);
            format!("{}_with_literals", sig.runtime)
        } else {
            sig.runtime.to_string()
        };
        let runtime = runtime.as_str();

        // Determine return type for the declare
        let ret_type = match sig.ret {
            NativeRetKind::GcPtr
            | NativeRetKind::NullableGcPtr
            | NativeRetKind::HandleId
            | NativeRetKind::Reference
            | NativeRetKind::Promise
            | NativeRetKind::Str
            | NativeRetKind::ObjFromJsonStr => I64,
            NativeRetKind::F64 => DOUBLE,
            NativeRetKind::I32Void => I32,
            NativeRetKind::Void => crate::types::VOID,
        };

        ctx.pending_declares
            .push((runtime.to_string(), ret_type, arg_types));

        let arg_slices: Vec<(crate::types::LlvmType, &str)> =
            llvm_args.iter().map(|(t, s)| (*t, s.as_str())).collect();

        match sig.ret {
            // The id may be of an old record that only native memory names: the runtime's
            // constructor tells a marking cycle of it (R-HANDED-ID).
            NativeRetKind::HandleId | NativeRetKind::Reference => {
                let boxed = match sig.ret {
                    NativeRetKind::HandleId => "js_nanbox_handle",
                    _ => "js_nanbox_pointer",
                };
                ctx.pending_declares
                    .push((boxed.to_string(), DOUBLE, vec![I64]));
                let blk = ctx.block();
                let raw = blk.call(I64, sig.runtime, &arg_slices);
                Ok(blk.call(DOUBLE, boxed, &[(I64, &raw)]))
            }

            NativeRetKind::NullableGcPtr => {
                let blk = ctx.block();
                let raw = blk.call(I64, sig.runtime, &arg_slices);
                let boxed = crate::expr::nanbox_pointer_inline(blk, &raw);
                let is_null = blk.icmp_eq(I64, &raw, "0");
                Ok(blk.select(
                    crate::types::I1,
                    &is_null,
                    DOUBLE,
                    &crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_NULL)),
                    &boxed,
                ))
            }
            NativeRetKind::GcPtr => {
                let blk = ctx.block();
                let raw = blk.call(I64, sig.runtime, &arg_slices);
                let lowered = LoweredValue::native_handle(raw.clone());
                ctx.record_lowered_value(
                    "NativeModuleReturn",
                    None,
                    "native_module.raw_handle",
                    &lowered,
                    ValueRecord {
                        bounds_state: None,
                        alias_state: None,
                        materialization_reason: None,
                        emitted_inbounds: false,
                        emitted_noalias: false,
                        notes: vec![format!("runtime={}", sig.runtime)],
                    },
                );
                Ok(materialize_native_handle_to_js_value(
                    ctx,
                    lowered,
                    MaterializationReason::ReturnAbi,
                ))
            }
            NativeRetKind::Promise => {
                let blk = ctx.block();
                let raw = blk.call(I64, sig.runtime, &arg_slices);
                let lowered = LoweredValue::promise_boundary(raw.clone());
                ctx.record_lowered_value(
                    "NativeModuleReturn",
                    None,
                    "native_module.raw_promise",
                    &lowered,
                    ValueRecord {
                        bounds_state: None,
                        alias_state: None,
                        materialization_reason: None,
                        emitted_inbounds: false,
                        emitted_noalias: false,
                        notes: vec![format!("runtime={}", sig.runtime)],
                    },
                );
                Ok(materialize_promise_boundary_to_js_value(
                    ctx,
                    lowered,
                    MaterializationReason::ReturnAbi,
                ))
            }
            NativeRetKind::Str => {
                // Returned raw *mut StringHeader — NaN-box with STRING_TAG so
                // downstream string ops (JSON.stringify, ===, .length) work.
                // Null pointer (header value 0) is returned as TAG_NULL so
                // `request.header('missing')` reads as `null` instead of a
                // dangling string pointer.
                let blk = ctx.block();
                let raw = blk.call(I64, sig.runtime, &arg_slices);
                let is_null = blk.icmp_eq(I64, &raw, "0");
                let boxed = nanbox_string_inline(blk, &raw);
                let null_val = double_literal(f64::from_bits(crate::nanbox::TAG_NULL));
                Ok(blk.select(crate::types::I1, &is_null, DOUBLE, &null_val, &boxed))
            }
            NativeRetKind::ObjFromJsonStr => {
                // Returned raw *mut StringHeader containing JSON — pipe
                // through `js_json_parse_or_null` so user code sees a real
                // object (e.g. `jwt.verify(...).sub` works). Symmetric
                // counterpart to the NA_JSON arg coercion landed in #915.
                // Null pointer (failure mode — e.g. `jwt.verify` on a bad
                // signature) is returned as TAG_NULL without throwing,
                // matching the previous NR_STR null-handling. #927.
                //
                // `js_json_parse_or_null` takes `*const StringHeader` (i64
                // on the FFI side) and returns the NaN-boxed JSValue bits
                // as i64. It returns TAG_NULL for null input (instead of
                // the throw that plain `js_json_parse` does). Declare
                // BEFORE grabbing `blk` so the mutable borrow on
                // pending_declares doesn't overlap the block borrow.
                ctx.pending_declares
                    .push(("js_json_parse_or_null".to_string(), I64, vec![I64]));
                let blk = ctx.block();
                let raw = blk.call(I64, sig.runtime, &arg_slices);
                let parsed_bits = blk.call(I64, "js_json_parse_or_null", &[(I64, &raw)]);
                Ok(blk.bitcast_i64_to_double(&parsed_bits))
            }
            NativeRetKind::F64 => Ok(ctx.block().call(DOUBLE, runtime, &arg_slices)),
            NativeRetKind::I32Void => {
                let _discard = ctx.block().call(I32, sig.runtime, &arg_slices);
                Ok(double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)))
            }
            NativeRetKind::Void => {
                ctx.block().call_void(sig.runtime, &arg_slices);
                Ok(double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)))
            }
        }
    };
    crate::rooting::with_rooted_group(ctx, operands.len(), |ctx, group| {
        // Incremental, one operand at a time: each is rooted BEFORE the next is
        // lowered. A `VarArgsAsArray` tail allocates its array after the
        // re-read, so every window is "collects" there; a later coercion is a
        // window too.
        let kind = recv.and_then(|_| native_row_receiver(sig.module, sig.class_filter, sig.method));
        let mut callee = None;
        for (i, operand) in operands.iter().enumerate() {
            let runs_code =
                crate::rooting::any_operand_may_collect(ctx, operands[i + 1..].iter().copied());
            let collects = packs_varargs || coerces[i + 1..].iter().any(|c| *c) || runs_code;
            group.lower(ctx, operand, collects)?;
            // An argument that runs code may replace the member; the call's
            // callee is the member before it.
            if let (0, true, Some(kind), NativeRowMember::Call(name)) = (
                i,
                runs_code,
                kind,
                native_row_member(sig.module, sig.method, args.len()),
            ) {
                let receiver = group.reread(ctx, 0)?;
                let is_own = receiver_is_of_row(ctx, kind, sig, args.len(), &receiver);
                let member = foreign_member(ctx, is_own.as_deref(), &receiver, name);
                let member = group.adopt_emitted(ctx, Repr::Boxed, &member, true);
                callee = Some((is_own, member));
            }
        }
        let Some(kind) = kind else {
            return row(ctx, group, &coerces, body);
        };
        let (is_own, member) = match callee {
            Some((is_own, member)) => (is_own, Some(member)),
            None => {
                let receiver = group.reread(ctx, 0)?;
                let is_own = receiver_is_of_row(ctx, kind, sig, args.len(), &receiver);
                (is_own, None)
            }
        };
        let Some(is_own) = is_own else {
            let values = group.reread_all(ctx)?;
            let member = member.map(|member| group.reread_emitted(ctx, member));
            return member_of_receiver(ctx, sig, &values, member);
        };
        let row_idx = ctx.new_block("native.row");
        let foreign_idx = ctx.new_cold_block("native.foreign");
        let merge_idx = ctx.new_block("native.merge");
        let row_label = ctx.block_label(row_idx);
        let foreign_label = ctx.block_label(foreign_idx);
        let merge_label = ctx.block_label(merge_idx);
        ctx.block().cond_br(&is_own, &row_label, &foreign_label);

        ctx.current_block = foreign_idx;
        let values = group.reread_all(ctx)?;
        let member = member.map(|member| group.reread_emitted(ctx, member));
        let foreign = member_of_receiver(ctx, sig, &values, member)?;
        let foreign_end = ctx.block().label.clone();
        ctx.block().br(&merge_label);

        ctx.current_block = row_idx;
        let native = row(ctx, group, &coerces, body)?;
        let native_end = ctx.block().label.clone();
        ctx.block().br(&merge_label);

        ctx.current_block = merge_idx;
        Ok(ctx
            .block()
            .phi(DOUBLE, &[(&native, &native_end), (&foreign, &foreign_end)]))
    })
}

/// The row's own call: coerce the operands that need it and run `body` on the
/// values read back below the last coercion, in operand order.
fn row<'f, 'a>(
    ctx: &mut FnCtx<'f>,
    group: &mut crate::rooting::RootedGroup<'a>,
    coerces: &[bool],
    body: impl FnOnce(&mut FnCtx<'f>, &[String]) -> Result<String>,
) -> Result<String> {
    let mut pending = coerces.iter().filter(|c| **c).count();
    let mut coerced = Vec::with_capacity(coerces.len());
    for (i, needs) in coerces.iter().enumerate() {
        coerced.push(if *needs {
            pending -= 1;
            Some(group.coerce_to_ptr(ctx, i, pending > 0, |ctx, v| {
                ctx.block()
                    .call(I64, "js_value_to_str_ptr_for_ffi", &[(DOUBLE, v)])
            })?)
        } else {
            None
        });
    }
    let mut values = Vec::with_capacity(coerces.len());
    for (i, emitted) in coerced.into_iter().enumerate() {
        values.push(match emitted {
            Some(e) => group.reread_emitted(ctx, e),
            None => group.reread(ctx, i)?,
        });
    }
    body(ctx, &values)
}

/// `i1`: the receiver is a value of the class whose row the call selected, and
/// the member the program wrote is the class's own.
/// `None` when no row of the class is quicker than the member itself.
fn receiver_is_of_row(
    ctx: &mut FnCtx<'_>,
    kind: NativeRowReceiver,
    sig: &NativeModSig,
    argc: usize,
    receiver: &str,
) -> Option<String> {
    let (test, births) = match kind {
        NativeRowReceiver::Object => return None,
        NativeRowReceiver::Handle => {
            let blk = ctx.block();
            let bits = blk.bitcast_double_to_i64(receiver);
            let tag = blk.lshr(I64, &bits, "48");
            let handle = (crate::nanbox::HANDLE_TAG >> 48).to_string();
            return Some(blk.icmp_eq(I64, &tag, &handle));
        }
        NativeRowReceiver::Transport => (
            "js_native_transport_is_own",
            &["SERVER_RESPONSE", "INCOMING_MESSAGE"][..],
        ),
        NativeRowReceiver::Stream => (
            "js_node_stream_is_own_instance",
            &["READABLE", "WRITABLE", "DUPLEX", "TRANSFORM", "PASSTHROUGH"][..],
        ),
        NativeRowReceiver::Worker => {
            let blk = ctx.block();
            let own = blk.call(I32, "js_worker_threads_is_worker", &[(DOUBLE, receiver)]);
            return Some(blk.icmp_ne(I32, &own, "0"));
        }
    };
    let (NativeRowMember::Get(name) | NativeRowMember::Set(name) | NativeRowMember::Call(name)) =
        native_row_member(sig.module, sig.method, argc);
    let word_idx = ctx.new_block("native.word");
    let walk_idx = ctx.new_cold_block("native.walk");
    let own_idx = ctx.new_block("native.own");
    let word_label = ctx.block_label(word_idx);
    let walk_label = ctx.block_label(walk_idx);
    let own_label = ctx.block_label(own_idx);

    // A heap object: the pointer tag over an address past the handle band.
    let floor = perry_abi::RECEIVER_HANDLE_FLOOR as u64;
    let first = crate::nanbox::i64_literal(crate::nanbox::POINTER_TAG | floor);
    let span = ((1u64 << 48) - floor).to_string();
    let blk = ctx.block();
    let bits = blk.bitcast_double_to_i64(receiver);
    let past = blk.sub(I64, &bits, &first);
    let is_object = blk.icmp_ult(I64, &past, &span);
    blk.cond_br(&is_object, &word_label, &walk_label);

    // An instance still on the shape of its birth has no member of the
    // program's in front of the class's.
    ctx.current_block = word_idx;
    let blk = ctx.block();
    let raw = blk.and(I64, &bits, crate::nanbox::POINTER_MASK_I64);
    let word_addr = blk.add(I64, &raw, "4");
    let word_ptr = blk.inttoptr(I64, &word_addr);
    let word = blk.load(I32, &word_ptr);
    let mut born = "false".to_string();
    for birth in births {
        let layout = perry_abi::native_layout_word(birth, 1) as i32;
        let same = blk.icmp_eq(I32, &word, &layout.to_string());
        born = blk.or(I1, &born, &same);
    }
    blk.cond_br(&born, &own_label, &walk_label);

    ctx.current_block = walk_idx;
    let key = member_key(ctx, name);
    let blk = ctx.block();
    let own = blk.call(I32, test, &[(DOUBLE, receiver), (I64, &key)]);
    let own = blk.icmp_ne(I32, &own, "0");
    blk.br(&own_label);

    ctx.current_block = own_idx;
    Some(
        ctx.block()
            .phi(I1, &[("true", &word_label), (&own, &walk_label)]),
    )
}

/// The bits of the property atom `name`.
fn member_key(ctx: &mut FnCtx<'_>, name: &str) -> String {
    let key_idx = ctx.strings.intern(name);
    let global = format!("@{}", ctx.strings.entry(key_idx).handle_global);
    let blk = ctx.block();
    let key = blk.load(DOUBLE, &global);
    blk.bitcast_double_to_i64(&key)
}

/// The function the shapes of `receiver` find under `name`, or a hole.
fn shape_member(ctx: &mut FnCtx<'_>, receiver: &str, name: &str) -> String {
    let key = member_key(ctx, name);
    ctx.block().call(
        DOUBLE,
        "js_native_row_member",
        &[(DOUBLE, receiver), (I64, &key)],
    )
}

/// [`shape_member`] of a receiver the row does not take, a hole for its own.
fn foreign_member(ctx: &mut FnCtx<'_>, is_own: Option<&str>, receiver: &str, name: &str) -> String {
    let Some(is_own) = is_own else {
        return shape_member(ctx, receiver, name);
    };
    let own_end = ctx.block().label.clone();
    let foreign_idx = ctx.new_cold_block("native.callee");
    let args_idx = ctx.new_block("native.args");
    let foreign_label = ctx.block_label(foreign_idx);
    let args_label = ctx.block_label(args_idx);
    ctx.block().cond_br(is_own, &args_label, &foreign_label);
    ctx.current_block = foreign_idx;
    let member = shape_member(ctx, receiver, name);
    ctx.block().br(&args_label);
    ctx.current_block = args_idx;
    let hole = double_literal(f64::from_bits(crate::nanbox::TAG_HOLE));
    ctx.block()
        .phi(DOUBLE, &[(&hole, &own_end), (&member, &foreign_label)])
}

/// The member the program wrote, on the receiver as an ordinary value;
/// `callee` is what [`shape_member`] found before the arguments ran.
fn member_of_receiver(
    ctx: &mut FnCtx<'_>,
    sig: &NativeModSig,
    values: &[String],
    callee: Option<String>,
) -> Result<String> {
    let receiver = &values[0];
    let args = &values[1..];
    match native_row_member(sig.module, sig.method, args.len()) {
        NativeRowMember::Get(name) => {
            let key_bits = member_key(ctx, name);
            let blk = ctx.block();
            let bits = blk.bitcast_double_to_i64(receiver);
            let key = blk.and(I64, &key_bits, crate::nanbox::POINTER_MASK_I64);
            Ok(blk.call(
                DOUBLE,
                "js_object_get_field_value",
                &[(I64, &bits), (I64, &key), (I64, "0")],
            ))
        }
        NativeRowMember::Set(name) => {
            let key_idx = ctx.strings.intern(name);
            let key_global = format!("@{}", ctx.strings.entry(key_idx).handle_global);
            let blk = ctx.block();
            let key = blk.load(DOUBLE, &key_global);
            Ok(blk.call(
                DOUBLE,
                "js_put_value_set",
                &[
                    (DOUBLE, receiver),
                    (DOUBLE, &key),
                    (DOUBLE, &args[0]),
                    (DOUBLE, receiver),
                    (I32, "1"),
                ],
            ))
        }
        NativeRowMember::Call(name) => {
            let argv = if args.is_empty() {
                "null".to_string()
            } else {
                let buf = ctx.func.alloca_entry_array(DOUBLE, args.len());
                let blk = ctx.block();
                for (i, value) in args.iter().enumerate() {
                    let slot = blk.gep(DOUBLE, &buf, &[(I64, &i.to_string())]);
                    blk.store(DOUBLE, value, &slot);
                }
                buf
            };
            let callee = callee.unwrap_or_else(|| shape_member(ctx, receiver, name));
            let name_idx = ctx.strings.intern(name);
            let entry = ctx.strings.entry(name_idx);
            let bytes = format!("@{}", entry.bytes_global);
            let len = entry.byte_len.to_string();
            Ok(ctx.block().call(
                DOUBLE,
                "js_native_row_member_call",
                &[
                    (DOUBLE, receiver),
                    (DOUBLE, &callee),
                    (PTR, &bytes),
                    (I64, &len),
                    (PTR, &argv),
                    (I64, &args.len().to_string()),
                ],
            ))
        }
    }
}

#[cfg(test)]
mod provider_tests {
    use super::*;

    fn http_routing(
        provider: crate::native_routing::NativeProvider,
    ) -> crate::native_routing::NativeRouting {
        crate::native_routing::NativeRouting::new([
            ("http".into(), provider.clone()),
            ("https".into(), provider.clone()),
            ("http2".into(), provider),
        ])
    }

    #[test]
    fn known_unavailable_bun_method_is_selected_then_rejected() {
        let sig = native_module_lookup("bun", false, "serve", None)
            .expect("Bun.serve has a native-table row");
        assert_eq!(sig.runtime, "js_bun_serve");
        let disabled = http_routing(crate::native_routing::NativeProvider::Bundled(
            "perry_ext_http".into(),
        ));
        let error = validate_native_module_provider(&disabled, sig)
            .expect_err("unprovided Bun.serve must fail before fallback")
            .to_string();
        for expected in [
            "bun.serve",
            "js_bun_serve",
            "http",
            "perry_ext_http",
            "PERRY_DISABLE_WELL_KNOWN=1",
        ] {
            assert!(error.contains(expected), "missing {expected}: {error}");
        }
    }

    #[test]
    fn provided_bun_method_is_admitted_and_unknown_methods_still_fall_back() {
        let sig = native_module_lookup("bun", false, "serve", None).unwrap();
        let routed = http_routing(crate::native_routing::NativeProvider::Wrapper(
            "perry_ext_http".into(),
        ));
        validate_native_module_provider(&routed, sig).unwrap();
        assert!(native_module_lookup("bun", false, "notARealMethod", None).is_none());
    }
}

#[cfg(test)]
mod ffi_return_type_tests {
    /// Verify that the `returns` manifest field values map to the correct
    /// dispatch flags. These tests guard against accidentally conflating
    /// "i64_str" with "i64" or "string" — the three are mutually exclusive.
    ///
    /// Related: issue #222 — explicit `returns: "i64_str"` for string-pointer
    /// detection when the Rust function is declared `-> i64`.
    fn parse_flags(manifest_ret: Option<&str>) -> (bool, bool, bool, bool) {
        // Mirror the manifest-driven arm of the flag computation in the
        // ExternFuncRef dispatch inside lower_call.  The name-based heuristic
        // and HIR-type fallback arms are omitted here; this only tests the
        // explicit manifest field.
        let returns_i64_str = matches!(manifest_ret, Some("i64_str"));
        let returns_string = matches!(manifest_ret, Some("string") | Some("ptr"));
        let returns_i64 = matches!(manifest_ret, Some("i64"));
        let returns_void = matches!(manifest_ret, Some("void"));
        (returns_i64_str, returns_string, returns_i64, returns_void)
    }

    #[test]
    fn i64_str_is_recognized() {
        let (i64_str, string, i64, void) = parse_flags(Some("i64_str"));
        assert!(i64_str, "returns_i64_str must be true for \"i64_str\"");
        assert!(!string, "returns_string must be false for \"i64_str\"");
        assert!(!i64, "returns_i64 must be false for \"i64_str\"");
        assert!(!void, "returns_void must be false for \"i64_str\"");
    }

    #[test]
    fn string_not_confused_with_i64_str() {
        let (i64_str, string, i64, void) = parse_flags(Some("string"));
        assert!(!i64_str, "returns_i64_str must be false for \"string\"");
        assert!(string, "returns_string must be true for \"string\"");
        assert!(!i64, "returns_i64 must be false for \"string\"");
        assert!(!void, "returns_void must be false for \"string\"");
    }

    #[test]
    fn ptr_alias_for_string() {
        let (i64_str, string, i64, void) = parse_flags(Some("ptr"));
        assert!(!i64_str, "returns_i64_str must be false for \"ptr\"");
        assert!(string, "returns_string must be true for \"ptr\"");
        assert!(!i64, "returns_i64 must be false for \"ptr\"");
        assert!(!void, "returns_void must be false for \"ptr\"");
    }

    #[test]
    fn i64_stays_numeric() {
        let (i64_str, string, i64, void) = parse_flags(Some("i64"));
        assert!(!i64_str, "returns_i64_str must be false for \"i64\"");
        assert!(!string, "returns_string must be false for \"i64\"");
        assert!(i64, "returns_i64 must be true for \"i64\"");
        assert!(!void, "returns_void must be false for \"i64\"");
    }

    #[test]
    fn void_recognized() {
        let (i64_str, string, i64, void) = parse_flags(Some("void"));
        assert!(!i64_str, "returns_i64_str must be false for \"void\"");
        assert!(!string, "returns_string must be false for \"void\"");
        assert!(!i64, "returns_i64 must be false for \"void\"");
        assert!(void, "returns_void must be true for \"void\"");
    }

    #[test]
    fn i64_str_dispatch_order() {
        // When manifest is "i64_str", it must take the i64_str path even
        // if the HIR type also says String (which would normally set
        // returns_string via the ext_return_type arm).
        let manifest_ret: Option<&str> = Some("i64_str");
        let returns_i64_str = matches!(manifest_ret, Some("i64_str"));
        // Simulate returns_string with HIR String type:
        let hir_string_arm = true; // ext_return_type == HirType::String
        let returns_string = matches!(manifest_ret, Some("string") | Some("ptr")) || hir_string_arm;
        // Both could be true simultaneously, but in the dispatch the
        // `returns_i64_str` branch is checked FIRST, so it wins.
        assert!(returns_i64_str);
        assert!(returns_string); // also true — but i64_str branch fires first
    }

    #[test]
    fn worker_post_message_keeps_its_actual_argument_count_and_method_lookup() {
        assert!(
            super::native_module_lookup("worker_threads", true, "postMessage", Some("Worker"))
                .is_none()
        );
    }

    #[test]
    fn worker_listener_admission_keeps_original_nanbox_payloads() {
        for (method, runtime) in [
            ("on", "js_worker_threads_worker_on"),
            ("once", "js_worker_threads_worker_once"),
            ("off", "js_worker_threads_worker_off"),
            (
                "addEventListener",
                "js_worker_threads_worker_add_event_listener",
            ),
            (
                "removeEventListener",
                "js_worker_threads_worker_remove_event_listener",
            ),
        ] {
            let signature =
                super::native_module_lookup("worker_threads", true, method, Some("Worker"))
                    .unwrap();
            assert_eq!(signature.runtime, runtime);
            assert_eq!(
                signature.args,
                &[super::NativeArgKind::F64, super::NativeArgKind::JsvalI64],
                "{method}"
            );
        }
    }

    #[test]
    fn net_socket_methods_keep_their_external_float_abi_without_id_lowering() {
        let abi = include_str!("../wasm32/runtime_abi.tsv");
        for (method, symbol) in [
            ("write", "js_ext_net_socket_write3"),
            ("end", "js_ext_net_socket_end3"),
        ] {
            assert!(
                super::native_module_lookup("net", true, method, Some("Socket")).is_none(),
                "net.Socket.{method} must use its ordinary prototype method"
            );
            let signature = abi
                .lines()
                .find_map(|line| {
                    let columns: Vec<_> = line.split('\t').collect();
                    (columns.first() == Some(&symbol)).then_some(columns)
                })
                .unwrap_or_else(|| panic!("{symbol} must remain available to linked archives"));
            assert_eq!(
                signature[2], "i64,f64,f64,f64",
                "{symbol} takes an ordinary owner address and three NaN-boxed arguments"
            );
        }
    }
}
