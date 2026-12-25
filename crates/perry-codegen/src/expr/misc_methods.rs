//! MathFround..SetClear.
//!
//! Extracted from `expr/mod.rs` to keep that file under the 2000-line cap.
//! Pure mechanical move — match arm bodies are verbatim copies, called from
//! `lower_expr`'s outer dispatch.

use anyhow::Result;
use perry_hir::{Expr, UnaryOp};

use crate::nanbox::double_literal;
use crate::native_value::{ExpectedNativeRep, LoweredValue, MaterializationReason, NativeRep};
use crate::rooting;
use crate::type_analysis::{is_numeric_expr, is_provably_not_bigint};
use crate::types::{DOUBLE, F32, I1, I16, I32, I64, I8, PTR};

use super::{
    i32_bool_to_nanbox, lower_expr, lower_expr_native, lower_expr_value, lower_js_args_array,
    lower_math_operand, materialize_js_value, nanbox_pointer_inline, nanbox_string_inline,
    unbox_str_handle, unbox_to_i64, FnCtx,
};

fn lowered_value_to_iter_result_f64(
    ctx: &mut FnCtx<'_>,
    lowered: LoweredValue,
) -> (LoweredValue, &'static str) {
    match lowered.rep {
        NativeRep::F64 => (lowered, "slot_kind=raw_f64_proven"),
        NativeRep::F32 => {
            let value = ctx.block().fpext(F32, &lowered.value, DOUBLE);
            (LoweredValue::f64(value), "slot_kind=raw_f64_proven")
        }
        NativeRep::I32 => {
            let value = ctx.block().sitofp(I32, &lowered.value, DOUBLE);
            (LoweredValue::f64(value), "slot_kind=raw_f64_proven")
        }
        NativeRep::I8 => {
            let widened = ctx.block().sext(I8, &lowered.value, I32);
            let value = ctx.block().sitofp(I32, &widened, DOUBLE);
            (LoweredValue::f64(value), "slot_kind=raw_f64_proven")
        }
        NativeRep::I16 => {
            let widened = ctx.block().sext(I16, &lowered.value, I32);
            let value = ctx.block().sitofp(I32, &widened, DOUBLE);
            (LoweredValue::f64(value), "slot_kind=raw_f64_proven")
        }
        NativeRep::U8 => {
            let widened = ctx.block().zext(I8, &lowered.value, I32);
            let value = ctx.block().uitofp(I32, &widened, DOUBLE);
            (LoweredValue::f64(value), "slot_kind=raw_f64_proven")
        }
        NativeRep::U16 => {
            let widened = ctx.block().zext(I16, &lowered.value, I32);
            let value = ctx.block().uitofp(I32, &widened, DOUBLE);
            (LoweredValue::f64(value), "slot_kind=raw_f64_proven")
        }
        NativeRep::U32 | NativeRep::BufferLen => {
            let value = ctx.block().uitofp(I32, &lowered.value, DOUBLE);
            (LoweredValue::f64(value), "slot_kind=raw_f64_proven")
        }
        _ => {
            let boxed = materialize_js_value(ctx, lowered, MaterializationReason::RuntimeApi);
            let value = ctx
                .block()
                .call(DOUBLE, "js_number_coerce", &[(DOUBLE, &boxed)]);
            (LoweredValue::f64(value), "slot_kind=raw_f64_coerced")
        }
    }
}

fn lower_iter_result_f64_payload(
    ctx: &mut FnCtx<'_>,
    value: &Expr,
) -> Result<(LoweredValue, &'static str)> {
    match value {
        Expr::Integer(_) | Expr::Number(_) | Expr::IterResultGetValue => {
            let Some(lowered) = lower_expr_value(ctx, value)? else {
                let boxed = lower_expr(ctx, value)?;
                let value = ctx
                    .block()
                    .call(DOUBLE, "js_number_coerce", &[(DOUBLE, &boxed)]);
                return Ok((LoweredValue::f64(value), "slot_kind=raw_f64_coerced"));
            };
            Ok(lowered_value_to_iter_result_f64(ctx, lowered))
        }
        _ => {
            let boxed = lower_expr(ctx, value)?;
            let value = ctx
                .block()
                .call(DOUBLE, "js_number_coerce", &[(DOUBLE, &boxed)]);
            Ok((LoweredValue::f64(value), "slot_kind=raw_f64_coerced"))
        }
    }
}

fn is_definite_bool_iter_result_payload(value: &Expr) -> bool {
    matches!(
        value,
        Expr::Bool(_)
            | Expr::Compare { .. }
            | Expr::Unary {
                op: UnaryOp::Not,
                ..
            }
            | Expr::BooleanCoerce(_)
            | Expr::IsFinite(_)
            | Expr::IsNaN(_)
            | Expr::NumberIsNaN(_)
            | Expr::NumberIsFinite(_)
            | Expr::NumberIsInteger(_)
            | Expr::SetHas { .. }
            | Expr::SetDelete { .. }
            | Expr::MapHas { .. }
            | Expr::MapDelete { .. }
            | Expr::ArrayIncludes { .. }
    )
}

fn lower_iter_result_i1_payload(ctx: &mut FnCtx<'_>, value: &Expr) -> Result<Option<LoweredValue>> {
    if let Expr::LocalGet(id) = value {
        // Decided before the read is emitted: any other local is read once,
        // by the lowering that takes over after `None`.
        if !super::is_plain_i1_local(ctx, *id)
            && !super::is_compiler_private_async_i1_control_local(ctx, *id)
        {
            return Ok(None);
        }
        let Some(lowered) = lower_expr_value(ctx, value)? else {
            return Ok(None);
        };
        return Ok(matches!(lowered.rep, NativeRep::I1).then_some(lowered));
    }
    if !is_definite_bool_iter_result_payload(value) {
        return Ok(None);
    }
    let lowered = lower_expr_native(ctx, value, ExpectedNativeRep::I1)?;
    Ok(matches!(lowered.rep, NativeRep::I1).then_some(lowered))
}

/// `value`'s Number IS the int32 its i32 chain computes. The chain alone
/// promises ToInt32 of the value: `x + y` of two int32s has 33 bits, a chain
/// over a local in an i64 slot up to 53, and a product may be `-0`. The slot
/// is read back as the settled value itself (ECMA-262 27.7.5.2 step 4.e:
/// Resolve with the completion's value), with no ToInt32 in between.
///
/// Negative control `PERRY_FACTS_SABOTAGE=asyncint`: the chain is taken for
/// the value again; check mode exits 86 at the first settled value it is not.
fn iter_result_payload_is_int32(ctx: &FnCtx<'_>, value: &Expr) -> bool {
    if !super::can_lower_expr_as_i32_in_current_region(ctx, value) {
        return false;
    }
    if std::env::var("PERRY_FACTS_SABOTAGE").as_deref() == Ok("asyncint") {
        return true;
    }
    chain_value_is_int32(ctx, value)
}

/// For an `e` with an i32 chain: its Number is an int32 and never -0, so the
/// chain's result is the value and not only ToInt32 of it.
pub(super) fn chain_value_is_int32(ctx: &FnCtx<'_>, value: &Expr) -> bool {
    super::i32_temps::exact(ctx, value)
        && (matches!(
            value,
            Expr::MathImul(..)
                | Expr::Unary {
                    op: UnaryOp::BitNot,
                    ..
                }
        ) || super::typed_element::never_negative_zero(ctx, value))
}

fn lower_iter_result_i32_payload(
    ctx: &mut FnCtx<'_>,
    value: &Expr,
) -> Result<Option<LoweredValue>> {
    if !iter_result_payload_is_int32(ctx, value) {
        return Ok(None);
    }
    if crate::verify_facts::enabled() {
        // Check mode: the Number itself is stored as an int32 only after the
        // claim above was tested on it.
        let number = lower_expr(ctx, value)?;
        super::int32_operand::witness_int32(ctx, &number, "async result", false);
        let int = ctx.block().fptosi(DOUBLE, &number, I32);
        return Ok(Some(LoweredValue::i32(int)));
    }
    let lowered = lower_expr_native(ctx, value, ExpectedNativeRep::I32)?;
    Ok(matches!(lowered.rep, NativeRep::I32).then_some(lowered))
}

