//! Native-method-call dispatcher: `lower_native_method_call`.
//!
//! The dispatcher routes `obj.method(args)` calls against native modules (mysql2, pg, redis,
//! mongo, ws, fastify, fetch, perry/ui, perry/system, perry/i18n,
//! perry/plugin, AbortController, …) to their runtime FFI symbols. It
//! also handles a handful of receiver-less perry/ui forms (`Text(...)`,
//! `Button(...)`).
//!
//! 14 helper cross-references reach back into the parent module via
//! `super::` (perry_*_table_lookup family, native_module_lookup,
//! lower_perry_ui_table_call, lower_fetch_native_method,
//! lower_abort_controller_call, lower_notification_schedule, …).
//!
//! Split into siblings:
//! - `box_style.rs` — `apply_box_style` + `emit_dim_setter` (perry/tui
//!   `Box(...)` inline-style destructure helpers).
//! The giant `lower_native_method_call` dispatcher itself stays here.

use anyhow::{Result, bail};
use perry_dispatch::ReturnKind as UiReturnKind;
use perry_hir::Expr;
use perry_hir::types::Type as HirType;

use crate::expr::{
    FnCtx, emit_root_nanbox_store_on_block, lower_expr, lower_expr_as_i32, nanbox_pointer_inline,
    unbox_to_i64,
};
use crate::nanbox::{POINTER_MASK_I64, double_literal};
use crate::types::{DOUBLE, I32, I64, PTR};

// Re-export parent items so siblings can pick them up via `use super::*;`.
// `pub(super)` is the visibility-tightest form that still lets the glob
// fire from children — `use super::name` (no `pub`) keeps the item
// scoped to mod.rs only and `super::*` from siblings can't see it.
pub(super) use super::{
    ThreadClosureHazard, apply_inline_style, branch_values, collect_closure_introduced_ids,
    config_defined, config_or, config_reads_of, config_typeof_is, extract_literal_options,
    find_outer_writes_stmt, find_thread_hazard_in_body, get_raw_string_ptr,
    hazardous_module_global_ids, if_config_defined, lower_fetch_native_method,
    lower_native_module_dispatch, lower_notification_schedule, lower_perry_ui_table_call,
    native_module_lookup, perry_audio_table_lookup, perry_i18n_table_lookup,
    perry_ios_table_lookup, perry_media_table_lookup, perry_plugin_instance_method_lookup,
    perry_plugin_table_lookup, perry_system_table_lookup, perry_ui_instance_method_lookup,
    perry_ui_table_lookup, perry_updater_table_lookup, with_config_reads,
};

mod box_style;
pub(crate) mod field_head;
#[cfg(test)]
mod field_head_tests;
mod perf_hooks;
mod runtime_config;
mod walk_entry;

use box_style::apply_box_style;

fn util_types_arg_is_async_function_static(ctx: &FnCtx<'_>, expr: &Expr) -> Option<bool> {
    match expr {
        Expr::FuncRef(fid) => Some(ctx.local_async_funcs.contains(fid)),
        Expr::Closure { is_async, .. } => Some(*is_async),
        Expr::LocalGet(id) => match ctx.stable_local_type_proof(id) {
            Some(HirType::Function(ft)) => Some(ft.is_async),
            _ => None,
        },
        _ => None,
    }
}

fn nanbox_bool_literal(value: bool) -> String {
    double_literal(f64::from_bits(if value {
        crate::nanbox::TAG_TRUE
    } else {
        crate::nanbox::TAG_FALSE
    }))
}

