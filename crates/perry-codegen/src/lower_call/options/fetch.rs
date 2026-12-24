//! Web Fetch API family lowering: Response / Headers / Request method
//! calls + property getters, plus axios / readable_stream.
//!
//! Extracted from `lower_call.rs` (#1099, part of #1097) — pure move,
//! no behavior change. Called before the generic
//! `lower_native_method_call` path so static factories
//! (`Response.json(v)`) also land here.

use anyhow::Result;
use perry_hir::Expr;

use crate::expr::{lower_expr, nanbox_pointer_inline, nanbox_string_inline, FnCtx};
use crate::nanbox::double_literal;
use crate::rooting::{with_rooted_group, Repr};
use crate::types::{DOUBLE, I64};

/// Dispatch for the Web Fetch API family: Response/Headers/Request
/// methods and property getters. Called before the generic
/// `lower_native_method_call` path so static factories
/// (`Response.json(v)`) also land here. Returns `Ok(None)` if the
/// (module, method) combination isn't handled.
///
/// Handle ABI note: Response/Headers/Request handles are plain numeric
/// doubles (ids into the runtime's registry), not NaN-boxed pointers.
/// Most runtime functions take the handle as f64; status/statusText/
/// ok/text/json take i64 and we convert via `fptosi`.
pub(in crate::lower_call) fn lower_fetch_native_method(
    ctx: &mut FnCtx<'_>,
    module: &str,
    method: &str,
    object: Option<&Expr>,
    args: &[Expr],
) -> Result<Option<String>> {
    if let Some((base, generic)) = object
        .and_then(|recv| super::fetch_user_value::userland_fallback(module, method, recv, args))
    {
        return super::fetch_user_value::lower_guarded(ctx, base, &generic, |ctx| {
            lower_fetch_native_method_unguarded(ctx, module, method, object, args)
        })
        .map(Some);
    }
    lower_fetch_native_method_unguarded(ctx, module, method, object, args)
}