pub(crate) fn lower(ctx: &mut FnCtx<'_>, expr: &Expr) -> Result<String> {
    match expr {
        Expr::MathFround(operand) => {
            let v = lower_math_operand(ctx, operand)?;
            Ok(ctx.block().call(DOUBLE, "js_math_fround", &[(DOUBLE, &v)]))
        }
        Expr::MathF16round(operand) => {
            let v = lower_math_operand(ctx, operand)?;
            Ok(ctx
                .block()
                .call(DOUBLE, "js_math_f16round", &[(DOUBLE, &v)]))
        }

        // -------- new Map(init) — consume any iterable + validate (#2770) --------
        // Pass the NaN-boxed init value so the runtime can classify it by tag
        // (number/symbol/object/iterable) and throw Node's exact TypeErrors for
        // non-iterables / malformed entries instead of mis-reading an
        // ArrayHeader.
        Expr::MapNewFromArray(arr_expr) => {
            let arr_box = lower_expr(ctx, arr_expr)?;
            let blk = ctx.block();
            let handle = blk.call(I64, "js_map_from_iterable", &[(DOUBLE, &arr_box)]);
            Ok(nanbox_pointer_inline(blk, &handle))
        }

        // -------- DateGetTime / DateGetTimezoneOffset --------
        Expr::DateGetTime(d) => {
            let v = lower_expr(ctx, d)?;
            Ok(ctx
                .block()
                .call(DOUBLE, "js_date_get_time", &[(DOUBLE, &v)]))
        }
        Expr::DateGetTimezoneOffset(d) => {
            let v = lower_expr(ctx, d)?;
            Ok(ctx
                .block()
                .call(DOUBLE, "js_date_get_timezone_offset", &[(DOUBLE, &v)]))
        }
        // -------- Date.UTC(year, month?, day?, hour?, minute?, second?, ms?) --------
        // #2826: the runtime needs the actual argument count to apply
        // Node-correct defaults (omitted month→0, day→1; argc==0→NaN; year
        // 0..99→1900+year), so we pass a NaN-boxed args buffer + count rather
        // than padding missing slots with 0.
        Expr::DateUtc(args) => {
            let (vals, args_group) = crate::lower_call::lower_call_args_rooted(ctx, args)?;
            // #10463: an entry-block buffer, not one per loop iteration.
            let (args_ptr, argc) = lower_js_args_array(ctx, &vals);
            let rooted_result =
                ctx.block()
                    .call(DOUBLE, "js_date_utc", &[(PTR, &args_ptr), (I32, &argc)]);
            args_group.release(ctx);
            Ok(rooted_result)
        }

        // -------- Object.defineProperty --------
        // #8258: root all three operands across each other's lowering.
        // `key` and `value` are arbitrary expressions that can allocate
        // (ToString, accessor descriptors, closure creation), leaving `obj`
        // and `key` stale in bare SSA registers across the collection point.
        Expr::ObjectDefineProperty(obj, key, value) => {
            // Fast path: the esbuild `__export` / CJS-interop descriptor
            // literal `{ get: <expr>, enumerable: true }` (either property
            // order) lowers to a direct accessor-install call, skipping the
            // descriptor allocation and its by-name field decode. `true` is
            // effect-free, so evaluating only obj → key → getter preserves
            // the literal's evaluation order; the runtime entrypoint owns the
            // exact `defineProperty` semantics (see
            // perry-runtime's object_ops/define_get_accessor.rs contract).
            if let Some(getter) = get_only_descriptor_getter(ctx.classes, value) {
                return rooting::with_operands_rooted(ctx, &[obj, key, getter], |ctx, vals| {
                    super::builtin_write_guard::check(ctx, key, &vals[0], &vals[1], None);
                    let blk = ctx.block();
                    blk.call(
                        DOUBLE,
                        "js_object_define_get_accessor",
                        &[(DOUBLE, &vals[0]), (DOUBLE, &vals[1]), (DOUBLE, &vals[2])],
                    );
                    Ok(vals[0].clone())
                });
            }
            rooting::with_operands_rooted(ctx, &[obj, key, value], |ctx, vals| {
                super::builtin_write_guard::check(ctx, key, &vals[0], &vals[1], None);
                let blk = ctx.block();
                blk.call(
                    DOUBLE,
                    "js_object_define_property",
                    &[(DOUBLE, &vals[0]), (DOUBLE, &vals[1]), (DOUBLE, &vals[2])],
                );
                Ok(vals[0].clone())
            })
        }

        // -------- path.isAbsolute(p) -> boolean --------
        Expr::PathIsAbsolute(p) => {
            let p_box = lower_expr(ctx, p)?;
            let blk = ctx.block();
            // #7621: SSO-safe unbox — see crates/perry-runtime/src/path/value_args.rs.
            let p_handle = blk.call(I64, "js_path_arg_header", &[(DOUBLE, &p_box)]);
            let i32_res = blk.call(I32, "js_path_is_absolute", &[(I64, &p_handle)]);
            Ok(i32_bool_to_nanbox(blk, &i32_res))
        }

        // -------- process.hrtime.bigint() — returns already NaN-boxed BigInt --------
        Expr::ProcessHrtimeBigint => Ok(ctx.block().call(DOUBLE, "js_process_hrtime_bigint", &[])),

        // -------- process.hrtime(prior?) — [secs, nanos] tuple (#1345) --------
        Expr::ProcessHrtime(prior) => {
            let prior_val = if let Some(e) = prior {
                lower_expr(ctx, e)?
            } else {
                crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
            };
            Ok(ctx
                .block()
                .call(DOUBLE, "js_process_hrtime", &[(DOUBLE, &prior_val)]))
        }

        // -------- process.title getter/setter (#1401) --------
        Expr::ProcessTitle => Ok(ctx.block().call(DOUBLE, "js_process_title", &[])),
        Expr::ProcessSetTitle(value) => {
            let v = lower_expr(ctx, value)?;
            ctx.block()
                .call_void("js_process_set_title", &[(DOUBLE, &v)]);
            Ok(v)
        }

        // -------- RegExpExecIndex — reads thread-local from the last exec() call --------
        Expr::RegExpExecIndex => Ok(ctx.block().call(DOUBLE, "js_regexp_exec_get_index", &[])),

        // -------- Crypto.* wired to real runtime helpers --------
        Expr::CryptoRandomUUID => {
            let blk = ctx.block();
            let undefined = double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
            let handle = blk.call(I64, "js_crypto_random_uuid", &[(DOUBLE, &undefined)]);
            Ok(nanbox_string_inline(blk, &handle))
        }
        Expr::CryptoRandomUUIDv7 => {
            let blk = ctx.block();
            let handle = blk.call(I64, "js_crypto_random_uuidv7", &[]);
            Ok(nanbox_string_inline(blk, &handle))
        }
        Expr::CryptoRandomBytes(operand) => {
            // Returns a raw *mut BufferHeader i64. NaN-box with
            // POINTER_TAG so downstream BUFFER_REGISTRY checks
            // (format_jsvalue, .length, etc.) see a real buffer.
            let size_box = lower_expr(ctx, operand)?;
            let blk = ctx.block();
            let buf_handle = blk.call(I64, "js_crypto_random_bytes_buffer", &[(DOUBLE, &size_box)]);
            Ok(nanbox_pointer_inline(blk, &buf_handle))
        }
        Expr::CryptoSha256(operand) => {
            let data_box = lower_expr(ctx, operand)?;
            let blk = ctx.block();
            // #11519: an SSO string has no header behind its masked bits.
            let data_handle = crate::expr::unbox_ffi_str_arg(blk, &data_box);
            let result = blk.call(I64, "js_crypto_sha256", &[(I64, &data_handle)]);
            Ok(nanbox_string_inline(blk, &result))
        }
        Expr::CryptoMd5(operand) => {
            let data_box = lower_expr(ctx, operand)?;
            let blk = ctx.block();
            let data_handle = crate::expr::unbox_ffi_str_arg(blk, &data_box);
            let result = blk.call(I64, "js_crypto_md5", &[(I64, &data_handle)]);
            Ok(nanbox_string_inline(blk, &result))
        }

        // -------- Web Crypto API (issue #561) --------
        // Each helper takes the JS values as f64 (NaN-boxed) and returns
        // a *mut Promise that codegen NaN-boxes with POINTER_TAG. The
        // runtime resolves synchronously inside the Promise body since
        // SHA / HMAC are CPU-bound — the await is decorative.
        Expr::WebCryptoDigest { algo, data } => {
            let rooted_operands: [&perry_hir::Expr; 2] = [algo, data];
            let (rooted_values, rooted_group) =
                crate::lower_call::lower_operand_list_rooted(ctx, &rooted_operands)?;
            let algo_box = rooted_values[0].clone();
            let data_box = rooted_values[1].clone();
            let blk = ctx.block();
            let promise = blk.call(
                I64,
                "js_webcrypto_digest",
                &[(DOUBLE, &algo_box), (DOUBLE, &data_box)],
            );
            let rooted_result = nanbox_pointer_inline(blk, &promise);
            rooted_group.release(ctx);
            Ok(rooted_result)
        }
        Expr::WebCryptoImportKey {
            format,
            key,
            algorithm,
            extractable,
            usages,
        } => {
            let rooted_operands: [&perry_hir::Expr; 5] =
                [format, key, algorithm, extractable, usages];
            let (rooted_values, rooted_group) =
                crate::lower_call::lower_operand_list_rooted(ctx, &rooted_operands)?;
            let format_box = rooted_values[0].clone();
            let key_box = rooted_values[1].clone();
            let algo_box = rooted_values[2].clone();
            let extractable_box = rooted_values[3].clone();
            let usages_box = rooted_values[4].clone();
            let blk = ctx.block();
            let promise = blk.call(
                I64,
                "js_webcrypto_import_key",
                &[
                    (DOUBLE, &format_box),
                    (DOUBLE, &key_box),
                    (DOUBLE, &algo_box),
                    (DOUBLE, &extractable_box),
                    (DOUBLE, &usages_box),
                ],
            );
            let rooted_result = nanbox_pointer_inline(blk, &promise);
            rooted_group.release(ctx);
            Ok(rooted_result)
        }
        Expr::WebCryptoExportKey { format, key } => {
            let rooted_operands: [&perry_hir::Expr; 2] = [format, key];
            let (rooted_values, rooted_group) =
                crate::lower_call::lower_operand_list_rooted(ctx, &rooted_operands)?;
            let format_box = rooted_values[0].clone();
            let key_box = rooted_values[1].clone();
            let blk = ctx.block();
            let promise = blk.call(
                I64,
                "js_webcrypto_export_key",
                &[(DOUBLE, &format_box), (DOUBLE, &key_box)],
            );
            let rooted_result = nanbox_pointer_inline(blk, &promise);
            rooted_group.release(ctx);
            Ok(rooted_result)
        }
        Expr::WebCryptoSign {
            algorithm,
            key,
            data,
        } => {
            let rooted_operands: [&perry_hir::Expr; 3] = [algorithm, key, data];
            let (rooted_values, rooted_group) =
                crate::lower_call::lower_operand_list_rooted(ctx, &rooted_operands)?;
            let algo_box = rooted_values[0].clone();
            let key_box = rooted_values[1].clone();
            let data_box = rooted_values[2].clone();
            let blk = ctx.block();
            let promise = blk.call(
                I64,
                "js_webcrypto_sign",
                &[(DOUBLE, &algo_box), (DOUBLE, &key_box), (DOUBLE, &data_box)],
            );
            let rooted_result = nanbox_pointer_inline(blk, &promise);
            rooted_group.release(ctx);
            Ok(rooted_result)
        }
        Expr::WebCryptoVerify {
            algorithm,
            key,
            signature,
            data,
        } => {
            let rooted_operands: [&perry_hir::Expr; 4] = [algorithm, key, signature, data];
            let (rooted_values, rooted_group) =
                crate::lower_call::lower_operand_list_rooted(ctx, &rooted_operands)?;
            let algo_box = rooted_values[0].clone();
            let key_box = rooted_values[1].clone();
            let sig_box = rooted_values[2].clone();
            let data_box = rooted_values[3].clone();
            let blk = ctx.block();
            let promise = blk.call(
                I64,
                "js_webcrypto_verify",
                &[
                    (DOUBLE, &algo_box),
                    (DOUBLE, &key_box),
                    (DOUBLE, &sig_box),
                    (DOUBLE, &data_box),
                ],
            );
            let rooted_result = nanbox_pointer_inline(blk, &promise);
            rooted_group.release(ctx);
            Ok(rooted_result)
        }
        Expr::WebCryptoDeriveBits {
            algorithm,
            base_key,
            length,
        } => {
            let rooted_operands: [&perry_hir::Expr; 3] = [algorithm, base_key, length];
            let (rooted_values, rooted_group) =
                crate::lower_call::lower_operand_list_rooted(ctx, &rooted_operands)?;
            let algo_box = rooted_values[0].clone();
            let key_box = rooted_values[1].clone();
            let length_box = rooted_values[2].clone();
            let blk = ctx.block();
            let promise = blk.call(
                I64,
                "js_webcrypto_derive_bits",
                &[
                    (DOUBLE, &algo_box),
                    (DOUBLE, &key_box),
                    (DOUBLE, &length_box),
                ],
            );
            let rooted_result = nanbox_pointer_inline(blk, &promise);
            rooted_group.release(ctx);
            Ok(rooted_result)
        }
        Expr::WebCryptoDeriveKey {
            algorithm,
            base_key,
            derived_key_algorithm,
            extractable,
            usages,
        } => {
            let rooted_operands: [&perry_hir::Expr; 5] = [
                algorithm,
                base_key,
                derived_key_algorithm,
                extractable,
                usages,
            ];
            let (rooted_values, rooted_group) =
                crate::lower_call::lower_operand_list_rooted(ctx, &rooted_operands)?;
            let algo_box = rooted_values[0].clone();
            let key_box = rooted_values[1].clone();
            let derived_algo_box = rooted_values[2].clone();
            let extractable_box = rooted_values[3].clone();
            let usages_box = rooted_values[4].clone();
            let blk = ctx.block();
            let promise = blk.call(
                I64,
                "js_webcrypto_derive_key",
                &[
                    (DOUBLE, &algo_box),
                    (DOUBLE, &key_box),
                    (DOUBLE, &derived_algo_box),
                    (DOUBLE, &extractable_box),
                    (DOUBLE, &usages_box),
                ],
            );
            let rooted_result = nanbox_pointer_inline(blk, &promise);
            rooted_group.release(ctx);
            Ok(rooted_result)
        }
        Expr::WebCryptoEncrypt {
            algorithm,
            key,
            data,
        } => {
            let rooted_operands: [&perry_hir::Expr; 3] = [algorithm, key, data];
            let (rooted_values, rooted_group) =
                crate::lower_call::lower_operand_list_rooted(ctx, &rooted_operands)?;
            let algo_box = rooted_values[0].clone();
            let key_box = rooted_values[1].clone();
            let data_box = rooted_values[2].clone();
            let blk = ctx.block();
            let promise = blk.call(
                I64,
                "js_webcrypto_encrypt",
                &[(DOUBLE, &algo_box), (DOUBLE, &key_box), (DOUBLE, &data_box)],
            );
            let rooted_result = nanbox_pointer_inline(blk, &promise);
            rooted_group.release(ctx);
            Ok(rooted_result)
        }
        Expr::WebCryptoDecrypt {
            algorithm,
            key,
            data,
        } => {
            let rooted_operands: [&perry_hir::Expr; 3] = [algorithm, key, data];
            let (rooted_values, rooted_group) =
                crate::lower_call::lower_operand_list_rooted(ctx, &rooted_operands)?;
            let algo_box = rooted_values[0].clone();
            let key_box = rooted_values[1].clone();
            let data_box = rooted_values[2].clone();
            let blk = ctx.block();
            let promise = blk.call(
                I64,
                "js_webcrypto_decrypt",
                &[(DOUBLE, &algo_box), (DOUBLE, &key_box), (DOUBLE, &data_box)],
            );
            let rooted_result = nanbox_pointer_inline(blk, &promise);
            rooted_group.release(ctx);
            Ok(rooted_result)
        }
        Expr::WebCryptoGenerateKey {
            algorithm,
            extractable,
            usages,
        } => {
            let rooted_operands: [&perry_hir::Expr; 3] = [algorithm, extractable, usages];
            let (rooted_values, rooted_group) =
                crate::lower_call::lower_operand_list_rooted(ctx, &rooted_operands)?;
            let algo_box = rooted_values[0].clone();
            let extractable_box = rooted_values[1].clone();
            let usages_box = rooted_values[2].clone();
            let blk = ctx.block();
            let promise = blk.call(
                I64,
                "js_webcrypto_generate_key",
                &[
                    (DOUBLE, &algo_box),
                    (DOUBLE, &extractable_box),
                    (DOUBLE, &usages_box),
                ],
            );
            let rooted_result = nanbox_pointer_inline(blk, &promise);
            rooted_group.release(ctx);
            Ok(rooted_result)
        }
        Expr::WebCryptoWrapKey {
            format,
            key,
            wrapping_key,
            wrap_algorithm,
        } => {
            let rooted_operands: [&perry_hir::Expr; 4] =
                [format, key, wrapping_key, wrap_algorithm];
            let (rooted_values, rooted_group) =
                crate::lower_call::lower_operand_list_rooted(ctx, &rooted_operands)?;
            let format_box = rooted_values[0].clone();
            let key_box = rooted_values[1].clone();
            let wrapping_key_box = rooted_values[2].clone();
            let wrap_algo_box = rooted_values[3].clone();
            let blk = ctx.block();
            let promise = blk.call(
                I64,
                "js_webcrypto_wrap_key",
                &[
                    (DOUBLE, &format_box),
                    (DOUBLE, &key_box),
                    (DOUBLE, &wrapping_key_box),
                    (DOUBLE, &wrap_algo_box),
                ],
            );
            let rooted_result = nanbox_pointer_inline(blk, &promise);
            rooted_group.release(ctx);
            Ok(rooted_result)
        }
        Expr::WebCryptoUnwrapKey {
            format,
            wrapped_key,
            unwrapping_key,
            unwrap_algorithm,
            unwrapped_key_algorithm,
            extractable,
            usages,
        } => {
            let rooted_operands: [&perry_hir::Expr; 7] = [
                format,
                wrapped_key,
                unwrapping_key,
                unwrap_algorithm,
                unwrapped_key_algorithm,
                extractable,
                usages,
            ];
            let (rooted_values, rooted_group) =
                crate::lower_call::lower_operand_list_rooted(ctx, &rooted_operands)?;
            let format_box = rooted_values[0].clone();
            let wrapped_key_box = rooted_values[1].clone();
            let unwrapping_key_box = rooted_values[2].clone();
            let unwrap_algo_box = rooted_values[3].clone();
            let unwrapped_algo_box = rooted_values[4].clone();
            let extractable_box = rooted_values[5].clone();
            let usages_box = rooted_values[6].clone();
            let blk = ctx.block();
            let promise = blk.call(
                I64,
                "js_webcrypto_unwrap_key",
                &[
                    (DOUBLE, &format_box),
                    (DOUBLE, &wrapped_key_box),
                    (DOUBLE, &unwrapping_key_box),
                    (DOUBLE, &unwrap_algo_box),
                    (DOUBLE, &unwrapped_algo_box),
                    (DOUBLE, &extractable_box),
                    (DOUBLE, &usages_box),
                ],
            );
            let rooted_result = nanbox_pointer_inline(blk, &promise);
            rooted_group.release(ctx);
            Ok(rooted_result)
        }
        Expr::CryptoRandomFillSync {
            buffer,
            offset,
            size,
        } => {
            // Fill `buffer` (Buffer or TypedArray) with random bytes
            // in-place; return the same NaN-boxed buffer value. `offset`
            // and `size` are NaN-boxed JS values (Undefined → use
            // defaults). The runtime accepts both layouts.
            let rooted_operands: [&perry_hir::Expr; 3] = [buffer, offset, size];
            let (rooted_values, rooted_group) =
                crate::lower_call::lower_operand_list_rooted(ctx, &rooted_operands)?;
            let buf_box = rooted_values[0].clone();
            let off_box = rooted_values[1].clone();
            let sz_box = rooted_values[2].clone();
            let blk = ctx.block();
            let result = blk.call(
                DOUBLE,
                "js_crypto_random_fill_sync",
                &[(DOUBLE, &buf_box), (DOUBLE, &off_box), (DOUBLE, &sz_box)],
            );
            let rooted_result = result;
            rooted_group.release(ctx);
            Ok(rooted_result)
        }

        // -------- arr.indexOf(value) -> number --------
        // Issue #214: route through `_jsvalue` so string elements
        // match by content (handles SSO + heap-string mixed arrays).
        // Mirrors the `includes` arm + the `lower_array_method::indexOf`
        // arm.
        Expr::ArrayIndexOf {
            array,
            value,
            from_index,
        } => {
            let rooted_operands: [&perry_hir::Expr; 2] = [array, value];
            let (rooted_values, rooted_group) =
                crate::lower_call::lower_operand_list_rooted(ctx, &rooted_operands)?;
            let arr_box = rooted_values[0].clone();
            let v = rooted_values[1].clone();
            // #2804: optional fromIndex. has_from=1 + lowered index when
            // present; otherwise has_from=0 with a placeholder DOUBLE (`v`).
            let (from_box, has_from) = match from_index {
                Some(fi) => (lower_expr(ctx, fi)?, "1"),
                None => (v.clone(), "0"),
            };
            let blk = ctx.block();
            let arr_handle = unbox_to_i64(blk, &arr_box);
            let i64_v = blk.call(
                I64,
                "js_array_indexOf_jsvalue",
                &[
                    (I64, &arr_handle),
                    (DOUBLE, &v),
                    (DOUBLE, &from_box),
                    (I32, has_from),
                ],
            );
            let rooted_result = blk.sitofp(I64, &i64_v, DOUBLE);
            rooted_group.release(ctx);
            Ok(rooted_result)
        }

        // arr.lastIndexOf(value, fromIndex?) — mirrors ArrayIndexOf + the
        // `lower_array_method::lastIndexOf` arm. Routed here (instead of the
        // string `lastIndexOf`) for known-not-string / typed-array locals.
        Expr::ArrayLastIndexOf {
            array,
            value,
            from_index,
        } => {
            let rooted_operands: [&perry_hir::Expr; 2] = [array, value];
            let (rooted_values, rooted_group) =
                crate::lower_call::lower_operand_list_rooted(ctx, &rooted_operands)?;
            let arr_box = rooted_values[0].clone();
            let v = rooted_values[1].clone();
            // With a fromIndex, pass has_from=1 + the lowered index; without,
            // pass has_from=0 and reuse `v` as an ignored placeholder DOUBLE
            // operand (runtime defaults to length-1).
            let (from_box, has_from) = match from_index {
                Some(fi) => (lower_expr(ctx, fi)?, "1"),
                None => (v.clone(), "0"),
            };
            let blk = ctx.block();
            let arr_handle = unbox_to_i64(blk, &arr_box);
            let i64_v = blk.call(
                I64,
                "js_array_last_index_of_jsvalue",
                &[
                    (I64, &arr_handle),
                    (DOUBLE, &v),
                    (DOUBLE, &from_box),
                    (I32, has_from),
                ],
            );
            let rooted_result = blk.sitofp(I64, &i64_v, DOUBLE);
            rooted_group.release(ctx);
            Ok(rooted_result)
        }

        // -------- arr.forEach(callback) — invoke callback for side effects --------
        Expr::ArrayForEach { array, callback } => {
            if let Some(value) = crate::try_lower!(
                ctx,
                super::logical_collections::array_callback_loop::try_lower(ctx, expr)
            )? {
                return Ok(value);
            }
            let rooted_operands: [&perry_hir::Expr; 2] = [array, callback];
            let (rooted_values, rooted_group) =
                crate::lower_call::lower_operand_list_rooted(ctx, &rooted_operands)?;
            let arr_box = rooted_values[0].clone();
            let cb_box = rooted_values[1].clone();
            let blk = ctx.block();
            let arr_handle = unbox_to_i64(blk, &arr_box);
            // #4091: throw TypeError for a non-callable callback before iterating
            // (validated up front so even an empty array throws, per spec).
            let cb_handle = blk.call(I64, "js_validate_array_callback", &[(DOUBLE, &cb_box)]);
            blk.call_void("js_array_forEach", &[(I64, &arr_handle), (I64, &cb_handle)]);
            let rooted_result = double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
            rooted_group.release(ctx);
            Ok(rooted_result)
        }

        // -------- Object.getOwnPropertyDescriptor(obj, key) --------
        Expr::ObjectGetOwnPropertyDescriptor(obj, key) => {
            let rooted_operands: [&perry_hir::Expr; 2] = [obj, key];
            let (rooted_values, rooted_group) =
                crate::lower_call::lower_operand_list_rooted(ctx, &rooted_operands)?;
            let o = rooted_values[0].clone();
            let k = rooted_values[1].clone();
            let rooted_result = ctx.block().call(
                DOUBLE,
                "js_object_get_own_property_descriptor",
                &[(DOUBLE, &o), (DOUBLE, &k)],
            );
            rooted_group.release(ctx);
            Ok(rooted_result)
        }

        // -------- Object.getOwnPropertyDescriptors(obj) --------
        Expr::ObjectGetOwnPropertyDescriptors(obj) => {
            let o = lower_expr(ctx, obj)?;
            Ok(ctx.block().call(
                DOUBLE,
                "js_object_get_own_property_descriptors",
                &[(DOUBLE, &o)],
            ))
        }

        // -------- Math.cbrt --------
        Expr::MathCbrt(operand) => {
            let v = lower_math_operand(ctx, operand)?;
            Ok(ctx.block().call(DOUBLE, "js_math_cbrt", &[(DOUBLE, &v)]))
        }

        // -------- Date.* getters: real runtime calls --------
        Expr::DateGetFullYear(d) => {
            let v = lower_expr(ctx, d)?;
            Ok(ctx
                .block()
                .call(DOUBLE, "js_date_get_full_year", &[(DOUBLE, &v)]))
        }
        Expr::DateGetMonth(d) => {
            let v = lower_expr(ctx, d)?;
            Ok(ctx
                .block()
                .call(DOUBLE, "js_date_get_month", &[(DOUBLE, &v)]))
        }
        Expr::DateGetUtcDay(d) => {
            let v = lower_expr(ctx, d)?;
            Ok(ctx
                .block()
                .call(DOUBLE, "js_date_get_utc_day", &[(DOUBLE, &v)]))
        }
        Expr::DateValueOf(d) => {
            let v = lower_expr(ctx, d)?;
            Ok(ctx
                .block()
                .call(DOUBLE, "js_date_value_of", &[(DOUBLE, &v)]))
        }

        // -------- process.on(event, handler) — EventEmitter listener
        // registration on the process singleton.
        // #8258: root `event` across `handler`'s lowering (closure creation
        // allocates) and across `unbox_str_handle` (SSO materialization
        // allocates). Root `handler` across `unbox_str_handle` for the same
        // reason. Without rooting, the event string held in a bare register
        // across the closure allocation becomes stale after a copying minor,
        // and the stale NaN-box is read as undefined/null by the runtime.
        Expr::ProcessOn { event, handler } => {
            let mut group = rooting::open_rooted_group(2);
            let event_idx = group.lower(ctx, event, true)?;
            let _handler_idx = group.lower(ctx, handler, true)?;
            // Re-read event after handler's lowering (closure creation).
            let event_box = group.reread(ctx, event_idx)?;
            // unbox_str_handle can allocate (SSO materialization).
            let event_handle = unbox_str_handle(ctx.block(), &event_box);
            // Re-read handler after unbox_str_handle's potential allocation.
            let handler_box = group.reread(ctx, _handler_idx)?;
            let handler_handle = unbox_to_i64(ctx.block(), &handler_box);
            let result = ctx.block().call(
                DOUBLE,
                "js_process_on",
                &[(I64, &event_handle), (I64, &handler_handle)],
            );
            group.release(ctx);
            Ok(result)
        }

        // -------- process.once(event, handler) — one-shot listener;
        // the handler is removed after its first invocation (Node parity).
        // #8258: same rooting as ProcessOn — see above.
        Expr::ProcessOnce { event, handler } => {
            let mut group = rooting::open_rooted_group(2);
            let event_idx = group.lower(ctx, event, true)?;
            let _handler_idx = group.lower(ctx, handler, true)?;
            let event_box = group.reread(ctx, event_idx)?;
            let event_handle = unbox_str_handle(ctx.block(), &event_box);
            let handler_box = group.reread(ctx, _handler_idx)?;
            let handler_handle = unbox_to_i64(ctx.block(), &handler_box);
            let result = ctx.block().call(
                DOUBLE,
                "js_process_once",
                &[(I64, &event_handle), (I64, &handler_handle)],
            );
            group.release(ctx);
            Ok(result)
        }

        // -------- process.stdin.setRawMode(enabled) — toggle raw-mode
        // termios on stdin and flip the readline reader's mode flag
        // (#347 Phase 2).
        Expr::ProcessStdinSetRawMode(arg) => {
            let arg_box = lower_expr(ctx, arg)?;
            Ok(ctx
                .block()
                .call(DOUBLE, "js_readline_set_raw_mode", &[(DOUBLE, &arg_box)]))
        }

        // -------- process.stdin.on(event, handler) — register a callback
        // for raw-mode 'data' / 'keypress' events or 'end'/'close' EOF
        // (#347 Phase 2). Event string goes through unbox_str_handle so
        // SSO operands resolve to a real heap StringHeader; handler is
        // unboxed to its closure pointer via the standard mask.
        Expr::ProcessStdinOn { event, handler } => {
            let rooted_operands: [&perry_hir::Expr; 2] = [event, handler];
            let (rooted_values, rooted_group) =
                crate::lower_call::lower_operand_list_rooted(ctx, &rooted_operands)?;
            let event_box = rooted_values[0].clone();
            let handler_box = rooted_values[1].clone();
            let blk = ctx.block();
            let event_handle = unbox_str_handle(blk, &event_box);
            let handler_handle = unbox_to_i64(blk, &handler_box);
            blk.call_void(
                "js_readline_stdin_on",
                &[(I64, &event_handle), (I64, &handler_handle)],
            );
            let rooted_result = double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
            rooted_group.release(ctx);
            Ok(rooted_result)
        }

        Expr::ProcessStdinRemoveListener { event, handler } => {
            let rooted_operands: [&perry_hir::Expr; 2] = [event, handler];
            let (rooted_values, rooted_group) =
                crate::lower_call::lower_operand_list_rooted(ctx, &rooted_operands)?;
            let event_box = rooted_values[0].clone();
            let handler_box = rooted_values[1].clone();
            let blk = ctx.block();
            let event_handle = unbox_str_handle(blk, &event_box);
            let handler_handle = unbox_to_i64(blk, &handler_box);
            let rooted_result = blk.call(
                DOUBLE,
                "js_readline_stdin_remove_listener",
                &[(I64, &event_handle), (I64, &handler_handle)],
            );
            rooted_group.release(ctx);
            Ok(rooted_result)
        }

        Expr::ProcessStdinLifecycle(method) => {
            let symbol = match method {
                perry_hir::ProcessStdinLifecycleMethod::Pause => "js_readline_stdin_pause",
                perry_hir::ProcessStdinLifecycleMethod::Resume => "js_readline_stdin_resume",
                perry_hir::ProcessStdinLifecycleMethod::Unref => "js_readline_stdin_unref",
                perry_hir::ProcessStdinLifecycleMethod::Ref => "js_readline_stdin_ref",
                perry_hir::ProcessStdinLifecycleMethod::Destroy => "js_readline_stdin_destroy",
            };
            Ok(ctx.block().call(DOUBLE, symbol, &[]))
        }

        // -------- process.stdout.on(event, handler) — register a callback
        // for the 'resize' event (#347 Phase 3). Other events fall
        // through to the runtime's no-op (silently ignored).
        Expr::ProcessStdoutOn { event, handler } => {
            lower_process_stdout_on(ctx, event, handler, false)
        }

        // -------- tty.isatty(fd) (#347 Phase 3) --------
        Expr::TtyIsAtty(fd) => {
            let fd_box = lower_expr(ctx, fd)?;
            Ok(ctx
                .block()
                .call(DOUBLE, "js_tty_isatty", &[(DOUBLE, &fd_box)]))
        }

        // -------- process.std{in,out,err}.isTTY (#347 Phase 3) --------
        Expr::ProcessStdinIsTTY => Ok(ctx.block().call(DOUBLE, "js_process_stdin_isatty", &[])),
        Expr::ProcessStdoutIsTTY => Ok(ctx.block().call(DOUBLE, "js_process_stdout_isatty", &[])),
        Expr::ProcessStderrIsTTY => Ok(ctx.block().call(DOUBLE, "js_process_stderr_isatty", &[])),

        // -------- process.stdout.columns / .rows (#347 Phase 3) --------
        Expr::ProcessStdoutColumns => {
            Ok(ctx.block().call(DOUBLE, "js_process_stdout_columns", &[]))
        }
        Expr::ProcessStdoutRows => Ok(ctx.block().call(DOUBLE, "js_process_stdout_rows", &[])),

        // -------- performance.now() — sub-millisecond resolution --------
        Expr::PerformanceNow => Ok(ctx.block().call(DOUBLE, "js_performance_now", &[])),

        // -------- async-step iter-result scratch helpers --------
        // Emitted only by the generator transform for `was_plain_async`
        // functions. The state machine writes (value, done) via
        // `IterResultSet`; the async-step driver reads them back via
        // `IterResultGetValue` / `IterResultGetDone`. Eliminates the
        // per-await `{value, done}` heap alloc on the hot path.
        Expr::IterResultSet(value, done) => {
            let value = match value.as_ref() {
                Expr::AwaitSite {
                    value,
                    resume: false,
                    ..
                } => value,
                _ => value,
            };
            let done_str = if *done { "1" } else { "0" };
            if let Some(raw) = lower_iter_result_i1_payload(ctx, value)? {
                let value_i32 = ctx.block().zext(I1, &raw.value, I32);
                let result = ctx.block().call(
                    DOUBLE,
                    "js_iter_result_set_i1",
                    &[(I32, &value_i32), (I32, done_str)],
                );
                ctx.record_lowered_value(
                    "IterResultSet",
                    None,
                    "compiler_private_async_iter_result_set_i1",
                    &raw,
                    None,
                    None,
                    None,
                    false,
                    false,
                    vec!["slot_kind=raw_i1_proven".to_string()],
                );
                Ok(result)
            } else if let Some(raw) = lower_iter_result_i32_payload(ctx, value)? {
                let result = ctx.block().call(
                    DOUBLE,
                    "js_iter_result_set_i32",
                    &[(I32, raw.value.as_str()), (I32, done_str)],
                );
                ctx.record_lowered_value(
                    "IterResultSet",
                    None,
                    "compiler_private_async_iter_result_set_i32",
                    &raw,
                    None,
                    None,
                    None,
                    false,
                    false,
                    vec!["slot_kind=raw_i32_proven".to_string()],
                );
                Ok(result)
            } else if is_numeric_expr(ctx, value) && is_provably_not_bigint(ctx, value) {
                let (raw, slot_note) = lower_iter_result_f64_payload(ctx, value)?;
                let result = ctx.block().call(
                    DOUBLE,
                    "js_iter_result_set_f64",
                    &[(DOUBLE, raw.value.as_str()), (I32, done_str)],
                );
                ctx.record_lowered_value(
                    "IterResultSet",
                    None,
                    "compiler_private_async_iter_result_set_f64",
                    &raw,
                    None,
                    None,
                    None,
                    false,
                    false,
                    vec![slot_note.to_string()],
                );
                Ok(result)
            } else {
                let v_box = lower_expr(ctx, value)?;
                let blk = ctx.block();
                Ok(blk.call(
                    DOUBLE,
                    "js_iter_result_set",
                    &[(DOUBLE, &v_box), (I32, done_str)],
                ))
            }
        }
        Expr::IterResultGetValue => Ok(ctx.block().call(DOUBLE, "js_iter_result_get_value", &[])),
        Expr::IterResultGetDone => {
            // Returns NaN-boxed bool (TAG_TRUE / TAG_FALSE) directly,
            // so it can be used in any conditional / property context
            // without a separate bool-to-JSValue conversion.
            Ok(ctx.block().call(DOUBLE, "js_iter_result_get_done", &[]))
        }

        // -------- Optimized async-step chain (perf hot path) --------
        // Equivalent to `Promise.resolve(value).then(v => step(v, false), e => step(e, true))`
        // but skips the wrapper-arrow allocations + dispatches.
        Expr::AsyncStepChain {
            value,
            step_closure,
        } => {
            let rooted_operands: [&perry_hir::Expr; 2] = [value, step_closure];
            let (rooted_values, rooted_group) =
                crate::lower_call::lower_operand_list_rooted(ctx, &rooted_operands)?;
            let value_box = rooted_values[0].clone();
            let step_box = rooted_values[1].clone();
            let blk = ctx.block();
            let step_handle = unbox_to_i64(blk, &step_box);
            let promise_handle = blk.call(
                I64,
                "js_async_step_chain",
                &[(DOUBLE, &value_box), (I64, &step_handle)],
            );
            let rooted_result = nanbox_pointer_inline(blk, &promise_handle);
            rooted_group.release(ctx);
            Ok(rooted_result)
        }

        // -------- Settled self-next continuation --------
        // Leaf probe: true (NaN-boxed) means the await result was written to
        // the iter-result cell and the step loops in place.
        Expr::AsyncStepResumeNow {
            value,
            step_closure,
        } => {
            let rooted_operands: [&perry_hir::Expr; 2] = [value, step_closure];
            let (rooted_values, rooted_group) =
                crate::lower_call::lower_operand_list_rooted(ctx, &rooted_operands)?;
            let value_box = rooted_values[0].clone();
            let step_box = rooted_values[1].clone();
            let blk = ctx.block();
            let step_handle = unbox_to_i64(blk, &step_box);
            let resumed = blk.call(
                DOUBLE,
                "js_async_step_resume_now",
                &[(DOUBLE, &value_box), (I64, &step_handle)],
            );
            rooted_group.release(ctx);
            Ok(resumed)
        }

        // True when an `AsyncStepResumeNow` result is the decline sentinel
        // (TAG_TDZ, never a legitimate await result). Pure bit compare.
        Expr::AsyncStepDeclined(operand) => {
            let resumed = lower_expr(ctx, operand)?;
            let blk = ctx.block();
            let bits = blk.bitcast_double_to_i64(&resumed);
            let declined = blk.icmp_eq(I64, &bits, &crate::nanbox::TAG_TDZ.to_string());
            let tag_true = (crate::nanbox::TAG_TRUE as i64).to_string();
            let tag_false = (crate::nanbox::TAG_FALSE as i64).to_string();
            let boxed = blk.select(I1, &declined, I64, &tag_true, &tag_false);
            Ok(blk.bitcast_i64_to_double(&boxed))
        }

        // The admitted await result: the probe's result as itself
        // (`awaited` only names the settled value for the facts).
        Expr::AwaitSite {
            value,
            site,
            resume,
        } => {
            let result = lower_expr(ctx, value)?;
            if *resume && crate::verify_facts::enabled() {
                super::await_site::witness(ctx, *site, &result);
            }
            Ok(result)
        }
        Expr::AsyncStepAdmitted { resumed, .. } => lower_expr(ctx, resumed),

        // -------- Optimized async-step done (perf hot path) --------
        // Equivalent to `Promise.resolve(value)` at the state-machine
        // terminal position, but reuses the in-flight `next` Promise
        // (stashed in INLINE_TRAP_NEXT by the microtask runner) when
        // step is being dispatched. Saves one fresh Promise alloc per
        // async function call. Gated by step_closure matching
        // CURRENT_STEP_CLOSURE so nested async-fn calls can't accidentally
        // resolve the outer activation's `next`.
        Expr::AsyncStepDone {
            value,
            step_closure,
        } => {
            let rooted_operands: [&perry_hir::Expr; 2] = [value, step_closure];
            let (rooted_values, rooted_group) =
                crate::lower_call::lower_operand_list_rooted(ctx, &rooted_operands)?;
            let value_box = rooted_values[0].clone();
            let step_box = rooted_values[1].clone();
            let blk = ctx.block();
            let step_handle = unbox_to_i64(blk, &step_box);
            let promise_handle = blk.call(
                I64,
                "js_async_step_done",
                &[(DOUBLE, &value_box), (I64, &step_handle)],
            );
            let rooted_result = nanbox_pointer_inline(blk, &promise_handle);
            rooted_group.release(ctx);
            Ok(rooted_result)
        }

        // -------- #691 Phase 2: current step closure (self-ref) ----
        // Reads the live step closure pointer from INLINE_TRAP.current_step
        // TLS and NaN-boxes it. Only safe inside a step body or any
        // code wrapped by js_async_first_call.
        Expr::CurrentStepClosure => {
            let blk = ctx.block();
            let step_handle = blk.call(I64, "js_get_current_step_closure", &[]);
            Ok(nanbox_pointer_inline(blk, &step_handle))
        }

        // -------- #691 Phase 2: first invocation with TLS setup -----
        // Runtime helper takes the NaN-boxed closure pointer, saves
        // the previous INLINE_TRAP, sets current_step, calls
        // js_closure_call2(closure, undefined, false), then restores.
        Expr::AsyncFirstCall { step_closure } => {
            let step_box = lower_expr(ctx, step_closure)?;
            let blk = ctx.block();
            Ok(blk.call(DOUBLE, "js_async_first_call", &[(DOUBLE, &step_box)]))
        }

        // -------- #6709: async-generator activation entry --------
        // Like AsyncFirstCall but delivers a caller-supplied value + is_error
        // flag to the step closure (gen.next(v) / gen.throw(e)).
        Expr::AsyncGenResume {
            step_closure,
            value,
            is_error,
        } => {
            let rooted_operands: [&perry_hir::Expr; 2] = [step_closure, value];
            let (rooted_values, rooted_group) =
                crate::lower_call::lower_operand_list_rooted(ctx, &rooted_operands)?;
            let step_box = rooted_values[0].clone();
            let value_box = rooted_values[1].clone();
            let is_error_lit = if *is_error {
                double_literal(f64::from_bits(crate::nanbox::TAG_TRUE))
            } else {
                double_literal(f64::from_bits(crate::nanbox::TAG_FALSE))
            };
            let blk = ctx.block();
            let rooted_result = blk.call(
                DOUBLE,
                "js_async_generator_resume",
                &[
                    (DOUBLE, &step_box),
                    (DOUBLE, &value_box),
                    (DOUBLE, is_error_lit.as_str()),
                ],
            );
            rooted_group.release(ctx);
            Ok(rooted_result)
        }

        // -------- Object.getOwnPropertyNames(obj) --------
        // Returns ALL own keys (including non-enumerable ones from
        // defineProperty), unlike Object.keys which skips them.
        Expr::ObjectGetOwnPropertyNames(obj) => {
            let obj_box = lower_expr(ctx, obj)?;
            let blk = ctx.block();
            let arr_box = blk.call(
                DOUBLE,
                "js_object_get_own_property_names",
                &[(DOUBLE, &obj_box)],
            );
            Ok(arr_box)
        }

        // -------- Math.hypot(...values) --------
        // V8's algorithms (perry-math): two arguments in registers to
        // `js_math_hypot`; three or more on the stack to `js_math_hypot_n`
        // (V8's three- and N-argument sums are not pairwise hypot).
        Expr::MathHypot(values) => {
            if values.is_empty() {
                return Ok(double_literal(0.0));
            }
            if values.len() == 1 {
                let v = lower_math_operand(ctx, &values[0])?;
                // Math.hypot(x) = |x|
                return Ok(ctx.block().call(DOUBLE, "llvm.fabs.f64", &[(DOUBLE, &v)]));
            }
            let exprs: Vec<&Expr> = values.iter().collect();
            super::dispatch::with_math_operands(ctx, &exprs, |ctx, vals| {
                if vals.len() == 2 {
                    return Ok(ctx.block().call(
                        DOUBLE,
                        "js_math_hypot",
                        &[(DOUBLE, &vals[0]), (DOUBLE, &vals[1])],
                    ));
                }
                let buffer = ctx.func.alloca_entry_array(DOUBLE, vals.len());
                let blk = ctx.block();
                for (i, v) in vals.iter().enumerate() {
                    let slot = blk.gep(DOUBLE, &buffer, &[(I64, &i.to_string())]);
                    blk.store(DOUBLE, v, &slot);
                }
                let n = vals.len().to_string();
                Ok(blk.call(DOUBLE, "js_math_hypot_n", &[(PTR, &buffer), (I32, &n)]))
            })
        }

        // -------- RegExpExecGroups — reads thread-local from the last exec() call --------
        // Returns an ObjectHeader* (as raw i64); NaN-box with POINTER_TAG so
        // `lastExecResult.groups.year` reaches the generic object field path.
        // When no named groups were matched the runtime returns 0, which we
        // surface as TAG_UNDEFINED so `groups?.year` and `groups === undefined`
        // probes behave correctly.
        Expr::RegExpExecGroups => {
            let blk = ctx.block();
            let handle = blk.call(I64, "js_regexp_exec_get_groups", &[]);
            let is_zero = blk.icmp_eq(I64, &handle, "0");
            let ptr_boxed = nanbox_pointer_inline(ctx.block(), &handle);
            let ptr_bits = ctx.block().bitcast_double_to_i64(&ptr_boxed);
            let selected = ctx.block().select(
                I1,
                &is_zero,
                I64,
                crate::nanbox::TAG_UNDEFINED_I64,
                &ptr_bits,
            );
            Ok(ctx.block().bitcast_i64_to_double(&selected))
        }

        // -------- set.clear() --------
        _ => unreachable!("expr/mod.rs dispatched a variant not handled by this submodule"),
    }
}

