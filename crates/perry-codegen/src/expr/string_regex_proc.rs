//! StringFromCodePoint..OsMachine (string/regex/process arms).
//!
//! Extracted from `expr/mod.rs` to keep that file under the 2000-line cap.
//! Pure mechanical move — match arm bodies are verbatim copies, called from
//! `lower_expr`'s outer dispatch.

use anyhow::Result;
use perry_hir::Expr;

use crate::nanbox::double_literal;
use crate::types::{DOUBLE, I32, I64};

use super::{
    FnCtx, lower_array_literal, lower_expr, lower_math_operand, nanbox_pointer_inline,
    nanbox_string_inline, unbox_cell_or_zero,
};

pub(crate) fn lower(ctx: &mut FnCtx<'_>, expr: &Expr) -> Result<String> {
    match expr {
        Expr::SetClear(s) => super::collection_receiver::lower_collection_clear(
            ctx,
            s,
            super::collection_receiver::ConstructedKind::Set,
        ),

        // -------- String.fromCodePoint(cp) — returns single-char string --------
        Expr::StringFromCodePoint(o) => {
            // #2788: pass the raw NaN-boxed value; the runtime validates the
            // code point and throws RangeError for negative/non-integer/>0x10FFFF.
            // A prior fptosi truncated `3.14` to `3` and hid the error.
            let v = lower_expr(ctx, o)?;
            let blk = ctx.block();
            let handle = blk.call(I64, "js_string_from_code_point", &[(DOUBLE, &v)]);
            Ok(crate::expr::nanbox_string_result(blk, &handle))
        }
        // -------- Callable String.raw(callSite, ...substitutions) (#2789) --------
        Expr::StringRaw {
            call_site,
            substitutions,
        } => {
            // callSite as a NaN-boxed value; substitutions collected into a
            // NaN-boxed array. The runtime reads `callSite.raw` (array-like),
            // interleaves the substitutions, and throws TypeError on nullish
            // callSite / raw.
            // #11789 sweep: the call site is held across the substitutions'
            // evaluation and the array's allocation.
            let mut raw_group = crate::rooting::open_rooted_group(1);
            let cs_root = raw_group.lower(ctx, call_site, true)?;
            let subs_arr = lower_array_literal(ctx, substitutions)?;
            let cs = raw_group.reread(ctx, cs_root)?;
            let blk = ctx.block();
            let handle = blk.call(I64, "js_string_raw", &[(DOUBLE, &cs), (DOUBLE, &subs_arr)]);
            let boxed = crate::expr::nanbox_string_result(blk, &handle);
            raw_group.release(ctx);
            Ok(boxed)
        }
        // -------- str.at(i) — returns single-char string or undefined --------
        Expr::StringAt { string, index } => {
            let rooted_operands: [&perry_hir::Expr; 2] = [string, index];
            let (rooted_values, rooted_group) =
                crate::lower_call::lower_operand_list_rooted(ctx, &rooted_operands)?;
            let s_box = rooted_values[0].clone();
            let idx_d = rooted_values[1].clone();
            let blk = ctx.block();
            // #11519: an SSO receiver has no header behind its masked bits.
            let s_handle = crate::expr::unbox_ffi_str_arg(blk, &s_box);
            let idx_i32 = blk.fptosi(DOUBLE, &idx_d, I32);
            // Runtime returns NaN-boxed f64 directly (string or undefined).
            let rooted_result =
                blk.call(DOUBLE, "js_string_at", &[(I64, &s_handle), (I32, &idx_i32)]);
            rooted_group.release(ctx);
            Ok(rooted_result)
        }
        Expr::StringCodePointAt { string, index } => {
            let rooted_operands: [&perry_hir::Expr; 2] = [string, index];
            let (rooted_values, rooted_group) =
                crate::lower_call::lower_operand_list_rooted(ctx, &rooted_operands)?;
            let s_box = rooted_values[0].clone();
            let idx_d = rooted_values[1].clone();
            let blk = ctx.block();
            let s_handle = crate::expr::unbox_ffi_str_arg(blk, &s_box);
            let idx_i32 = blk.fptosi(DOUBLE, &idx_d, I32);
            let rooted_result = blk.call(
                DOUBLE,
                "js_string_code_point_at",
                &[(I64, &s_handle), (I32, &idx_i32)],
            );
            rooted_group.release(ctx);
            Ok(rooted_result)
        }
        Expr::ProcessChdir(p) => {
            // #2013 — route through the f64-taking entry so a
            // non-string argument throws TypeError ERR_INVALID_ARG_TYPE
            // instead of dereferencing whatever NaN-boxed bits we'd
            // have shoved into a `*const StringHeader`. The runtime
            // entry validates and re-dispatches to the legacy
            // string-only path.
            let p_box = lower_expr(ctx, p)?;
            ctx.block()
                .call_void("js_process_chdir_jsv", &[(DOUBLE, &p_box)]);
            Ok(double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)))
        }
        Expr::ProcessExit(code) => {
            // Node assigns a given code, also `undefined`, to `process.exitCode`.
            // A bare `process.exit()` leaves the stored one (#6666).
            if let Some(e) = code {
                let given = lower_expr(ctx, e)?;
                ctx.block()
                    .call(DOUBLE, "js_process_exit_code_set", &[(DOUBLE, &given)]);
            }
            let code_val = double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
            ctx.block()
                .call_void("js_process_exit", &[(DOUBLE, &code_val)]);
            Ok(double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)))
        }
        Expr::ProcessAbort => {
            // process.abort() — raises SIGABRT immediately. The runtime fn
            // calls libc::abort(); we still return undefined to satisfy the
            // expression type even though control never reaches the caller.
            ctx.block().call_void("js_process_abort", &[]);
            Ok(double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)))
        }
        Expr::ProcessUmask(mask) => {
            // process.umask(mask?) — returns the current file-mode creation
            // mask as a number. The arg form sets the mask first and returns
            // the previous value. The no-arg form reads-and-restores so the
            // mask isn't disturbed.
            if let Some(e) = mask {
                let v = lower_expr(ctx, e)?;
                Ok(ctx
                    .block()
                    .call(DOUBLE, "js_process_umask_set", &[(DOUBLE, &v)]))
            } else {
                Ok(ctx.block().call(DOUBLE, "js_process_umask", &[]))
            }
        }
        Expr::ObjectGetPrototypeOf(o) => {
            // v0.5.751: route through the runtime helper which walks
            // the class registry's parent_class_id chain for INT32-tagged
            // class refs. Pre-fix this returned the operand unchanged,
            // causing infinite loops in `cur = Object.getPrototypeOf(cur);
            // while (cur) {...}` walks (drizzle's is() chain). Refs
            // #420 / #618 followup.
            let v = lower_expr(ctx, o)?;
            Ok(ctx
                .block()
                .call(DOUBLE, "js_object_get_prototype_of", &[(DOUBLE, &v)]))
        }
        Expr::ObjectDefineProperties(target, descs) => {
            // chalk's `Object.defineProperties(createChalk.prototype, styles)`
            // — `styles` is constructed from `Object.create(null)` + dynamic
            // assignment, so the static desugaring in expr_call.rs's
            // `defineProperties` arm doesn't fire and we fall here. Route
            // to a runtime helper that iterates the descriptor object's
            // own keys and reuses `js_object_define_property` per key.
            let rooted_operands: [&perry_hir::Expr; 2] = [target, descs];
            let (rooted_values, rooted_group) =
                crate::lower_call::lower_operand_list_rooted(ctx, &rooted_operands)?;
            let t = rooted_values[0].clone();
            let d = rooted_values[1].clone();
            let rooted_result = ctx.block().call(
                DOUBLE,
                "js_object_define_properties",
                &[(DOUBLE, &t), (DOUBLE, &d)],
            );
            rooted_group.release(ctx);
            Ok(rooted_result)
        }
        Expr::ObjectSetPrototypeOf(obj, proto) => {
            // chalk's foundation idiom (`Object.setPrototypeOf(closure,
            // ClassProto)`): perry doesn't track per-instance prototype
            // chains (class IDs are baked at allocation, the runtime walks
            // `parent_class_id` for INT32-tagged class refs and stops
            // there). The runtime helper registers the (obj, proto) pair
            // in a side-table so a later `Object.getPrototypeOf(obj)` can
            // observe the user's intent — even if Perry's downstream
            // dispatch ignores it. Returning the target matches the spec.
            //
            // Pre-fix this expression fell through to a generic
            // `(Object).setPrototypeOf(...)` PropertyGet → Call which
            // throws `TypeError: value is not a function` because
            // `Object` isn't a runtime object with method dispatch.
            // chalk's `import chalk from "chalk"` died at module init.
            let rooted_operands: [&perry_hir::Expr; 2] = [obj, proto];
            let (rooted_values, rooted_group) =
                crate::lower_call::lower_operand_list_rooted(ctx, &rooted_operands)?;
            let obj_v = rooted_values[0].clone();
            let proto_v = rooted_values[1].clone();
            let rooted_result = ctx.block().call(
                DOUBLE,
                "js_object_set_prototype_of",
                &[(DOUBLE, &obj_v), (DOUBLE, &proto_v)],
            );
            rooted_group.release(ctx);
            Ok(rooted_result)
        }
        Expr::MathExpm1(o) => {
            let v = lower_math_operand(ctx, o)?;
            Ok(ctx.block().call(DOUBLE, "js_math_expm1", &[(DOUBLE, &v)]))
        }
        Expr::MathExp(o) => {
            let v = lower_math_operand(ctx, o)?;
            // V8-exact exp (see `js_math_exp`), not `llvm.exp.f64`: that is the
            // platform libm, which differs from V8 in the last bit for some inputs.
            Ok(ctx.block().call(DOUBLE, "js_math_exp", &[(DOUBLE, &v)]))
        }
        Expr::DateSetUtcFullYear { date, args } => super::os_uri_dates::lower_date_setter(
            ctx,
            date,
            args,
            true,
            super::os_uri_dates::DATE_FIELD_FULL_YEAR,
        ),
        Expr::DateGetDate(d) => {
            let v = lower_expr(ctx, d)?;
            Ok(ctx
                .block()
                .call(DOUBLE, "js_date_get_date", &[(DOUBLE, &v)]))
        }
        Expr::DateGetDay(d) => {
            let v = lower_expr(ctx, d)?;
            Ok(ctx.block().call(DOUBLE, "js_date_get_day", &[(DOUBLE, &v)]))
        }
        Expr::DateGetUtcDate(d) => {
            let v = lower_expr(ctx, d)?;
            Ok(ctx
                .block()
                .call(DOUBLE, "js_date_get_utc_date", &[(DOUBLE, &v)]))
        }
        Expr::DateGetUtcFullYear(d) => {
            let v = lower_expr(ctx, d)?;
            Ok(ctx
                .block()
                .call(DOUBLE, "js_date_get_utc_full_year", &[(DOUBLE, &v)]))
        }
        Expr::DateGetUtcMonth(d) => {
            let v = lower_expr(ctx, d)?;
            Ok(ctx
                .block()
                .call(DOUBLE, "js_date_get_utc_month", &[(DOUBLE, &v)]))
        }
        Expr::DateGetHours(d) => {
            let v = lower_expr(ctx, d)?;
            Ok(ctx
                .block()
                .call(DOUBLE, "js_date_get_hours", &[(DOUBLE, &v)]))
        }
        Expr::DateGetMinutes(d) => {
            let v = lower_expr(ctx, d)?;
            Ok(ctx
                .block()
                .call(DOUBLE, "js_date_get_minutes", &[(DOUBLE, &v)]))
        }
        Expr::DateGetSeconds(d) => {
            let v = lower_expr(ctx, d)?;
            Ok(ctx
                .block()
                .call(DOUBLE, "js_date_get_seconds", &[(DOUBLE, &v)]))
        }
        Expr::DateGetMilliseconds(d) => {
            let v = lower_expr(ctx, d)?;
            Ok(ctx
                .block()
                .call(DOUBLE, "js_date_get_milliseconds", &[(DOUBLE, &v)]))
        }
        Expr::DateGetUtcHours(d) => {
            let v = lower_expr(ctx, d)?;
            Ok(ctx
                .block()
                .call(DOUBLE, "js_date_get_utc_hours", &[(DOUBLE, &v)]))
        }
        Expr::DateGetUtcMinutes(d) => {
            let v = lower_expr(ctx, d)?;
            Ok(ctx
                .block()
                .call(DOUBLE, "js_date_get_utc_minutes", &[(DOUBLE, &v)]))
        }
        Expr::DateGetUtcSeconds(d) => {
            let v = lower_expr(ctx, d)?;
            Ok(ctx
                .block()
                .call(DOUBLE, "js_date_get_utc_seconds", &[(DOUBLE, &v)]))
        }
        Expr::DateGetUtcMilliseconds(d) => {
            let v = lower_expr(ctx, d)?;
            Ok(ctx
                .block()
                .call(DOUBLE, "js_date_get_utc_milliseconds", &[(DOUBLE, &v)]))
        }
        Expr::Atob(inner) => {
            // atob(base64) — decode to a binary string. Runtime takes a
            // NaN-boxed string (f64) and returns a raw *const StringHeader
            // (i64), which we re-NaN-box with STRING_TAG.
            let v = lower_expr(ctx, inner)?;
            let blk = ctx.block();
            let handle = blk.call(I64, "js_atob", &[(DOUBLE, &v)]);
            Ok(crate::expr::nanbox_string_result(blk, &handle))
        }
        Expr::Btoa(inner) => {
            // btoa(string) — base64-encode a binary string. Same ABI as atob.
            let v = lower_expr(ctx, inner)?;
            let blk = ctx.block();
            let handle = blk.call(I64, "js_btoa", &[(DOUBLE, &v)]);
            Ok(crate::expr::nanbox_string_result(blk, &handle))
        }
        Expr::ArrayFlat { array } => {
            let arr_box = lower_expr(ctx, array)?;
            let blk = ctx.block();
            let arr_handle = unbox_cell_or_zero(blk, &arr_box);
            let result = blk.call(I64, "js_array_flat", &[(I64, &arr_handle)]);
            Ok(nanbox_pointer_inline(blk, &result))
        }
        Expr::ArrayFlatMap { array, callback } => {
            let rooted_operands: [&perry_hir::Expr; 2] = [array, callback];
            let (rooted_values, rooted_group) =
                crate::lower_call::lower_operand_list_rooted(ctx, &rooted_operands)?;
            let arr_box = rooted_values[0].clone();
            let cb_box = rooted_values[1].clone();
            let blk = ctx.block();
            let arr_handle = unbox_cell_or_zero(blk, &arr_box);
            // #4091: throw TypeError for a non-callable callback before iterating.
            let cb_handle = blk.call(I64, "js_validate_array_callback", &[(DOUBLE, &cb_box)]);
            let result = blk.call(
                I64,
                "js_array_flatMap",
                &[(I64, &arr_handle), (I64, &cb_handle)],
            );
            let rooted_result = nanbox_pointer_inline(blk, &result);
            rooted_group.release(ctx);
            Ok(rooted_result)
        }

        // -------- Math.sin/cos via LLVM intrinsics --------
        Expr::MathSin(o) => {
            let v = lower_math_operand(ctx, o)?;
            Ok(ctx.block().call(DOUBLE, "llvm.sin.f64", &[(DOUBLE, &v)]))
        }
        Expr::MathCos(o) => {
            let v = lower_math_operand(ctx, o)?;
            Ok(ctx.block().call(DOUBLE, "llvm.cos.f64", &[(DOUBLE, &v)]))
        }
        // Hyperbolic + extra trig via runtime (uses Rust's f64 methods).
        Expr::MathSinh(o) => {
            let v = lower_math_operand(ctx, o)?;
            Ok(ctx.block().call(DOUBLE, "js_math_sinh", &[(DOUBLE, &v)]))
        }
        Expr::MathCosh(o) => {
            let v = lower_math_operand(ctx, o)?;
            Ok(ctx.block().call(DOUBLE, "js_math_cosh", &[(DOUBLE, &v)]))
        }
        Expr::MathTanh(o) => {
            let v = lower_math_operand(ctx, o)?;
            Ok(ctx.block().call(DOUBLE, "js_math_tanh", &[(DOUBLE, &v)]))
        }
        Expr::MathTan(o) => {
            let v = lower_math_operand(ctx, o)?;
            Ok(ctx.block().call(DOUBLE, "js_math_tan", &[(DOUBLE, &v)]))
        }
        Expr::MathAsin(o) => {
            let v = lower_math_operand(ctx, o)?;
            Ok(ctx.block().call(DOUBLE, "js_math_asin", &[(DOUBLE, &v)]))
        }
        Expr::MathAcos(o) => {
            let v = lower_math_operand(ctx, o)?;
            Ok(ctx.block().call(DOUBLE, "js_math_acos", &[(DOUBLE, &v)]))
        }
        Expr::MathAtan(o) => {
            let v = lower_math_operand(ctx, o)?;
            Ok(ctx.block().call(DOUBLE, "js_math_atan", &[(DOUBLE, &v)]))
        }
        Expr::MathAtan2(y, x) => super::dispatch::with_math_operands(ctx, &[y, x], |ctx, v| {
            Ok(ctx
                .block()
                .call(DOUBLE, "js_math_atan2", &[(DOUBLE, &v[0]), (DOUBLE, &v[1])]))
        }),

        // -------- String.fromCharCode(code) --------
        Expr::StringFromCharCode(o) => {
            // #2788: pass the raw NaN-boxed value; the runtime applies ToUint16
            // so negative/out-of-range codes wrap modulo 65536. A prior fptosi
            // is UB on a NaN and dropped the wrap semantics.
            let v = lower_expr(ctx, o)?;
            let blk = ctx.block();
            let handle = blk.call(I64, "js_string_from_char_code", &[(DOUBLE, &v)]);
            Ok(crate::expr::nanbox_string_result(blk, &handle))
        }
        Expr::StringFromCharCodeSpread(o) => {
            let v = lower_expr(ctx, o)?;
            let blk = ctx.block();
            let handle = blk.call(I64, "js_string_from_char_code_array", &[(DOUBLE, &v)]);
            Ok(crate::expr::nanbox_string_result(blk, &handle))
        }
        Expr::ProcessStdin => {
            crate::lower_call::unborn_site::require_stdio_reach(ctx, "process.stdin")?;
            Ok(ctx.block().call(DOUBLE, "js_process_stdin", &[]))
        }
        Expr::ProcessStdout => {
            crate::lower_call::unborn_site::require_stdio_reach(ctx, "process.stdout")?;
            Ok(ctx.block().call(DOUBLE, "js_process_stdout", &[]))
        }
        Expr::ProcessStderr => {
            crate::lower_call::unborn_site::require_stdio_reach(ctx, "process.stderr")?;
            Ok(ctx.block().call(DOUBLE, "js_process_stderr", &[]))
        }
        Expr::MathAsinh(o) => {
            let v = lower_math_operand(ctx, o)?;
            Ok(ctx.block().call(DOUBLE, "js_math_asinh", &[(DOUBLE, &v)]))
        }
        Expr::MathAcosh(o) => {
            let v = lower_math_operand(ctx, o)?;
            Ok(ctx.block().call(DOUBLE, "js_math_acosh", &[(DOUBLE, &v)]))
        }
        Expr::MathAtanh(o) => {
            let v = lower_math_operand(ctx, o)?;
            Ok(ctx.block().call(DOUBLE, "js_math_atanh", &[(DOUBLE, &v)]))
        }
        Expr::DateSetUtcDate { date, args } => super::os_uri_dates::lower_date_setter(
            ctx,
            date,
            args,
            true,
            super::os_uri_dates::DATE_FIELD_DATE,
        ),
        Expr::DateSetUtcHours { date, args } => super::os_uri_dates::lower_date_setter(
            ctx,
            date,
            args,
            true,
            super::os_uri_dates::DATE_FIELD_HOURS,
        ),
        Expr::ProcessKill { pid, signal } => {
            let pid_d = lower_expr(ctx, pid)?;
            let sig_d = match signal {
                Some(s) => lower_expr(ctx, s)?,
                None => double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)),
            };
            let blk = ctx.block();
            Ok(blk.call(
                DOUBLE,
                "js_process_kill",
                &[(DOUBLE, &pid_d), (DOUBLE, &sig_d)],
            ))
        }
        // -------- Symbol() / Symbol.for / ObjectGetOwnPropertySymbols --------
        // Runtime functions in perry-runtime/src/symbol.rs take and return
        // NaN-boxed f64 values directly, so no unbox/box dance needed.
        Expr::SymbolNew(desc) => match desc {
            Some(d) => {
                let d_box = lower_expr(ctx, d)?;
                let blk = ctx.block();
                Ok(blk.call(DOUBLE, "js_symbol_new", &[(DOUBLE, &d_box)]))
            }
            None => {
                let blk = ctx.block();
                Ok(blk.call(DOUBLE, "js_symbol_new_empty", &[]))
            }
        },
        Expr::SymbolFor(key) => {
            let k_box = lower_expr(ctx, key)?;
            Ok(ctx
                .block()
                .call(DOUBLE, "js_symbol_for", &[(DOUBLE, &k_box)]))
        }
        Expr::WellKnownSymbol(name) => {
            let number = perry_abi::well_known_symbol_number(name)
                .ok_or_else(|| anyhow::anyhow!("unknown well-known symbol {name}"))?;
            Ok(ctx.block().call(
                DOUBLE,
                "js_well_known_symbol",
                &[(I32, &number.to_string())],
            ))
        }
        Expr::SymbolKeyFor(sym) => {
            let s_box = lower_expr(ctx, sym)?;
            Ok(ctx
                .block()
                .call(DOUBLE, "js_symbol_key_for", &[(DOUBLE, &s_box)]))
        }
        // RegExp.escape(str) — runtime returns a NaN-boxed string f64.
        Expr::RegExpEscape(arg) => {
            let a_box = lower_expr(ctx, arg)?;
            Ok(ctx
                .block()
                .call(DOUBLE, "js_regexp_escape", &[(DOUBLE, &a_box)]))
        }
        Expr::SymbolDescription(sym) => {
            let s_box = lower_expr(ctx, sym)?;
            Ok(ctx
                .block()
                .call(DOUBLE, "js_symbol_description", &[(DOUBLE, &s_box)]))
        }
        Expr::SymbolToString(sym) => {
            // Returns i64 string pointer (not NaN-boxed).
            let s_box = lower_expr(ctx, sym)?;
            let blk = ctx.block();
            let h = blk.call(I64, "js_symbol_to_string", &[(DOUBLE, &s_box)]);
            Ok(nanbox_string_inline(blk, &h))
        }
        Expr::ObjectGetOwnPropertySymbols(obj) => {
            // Runtime takes a NaN-boxed f64 (the runtime decl is `[DOUBLE]`),
            // returns a raw `*mut ArrayHeader` as i64. Pass the boxed value
            // directly — do NOT unbox to i64, that would put the raw pointer
            // in an integer register while the runtime expects it in a float
            // register.
            let o_box = lower_expr(ctx, obj)?;
            let blk = ctx.block();
            let arr = blk.call(
                I64,
                "js_object_get_own_property_symbols",
                &[(DOUBLE, &o_box)],
            );
            Ok(nanbox_pointer_inline(blk, &arr))
        }
        Expr::TextEncoderNew => {
            // Stateless UTF-8 encoder — return a non-null sentinel pointer.
            // NaN-box with POINTER_TAG so `typeof encoder === "object"` holds.
            let blk = ctx.block();
            let h = blk.call(I64, "js_text_encoder_new", &[]);
            Ok(nanbox_pointer_inline(blk, &h))
        }
        Expr::TextDecoderNew {
            label,
            fatal,
            ignore_bom,
        } => {
            // new TextDecoder(label?, { fatal?, ignoreBOM? }) — the runtime
            // validates the label, stores per-instance state, and returns a
            // small-int handle. NaN-box with POINTER_TAG so the handle reads
            // back through `decoder_handle_id` for decode/property access.
            let rooted_operands: [&perry_hir::Expr; 3] = [label, fatal, ignore_bom];
            let (rooted_values, rooted_group) =
                crate::lower_call::lower_operand_list_rooted(ctx, &rooted_operands)?;
            let label = rooted_values[0].clone();
            let fatal = rooted_values[1].clone();
            let ignore_bom = rooted_values[2].clone();
            let blk = ctx.block();
            let h = blk.call(
                I64,
                "js_text_decoder_new",
                &[(DOUBLE, &label), (DOUBLE, &fatal), (DOUBLE, &ignore_bom)],
            );
            let rooted_result = nanbox_pointer_inline(blk, &h);
            rooted_group.release(ctx);
            Ok(rooted_result)
        }
        Expr::TextEncoderEncode(o) => {
            // encoder.encode(str) — runtime returns an i64 pointer to an
            // ArrayHeader whose f64 elements hold the UTF-8 byte values
            // (see crates/perry-runtime/src/text.rs). NaN-box with
            // POINTER_TAG so `.length` / `[i]` inline paths can unbox it
            // as an array handle. The runtime also registers the result
            // pointer in BUFFER_REGISTRY so `instanceof Uint8Array` holds.
            let v = lower_expr(ctx, o)?;
            let blk = ctx.block();
            let arr_ptr = blk.call(I64, "js_text_encoder_encode_llvm", &[(DOUBLE, &v)]);
            Ok(nanbox_pointer_inline(blk, &arr_ptr))
        }
        Expr::TextEncoderEncodeInto { source, dest } => {
            let rooted_operands: [&perry_hir::Expr; 2] = [source, dest];
            let (rooted_values, rooted_group) =
                crate::lower_call::lower_operand_list_rooted(ctx, &rooted_operands)?;
            let source = rooted_values[0].clone();
            let dest = rooted_values[1].clone();
            let blk = ctx.block();
            let obj_ptr = blk.call(
                I64,
                "js_text_encoder_encode_into_llvm",
                &[(DOUBLE, &source), (DOUBLE, &dest)],
            );
            let rooted_result = nanbox_pointer_inline(blk, &obj_ptr);
            rooted_group.release(ctx);
            Ok(rooted_result)
        }
        Expr::TextDecoderDecode { decoder, input } => {
            // decoder.decode(bufOrArr) — runtime reads the decoder handle's
            // encoding/fatal state and decodes `input` (BufferHeader-backed
            // value from `encoder.encode(...)` or `new Uint8Array([...])`).
            // NaN-box the result with STRING_TAG.
            if let Some(text) = lower_decode_of_subarray(ctx, decoder, input)? {
                return Ok(text);
            }
            let rooted_operands: [&perry_hir::Expr; 2] = [decoder, input];
            let (rooted_values, rooted_group) =
                crate::lower_call::lower_operand_list_rooted(ctx, &rooted_operands)?;
            let dec = rooted_values[0].clone();
            let v = rooted_values[1].clone();
            let blk = ctx.block();
            let str_ptr = blk.call(
                I64,
                "js_text_decoder_decode_llvm",
                &[(DOUBLE, &dec), (DOUBLE, &v)],
            );
            let rooted_result = nanbox_string_inline(blk, &str_ptr);
            rooted_group.release(ctx);
            Ok(rooted_result)
        }
        Expr::TextDecoderEncoding(d) => {
            let dec = lower_expr(ctx, d)?;
            let blk = ctx.block();
            let str_ptr = blk.call(I64, "js_text_decoder_encoding", &[(DOUBLE, &dec)]);
            Ok(nanbox_string_inline(blk, &str_ptr))
        }
        Expr::TextDecoderFatal(d) => {
            let dec = lower_expr(ctx, d)?;
            let blk = ctx.block();
            // Runtime returns a NaN-boxed boolean (DOUBLE) directly.
            Ok(blk.call(DOUBLE, "js_text_decoder_fatal", &[(DOUBLE, &dec)]))
        }
        Expr::TextDecoderIgnoreBom(d) => {
            let dec = lower_expr(ctx, d)?;
            let blk = ctx.block();
            Ok(blk.call(DOUBLE, "js_text_decoder_ignore_bom", &[(DOUBLE, &dec)]))
        }
        Expr::OsArch => {
            let blk = ctx.block();
            let h = blk.call(I64, "js_os_arch", &[]);
            Ok(nanbox_string_inline(blk, &h))
        }
        Expr::OsType => {
            let blk = ctx.block();
            let h = blk.call(I64, "js_os_type", &[]);
            Ok(nanbox_string_inline(blk, &h))
        }
        Expr::OsPlatform => {
            let blk = ctx.block();
            let h = blk.call(I64, "js_os_platform", &[]);
            Ok(nanbox_string_inline(blk, &h))
        }
        Expr::OsRelease => {
            let blk = ctx.block();
            let h = blk.call(I64, "js_os_release", &[]);
            Ok(nanbox_string_inline(blk, &h))
        }
        Expr::OsHostname => {
            let blk = ctx.block();
            let h = blk.call(I64, "js_os_hostname", &[]);
            Ok(nanbox_string_inline(blk, &h))
        }
        Expr::OsHomedir => {
            let blk = ctx.block();
            let h = blk.call(I64, "js_os_homedir", &[]);
            Ok(nanbox_string_inline(blk, &h))
        }
        Expr::OsTmpdir => {
            let blk = ctx.block();
            let h = blk.call(I64, "js_os_tmpdir", &[]);
            Ok(nanbox_string_inline(blk, &h))
        }
        Expr::OsTotalmem => Ok(ctx.block().call(DOUBLE, "js_os_totalmem", &[])),
        Expr::OsFreemem => Ok(ctx.block().call(DOUBLE, "js_os_freemem", &[])),
        Expr::OsUptime => Ok(ctx.block().call(DOUBLE, "js_os_uptime", &[])),
        Expr::OsCpus => {
            let blk = ctx.block();
            let h = blk.call(I64, "js_os_cpus", &[]);
            Ok(nanbox_pointer_inline(blk, &h))
        }
        Expr::OsNetworkInterfaces => {
            let blk = ctx.block();
            let h = blk.call(I64, "js_os_network_interfaces", &[]);
            Ok(nanbox_pointer_inline(blk, &h))
        }
        Expr::OsUserInfo => {
            let blk = ctx.block();
            let h = blk.call(I64, "js_os_user_info", &[]);
            Ok(nanbox_pointer_inline(blk, &h))
        }
        Expr::OsUserInfoBuffer => {
            let blk = ctx.block();
            let h = blk.call(I64, "js_os_user_info_buffer", &[]);
            Ok(nanbox_pointer_inline(blk, &h))
        }
        Expr::OsDevNull => {
            let blk = ctx.block();
            let h = blk.call(I64, "js_os_dev_null", &[]);
            Ok(nanbox_string_inline(blk, &h))
        }
        Expr::OsAvailableParallelism => {
            Ok(ctx.block().call(DOUBLE, "js_os_available_parallelism", &[]))
        }
        Expr::OsEndianness => {
            let blk = ctx.block();
            let h = blk.call(I64, "js_os_endianness", &[]);
            Ok(nanbox_string_inline(blk, &h))
        }
        Expr::OsLoadavg => {
            let blk = ctx.block();
            let h = blk.call(I64, "js_os_loadavg", &[]);
            Ok(nanbox_pointer_inline(blk, &h))
        }
        Expr::OsMachine => {
            let blk = ctx.block();
            let h = blk.call(I64, "js_os_machine", &[]);
            Ok(nanbox_string_inline(blk, &h))
        }
        _ => unreachable!("expr/mod.rs dispatched a variant not handled by this submodule"),
    }
}