/// `__perry_native_language.call(receiver, key, a0..an)`: GetValue of
/// `receiver[key]` before the arguments (observable getters keep their
/// order), then `Call(f, receiver, a0..an)` with the arguments passed in place
/// (`js_native_language_call`), not through an argument array.
#[cfg(feature = "native-frontend-host")]
fn native_language_call(
    ctx: &mut FnCtx<'_>,
    receiver: &Expr,
    key: &Expr,
    arguments: &[Expr],
) -> Result<String> {
    crate::rooting::with_rooted_group(ctx, 3 + arguments.len(), |ctx, group| {
        let receiver_index = group.lower(ctx, receiver, true)?;
        let key_index = group.lower(ctx, key, true)?;
        let receiver_value = group.reread(ctx, receiver_index)?;
        let key_value = group.reread(ctx, key_index)?;
        let function = ctx.block().call(
            DOUBLE,
            "js_dyn_index_get",
            &[(DOUBLE, &receiver_value), (DOUBLE, &key_value)],
        );
        let function = group.adopt_emitted(ctx, crate::rooting::Repr::Boxed, &function, true);
        let mut indices = Vec::with_capacity(arguments.len());
        for argument in arguments {
            indices.push(group.lower(ctx, argument, true)?);
        }
        let function_value = group.reread_emitted(ctx, function);
        let receiver_value = group.reread(ctx, receiver_index)?;
        let (argv, argc) = if indices.is_empty() {
            ("null".to_string(), "0".to_string())
        } else {
            // An entry alloca cannot grow the stack on each loop iteration.
            let buffer = ctx.func.alloca_entry_array(DOUBLE, indices.len());
            for (position, index) in indices.iter().enumerate() {
                let value = group.reread(ctx, *index)?;
                let slot = ctx
                    .block()
                    .gep(DOUBLE, &buffer, &[(I64, &position.to_string())]);
                ctx.block().store(DOUBLE, &value, &slot);
            }
            (buffer, indices.len().to_string())
        };
        Ok(ctx.block().call(
            DOUBLE,
            "js_native_language_call",
            &[
                (DOUBLE, &function_value),
                (DOUBLE, &receiver_value),
                (PTR, &argv),
                (I64, &argc),
            ],
        ))
    })
}

/// The pointer to a string option of `App` or `WebView`, null when the option is absent. A short
/// string has no address of its own, so this may allocate: call it right before the pointer is used.
fn string_option(
    ctx: &mut FnCtx<'_>,
    options: &crate::rooting::RootedGroup<'_>,
    option: Option<usize>,
) -> Result<String> {
    let Some(option) = option else {
        return Ok("0".to_string());
    };
    let value = options.reread(ctx, option)?;
    Ok(crate::expr::unbox_str_handle(ctx.block(), &value))
}