/// The esbuild `__export` descriptor literal: a closed-shape two-field
/// `{ get: <expr>, enumerable: true }` (either property order), lowered by
/// perry-hir to `new __AnonShape_N(<get value>, true)`. Returns the getter's
/// argument expression when — and only when — the descriptor is exactly that
/// shape; anything else (extra fields, a non-`true`-literal `enumerable`, a
/// non-anon-shape class, appended capture args) keeps the generic
/// `js_object_define_property` lowering. Dropping the `enumerable` position
/// is order-preserving because its argument is the effect-free literal
/// `true`.
fn get_only_descriptor_getter<'e>(
    classes: &std::collections::HashMap<String, &perry_hir::Class>,
    desc: &'e Expr,
) -> Option<&'e Expr> {
    let Expr::New {
        class_name,
        args,
        cap_args_appended,
        ..
    } = desc
    else {
        return None;
    };
    if !class_name.starts_with("__AnonShape_") || *cap_args_appended != 0 || args.len() != 2 {
        return None;
    }
    let class = classes.get(class_name)?;
    // Anon-shape classes are pure field records; fail closed if this one is
    // anything more (a parent chain or any method surface could change what
    // constructing — or decoding — the literal observes).
    if class.extends.is_some()
        || class.extends_name.is_some()
        || class.extends_expr.is_some()
        || class.fields.len() != 2
        || !class.methods.is_empty()
        || !class.static_methods.is_empty()
        || !class.getters.is_empty()
        || !class.setters.is_empty()
        || !class.computed_members.is_empty()
        || !class.static_fields.is_empty()
    {
        return None;
    }
    let (get_idx, enumerable_idx) =
        match (class.fields[0].name.as_str(), class.fields[1].name.as_str()) {
            ("get", "enumerable") => (0usize, 1usize),
            ("enumerable", "get") => (1, 0),
            _ => return None,
        };
    matches!(args[enumerable_idx], Expr::Bool(true)).then(|| &args[get_idx])
}