/// `decoder.decode(ta.subarray(begin, end))` for a receiver typed as a typed
/// array: one call that decodes the range, since only the decoder ever sees
/// the view. The runtime makes the view where it is not an ordinary one. The
/// order is that of the two calls: decoder, receiver, its nullish test,
/// arguments.
fn lower_decode_of_subarray(
    ctx: &mut FnCtx<'_>,
    decoder: &Expr,
    input: &Expr,
) -> Result<Option<String>> {
    let Expr::Call { callee, args, .. } = input else {
        return Ok(None);
    };
    let Expr::PropertyGet {
        object,
        property,
        byte_offset,
        ..
    } = callee.as_ref()
    else {
        return Ok(None);
    };
    if property != "subarray"
        || args.len() > 2
        || crate::verify_facts::enabled()
        || !crate::type_analysis::is_typed_array_expr(ctx, object)
    {
        return Ok(None);
    }
    let operands: Vec<&Expr> = std::iter::once(object.as_ref()).chain(args).collect();
    crate::rooting::with_rooted_group(ctx, 1, |ctx, group| {
        let decoder = lower_expr(ctx, decoder)?;
        let decoder = group.adopt_emitted(ctx, crate::rooting::Repr::Boxed, &decoder, true);
        crate::lower_call::member_call::with_receiver_tested(
            ctx,
            property,
            Some(*byte_offset),
            &operands,
            |ctx, vals| {
                let decoder = group.reread_emitted(ctx, decoder);
                let undefined =
                    crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
                let argc = (vals.len() - 1).to_string();
                let blk = ctx.block();
                let text = blk.call(
                    I64,
                    "js_text_decoder_decode_subarray",
                    &[
                        (DOUBLE, &decoder),
                        (DOUBLE, &vals[0]),
                        (DOUBLE, vals.get(1).unwrap_or(&undefined)),
                        (DOUBLE, vals.get(2).unwrap_or(&undefined)),
                        (I32, &argc),
                    ],
                );
                Ok(Some(nanbox_string_inline(blk, &text)))
            },
        )
    })
}