pub(crate) fn lower_native_method_call(
    ctx: &mut FnCtx<'_>,
    module: &str,
    class_name: Option<&str>,
    method: &str,
    object: Option<&Expr>,
    args: &[Expr],
) -> Result<String> {
    if module == "__perry_borrowed_proof" {
        return crate::expr::borrowed_call::lower_proof(ctx, class_name, object);
    }
    if module == "array" && method == "push_field_single" {
        let (Some(receiver), [value]) = (object, args) else {
            bail!("push_field_single requires one receiver and argument");
        };
        return crate::expr::class_field_push::lower(ctx, receiver, value);
    }
    #[cfg(feature = "native-frontend-host")]
    if module == crate::codegen::native_compiled_module::PRIVATE_MODULE {
        if method != "import_meta" || class_name.is_some() || object.is_some() || !args.is_empty() {
            bail!("Invalid compiler-private lexical module operation");
        }
        let token = crate::codegen::native_module_token::symbol(ctx.strings.module_prefix());
        return Ok(ctx.block().call(
            DOUBLE,
            "js_native_import_meta",
            &[(PTR, &format!("@{token}"))],
        ));
    }
    #[cfg(feature = "native-frontend-host")]
    if module == "__perry_native_language" {
        let valid = match method {
            "apply" => args.len() == 2,
            "call" => !args.is_empty(),
            _ => false,
        };
        if !valid || class_name.is_some() {
            bail!("Invalid native language member call");
        }
        let receiver = object.ok_or_else(|| anyhow::anyhow!("Missing language receiver"))?;
        if method == "call" {
            return native_language_call(ctx, receiver, &args[0], &args[1..]);
        }
        return crate::rooting::with_rooted_group(ctx, 3, |ctx, group| {
            let receiver_index = group.lower(ctx, receiver, true)?;
            let key_index = group.lower(ctx, &args[0], true)?;
            let receiver_value = group.reread(ctx, receiver_index)?;
            let key_value = group.reread(ctx, key_index)?;
            // GetValue precedes argument evaluation, including observable getters.
            let function = ctx.block().call(
                DOUBLE,
                "js_dyn_index_get",
                &[(DOUBLE, &receiver_value), (DOUBLE, &key_value)],
            );
            let function = group.adopt_emitted(ctx, crate::rooting::Repr::Boxed, &function, true);
            let arguments_index = group.lower(ctx, &args[1], true)?;
            let function_value = group.reread_emitted(ctx, function);
            let receiver_value = group.reread(ctx, receiver_index)?;
            let arguments_value = group.reread(ctx, arguments_index)?;
            Ok(ctx.block().call(
                DOUBLE,
                "js_reflect_apply",
                &[
                    (DOUBLE, &function_value),
                    (DOUBLE, &receiver_value),
                    (DOUBLE, &arguments_value),
                ],
            ))
        });
    }
    include!("native_runtime_branch.rs");
    include!("native_tui_layout_branch.rs");
    include!("native_ui_widgets_branch.rs");
    include!("native_ui_appshell_branch.rs");
    include!("native_fs_branch.rs");

    // process module functions: cwd / uptime / memoryUsage / versions
    // accessed as destructured imports. `import { cwd } from 'node:process'`
    // → NativeMethodCall { module: "process", method: "cwd", object: None }.
    // The implicit-global form `process.cwd()` is already lowered to
    // dedicated HIR variants (Expr::ProcessCwd etc) in
    // perry-hir/src/lower/expr_call.rs:262, so the runtime helpers
    // (js_process_cwd / js_process_uptime / js_process_versions /
    // js_process_memory_usage) already exist — this arm just routes the
    // destructured-import shape to the same helpers. Closes #360 item #2's
    // dispatch gap (the warning fix alone would link cwd() but return
    // undefined silently — worse UX than the original "Could not resolve").
    if module == "process" && object.is_none() {
        match method {
            "cwd" => {
                let blk = ctx.block();
                let h = blk.call(I64, "js_process_cwd", &[]);
                return Ok(crate::expr::nanbox_string_inline(blk, &h));
            }
            "uptime" => {
                return Ok(ctx.block().call(DOUBLE, "js_process_uptime", &[]));
            }
            "memoryUsage" => {
                return Ok(ctx.block().call(DOUBLE, "js_process_memory_usage", &[]));
            }
            _ => {
                // Unknown process method — fall through to the generic
                // dispatch which will emit a diagnostic if no signature
                // matches. Likely candidates not wired here: nextTick
                // (needs a callback arg), exit (takes a code), kill,
                // hrtime. Each is its own follow-up under #360.
            }
        }
    }

    // `MockTracker.property(object, name[, value])` must distinguish an
    // omitted third argument from an explicitly supplied `undefined`.
    // Generic native-table lowering pads both shapes to the same three f64
    // values, so pass the source argument-presence bit through a dedicated
    // ABI. Node uses omission to select the original property value while
    // explicit `undefined` is a real replacement value.
    if matches!(module, "test" | "node:test") && object.is_none() && method == "property" {
        // #11789 sweep: target, property and value are each held across the
        // ones after them.
        let (lowered, args_group) = super::lower_call_args_rooted(ctx, args)?;
        let undefined = double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
        let target = lowered.first().unwrap_or(&undefined);
        let property = lowered.get(1).unwrap_or(&undefined);
        let value = lowered.get(2).unwrap_or(&undefined);
        let value_present = if args.len() > 2 { "1" } else { "0" };
        ctx.pending_declares.push((
            "js_node_test_mock_property_with_presence".to_string(),
            DOUBLE,
            vec![DOUBLE, DOUBLE, DOUBLE, I32],
        ));
        let result = ctx.block().call(
            DOUBLE,
            "js_node_test_mock_property_with_presence",
            &[
                (DOUBLE, target),
                (DOUBLE, property),
                (DOUBLE, value),
                (I32, value_present),
            ],
        );
        args_group.release(ctx);
        return Ok(result);
    }

    // Generic native module dispatch (receiver-less): fastify, mysql2,
    // ws, pg, mongodb, better-sqlite3, etc. These were in the
    // old Cranelift codegen's dispatch table but lost in the v0.5.0
    // LLVM cutover.
    if object.is_none() {
        if let Some(sig) = native_module_lookup(module, false, method, class_name) {
            // perry/thread thread-safety check: the closure passed to
            // parallelMap / parallelFilter / spawn must not write to any
            // variable declared outside its own body. Each worker thread
            // gets its own deep-copied snapshot of ordinary captures, and
            // module-level variables live in global slots that would race
            // across workers — either way, writes are silently lost or
            // corrupted relative to user expectations. Enforce at compile
            // time so the docs' promise is real.
            //
            // Note we can't rely on the closure's `mutable_captures` field
            // alone: the HIR filters module-level IDs out of `captures`
            // via `filter_module_level_captures` (see lower.rs:457), so a
            // top-level `let counter = 0; parallelMap(data, () => counter++)`
            // ends up with `captures: [], mutable_captures: []` even though
            // the body obviously writes to `counter`. Instead, walk the
            // body ourselves and flag any LocalSet/Update whose target
            // isn't a parameter or a `let` introduced inside the body.
            // WASI spawn is a same-agent deferred task, so it neither
            // copies captures nor crosses heaps. The worker-only hazards
            // below do not apply to that sequential fallback.
            if module == "perry/thread"
                && !(ctx.target_triple.starts_with("wasm32") && method == "spawn")
            {
                let closure_arg = match method {
                    "parallelMap" | "parallelFilter" => args.get(1),
                    "spawn" => args.first(),
                    _ => None,
                };
                if let Some(callback) = closure_arg {
                    match callback {
                        Expr::Closure {
                            func_id,
                            is_async,
                            params,
                            body,
                            ..
                        } => {
                            let mut inner_ids: std::collections::HashSet<
                                perry_hir::types::LocalId,
                            > = params.iter().map(|p| p.id).collect();
                            for stmt in body {
                                collect_closure_introduced_ids(stmt, &mut inner_ids);
                            }
                            let mut outer_writes: Vec<perry_hir::types::LocalId> = Vec::new();
                            for stmt in body {
                                find_outer_writes_stmt(stmt, &inner_ids, &mut outer_writes);
                            }
                            if let Some(&first_outer) = outer_writes.first() {
                                anyhow::bail!(
                                    "perry/thread: closure passed to `{}` writes to outer variable (LocalId {}) — \
                                     this is not allowed because each worker thread receives a deep-copied \
                                     snapshot of captured values (and module-level slots are not shared across \
                                     workers in the way ordinary TS globals appear to be), so writes would be \
                                     silently lost or corrupted relative to user expectations. Return values \
                                     from the closure and aggregate them on the main thread instead. \
                                     See docs/src/threading/overview.md#no-shared-mutable-state.",
                                    method,
                                    first_outer,
                                );
                            }
                            // #6185 Tier-1 containment: reject async work,
                            // nested thread primitives, and reads of
                            // heap-typed module globals inside the worker
                            // body. Each is a cross-heap unsoundness: the
                            // await loop drains process-global queues on
                            // whatever thread runs it, and module globals
                            // are process-wide slots read in place
                            // (bypassing the capture deep-copy).
                            let worker_is_async =
                                *is_async || ctx.async_step_closures.contains(func_id);
                            let hazard = if worker_is_async {
                                Some(ThreadClosureHazard::AsyncClosure)
                            } else {
                                let hazardous_ids = hazardous_module_global_ids(
                                    ctx.module_globals,
                                    &ctx.module_global_proven_types,
                                );
                                find_thread_hazard_in_body(
                                    body,
                                    &hazardous_ids,
                                    ctx.async_step_closures,
                                )
                            };
                            match hazard {
                                None => {}
                                Some(
                                    ThreadClosureHazard::AsyncClosure | ThreadClosureHazard::Await,
                                ) => {
                                    anyhow::bail!(
                                        "perry/thread: closure passed to `{}` must be synchronous — it is \
                                         (or contains) an async closure or `await`. An `await` inside a \
                                         worker runs the process-wide completion/timer pump on the worker \
                                         thread: it can steal another thread's completion, fire foreign-heap \
                                         timer callbacks, and resolve main-heap promises with pointers into \
                                         the worker's arena, which is unmapped when the worker exits \
                                         (use-after-free; issue #6185). Do the async work on the main thread \
                                         and pass plain data into the worker, or return a value from the \
                                         worker and `await` the {} result on the main thread instead.",
                                        method,
                                        method,
                                    );
                                }
                                Some(ThreadClosureHazard::NestedThreadCall(inner)) => {
                                    anyhow::bail!(
                                        "perry/thread: `{}` may not be called inside a closure passed to \
                                         `{}` — nested thread primitives make the worker pump the \
                                         process-global thread-completion queue, which can deserialize \
                                         another thread's result into the wrong arena (issue #6185). \
                                         Restructure so all `spawn`/`parallelMap`/`parallelFilter` calls \
                                         happen on the main thread.",
                                        inner,
                                        method,
                                    );
                                }
                                Some(ThreadClosureHazard::ModuleGlobalAccess(id)) => {
                                    anyhow::bail!(
                                        "perry/thread: closure passed to `{}` accesses a module-scope \
                                         variable (LocalId {}) whose value is a heap object (object, array, \
                                         function, Map/Set, class instance, ...). Module-level bindings are \
                                         process-wide slots read in place — they do NOT go through the \
                                         capture deep-copy — so the worker thread would alias objects on the \
                                         main thread's heap with no synchronization (issue #6185). Bind the \
                                         value to a function-scope local first (`const copy = theGlobal;`) so \
                                         the closure captures it and it is deep-copied to the worker, or \
                                         declare module-level helpers with `function name(...)` instead of \
                                         `const name = (...) => ...`. Primitive module globals (numbers, \
                                         strings, booleans) are unaffected. \
                                         See docs/src/threading/overview.md#no-shared-mutable-state.",
                                        method,
                                        id,
                                    );
                                }
                            }
                        }
                        // Named-function callback bypass: `function worker(n) { counter++; }
                        // parallelMap(xs, worker)` is semantically identical to the inline-
                        // closure form we check above, but we don't have the callee's HIR
                        // body accessible from FnCtx (only `func_names: FuncId -> String`,
                        // not the full function table). Bail with a helpful diagnostic
                        // pointing the user at the inline-closure workaround. Pure
                        // function workers work fine when wrapped (`(x) => worker(x)`);
                        // this just closes the compile-time safety bypass that silently
                        // let outer-writing named functions through.
                        Expr::FuncRef(_) | Expr::LocalGet(_) | Expr::ExternFuncRef { .. } => {
                            anyhow::bail!(
                                "perry/thread: `{}` callback must be an inline arrow/closure, not a \
                                 named function reference. Compile-time thread-safety analysis can only \
                                 inspect inline closures today; a named function could write to outer \
                                 variables which would be silently lost on the deep-copy worker boundary. \
                                 Workaround: wrap the named function in an inline closure — \
                                 `{}(xs, (x) => myFn(x))`. See docs/src/threading/overview.md#no-shared-mutable-state.",
                                method,
                                method,
                            );
                        }
                        _ => {}
                    }
                }
            }
            return lower_native_module_dispatch(ctx, sig, None, args);
        }
    }

    // #1002: native `util.format` / `util.formatWithOptions`. The HIR
    // surfaces these as receiver-less `NativeMethodCall { module:
    // "util", method: "format" | "formatWithOptions", args }`. Before
    // this arm, both fell into the receiver-less fall-through below
    // and returned `TAG_UNDEFINED` — `console.log(util.format("hi %s",
    // "x"))` printed `undefined` and `node-suite/util/util-format-with-options`
    // failed the parity gate on every PR.
    //
    // Bundle the substitution args into a heap array (same shape
    // `js_console_log_spread` uses). For `formatWithOptions(opts, fmt,
    // ...args)`, pass arg[0] separately so the runtime can apply the
    // inspect options around `%O` / `%o`.
    if module == "util" && object.is_none() && (method == "format" || method == "formatWithOptions")
    {
        // #11789 sweep: the options value is held across the array allocation
        // and every payload element's evaluation, and the half-built array
        // across the elements still to be lowered. Both live in one group,
        // exactly as `console.log(a, b)`'s accumulator does.
        let skip = usize::from(method == "formatWithOptions");
        let payload: Vec<&Expr> = args.iter().skip(skip).collect();
        let cap = (payload.len() as u32).to_string();
        let mut group = crate::rooting::open_rooted_group(1);
        let options_root = if method == "formatWithOptions" {
            args.first()
                .map(|options_arg| group.lower(ctx, options_arg, true))
                .transpose()?
        } else {
            None
        };
        let acc = group.begin_array(ctx, &cap);
        for arg in &payload {
            let v = lower_expr(ctx, arg)?;
            group.push_array(ctx, acc, &v);
        }
        let current_arr = group.read_array(ctx, acc);
        let options_value = if method == "formatWithOptions" {
            Some(match options_root {
                Some(root) => group.reread(ctx, root)?,
                None => double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)),
            })
        } else {
            None
        };
        let blk = ctx.block();
        let result = if let Some(options_value) = options_value {
            blk.call(
                DOUBLE,
                "js_util_format_with_options",
                &[(DOUBLE, &options_value), (I64, &current_arr)],
            )
        } else {
            blk.call(DOUBLE, "js_util_format", &[(I64, &current_arr)])
        };
        group.release(ctx);
        return Ok(result);
    }

    // `new Console({ stdout, stderr }).log(...)` reaches HIR as an instance
    // `NativeMethodCall` on module "console" / class "Console", not as a
    // generic `PropertyGet` call. Preserve the receiver and route through the
    // runtime's method dispatcher so per-instance streams, indentation, and
    // counters are used instead of the process-global console helpers.
    if module == "console" && class_name == Some("Console") {
        if let Some(recv) = object {
            // #11789 sweep: the receiver is held across every argument, each
            // of which is held across the ones after it.
            let (recv_box, lowered_args, call_group) =
                super::lower_operands_rooted(ctx, recv, args)?;

            let (args_ptr, args_len) = if lowered_args.is_empty() {
                ("null".to_string(), "0".to_string())
            } else {
                let n = lowered_args.len();
                let buf = ctx.func.alloca_entry_array(DOUBLE, n);
                {
                    let blk = ctx.block();
                    for (i, value) in lowered_args.iter().enumerate() {
                        let slot = blk.gep(DOUBLE, &buf, &[(I64, &i.to_string())]);
                        blk.store(DOUBLE, value, &slot);
                    }
                }
                (buf, n.to_string())
            };

            let method_idx = ctx.strings.intern(method);
            let entry = ctx.strings.entry(method_idx);
            let bytes_global = format!("@{}", entry.bytes_global);
            let name_len = entry.byte_len.to_string();
            let result = ctx.block().call(
                DOUBLE,
                "js_native_call_method",
                &[
                    (DOUBLE, &recv_box),
                    (PTR, &bytes_global),
                    (I64, &name_len),
                    (PTR, &args_ptr),
                    (I64, &args_len),
                ],
            );
            call_group.release(ctx);
            return Ok(result);
        }
    }

    // `X509Certificate` instances are compact native handles.  Their method
    // calls normally miss the static native table. `js_native_call_method_nullsafe`
    // also serves native *property reads*, so its zero-argument path asks the
    // handle-property dispatcher first. For `cert.toLegacyObject()` that returns the bound
    // method closure instead of invoking it.
    //
    // Bare method-value reads (`const f = cert.toLegacyObject`) remain ordinary
    // `PropertyGet`s in HIR (`is_native_dispatch_member` deliberately excludes
    // crypto), so an actual `NativeMethodCall` for this exact class is
    // unambiguously a call.  Route it through the non-property dispatcher just
    // like the Console instance arm above.
    //
    // The same holds for a better-sqlite3 method without a table row, and for
    // `server._getServerData()`: `stmt.pluck()` must not read as the method
    // without running it.
    if module == "crypto" && class_name == Some("X509Certificate")
        || module == "tls" && class_name == Some("Server") && method == "_getServerData"
        || module == "better-sqlite3"
            && native_module_lookup(module, true, method, class_name).is_none()
    {
        if let Some(recv) = object {
            // #11789 sweep: the receiver is held across every argument, each
            // of which is held across the ones after it.
            let (recv_box, lowered_args, call_group) =
                super::lower_operands_rooted(ctx, recv, args)?;

            let (args_ptr, args_len) = if lowered_args.is_empty() {
                ("null".to_string(), "0".to_string())
            } else {
                let n = lowered_args.len();
                let buf = ctx.func.alloca_entry_array(DOUBLE, n);
                {
                    let blk = ctx.block();
                    for (i, value) in lowered_args.iter().enumerate() {
                        let slot = blk.gep(DOUBLE, &buf, &[(I64, &i.to_string())]);
                        blk.store(DOUBLE, value, &slot);
                    }
                }
                (buf, n.to_string())
            };

            let method_idx = ctx.strings.intern(method);
            let entry = ctx.strings.entry(method_idx);
            let bytes_global = format!("@{}", entry.bytes_global);
            let name_len = entry.byte_len.to_string();
            let result = ctx.block().call(
                DOUBLE,
                "js_native_call_method",
                &[
                    (DOUBLE, &recv_box),
                    (PTR, &bytes_global),
                    (I64, &name_len),
                    (PTR, &args_ptr),
                    (I64, &args_len),
                ],
            );
            call_group.release(ctx);
            return Ok(result);
        }
    }

    // Receiver-less native method calls (e.g. plugin::setConfig(...)
    // as a static module function): lower args for side effects and
    // return TAG_UNDEFINED. Using TAG_UNDEFINED (not 0.0) so that
    // downstream .length reads return 0 instead of crashing (the
    // inline .length guard checks ptr < 4096, and TAG_UNDEFINED's
    // lower 48 bits = 1).
    let Some(recv) = object else {
        if let Some(export) =
            crate::native_export_value::prepare(ctx.strings, module, method, false)
        {
            return crate::native_export_value::call(ctx, export, args);
        }
        // `import { promises } from "node:fs"` / `"node:stream"`: the HIR
        // routes the binding to the `<mod>/promises` SUBMODULE (module_decl's
        // named-import table), so the call arrives as a receiver-less
        // `NativeMethodCall { module: "fs/promises", method }`. Dispatch it on
        // the populated submodule namespace singleton — its members are the
        // real promise-returning thunks. Without this arm the call fell to the
        // TAG_UNDEFINED sentinel below and `promises.realpath(p)` resolved
        // `undefined` (the compiled CLI's file cache then normalized every path to
        // `undefined` and each later fs call threw).
        let promises_submod_key = crate::nm_install::native_namespace_submodule_key(module);
        if let Some(submod_key) = promises_submod_key {
            let submod_label = crate::expr::emit_string_literal_global(ctx, submod_key);
            let install_sym = crate::nm_install::nm_submod_install_symbol(submod_key);
            let recv_box = {
                let blk = ctx.block();
                if let Some(s) = install_sym {
                    blk.call_void(s, &[]);
                }
                blk.call(
                    DOUBLE,
                    "js_node_submodule_namespace",
                    &[(PTR, &submod_label), (I32, &submod_key.len().to_string())],
                )
            };
            // #11789 sweep: the namespace object is held across every
            // argument, each of which is held across the ones after it.
            let (recv_box, lowered_args, call_group) =
                super::lower_args_after_emitted_rooted(ctx, &recv_box, args)?;
            let (args_ptr, args_len) = if lowered_args.is_empty() {
                ("null".to_string(), "0".to_string())
            } else {
                let n = lowered_args.len();
                let buf = ctx.func.alloca_entry_array(DOUBLE, n);
                {
                    let blk = ctx.block();
                    for (i, value) in lowered_args.iter().enumerate() {
                        let slot = blk.gep(DOUBLE, &buf, &[(I64, &i.to_string())]);
                        blk.store(DOUBLE, value, &slot);
                    }
                }
                (buf, n.to_string())
            };
            let method_idx = ctx.strings.intern(method);
            let entry = ctx.strings.entry(method_idx);
            let bytes_global = format!("@{}", entry.bytes_global);
            let name_len = entry.byte_len.to_string();
            let result = ctx.block().call(
                DOUBLE,
                "js_native_call_method",
                &[
                    (DOUBLE, &recv_box),
                    (PTR, &bytes_global),
                    (I64, &name_len),
                    (PTR, &args_ptr),
                    (I64, &args_len),
                ],
            );
            call_group.release(ctx);
            return Ok(result);
        }
        // Named/value-form imports of node-core native-module functions
        // (`import { realpathSync } from "fs"; realpathSync(p)`) reach here
        // as a receiver-less `NativeMethodCall` with no static-table row.
        // Pre-fix they fell straight to the TAG_UNDEFINED sentinel below, so
        // the call returned `undefined` even though the member form
        // (`fs.realpathSync(p)`) works — the member form routes through the
        // runtime by-name dispatcher (`dispatch_native_module_method`), which
        // DOES implement these. Bridge the value form onto that same path by
        // synthesizing the module namespace receiver (exactly what
        // `NativeModuleRef(module)` lowers to) and dispatching the method on
        // it via `js_native_call_method`. Scope strictly to modules that own a
        // runtime dispatch bucket (`nm_install_symbol(module).is_some()`) so
        // perry/* internal modules and genuinely-unimplemented modules keep
        // the historical undefined fall-through and never mis-dispatch.
        // Fixes the realpathSync class (fs/os/path/url/... named-import fns).
        if crate::nm_install::nm_install_symbol(module).is_some() {
            let recv_expr = Expr::NativeModuleRef(module.to_string());
            // #11789 sweep: the module namespace is held across every
            // argument, each of which is held across the ones after it.
            let (recv_box, lowered_args, call_group) =
                super::lower_operands_rooted(ctx, &recv_expr, args)?;
            let (args_ptr, args_len) = if lowered_args.is_empty() {
                ("null".to_string(), "0".to_string())
            } else {
                let n = lowered_args.len();
                let buf = ctx.func.alloca_entry_array(DOUBLE, n);
                {
                    let blk = ctx.block();
                    for (i, value) in lowered_args.iter().enumerate() {
                        let slot = blk.gep(DOUBLE, &buf, &[(I64, &i.to_string())]);
                        blk.store(DOUBLE, value, &slot);
                    }
                }
                (buf, n.to_string())
            };
            let method_idx = ctx.strings.intern(method);
            let entry = ctx.strings.entry(method_idx);
            let bytes_global = format!("@{}", entry.bytes_global);
            let name_len = entry.byte_len.to_string();
            let result = ctx.block().call(
                DOUBLE,
                "js_native_call_method",
                &[
                    (DOUBLE, &recv_box),
                    (PTR, &bytes_global),
                    (I64, &name_len),
                    (PTR, &args_ptr),
                    (I64, &args_len),
                ],
            );
            call_group.release(ctx);
            return Ok(result);
        }
        for a in args {
            let _ = lower_expr(ctx, a)?;
        }
        return Ok(double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)));
    };
    let _ = (module, method); // shut up unused warnings on the early-out path

    include!("native_instance_branch.rs")
}

#[cfg(test)]
mod iterator_step_tests;

#[cfg(test)]
mod fs_stream_list_tests {
    /// Every method name the fs receiver arms match is in the one list
    /// wpfacts reads (`perry_hir::folded_call::FS_STREAM_METHODS`), and the
    /// list names no method without an arm.
    #[test]
    fn fs_receiver_arms_are_the_listed_methods() {
        let src = include_str!("native_fs_branch.rs");
        let end = src
            .find("// fs module functions")
            .expect("receiver block end");
        let mut arms: Vec<&str> = Vec::new();
        for (i, part) in src[..end].split('"').enumerate() {
            let ident = !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric());
            if i % 2 == 1 && ident && !part.starts_with("js_") && part != "fs" && part != "node" {
                arms.push(part);
            }
        }
        arms.sort_unstable();
        arms.dedup();
        let mut listed = perry_hir::folded_call::FS_STREAM_METHODS.to_vec();
        listed.sort_unstable();
        assert_eq!(arms, listed);
    }
}

#[cfg(all(test, feature = "native-frontend-host"))]
mod language_call_tests;