#[cfg(test)]
mod define_get_accessor_tests {
    use super::*;
    use crate::{compile_module, CompileOptions};
    use perry_hir::types::Type;
    use perry_hir::{Class, ClassField, Module, ModuleInitKind, Stmt};

    const DESC_SHAPE: &str = "__AnonShape_00000000000desc";
    const EMPTY_SHAPE: &str = "__AnonShape_0000000000empty";

    fn anon_shape_class(id: u32, name: &str, fields: &[&str]) -> Class {
        Class {
            id,
            name: name.to_string(),
            type_params: Vec::new(),
            extends: None,
            extends_name: None,
            native_extends: None,
            extends_expr: None,
            heritage_lexically_shadowed: false,
            fields: fields
                .iter()
                .map(|field| ClassField {
                    byte_offset: 0,
                    origin: perry_hir::ClassFieldOrigin::Definition,
                    name: (*field).to_string(),
                    key_expr: None,
                    ty: Type::Any,
                    init: None,
                    is_private: false,
                    is_readonly: false,
                    decorators: Vec::new(),
                })
                .collect(),
            constructor: None,
            methods: Vec::new(),
            getters: Vec::new(),
            setters: Vec::new(),
            static_accessor_names: Vec::new(),
            static_accessor_fn_ids: Vec::new(),
            computed_members: Vec::new(),
            static_fields: Vec::new(),
            static_methods: Vec::new(),
            decorators: Vec::new(),
            is_exported: false,
            aliases: Vec::new(),
            is_nested: false,
            decl_stmt: None,
            alloc_width_hint: 0,
            specialized_from: None,
        }
    }