fn lower_fetch_native_method_unguarded(
    ctx: &mut FnCtx<'_>,
    module: &str,
    method: &str,
    object: Option<&Expr>,
    args: &[Expr],
) -> Result<Option<String>> {
    // ── Response static factories (no receiver) ──
    if module == "fetch" && object.is_none() {
        match method {
            "static_json" => {
                // #11789 sweep: `data` is held across the whole `init`
                // evaluation (a callback, a header literal's allocation) and
                // is read back below it.
                let mut json_group = crate::rooting::open_rooted_group(1);
                let v_root = args
                    .first()
                    .map(|data| json_group.lower(ctx, data, args.len() >= 2))
                    .transpose()?;
                // #2638: honor the optional `init` arg
                // (`Response.json(data, { status, statusText, headers })`).
                // Mirror `new Response(body, init)` field extraction: pull
                // `status` (NaN-boxed f64), `statusText` (raw string ptr) and
                // `headers` (a Headers handle, built inline from an object
                // literal) and feed them to the widened runtime helper. Missing
                // fields keep their sentinels (status 200, no statusText, no
                // headers) so the default `Response.json(data)` is unchanged.
                let (status_val, status_text_ptr, headers_handle) = if args.len() >= 2 {
                    let (_, status, text, headers) =
                        lower_response_init(ctx, &args[1], |_| Ok(None))?;
                    (status, text, headers)
                } else {
                    ("200.0".to_string(), "0".to_string(), "0.0".to_string())
                };
                let v = match v_root {
                    Some(root) => json_group.reread(ctx, root)?,
                    None => double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)),
                };
                let handle = ctx.block().call(
                    DOUBLE,
                    "js_response_static_json",
                    &[
                        (DOUBLE, &v),
                        (DOUBLE, &status_val),
                        (I64, &status_text_ptr),
                        (DOUBLE, &headers_handle),
                    ],
                );
                json_group.release(ctx);
                return Ok(Some(handle));
            }
            "static_redirect" => {
                let url_ptr = if let Some(url_expr) = args.first() {
                    let url_value = lower_expr(ctx, url_expr)?;
                    ctx.block()
                        .call(I64, "js_jsvalue_to_string", &[(DOUBLE, &url_value)])
                } else {
                    "0".to_string()
                };
                let (arg_values, arg_group) =
                    crate::lower_call::lower_call_args_rooted(ctx, &args[..args.len().min(2)])?;
                let status = if args.len() >= 2 {
                    arg_values[1].clone()
                } else {
                    "302.0".to_string()
                };
                let handle = ctx.block().call(
                    DOUBLE,
                    "js_response_static_redirect",
                    &[(I64, &url_ptr), (DOUBLE, &status)],
                );
                let result = Some(handle);
                arg_group.release(ctx);
                return Ok(result);
            }
            "static_error" => {
                let handle = ctx.block().call(DOUBLE, "js_response_static_error", &[]);
                return Ok(Some(handle));
            }
            _ => {}
        }
    }

    // Web Streams static factories.
    if module == "readable_stream" && object.is_none() && method == "from" {
        let iterable = if !args.is_empty() {
            lower_expr(ctx, &args[0])?
        } else {
            double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
        };
        let handle = ctx.block().call(
            DOUBLE,
            "js_readable_stream_from_iterable",
            &[(DOUBLE, &iterable)],
        );
        return Ok(Some(handle));
    }

    // Everything below needs a receiver.
    let Some(recv) = object else {
        return Ok(None);
    };

    // ── Headers method dispatch ──
    // A Headers is an ordinary GC object: the receiver is lowered TOGETHER
    // with the arguments and rooted across them, and every operand reaches
    // the runtime boxed, so the string coercions (user `toString`) run there
    // with the receiver rooted.
    if module == "Headers" {
        let (runtime_fn, arity, returns_undefined) = match method {
            "set" => ("js_headers_set", 2, true),
            "append" => ("js_headers_append", 2, true),
            "get" => ("js_headers_get", 1, false),
            "has" => ("js_headers_has", 1, false),
            "delete" => ("js_headers_delete", 1, true),
            "forEach" => ("js_headers_for_each", 2, true),
            "getSetCookie" => ("js_headers_get_set_cookie", 0, false),
            // Iterators in header name order (WHATWG Fetch).
            "keys" => ("js_headers_keys", 0, false),
            "values" => ("js_headers_values", 0, false),
            "entries" => ("js_headers_entries", 0, false),
            _ => return Ok(None),
        };
        let lowered = &args[..args.len().min(arity)];
        let (h, values, group) = crate::lower_call::lower_operands_rooted(ctx, recv, lowered)?;
        let undefined = double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
        let mut operands = vec![h];
        operands.extend(values);
        while operands.len() < arity + 1 {
            operands.push(undefined.clone());
        }
        let call_args: Vec<(crate::types::LlvmType, &str)> =
            operands.iter().map(|v| (DOUBLE, v.as_str())).collect();
        let out = ctx.block().call(DOUBLE, runtime_fn, &call_args);
        group.release(ctx);
        return Ok(Some(if returns_undefined { undefined } else { out }));
    }

    // ── Request property getters ──
    if module == "Request" {
        // Evaluated by the arm that takes the method: `None` for any other
        // name must leave the receiver to the lowering that takes over.
        let receiver = |ctx: &mut FnCtx<'_>| -> Result<String> {
            let value = lower_expr(ctx, recv)?;
            Ok(ctx
                .block()
                .call(DOUBLE, "js_fetch_unwrap_handle", &[(DOUBLE, &value)]))
        };
        match method {
            "url" => {
                let h_handle = receiver(ctx)?;
                let str_ptr = ctx
                    .block()
                    .call(I64, "js_request_get_url", &[(DOUBLE, &h_handle)]);
                let blk = ctx.block();
                return Ok(Some(nanbox_string_inline(blk, &str_ptr)));
            }
            "method" => {
                let h_handle = receiver(ctx)?;
                let str_ptr =
                    ctx.block()
                        .call(I64, "js_request_get_method", &[(DOUBLE, &h_handle)]);
                let blk = ctx.block();
                return Ok(Some(nanbox_string_inline(blk, &str_ptr)));
            }
            "destination" => {
                let h_handle = receiver(ctx)?;
                let str_ptr =
                    ctx.block()
                        .call(I64, "js_request_get_destination", &[(DOUBLE, &h_handle)]);
                let blk = ctx.block();
                return Ok(Some(nanbox_string_inline(blk, &str_ptr)));
            }
            "referrer" => {
                let h_handle = receiver(ctx)?;
                let str_ptr =
                    ctx.block()
                        .call(I64, "js_request_get_referrer", &[(DOUBLE, &h_handle)]);
                let blk = ctx.block();
                return Ok(Some(nanbox_string_inline(blk, &str_ptr)));
            }
            "referrerPolicy" => {
                let h_handle = receiver(ctx)?;
                let str_ptr = ctx.block().call(
                    I64,
                    "js_request_get_referrer_policy",
                    &[(DOUBLE, &h_handle)],
                );
                let blk = ctx.block();
                return Ok(Some(nanbox_string_inline(blk, &str_ptr)));
            }
            "mode" => {
                let h_handle = receiver(ctx)?;
                let str_ptr = ctx
                    .block()
                    .call(I64, "js_request_get_mode", &[(DOUBLE, &h_handle)]);
                let blk = ctx.block();
                return Ok(Some(nanbox_string_inline(blk, &str_ptr)));
            }
            "credentials" => {
                let h_handle = receiver(ctx)?;
                let str_ptr =
                    ctx.block()
                        .call(I64, "js_request_get_credentials", &[(DOUBLE, &h_handle)]);
                let blk = ctx.block();
                return Ok(Some(nanbox_string_inline(blk, &str_ptr)));
            }
            "cache" => {
                let h_handle = receiver(ctx)?;
                let str_ptr = ctx
                    .block()
                    .call(I64, "js_request_get_cache", &[(DOUBLE, &h_handle)]);
                let blk = ctx.block();
                return Ok(Some(nanbox_string_inline(blk, &str_ptr)));
            }
            "redirect" => {
                let h_handle = receiver(ctx)?;
                let str_ptr =
                    ctx.block()
                        .call(I64, "js_request_get_redirect", &[(DOUBLE, &h_handle)]);
                let blk = ctx.block();
                return Ok(Some(nanbox_string_inline(blk, &str_ptr)));
            }
            "integrity" => {
                let h_handle = receiver(ctx)?;
                let str_ptr =
                    ctx.block()
                        .call(I64, "js_request_get_integrity", &[(DOUBLE, &h_handle)]);
                let blk = ctx.block();
                return Ok(Some(nanbox_string_inline(blk, &str_ptr)));
            }
            "keepalive" => {
                let h_handle = receiver(ctx)?;
                let out =
                    ctx.block()
                        .call(DOUBLE, "js_request_get_keepalive", &[(DOUBLE, &h_handle)]);
                return Ok(Some(out));
            }
            "duplex" => {
                let h_handle = receiver(ctx)?;
                let str_ptr =
                    ctx.block()
                        .call(I64, "js_request_get_duplex", &[(DOUBLE, &h_handle)]);
                let blk = ctx.block();
                return Ok(Some(nanbox_string_inline(blk, &str_ptr)));
            }
            "signal" => {
                let h_handle = receiver(ctx)?;
                let out = ctx
                    .block()
                    .call(DOUBLE, "js_request_get_signal", &[(DOUBLE, &h_handle)]);
                return Ok(Some(out));
            }
            "body" => {
                let h_handle = receiver(ctx)?;
                let val = ctx
                    .block()
                    .call(DOUBLE, "js_request_get_body", &[(DOUBLE, &h_handle)]);
                return Ok(Some(val));
            }
            "bodyUsed" => {
                let h_handle = receiver(ctx)?;
                let out = ctx
                    .block()
                    .call(DOUBLE, "js_request_body_used", &[(DOUBLE, &h_handle)]);
                return Ok(Some(out));
            }
            // #1649: `req.headers` returns a `Headers` object (NaN-boxed
            // handle), not the raw numeric request handle. Without this the
            // typed path fell through to `Ok(None)` → the receiver handle
            // surfaced as a number and `req.headers.get(...)` threw
            // "(number).get is not a function", crashing every Hono adapter.
            "headers" => {
                let h_handle = receiver(ctx)?;
                let out =
                    ctx.block()
                        .call(DOUBLE, "js_request_get_headers", &[(DOUBLE, &h_handle)]);
                return Ok(Some(out));
            }
            // #1688: body-consuming methods. `js_request_get_body` already
            // stores the body string; mirror the Response `.text()`/`.json()`/
            // `.arrayBuffer()` path (each returns a Promise pointer NaN-boxed
            // as POINTER_TAG).
            "text" => {
                let h_handle = receiver(ctx)?;
                let blk = ctx.block();
                let promise = blk.call(I64, "js_request_text", &[(DOUBLE, &h_handle)]);
                return Ok(Some(nanbox_pointer_inline(blk, &promise)));
            }
            "json" => {
                let h_handle = receiver(ctx)?;
                let blk = ctx.block();
                let promise = blk.call(I64, "js_request_json", &[(DOUBLE, &h_handle)]);
                return Ok(Some(nanbox_pointer_inline(blk, &promise)));
            }
            "arrayBuffer" => {
                let h_handle = receiver(ctx)?;
                let blk = ctx.block();
                let promise = blk.call(I64, "js_request_array_buffer", &[(DOUBLE, &h_handle)]);
                return Ok(Some(nanbox_pointer_inline(blk, &promise)));
            }
            "blob" => {
                let h_handle = receiver(ctx)?;
                let blk = ctx.block();
                let promise = blk.call(I64, "js_request_blob", &[(DOUBLE, &h_handle)]);
                return Ok(Some(nanbox_pointer_inline(blk, &promise)));
            }
            "bytes" => {
                let h_handle = receiver(ctx)?;
                let blk = ctx.block();
                let promise = blk.call(I64, "js_request_bytes", &[(DOUBLE, &h_handle)]);
                return Ok(Some(nanbox_pointer_inline(blk, &promise)));
            }
            "formData" => {
                let h_handle = receiver(ctx)?;
                let blk = ctx.block();
                let promise = blk.call(I64, "js_request_form_data", &[(DOUBLE, &h_handle)]);
                return Ok(Some(nanbox_pointer_inline(blk, &promise)));
            }
            "clone" => {
                let h_handle = receiver(ctx)?;
                let out = ctx
                    .block()
                    .call(DOUBLE, "js_request_clone", &[(DOUBLE, &h_handle)]);
                return Ok(Some(out));
            }
            _ => return Ok(None),
        }
    }

    // ── Response methods / property getters ──
    if module == "fetch" {
        // Lower the receiver once. It's a NaN-boxed POINTER_TAG handle (Phase 1
        // of the handle-NaN-boxing unification, refs #421) — accessors unbox
        // via `handle_id` on entry, so codegen passes recv_handle through as
        // DOUBLE without any fptosi/bitcast conversion. May also be a chained
        // result from `.headers` / `.clone()` — those cases are recognised at
        // the Call callsite in lower_call.
        // Evaluated by the arm that takes the method: `None` for any other
        // name must leave the receiver to the lowering that takes over.
        let receiver = |ctx: &mut FnCtx<'_>| -> Result<(String, String)> {
            let value = lower_expr(ctx, recv)?;
            let handle = ctx
                .block()
                .call(DOUBLE, "js_fetch_unwrap_handle", &[(DOUBLE, &value)]);
            Ok((value, handle))
        };
        match method {
            "text" => {
                let (_, recv_handle) = receiver(ctx)?;
                let blk = ctx.block();
                let promise = blk.call(I64, "js_fetch_response_text", &[(DOUBLE, &recv_handle)]);
                return Ok(Some(nanbox_pointer_inline(blk, &promise)));
            }
            "json" => {
                let (_, recv_handle) = receiver(ctx)?;
                let blk = ctx.block();
                let promise = blk.call(I64, "js_fetch_response_json", &[(DOUBLE, &recv_handle)]);
                return Ok(Some(nanbox_pointer_inline(blk, &promise)));
            }
            "status" => {
                let (_, recv_handle) = receiver(ctx)?;
                let blk = ctx.block();
                let status = blk.call(
                    DOUBLE,
                    "js_fetch_response_status",
                    &[(DOUBLE, &recv_handle)],
                );
                return Ok(Some(status));
            }
            "statusText" => {
                let (_, recv_handle) = receiver(ctx)?;
                let blk = ctx.block();
                let str_ptr = blk.call(
                    I64,
                    "js_fetch_response_status_text",
                    &[(DOUBLE, &recv_handle)],
                );
                return Ok(Some(nanbox_string_inline(blk, &str_ptr)));
            }
            "ok" => {
                let (_, recv_handle) = receiver(ctx)?;
                // js_fetch_response_ok returns 1.0 or 0.0 as f64. Map to
                // TAG_TRUE/TAG_FALSE so console.log prints "true"/"false".
                let blk = ctx.block();
                let raw = blk.call(DOUBLE, "js_fetch_response_ok", &[(DOUBLE, &recv_handle)]);
                let cmp = blk.fcmp("une", &raw, "0.0");
                let tagged = blk.select(
                    crate::types::I1,
                    &cmp,
                    I64,
                    crate::nanbox::TAG_TRUE_I64,
                    crate::nanbox::TAG_FALSE_I64,
                );
                return Ok(Some(blk.bitcast_i64_to_double(&tagged)));
            }
            "type" => {
                let (_, recv_handle) = receiver(ctx)?;
                let blk = ctx.block();
                let str_ptr = blk.call(I64, "js_fetch_response_type", &[(DOUBLE, &recv_handle)]);
                return Ok(Some(nanbox_string_inline(blk, &str_ptr)));
            }
            "url" => {
                let (_, recv_handle) = receiver(ctx)?;
                let blk = ctx.block();
                let str_ptr = blk.call(I64, "js_fetch_response_url", &[(DOUBLE, &recv_handle)]);
                return Ok(Some(nanbox_string_inline(blk, &str_ptr)));
            }
            "redirected" => {
                let (_, recv_handle) = receiver(ctx)?;
                let out = ctx.block().call(
                    DOUBLE,
                    "js_fetch_response_redirected",
                    &[(DOUBLE, &recv_handle)],
                );
                return Ok(Some(out));
            }
            "bodyUsed" => {
                let (_, recv_handle) = receiver(ctx)?;
                let out =
                    ctx.block()
                        .call(DOUBLE, "js_response_body_used", &[(DOUBLE, &recv_handle)]);
                return Ok(Some(out));
            }
            "headers" => {
                let (_, recv_handle) = receiver(ctx)?;
                let out =
                    ctx.block()
                        .call(DOUBLE, "js_response_get_headers", &[(DOUBLE, &recv_handle)]);
                return Ok(Some(out));
            }
            "clone" => {
                let (_, recv_handle) = receiver(ctx)?;
                let out = ctx
                    .block()
                    .call(DOUBLE, "js_response_clone", &[(DOUBLE, &recv_handle)]);
                return Ok(Some(out));
            }
            "textStream" => {
                let (recv_value, recv_handle) = receiver(ctx)?;
                // `textStream` takes no arguments, but their side effects still
                // run, with the receiver rooted across them.
                let out = with_rooted_group(ctx, 1, |ctx, roots| {
                    let receiver = roots.adopt(ctx, recv, &recv_value, !args.is_empty());
                    for arg in args {
                        lower_expr(ctx, arg)?;
                    }
                    let receiver = roots.reread(ctx, receiver)?;
                    let handle =
                        ctx.block()
                            .call(DOUBLE, "js_fetch_unwrap_handle", &[(DOUBLE, &receiver)]);
                    Ok(ctx
                        .block()
                        .call(DOUBLE, "js_response_text_stream", &[(DOUBLE, &handle)]))
                })?;
                return Ok(Some(out));
            }
            "arrayBuffer" => {
                let (_, recv_handle) = receiver(ctx)?;
                let blk = ctx.block();
                let promise = blk.call(I64, "js_response_array_buffer", &[(DOUBLE, &recv_handle)]);
                return Ok(Some(nanbox_pointer_inline(blk, &promise)));
            }
            "blob" => {
                let (_, recv_handle) = receiver(ctx)?;
                let blk = ctx.block();
                let promise = blk.call(I64, "js_response_blob", &[(DOUBLE, &recv_handle)]);
                return Ok(Some(nanbox_pointer_inline(blk, &promise)));
            }
            "bytes" => {
                let (_, recv_handle) = receiver(ctx)?;
                let blk = ctx.block();
                let promise = blk.call(I64, "js_response_bytes", &[(DOUBLE, &recv_handle)]);
                return Ok(Some(nanbox_pointer_inline(blk, &promise)));
            }
            "formData" => {
                let (_, recv_handle) = receiver(ctx)?;
                let blk = ctx.block();
                let promise = blk.call(I64, "js_response_form_data", &[(DOUBLE, &recv_handle)]);
                return Ok(Some(nanbox_pointer_inline(blk, &promise)));
            }
            // Issue #237: response.body — returns ReadableStream over the
            // buffered body bytes. Property access lowers as a zero-arg
            // method call here, same as response.headers above.
            "body" => {
                let (_, recv_handle) = receiver(ctx)?;
                let h = ctx
                    .block()
                    .call(DOUBLE, "js_response_body", &[(DOUBLE, &recv_handle)]);
                return Ok(Some(h));
            }
            _ => return Ok(None),
        }
    }

    if module == "FormData" {
        // Evaluated by the arm that takes the method: `None` for any other
        // name must leave the receiver to the lowering that takes over.
        let receiver = |ctx: &mut FnCtx<'_>| lower_expr(ctx, recv);
        match method {
            "append" | "set" => {
                let handle = receiver(ctx)?;
                let (arg_values, arg_group) =
                    crate::lower_call::lower_call_args_rooted(ctx, &args[..args.len().min(3)])?;
                let name = if !args.is_empty() {
                    arg_values[0].clone()
                } else {
                    double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
                };
                let value = if args.len() >= 2 {
                    arg_values[1].clone()
                } else {
                    double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
                };
                let filename = if args.len() >= 3 {
                    arg_values[2].clone()
                } else {
                    double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
                };
                let runtime_fn = if method == "append" {
                    "js_form_data_append"
                } else {
                    "js_form_data_set"
                };
                ctx.block().call(
                    DOUBLE,
                    runtime_fn,
                    &[
                        (DOUBLE, &handle),
                        (DOUBLE, &name),
                        (DOUBLE, &value),
                        (DOUBLE, &filename),
                    ],
                );
                let result = Some(double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)));
                arg_group.release(ctx);
                return Ok(result);
            }
            "delete" | "get" | "has" | "getAll" => {
                let handle = receiver(ctx)?;
                // The name reaches the runtime boxed: its ToString (a
                // `toString()` of an object is program code) runs there.
                let name = if args.is_empty() {
                    double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
                } else {
                    lower_expr(ctx, &args[0])?
                };
                let runtime_fn = match method {
                    "delete" => "js_form_data_delete",
                    "get" => "js_form_data_get",
                    "has" => "js_form_data_has",
                    _ => "js_form_data_get_all",
                };
                let value =
                    ctx.block()
                        .call(DOUBLE, runtime_fn, &[(DOUBLE, &handle), (DOUBLE, &name)]);
                return Ok(Some(value));
            }
            "entries" => {
                let handle = receiver(ctx)?;
                let arr = ctx
                    .block()
                    .call(DOUBLE, "js_form_data_entries", &[(DOUBLE, &handle)]);
                return Ok(Some(arr));
            }
            "keys" => {
                let handle = receiver(ctx)?;
                let arr = ctx
                    .block()
                    .call(DOUBLE, "js_form_data_keys", &[(DOUBLE, &handle)]);
                return Ok(Some(arr));
            }
            "values" => {
                let handle = receiver(ctx)?;
                let arr = ctx
                    .block()
                    .call(DOUBLE, "js_form_data_values", &[(DOUBLE, &handle)]);
                return Ok(Some(arr));
            }
            "forEach" => {
                let handle = receiver(ctx)?;
                // `form.forEach(callback, thisArg)`: the runtime calls the
                // callback with `thisArg` as `this`; a missing callback throws.
                let (arg_values, arg_group) =
                    crate::lower_call::lower_call_args_rooted(ctx, &args[..args.len().min(2)])?;
                let undefined = double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
                let callback = arg_values
                    .first()
                    .cloned()
                    .unwrap_or_else(|| undefined.clone());
                let this_arg = arg_values
                    .get(1)
                    .cloned()
                    .unwrap_or_else(|| undefined.clone());
                ctx.block().call(
                    DOUBLE,
                    "js_form_data_for_each",
                    &[(DOUBLE, &handle), (DOUBLE, &callback), (DOUBLE, &this_arg)],
                );
                arg_group.release(ctx);
                return Ok(Some(undefined));
            }
            _ => return Ok(None),
        }
    }

    // ─────────────────────────────────────────────────────────────────
    // Web Streams API (issue #237)
    // The writable-side receivers are numeric registry-id handles carried
    // as f64, mirroring the Blob/Response handle ABI; readable streams and
    // their readers are GC objects (streams P2a). Locals are tagged
    // (module, class_name) by `register_native_instance` in
    // `destructuring.rs`.
    // ─────────────────────────────────────────────────────────────────

    if module == "readable_stream" {
        // Streams P2a: a ReadableStream is a GC object, so the receiver is
        // rooted across the arguments the method lowers after it (an
        // `options()` call that collects moves it), and each argument across
        // the ones after it. Read back below the last argument.
        let lowered = match method {
            "getReader" | "cancel" => args.len().min(1),
            "pipeTo" | "pipeThrough" => args.len().min(2),
            "tee" | "locked" => 0,
            // Before the receiver is emitted: the lowering that takes over
            // evaluates it.
            _ => return Ok(None),
        };
        let (recv_handle_raw, arg_values, arg_group) =
            crate::lower_call::lower_operands_rooted(ctx, recv, &args[..lowered])?;
        // Issue #562: subclass instances stash the handle id under
        // `__perry_stream_handle__`; bare numeric handles pass through
        // unchanged. Cheap (one runtime call) and applied uniformly so
        // the FFIs below see a clean registry id either way.
        let recv_handle = ctx.block().call(
            DOUBLE,
            "js_stream_unwrap_handle",
            &[(DOUBLE, &recv_handle_raw)],
        );
        let undefined = || double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
        let arg = |i: usize| arg_values.get(i).cloned().unwrap_or_else(undefined);
        let result = match method {
            "getReader" => {
                let options = arg(0);
                Some(ctx.block().call(
                    DOUBLE,
                    "js_readable_stream_get_reader_with_options",
                    &[(DOUBLE, &recv_handle), (DOUBLE, &options)],
                ))
            }
            "cancel" => {
                let reason = arg(0);
                let blk = ctx.block();
                let promise = blk.call(
                    I64,
                    "js_readable_stream_cancel",
                    &[(DOUBLE, &recv_handle), (DOUBLE, &reason)],
                );
                Some(nanbox_pointer_inline(blk, &promise))
            }
            "tee" => Some(ctx.block().call(
                DOUBLE,
                "js_readable_stream_tee",
                &[(DOUBLE, &recv_handle)],
            )),
            "pipeTo" => {
                let dest_raw = arg(0);
                let options = arg(1);
                // Issue #562: `dest` may be a subclass instance — unwrap.
                let dest =
                    ctx.block()
                        .call(DOUBLE, "js_stream_unwrap_handle", &[(DOUBLE, &dest_raw)]);
                let blk = ctx.block();
                let promise = blk.call(
                    I64,
                    "js_readable_stream_pipe_to",
                    &[(DOUBLE, &recv_handle), (DOUBLE, &dest), (DOUBLE, &options)],
                );
                Some(nanbox_pointer_inline(blk, &promise))
            }
            "pipeThrough" => {
                // Preserve the original numeric sequence for a write-stable
                // native TransformStream and no options. This proof comes from
                // its initializer's runtime contract, never a TS annotation.
                let numeric_transform = args.len() == 1
                    && !ctx.classes.contains_key("TransformStream")
                    && !(ctx.import_function_prefixes.contains_key("TransformStream")
                        && !ctx
                            .import_function_v8_specifiers
                            .contains_key("TransformStream"))
                    && matches!(
                        crate::type_analysis::proven_type_from_init(ctx, &args[0]),
                        Some(perry_hir::types::Type::Named(name)) if name == "TransformStream"
                    );
                if numeric_transform {
                    let transform = ctx.block().call(
                        DOUBLE,
                        "js_stream_unwrap_handle",
                        &[(DOUBLE, &arg_values[0])],
                    );
                    let writable = ctx.block().call(
                        DOUBLE,
                        "js_transform_stream_writable",
                        &[(DOUBLE, &transform)],
                    );
                    let readable = ctx.block().call(
                        DOUBLE,
                        "js_transform_stream_readable",
                        &[(DOUBLE, &transform)],
                    );
                    let options = undefined();
                    let _ = ctx.block().call(
                        DOUBLE,
                        "js_readable_stream_pipe_through_validate",
                        &[
                            (DOUBLE, &recv_handle),
                            (DOUBLE, &writable),
                            (DOUBLE, &readable),
                            (DOUBLE, &options),
                        ],
                    );
                    let pipe = ctx.block().call(
                        I64,
                        "js_readable_stream_pipe_to",
                        &[
                            (DOUBLE, &recv_handle),
                            (DOUBLE, &writable),
                            (DOUBLE, &options),
                        ],
                    );
                    ctx.block()
                        .call_void("js_promise_mark_internally_handled", &[(I64, &pipe)]);
                    Some(readable)
                } else {
                    // Both arguments are evaluated before the pair getters;
                    // the runtime owns the roots across those getters.
                    let transform = arg(0);
                    let options = arg(1);
                    Some(ctx.block().call(
                        DOUBLE,
                        "js_readable_stream_pipe_through_pair",
                        &[
                            (DOUBLE, &recv_handle),
                            (DOUBLE, &transform),
                            (DOUBLE, &options),
                        ],
                    ))
                }
            }
            "locked" => Some(ctx.block().call(
                DOUBLE,
                "js_readable_stream_locked",
                &[(DOUBLE, &recv_handle)],
            )),
            _ => None,
        };
        arg_group.release(ctx);
        return Ok(result);
    }

    if module == "readable_stream_reader" {
        // Streams P2a: a reader is a GC object; rooted across the argument
        // `read(view)` / `cancel(reason)` lowers after it.
        let lowered = match method {
            "read" | "cancel" => args.len().min(1),
            "releaseLock" | "closed" => 0,
            // Before the receiver is emitted: the lowering that takes over
            // evaluates it.
            _ => return Ok(None),
        };
        let (recv_handle, arg_values, arg_group) =
            crate::lower_call::lower_operands_rooted(ctx, recv, &args[..lowered])?;
        let result = match method {
            // #4915: `read(view)` is the BYOB form — the runtime fills the
            // caller-supplied view (default readers ignore the argument).
            "read" if !arg_values.is_empty() => {
                let view = arg_values[0].clone();
                let blk = ctx.block();
                let promise = blk.call(
                    I64,
                    "js_reader_read_with_view",
                    &[(DOUBLE, &recv_handle), (DOUBLE, &view)],
                );
                Some(nanbox_pointer_inline(blk, &promise))
            }
            "read" => {
                let blk = ctx.block();
                let promise = blk.call(I64, "js_reader_read", &[(DOUBLE, &recv_handle)]);
                Some(nanbox_pointer_inline(blk, &promise))
            }
            "releaseLock" => Some(ctx.block().call(
                DOUBLE,
                "js_reader_release_lock",
                &[(DOUBLE, &recv_handle)],
            )),
            "cancel" => {
                let reason = arg_values.first().cloned().unwrap_or_else(|| {
                    double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
                });
                let blk = ctx.block();
                let promise = blk.call(
                    I64,
                    "js_reader_cancel",
                    &[(DOUBLE, &recv_handle), (DOUBLE, &reason)],
                );
                Some(nanbox_pointer_inline(blk, &promise))
            }
            "closed" => {
                let blk = ctx.block();
                let promise = blk.call(I64, "js_reader_closed", &[(DOUBLE, &recv_handle)]);
                Some(nanbox_pointer_inline(blk, &promise))
            }
            _ => None,
        };
        arg_group.release(ctx);
        return Ok(result);
    }

    if module == "writable_stream" {
        // Evaluated by the arm that takes the method: `None` for any other
        // name must leave the receiver to the lowering that takes over.
        let receiver = |ctx: &mut FnCtx<'_>| -> Result<String> {
            let value = lower_expr(ctx, recv)?;
            Ok(ctx
                .block()
                .call(DOUBLE, "js_stream_unwrap_handle", &[(DOUBLE, &value)]))
        };
        match method {
            "getWriter" => {
                let recv_handle = receiver(ctx)?;
                let h = ctx.block().call(
                    DOUBLE,
                    "js_writable_stream_get_writer",
                    &[(DOUBLE, &recv_handle)],
                );
                return Ok(Some(h));
            }
            "abort" => {
                let recv_handle = receiver(ctx)?;
                let reason = if !args.is_empty() {
                    lower_expr(ctx, &args[0])?
                } else {
                    double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
                };
                let blk = ctx.block();
                let promise = blk.call(
                    I64,
                    "js_writable_stream_abort",
                    &[(DOUBLE, &recv_handle), (DOUBLE, &reason)],
                );
                return Ok(Some(nanbox_pointer_inline(blk, &promise)));
            }
            "close" => {
                let recv_handle = receiver(ctx)?;
                let blk = ctx.block();
                let promise = blk.call(I64, "js_writable_stream_close", &[(DOUBLE, &recv_handle)]);
                return Ok(Some(nanbox_pointer_inline(blk, &promise)));
            }
            "locked" => {
                let recv_handle = receiver(ctx)?;
                let v = ctx.block().call(
                    DOUBLE,
                    "js_writable_stream_locked",
                    &[(DOUBLE, &recv_handle)],
                );
                return Ok(Some(v));
            }
            _ => return Ok(None),
        }
    }

    if module == "writable_stream_writer" {
        // Evaluated by the arm that takes the method: `None` for any other
        // name must leave the receiver to the lowering that takes over.
        let receiver = |ctx: &mut FnCtx<'_>| lower_expr(ctx, recv);
        match method {
            "write" => {
                let recv_handle = receiver(ctx)?;
                let chunk = if !args.is_empty() {
                    lower_expr(ctx, &args[0])?
                } else {
                    double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
                };
                let blk = ctx.block();
                let promise = blk.call(
                    I64,
                    "js_writer_write",
                    &[(DOUBLE, &recv_handle), (DOUBLE, &chunk)],
                );
                return Ok(Some(nanbox_pointer_inline(blk, &promise)));
            }
            "close" => {
                let recv_handle = receiver(ctx)?;
                let blk = ctx.block();
                let promise = blk.call(I64, "js_writer_close", &[(DOUBLE, &recv_handle)]);
                return Ok(Some(nanbox_pointer_inline(blk, &promise)));
            }
            "abort" => {
                let recv_handle = receiver(ctx)?;
                let reason = if !args.is_empty() {
                    lower_expr(ctx, &args[0])?
                } else {
                    double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
                };
                let blk = ctx.block();
                let promise = blk.call(
                    I64,
                    "js_writer_abort",
                    &[(DOUBLE, &recv_handle), (DOUBLE, &reason)],
                );
                return Ok(Some(nanbox_pointer_inline(blk, &promise)));
            }
            "releaseLock" => {
                let recv_handle = receiver(ctx)?;
                let v =
                    ctx.block()
                        .call(DOUBLE, "js_writer_release_lock", &[(DOUBLE, &recv_handle)]);
                return Ok(Some(v));
            }
            "closed" => {
                let recv_handle = receiver(ctx)?;
                let blk = ctx.block();
                let promise = blk.call(I64, "js_writer_closed", &[(DOUBLE, &recv_handle)]);
                return Ok(Some(nanbox_pointer_inline(blk, &promise)));
            }
            "ready" => {
                let recv_handle = receiver(ctx)?;
                let blk = ctx.block();
                let promise = blk.call(I64, "js_writer_ready", &[(DOUBLE, &recv_handle)]);
                return Ok(Some(nanbox_pointer_inline(blk, &promise)));
            }
            "desiredSize" => {
                let recv_handle = receiver(ctx)?;
                let v =
                    ctx.block()
                        .call(DOUBLE, "js_writer_desired_size", &[(DOUBLE, &recv_handle)]);
                return Ok(Some(v));
            }
            _ => return Ok(None),
        }
    }

    if module == "transform_stream" {
        // Evaluated by the arm that takes the method: `None` for any other
        // name must leave the receiver to the lowering that takes over.
        let receiver = |ctx: &mut FnCtx<'_>| -> Result<String> {
            let value = lower_expr(ctx, recv)?;
            Ok(ctx
                .block()
                .call(DOUBLE, "js_stream_unwrap_handle", &[(DOUBLE, &value)]))
        };
        match method {
            "readable" => {
                let recv_handle = receiver(ctx)?;
                let v = ctx.block().call(
                    DOUBLE,
                    "js_transform_stream_readable",
                    &[(DOUBLE, &recv_handle)],
                );
                return Ok(Some(v));
            }
            "writable" => {
                let recv_handle = receiver(ctx)?;
                let v = ctx.block().call(
                    DOUBLE,
                    "js_transform_stream_writable",
                    &[(DOUBLE, &recv_handle)],
                );
                return Ok(Some(v));
            }
            _ => return Ok(None),
        }
    }

    Ok(None)
}