    /// `const o = {}; Object.defineProperty(o, "a", new __AnonShape(<desc args>))`
    fn define_property_module(desc_fields: &[&str], desc_args: Vec<Expr>) -> Module {
        let mut m = Module::new("define_get_accessor.ts");
        m.classes = vec![
            anon_shape_class(701, EMPTY_SHAPE, &[]),
            anon_shape_class(702, DESC_SHAPE, desc_fields),
        ];
        m.init = vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "o".to_string(),
                ty: Type::Any,
                mutable: false,
                init: Some(Expr::New {
                    byte_end: 0,
                    class_name: EMPTY_SHAPE.to_string(),
                    args: Vec::new(),
                    type_args: Vec::new(),
                    byte_offset: 0,
                    cap_args_appended: 0,
                }),
            },
            Stmt::Expr(Expr::ObjectDefineProperty(
                Box::new(Expr::LocalGet(1)),
                Box::new(Expr::String("a".to_string())),
                Box::new(Expr::New {
                    byte_end: 0,
                    class_name: DESC_SHAPE.to_string(),
                    args: desc_args,
                    type_args: Vec::new(),
                    byte_offset: 0,
                    cap_args_appended: 0,
                }),
            )),
        ];
        m.init_kind = ModuleInitKind::Eager;
        m
    }

    fn emit(m: &Module) -> String {
        let opts = CompileOptions {
            is_entry_module: true,
            emit_ir_only: true,
            ..Default::default()
        };
        String::from_utf8(compile_module(m, opts).unwrap()).expect("LLVM IR should be UTF-8")
    }

    #[test]
    fn get_enumerable_true_literal_takes_the_fast_call() {
        for fields in [&["get", "enumerable"][..], &["enumerable", "get"][..]] {
            let mut args = vec![Expr::Undefined, Expr::Bool(true)];
            if fields[0] == "enumerable" {
                args.reverse();
            }
            let ir = emit(&define_property_module(fields, args));
            // Assert on CALL SITES (`@name(double %…`) — the runtime decl
            // block declares both symbols in every module.
            assert!(
                ir.contains("@js_object_define_get_accessor(double %"),
                "{fields:?}: the literal shape must lower to the direct accessor install"
            );
            assert!(
                !ir.contains("@js_object_define_property(double %"),
                "{fields:?}: the descriptor allocation + generic decode must be gone"
            );
        }
    }

    #[test]
    fn non_matching_descriptors_keep_the_generic_call() {
        // `enumerable: false`, `enumerable: <non-literal>`, a third field, and
        // a get-less two-field record all stay on the generic path.
        let cases: Vec<(Vec<&str>, Vec<Expr>)> = vec![
            (
                vec!["get", "enumerable"],
                vec![Expr::Undefined, Expr::Bool(false)],
            ),
            (
                vec!["get", "enumerable"],
                vec![Expr::Undefined, Expr::LocalGet(1)],
            ),
            (
                vec!["get", "enumerable", "configurable"],
                vec![Expr::Undefined, Expr::Bool(true), Expr::Bool(true)],
            ),
            (
                vec!["value", "enumerable"],
                vec![Expr::Undefined, Expr::Bool(true)],
            ),
        ];
        for (fields, args) in cases {
            let ir = emit(&define_property_module(&fields, args));
            assert!(
                ir.contains("@js_object_define_property(double %"),
                "{fields:?}: must keep the generic lowering"
            );
            assert!(
                !ir.contains("@js_object_define_get_accessor(double %"),
                "{fields:?}: must not take the fast call"
            );
        }
    }
}

/// `process.stdout.on(event, handler)`: registers a `resize` callback (#347
/// Phase 3). Its value is `process.stdout`, read only when the program uses
/// it: a `discarded` call (`js_process_stdout_on_discard`) births no stream
/// (R-STDOUT-WRITE-UNBORN).
pub(crate) fn lower_process_stdout_on(
    ctx: &mut FnCtx<'_>,
    event: &Expr,
    handler: &Expr,
    discarded: bool,
) -> Result<String> {
    if !discarded {
        crate::lower_call::unborn_site::require_stdio_reach(ctx, "process.stdout")?;
    }
    let rooted_operands: [&perry_hir::Expr; 2] = [event, handler];
    let (rooted_values, rooted_group) =
        crate::lower_call::lower_operand_list_rooted(ctx, &rooted_operands)?;
    let event_box = rooted_values[0].clone();
    let handler_box = rooted_values[1].clone();
    let blk = ctx.block();
    let event_handle = unbox_str_handle(blk, &event_box);
    let handler_handle = unbox_to_i64(blk, &handler_box);
    let entry = if discarded {
        "js_process_stdout_on_discard"
    } else {
        "js_process_stdout_on"
    };
    let rooted_result = blk.call(
        DOUBLE,
        entry,
        &[(I64, &event_handle), (I64, &handler_handle)],
    );
    rooted_group.release(ctx);
    Ok(rooted_result)
}