/// Lower a `Response` init (`{ status?, statusText?, headers? }`, or any
/// runtime value standing for one) to the three values `js_response_new` /
/// `js_response_static_json` take: the NaN-boxed status, the RAW `statusText`
/// string pointer, and the headers value.
///
/// Shared by `Response.json(data, init)` and `new Response(body, init)`.
/// Every field value is rooted across the steps after it (a field expression,
/// a getter and the `toString` of the body or of `statusText` are arbitrary
/// user code); the results are re-read below the last one, so nothing collects
/// between them and the call that consumes them.
///
/// `convert_body` emits the conversion of the body, which node runs after the
/// init expression is evaluated and before the init is read; its boxed result
/// comes back first.
pub(in crate::lower_call) fn lower_response_init<'f>(
    ctx: &mut FnCtx<'f>,
    init: &Expr,
    convert_body: impl FnOnce(&mut FnCtx<'f>) -> Result<Option<String>>,
) -> Result<(Option<String>, String, String, String)> {
    with_rooted_group(ctx, 0, |ctx, group| {
        let (mut status, mut status_text, mut headers) = (None, None, None);
        let body;
        if let Some(props) = super::extract_options_fields(ctx, init) {
            for (k, vexpr) in &props {
                // An inline `headers` object builds the Headers directly.
                let header_fields = (k == "headers")
                    .then(|| super::extract_options_fields(ctx, vexpr))
                    .flatten();
                let value = match header_fields {
                    Some(fields) => super::build_headers_from_object(ctx, &fields)?,
                    None => lower_expr(ctx, vexpr)?,
                };
                let field = match k.as_str() {
                    "status" => &mut status,
                    "statusText" => &mut status_text,
                    "headers" => &mut headers,
                    _ => continue,
                };
                let on_heap = !matches!(vexpr, Expr::Integer(_) | Expr::Number(_));
                *field = Some(group.adopt_emitted(ctx, Repr::Boxed, &value, on_heap));
            }
            body = convert_body(ctx)?.map(|b| group.adopt_emitted(ctx, Repr::Boxed, &b, true));
        } else {
            let opts = lower_expr(ctx, init)?;
            let opts = group.adopt_emitted(ctx, Repr::Boxed, &opts, true);
            body = convert_body(ctx)?.map(|b| group.adopt_emitted(ctx, Repr::Boxed, &b, true));
            for (key, field) in [
                ("status", &mut status),
                ("statusText", &mut status_text),
                ("headers", &mut headers),
            ] {
                let opts = group.reread_emitted(ctx, opts);
                let key_idx = ctx.strings.intern(key);
                let key_global = format!("@{}", ctx.strings.entry(key_idx).handle_global);
                let blk = ctx.block();
                let key_box = blk.load(DOUBLE, &key_global);
                let key_bits = blk.bitcast_double_to_i64(&key_box);
                let key_raw = blk.and(I64, &key_bits, crate::nanbox::POINTER_MASK_I64);
                // `init` need not be an object (`Response.json(x, 3.14)`): the
                // boxed helper validates the receiver and answers `undefined`.
                let value = blk.call(
                    DOUBLE,
                    "js_object_get_field_by_name_boxed",
                    &[(DOUBLE, &opts), (I64, &key_raw)],
                );
                *field = Some(group.adopt_emitted(ctx, Repr::Boxed, &value, true));
            }
        }
        let status_text = match status_text {
            Some(text) => {
                // ToString, whose `undefined` is the default "".
                let text = group.reread_emitted(ctx, text);
                let text = ctx
                    .block()
                    .call(DOUBLE, "js_blob_options_type", &[(DOUBLE, &text)]);
                super::raw_string_ptr_of(ctx, &text)
            }
            None => "0".to_string(),
        };
        let status = status.map(|v| group.reread_emitted(ctx, v));
        let headers = headers.map(|v| group.reread_emitted(ctx, v));
        Ok((
            body.map(|v| group.reread_emitted(ctx, v)),
            status.unwrap_or_else(|| "200.0".to_string()),
            status_text,
            headers.unwrap_or_else(|| "0.0".to_string()),
        ))
    })
}
