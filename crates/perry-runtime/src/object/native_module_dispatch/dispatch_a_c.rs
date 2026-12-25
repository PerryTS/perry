//! Per-module native-module dispatch buckets, relocated from
//! `native_module_dispatch.rs` to keep each file under the size budget
//! (issue #1103 split). Pure relocation — no logic change. The
//! `nm_general_closures!` macro is supplied by the parent module.
use super::*;

#[allow(
    unused_variables,
    unused_mut,
    unused_unsafe,
    clippy::let_and_return,
    clippy::all
)]
#[inline(always)]
pub(crate) unsafe fn nm_dispatch_assert(ctx: &NmCtx, module_name: &str, method_name: &str) -> f64 {
    let NmCtx {
        obj,
        args_ptr,
        args_len,
        assert_skip_prototype,
    } = *ctx;
    let _ = (obj, args_ptr, args_len, assert_skip_prototype);
    nm_general_closures!(
        obj,
        args_ptr,
        args_len,
        arg,
        i32_arg,
        bool_to_f64,
        str_to_f64,
        pack_args,
        pack_args_from,
        bool_tag,
        ptr_addr,
        optional_ptr_addr,
        _arg_event_ptr,
        arg_bits,
        _arg_closure_ptr,
        ptr_to_f64,
        typed_kind
    );
    match (module_name, method_name) {
        ("assert", "default") | ("assert/strict", "default") => js_assert_ok(arg(0), arg(1)),
        ("assert", "strict") | ("assert/strict", "strict") => js_assert_ok(arg(0), arg(1)),
        ("assert", "ok") | ("assert/strict", "ok") => js_assert_ok(arg(0), arg(1)),
        ("assert", "fail") | ("assert/strict", "fail") => js_assert_fail(arg(0)),
        ("assert", "equal") => js_assert_equal(arg(0), arg(1), arg(2)),
        ("assert", "notEqual") => js_assert_not_equal(arg(0), arg(1), arg(2)),
        ("assert", "strictEqual")
        | ("assert/strict", "strictEqual")
        | ("assert/strict", "equal") => js_assert_strict_equal(arg(0), arg(1), arg(2)),
        ("assert", "notStrictEqual")
        | ("assert/strict", "notStrictEqual")
        | ("assert/strict", "notEqual") => js_assert_not_strict_equal(arg(0), arg(1), arg(2)),
        ("assert", "deepStrictEqual")
        | ("assert/strict", "deepStrictEqual")
        | ("assert/strict", "deepEqual")
            if assert_skip_prototype =>
        {
            js_assert_deep_strict_equal_skip_prototype(arg(0), arg(1), arg(2))
        }
        ("assert", "notDeepStrictEqual")
        | ("assert/strict", "notDeepStrictEqual")
        | ("assert/strict", "notDeepEqual")
            if assert_skip_prototype =>
        {
            js_assert_not_deep_strict_equal_skip_prototype(arg(0), arg(1), arg(2))
        }
        ("assert", "deepEqual") => js_assert_deep_equal(arg(0), arg(1), arg(2)),
        ("assert", "notDeepEqual") => js_assert_not_deep_equal(arg(0), arg(1), arg(2)),
        ("assert", "deepStrictEqual")
        | ("assert/strict", "deepStrictEqual")
        | ("assert/strict", "deepEqual") => js_assert_deep_strict_equal(arg(0), arg(1), arg(2)),
        ("assert", "partialDeepStrictEqual") | ("assert/strict", "partialDeepStrictEqual") => {
            js_assert_partial_deep_strict_equal(arg(0), arg(1), arg(2))
        }
        ("assert", "notDeepStrictEqual")
        | ("assert/strict", "notDeepStrictEqual")
        | ("assert/strict", "notDeepEqual") => {
            js_assert_not_deep_strict_equal(arg(0), arg(1), arg(2))
        }
        ("assert", "match") | ("assert/strict", "match") => js_assert_match(arg(0), arg(1), arg(2)),
        ("assert", "doesNotMatch") | ("assert/strict", "doesNotMatch") => {
            js_assert_does_not_match(arg(0), arg(1), arg(2))
        }
        ("assert", "throws") | ("assert/strict", "throws") => {
            js_assert_throws(arg(0), arg(1), arg(2))
        }
        ("assert", "doesNotThrow") | ("assert/strict", "doesNotThrow") => {
            js_assert_does_not_throw(arg(0), arg(1), arg(2))
        }
        ("assert", "rejects") | ("assert/strict", "rejects") => {
            js_assert_rejects(arg(0), arg(1), arg(2))
        }
        ("assert", "doesNotReject") | ("assert/strict", "doesNotReject") => {
            js_assert_does_not_reject(arg(0), arg(1), arg(2))
        }
        ("assert", "ifError") | ("assert/strict", "ifError") => js_assert_if_error(arg(0)),
        ("assert", "AssertionError") | ("assert/strict", "AssertionError") => {
            crate::collection_iter::throw_type_error(
                "Class constructor AssertionError cannot be invoked without 'new'",
            )
        }
        ("assert", "Assert") | ("assert/strict", "Assert") => {
            crate::fs::validate::throw_type_error_with_code(
                "Class constructor Assert cannot be invoked without 'new'",
                "ERR_CONSTRUCT_CALL_REQUIRED",
            )
        }

        // ── fs module (args are NaN-boxed f64, booleans return as i32→f64) ──
        _ => NOT_RUN,
    }
}

#[allow(
    unused_variables,
    unused_mut,
    unused_unsafe,
    clippy::let_and_return,
    clippy::all
)]
#[inline(always)]
pub(crate) unsafe fn nm_dispatch_async_hooks(
    ctx: &NmCtx,
    module_name: &str,
    method_name: &str,
) -> f64 {
    let NmCtx {
        obj,
        args_ptr,
        args_len,
        assert_skip_prototype,
    } = *ctx;
    let _ = (obj, args_ptr, args_len, assert_skip_prototype);
    nm_general_closures!(
        obj,
        args_ptr,
        args_len,
        arg,
        i32_arg,
        bool_to_f64,
        str_to_f64,
        pack_args,
        pack_args_from,
        bool_tag,
        ptr_addr,
        optional_ptr_addr,
        _arg_event_ptr,
        arg_bits,
        _arg_closure_ptr,
        ptr_to_f64,
        typed_kind
    );
    match (module_name, method_name) {
        ("async_hooks", "AsyncLocalStorage") | ("async_hooks", "AsyncResource") => {
            let message =
                format!("Class constructor {method_name} cannot be invoked without 'new'");
            let scope = crate::gc::RuntimeHandleScope::new();
            let msg = scope.root_string_ptr(crate::string::js_string_from_bytes(
                message.as_ptr(),
                message.len() as u32,
            ));
            let err = msg.with_mut_ptr::<crate::StringHeader, _>(|msg| {
                crate::error::CoreError::type_error(msg)
            });
            crate::exception::throw_core(err)
        }
        ("async_hooks", "createHook") => {
            crate::async_hook_slots::js_async_hooks_create_hook(arg(0))
        }
        ("async_hooks", "executionAsyncId") => {
            crate::async_hook_slots::js_async_hooks_execution_async_id()
        }
        ("async_hooks", "triggerAsyncId") => {
            crate::async_hook_slots::js_async_hooks_trigger_async_id()
        }
        ("async_hooks", "executionAsyncResource") => {
            crate::async_hook_slots::js_async_hooks_execution_async_resource()
        }
        _ => NOT_RUN,
    }
}

#[allow(
    unused_variables,
    unused_mut,
    unused_unsafe,
    clippy::let_and_return,
    clippy::all
)]
#[inline(always)]
pub(crate) unsafe fn nm_dispatch_bigint(ctx: &NmCtx, module_name: &str, method_name: &str) -> f64 {
    let NmCtx {
        obj,
        args_ptr,
        args_len,
        assert_skip_prototype,
    } = *ctx;
    let _ = (obj, args_ptr, args_len, assert_skip_prototype);
    nm_general_closures!(
        obj,
        args_ptr,
        args_len,
        arg,
        i32_arg,
        bool_to_f64,
        str_to_f64,
        pack_args,
        pack_args_from,
        bool_tag,
        ptr_addr,
        optional_ptr_addr,
        _arg_event_ptr,
        arg_bits,
        _arg_closure_ptr,
        ptr_to_f64,
        typed_kind
    );
    match (module_name, method_name) {
        ("bigint", "asIntN") => crate::object::bigint_as_n_dispatch(arg(0), arg(1), true),
        ("bigint", "asUintN") => crate::object::bigint_as_n_dispatch(arg(0), arg(1), false),
        _ => NOT_RUN,
    }
}

/// bun:ffi (#6562) — dlopen / ptr / CString / FFIType / suffix. Method
/// resolution lives in `crate::bun_ffi::dispatch`; this bucket just forwards
/// the raw NaN-boxed args.
#[allow(unused_variables, unused_mut, unused_unsafe, clippy::all)]
#[inline(always)]
pub(crate) unsafe fn nm_dispatch_bun_ffi(ctx: &NmCtx, module_name: &str, method_name: &str) -> f64 {
    let NmCtx {
        obj,
        args_ptr,
        args_len,
        assert_skip_prototype,
    } = *ctx;
    let _ = (obj, assert_skip_prototype);
    if !matches!(module_name, "bun:ffi" | "ffi" | "ffi.default") {
        return NOT_RUN;
    }
    match crate::bun_ffi::dispatch(module_name, method_name, args_ptr, args_len) {
        Some(v) => v,
        None => NOT_RUN,
    }
}

/// `"bun"` module shim pack (#6560). Callable exports; `stdin`/`stdout`/
/// `stderr` are property reads handled in `native_module.rs`, and
/// `pathToFileURL`/`fileURLToPath` alias the `node:url` implementations.
#[allow(clippy::all)]
#[inline(always)]
pub(crate) unsafe fn nm_dispatch_bun(ctx: &NmCtx, module_name: &str, method_name: &str) -> f64 {
    let NmCtx {
        obj,
        args_ptr,
        args_len,
        assert_skip_prototype,
    } = *ctx;
    let _ = (obj, args_ptr, args_len, assert_skip_prototype);
    nm_general_closures!(
        obj,
        args_ptr,
        args_len,
        arg,
        i32_arg,
        bool_to_f64,
        str_to_f64,
        pack_args,
        pack_args_from,
        bool_tag,
        ptr_addr,
        optional_ptr_addr,
        _arg_event_ptr,
        arg_bits,
        _arg_closure_ptr,
        ptr_to_f64,
        typed_kind
    );
    match (module_name, method_name) {
        ("bun:jsc", "heapStats") => crate::bun_compat::js_bun_jsc_heap_stats(arg(0)),
        ("bun", "spawn") => crate::bun_compat::js_bun_spawn(arg(0), arg(1)),
        ("bun", "plugin") => crate::bun_compat::js_bun_plugin(arg(0)),
        ("bun", "Terminal") => crate::bun_compat::js_bun_terminal_new(arg(0)),
        ("bun", "serve") => {
            let ptr =
                crate::value::JS_NATIVE_HTTP_DISPATCH.load(std::sync::atomic::Ordering::SeqCst);
            if ptr.is_null() {
                f64::from_bits(JSValue::undefined().bits())
            } else {
                let dispatch: unsafe extern "C" fn(
                    *const u8,
                    usize,
                    *const u8,
                    usize,
                    *const f64,
                    usize,
                ) -> f64 = std::mem::transmute(ptr);
                dispatch(
                    module_name.as_ptr(),
                    module_name.len(),
                    method_name.as_ptr(),
                    method_name.len(),
                    args_ptr,
                    args_len,
                )
            }
        }
        ("bun", "listen" | "connect") => {
            let ptr =
                crate::value::JS_NATIVE_BUN_TCP_DISPATCH.load(std::sync::atomic::Ordering::SeqCst);
            if ptr.is_null() {
                f64::from_bits(JSValue::undefined().bits())
            } else {
                let dispatch: unsafe extern "C" fn(*const u8, usize, *const f64, usize) -> f64 =
                    std::mem::transmute(ptr);
                dispatch(method_name.as_ptr(), method_name.len(), args_ptr, args_len)
            }
        }
        ("bun", "stringWidth") => crate::bun_compat::js_bun_string_width(arg(0), arg(1)),
        ("bun", "hash") => crate::bun_compat::js_bun_hash(arg(0), arg(1)),
        ("bun", "deepEquals") => crate::bun_compat::js_bun_deep_equals(arg(0), arg(1), arg(2)),
        ("bun", "stripANSI") => crate::bun_compat::js_bun_strip_ansi(arg(0)),
        ("bun", "wrapAnsi") => crate::bun_compat::js_bun_wrap_ansi(arg(0), arg(1), arg(2)),
        ("bun", "which") => crate::bun_compat::js_bun_which(arg(0), arg(1)),
        ("bun", "sleep") => crate::bun_compat::js_bun_sleep(arg(0)),
        ("bun", "sleepSync") => crate::bun_compat::js_bun_sleep_sync(arg(0)),
        ("bun", "zstdDecompress") => crate::bun_compat::js_bun_zstd_decompress(arg(0)),
        ("bun", "zstdDecompressSync") => crate::bun_compat::js_bun_zstd_decompress_sync(arg(0)),
        ("bun", "gc") => crate::bun_compat::js_bun_gc(arg(0)),
        ("bun", "generateHeapSnapshot") => {
            crate::bun_compat::js_bun_generate_heap_snapshot(arg(0), arg(1))
        }
        ("bun", "file") => crate::bun_compat::js_bun_file(arg(0)),
        ("bun", "write") => crate::bun_compat::js_bun_write(arg(0), arg(1)),
        ("bun", "Glob") => crate::bun_compat::js_bun_glob_new(arg(0)),
        ("bun", "unsupported") => crate::bun_compat::js_bun_unsupported(arg(0)),
        ("bun", "pathToFileURL") => crate::url_hooks::url_path_to_file_url(arg(0), arg(1)),
        ("bun", "fileURLToPath") => crate::url_hooks::url_file_url_to_path(arg(0), arg(1)),
        ("bun.ant", "getPeerUid") => crate::bun_compat::js_bun_ant_get_peer_uid(arg(0)),
        ("bun.ant", "getPeerPid") => crate::bun_compat::js_bun_ant_get_peer_pid(arg(0)),
        ("bun.ant", "memoryPressureLevel") => crate::bun_compat::js_bun_ant_memory_pressure_level(),
        _ => NOT_RUN,
    }
}

#[allow(
    unused_variables,
    unused_mut,
    unused_unsafe,
    clippy::let_and_return,
    clippy::all
)]
#[inline(always)]
pub(crate) unsafe fn nm_dispatch_buffer(ctx: &NmCtx, module_name: &str, method_name: &str) -> f64 {
    let NmCtx {
        obj,
        args_ptr,
        args_len,
        assert_skip_prototype,
    } = *ctx;
    let _ = (obj, args_ptr, args_len, assert_skip_prototype);
    nm_general_closures!(
        obj,
        args_ptr,
        args_len,
        arg,
        i32_arg,
        bool_to_f64,
        str_to_f64,
        pack_args,
        pack_args_from,
        bool_tag,
        ptr_addr,
        optional_ptr_addr,
        _arg_event_ptr,
        arg_bits,
        _arg_closure_ptr,
        ptr_to_f64,
        typed_kind
    );
    match (module_name, method_name) {
        ("buffer.Buffer", "from") => {
            let data = arg(0);
            let second = JSValue::from_bits(arg(1).to_bits());
            let second_is_offset = args_len >= 2
                && !second.is_undefined()
                && !second.is_null()
                && !second.is_string()
                && !second.is_short_string();
            let buf = if args_len >= 3 || second_is_offset {
                let len = if args_len >= 3 { i32_arg(2) } else { -1 };
                crate::buffer::js_buffer_from_arraybuffer_slice(
                    data.to_bits() as i64,
                    i32_arg(1),
                    len,
                )
            } else {
                let enc = if args_len >= 2 {
                    crate::buffer::js_encoding_tag_from_value(arg(1))
                } else {
                    0
                };
                crate::buffer::js_buffer_from_value(data.to_bits() as i64, enc)
            };
            ptr_to_f64(buf as *const u8)
        }
        ("buffer.Buffer", "alloc") => {
            let size = crate::buffer::js_buffer_validate_size(arg(0));
            let buf = if args_len >= 2 {
                crate::buffer::js_buffer_alloc_fill_value(size, arg(1), arg(2))
            } else {
                crate::buffer::js_buffer_alloc(size, 0)
            };
            ptr_to_f64(buf as *const u8)
        }
        ("buffer.Buffer", "allocUnsafe") => {
            let size = crate::buffer::js_buffer_validate_size(arg(0));
            let buf = crate::buffer::js_buffer_alloc_unsafe(size);
            ptr_to_f64(buf as *const u8)
        }
        ("buffer.Buffer", "allocUnsafeSlow") => {
            ptr_to_f64(crate::buffer::js_buffer_alloc_unsafe_slow(arg(0)) as *const u8)
        }
        ("buffer.Buffer", "concat") => {
            crate::buffer::js_buffer_validate_concat_list(arg(0));
            let arr = ptr_addr(arg(0)) as *const crate::array::ArrayHeader;
            let buf = if args_len >= 2 {
                crate::buffer::js_buffer_concat_with_length(arr, arg(1))
            } else {
                crate::buffer::js_buffer_concat(arr)
            };
            ptr_to_f64(buf as *const u8)
        }
        ("buffer.Buffer", "copyBytesFrom") => {
            let buf = crate::buffer::js_buffer_copy_bytes_from(arg(0), arg(1), arg(2));
            ptr_to_f64(buf as *const u8)
        }
        ("buffer.Buffer", "of") => {
            let arr = pack_args();
            ptr_to_f64(crate::buffer::js_buffer_from_array(arr) as *const u8)
        }
        ("buffer.Buffer", "isBuffer") => bool_to_f64(crate::buffer::js_buffer_is_node_buffer(
            arg(0).to_bits() as i64,
        )),
        ("buffer.Buffer", "isEncoding") => {
            bool_to_f64(crate::buffer::js_buffer_is_encoding(arg(0)))
        }
        ("buffer.Buffer", "byteLength") => {
            crate::buffer::js_buffer_byte_length_value(arg(0), arg(1)) as f64
        }
        ("buffer.Buffer", "compare") => {
            let a = ptr_addr(arg(0));
            let b = ptr_addr(arg(1));
            if crate::buffer::is_registered_buffer(a) && crate::buffer::is_registered_buffer(b) {
                crate::buffer::js_buffer_compare(
                    a as *const crate::buffer::BufferHeader,
                    b as *const crate::buffer::BufferHeader,
                ) as f64
            } else {
                0.0
            }
        }
        ("buffer", "isAscii") => crate::buffer::js_buffer_is_ascii(arg(0)),
        ("buffer", "isUtf8") => crate::buffer::js_buffer_is_utf8(arg(0)),
        ("buffer", "atob" | "btoa") if args_len == 0 => {
            crate::fs::validate::throw_type_error_with_code(
                "The \"input\" argument must be specified",
                "ERR_MISSING_ARGS",
            )
        }
        ("buffer", "atob") => crate::value::js_nanbox_string(crate::string::js_atob(arg(0)) as i64),
        ("buffer", "btoa") => crate::value::js_nanbox_string(crate::string::js_btoa(arg(0)) as i64),
        ("buffer", "resolveObjectURL") => {
            crate::object::global_fetch::call_buffer_resolve_object_url(arg(0))
        }
        ("buffer", "transcode") => {
            ptr_to_f64(crate::buffer::js_buffer_transcode(arg(0), arg(1), arg(2)) as *const u8)
        }

        // ── process EventEmitter API ──
        _ => NOT_RUN,
    }
}

/// The kinds `spawn` and `spawnSync` accept, in the order Node checks them.
fn check_spawn_arguments(arguments: &dyn Fn(usize) -> f64, sync: bool) {
    crate::child_process::cp_validate_command(arguments(0), "file");
    crate::child_process::js_child_process_validate_spawn_args(arguments(1), sync as i32, 0);
    crate::child_process::js_child_process_validate_options(arguments(2), sync as i32, 0);
}

#[allow(
    unused_variables,
    unused_mut,
    unused_unsafe,
    clippy::let_and_return,
    clippy::all
)]
#[inline(always)]
pub(crate) unsafe fn nm_dispatch_child_process(
    ctx: &NmCtx,
    module_name: &str,
    method_name: &str,
) -> f64 {
    let NmCtx {
        obj,
        args_ptr,
        args_len,
        assert_skip_prototype,
    } = *ctx;
    let _ = (obj, args_ptr, args_len, assert_skip_prototype);
    nm_general_closures!(
        obj,
        args_ptr,
        args_len,
        arg,
        i32_arg,
        bool_to_f64,
        str_to_f64,
        pack_args,
        pack_args_from,
        bool_tag,
        ptr_addr,
        optional_ptr_addr,
        _arg_event_ptr,
        arg_bits,
        _arg_closure_ptr,
        ptr_to_f64,
        typed_kind
    );
    // A check can run a getter of the options, so the arguments are read back
    // from roots.
    let scope = crate::gc::RuntimeHandleScope::new();
    let held = [0, 1, 2, 3].map(|n| scope.root_nanbox_f64(arg(n)));
    let arg = |n: usize| held[n].get_nanbox_f64();
    match (module_name, method_name) {
        // The entry points take the command as a raw string: its kind, and that
        // of the other arguments, is checked before, as at a direct call.
        ("child_process", "spawn") => {
            check_spawn_arguments(&arg, false);
            let cmd = crate::string::js_string_materialize_to_heap(arg(0)) as i64;
            crate::child_process::reactor::js_child_process_spawn_streams(cmd, arg(1), arg(2))
        }
        ("child_process", "spawnSync") => {
            check_spawn_arguments(&arg, true);
            let cmd = crate::string::js_string_materialize_to_heap(arg(0));
            let result = crate::child_process::js_child_process_spawn_sync(cmd, arg(1), arg(2));
            ptr_to_f64(result as *const u8)
        }
        ("child_process", "execSync") => {
            crate::child_process::cp_validate_command(arg(0), "command");
            let cmd = crate::string::js_string_materialize_to_heap(arg(0));
            crate::child_process::js_child_process_exec_sync(cmd, arg(1))
        }
        ("child_process", "exec") => {
            crate::child_process::cp_validate_command(arg(0), "command");
            let cmd = crate::string::js_string_materialize_to_heap(arg(0));
            crate::child_process::js_child_process_exec(cmd, arg(1), arg(2))
        }
        ("child_process", "execFile") => {
            crate::child_process::cp_validate_command(arg(0), "file");
            crate::child_process::js_child_process_validate_args(arg(1));
            let file = crate::string::js_string_materialize_to_heap(arg(0)) as i64;
            crate::child_process::js_child_process_exec_file(file, arg(1), arg(2), arg(3))
        }
        ("child_process", "execFileSync") => {
            crate::child_process::cp_validate_command(arg(0), "file");
            crate::child_process::js_child_process_validate_args(arg(1));
            let file = crate::string::js_string_materialize_to_heap(arg(0)) as i64;
            crate::child_process::js_child_process_exec_file_sync(file, arg(1), arg(2))
        }
        ("child_process", "_forkChild") => crate::child_process::js_fork_child(args_len),
        ("child_process", "fork") => {
            crate::child_process::js_child_process_validate_fork_module(arg(0));
            crate::child_process::js_child_process_validate_spawn_args(arg(1), 0, 1);
            crate::child_process::js_child_process_validate_options(arg(2), 0, 1);
            // A Buffer or URL is a module path too.
            let module = crate::value::js_jsvalue_to_string_coerce(arg(0)) as i64;
            crate::child_process::fork::js_child_process_fork(module, arg(1), arg(2))
        }
        _ => NOT_RUN,
    }
}

#[allow(
    unused_variables,
    unused_mut,
    unused_unsafe,
    clippy::let_and_return,
    clippy::all
)]
#[inline(always)]
pub(crate) unsafe fn nm_dispatch_cluster(ctx: &NmCtx, module_name: &str, method_name: &str) -> f64 {
    let NmCtx {
        obj,
        args_ptr,
        args_len,
        assert_skip_prototype,
    } = *ctx;
    let _ = (obj, args_ptr, args_len, assert_skip_prototype);
    nm_general_closures!(
        obj,
        args_ptr,
        args_len,
        arg,
        i32_arg,
        bool_to_f64,
        str_to_f64,
        pack_args,
        pack_args_from,
        bool_tag,
        ptr_addr,
        optional_ptr_addr,
        _arg_event_ptr,
        arg_bits,
        _arg_closure_ptr,
        ptr_to_f64,
        typed_kind
    );
    match (module_name, method_name) {
        ("cluster", "setupPrimary") => crate::cluster::js_cluster_setup_primary(arg(0)),
        ("cluster", "setupMaster") => crate::cluster::js_cluster_setup_primary(arg(0)),
        ("cluster", "fork") => crate::cluster::js_cluster_fork(arg(0)),
        ("cluster", "disconnect") => crate::cluster::js_cluster_disconnect(arg(0)),
        ("cluster", "Worker") => f64::from_bits(JSValue::undefined().bits()),
        // #3687: node:cluster default-import EventEmitter surface.
        ("cluster", "on") | ("cluster", "addListener") => {
            crate::cluster::js_cluster_on(arg(0), arg(1))
        }
        ("cluster", "once") => crate::cluster::js_cluster_once(arg(0), arg(1)),
        ("cluster", "prependListener") => {
            crate::cluster::js_cluster_prepend_listener(arg(0), arg(1))
        }
        ("cluster", "prependOnceListener") => {
            crate::cluster::js_cluster_prepend_once_listener(arg(0), arg(1))
        }
        ("cluster", "emit") => crate::cluster::js_cluster_emit(arg(0), pack_args_from(1)),
        ("cluster", "eventNames") => crate::cluster::js_cluster_event_names(),
        ("cluster", "listeners") => crate::cluster::js_cluster_listeners(arg(0)),
        ("cluster", "rawListeners") => crate::cluster::js_cluster_raw_listeners(arg(0)),
        ("cluster", "setMaxListeners") => crate::cluster::js_cluster_set_max_listeners(arg(0)),
        ("cluster", "getMaxListeners") => crate::cluster::js_cluster_get_max_listeners(),
        ("cluster", "listenerCount") => crate::cluster::js_cluster_listener_count(arg(0), arg(1)),
        ("cluster", "removeListener") | ("cluster", "off") => {
            crate::cluster::js_cluster_remove_listener(arg(0), arg(1))
        }
        ("cluster", "removeAllListeners") => {
            crate::cluster::js_cluster_remove_all_listeners(arg(0), (args_len > 0) as i32)
        }

        // #1577: captured-then-called crypto methods (`const f =
        // crypto.createHash; f(...)`). The impls live in perry-stdlib (which
        // depends on this crate), so route through the dispatcher stdlib
        // registers at startup via `js_set_native_crypto_dispatch`. Null when
        // stdlib isn't linked (e.g. runtime-only tests) → undefined. The
        // `randomFillSync` arm above is handled inline and never reaches here.
        _ => NOT_RUN,
    }
}

#[allow(
    unused_variables,
    unused_mut,
    unused_unsafe,
    clippy::let_and_return,
    clippy::all
)]
#[inline(always)]
pub(crate) unsafe fn nm_dispatch_console(ctx: &NmCtx, module_name: &str, method_name: &str) -> f64 {
    let NmCtx {
        obj,
        args_ptr,
        args_len,
        assert_skip_prototype,
    } = *ctx;
    let _ = (obj, args_ptr, args_len, assert_skip_prototype);
    nm_general_closures!(
        obj,
        args_ptr,
        args_len,
        arg,
        i32_arg,
        bool_to_f64,
        str_to_f64,
        pack_args,
        pack_args_from,
        bool_tag,
        ptr_addr,
        optional_ptr_addr,
        _arg_event_ptr,
        arg_bits,
        _arg_closure_ptr,
        ptr_to_f64,
        typed_kind
    );
    match (module_name, method_name) {
        ("console", "Console") => crate::builtins::js_console_new2(arg(0), arg(1)),
        ("console", "log") => {
            crate::builtins::js_console_log_spread(pack_args());
            f64::from_bits(JSValue::undefined().bits())
        }
        // Node publishes `console.info` / `console.debug` on their own
        // channels; `dirxml` is `this.log(...)`.
        ("console", "info") => {
            crate::builtins::js_console_info_spread(pack_args());
            f64::from_bits(JSValue::undefined().bits())
        }
        ("console", "debug") => {
            crate::builtins::js_console_debug_spread(pack_args());
            f64::from_bits(JSValue::undefined().bits())
        }
        ("console", "dirxml") => {
            crate::builtins::js_console_dirxml_spread(pack_args());
            f64::from_bits(JSValue::undefined().bits())
        }
        ("console", "error") => {
            crate::builtins::js_console_error_spread(pack_args());
            f64::from_bits(JSValue::undefined().bits())
        }
        ("console", "warn") => {
            crate::builtins::js_console_warn_spread(pack_args());
            f64::from_bits(JSValue::undefined().bits())
        }
        ("console", "assert") => {
            crate::builtins::js_console_assert_spread(arg(0), pack_args_from(1) as i64);
            f64::from_bits(JSValue::undefined().bits())
        }
        ("console", "dir") => {
            crate::builtins::js_console_log_dynamic(arg(0));
            f64::from_bits(JSValue::undefined().bits())
        }
        ("console", "trace") => {
            crate::builtins::js_console_trace_spread(pack_args());
            f64::from_bits(JSValue::undefined().bits())
        }
        ("console", "table") => {
            if args_len > 1 {
                crate::builtins::js_console_table_with_properties(arg(0), arg(1));
            } else {
                crate::builtins::js_console_table(arg(0));
            }
            f64::from_bits(JSValue::undefined().bits())
        }
        ("console", "clear") => {
            crate::builtins::js_console_clear();
            f64::from_bits(JSValue::undefined().bits())
        }
        ("console", "count") => {
            crate::builtins::js_console_count_value(arg(0));
            f64::from_bits(JSValue::undefined().bits())
        }
        ("console", "countReset") => {
            crate::builtins::js_console_count_reset_value(arg(0));
            f64::from_bits(JSValue::undefined().bits())
        }
        ("console", "time") => {
            crate::builtins::js_console_time_value(arg(0));
            f64::from_bits(JSValue::undefined().bits())
        }
        ("console", "timeEnd") => {
            crate::builtins::js_console_time_end_value(arg(0));
            f64::from_bits(JSValue::undefined().bits())
        }
        ("console", "timeLog") => {
            if args_len > 1 {
                crate::builtins::js_console_time_log_spread(arg(0), pack_args_from(1));
            } else {
                crate::builtins::js_console_time_log_value(arg(0));
            }
            f64::from_bits(JSValue::undefined().bits())
        }
        ("console", "group") | ("console", "groupCollapsed") => {
            if args_len > 0 {
                crate::builtins::js_console_log_dynamic(arg(0));
            }
            crate::builtins::js_console_group_begin();
            f64::from_bits(JSValue::undefined().bits())
        }
        ("console", "groupEnd") => {
            crate::builtins::js_console_group_end();
            f64::from_bits(JSValue::undefined().bits())
        }
        ("console", "profile") | ("console", "profileEnd") | ("console", "timeStamp") => {
            f64::from_bits(JSValue::undefined().bits())
        }
        ("console", "context") => crate::builtins::js_console_context(arg(0)),
        ("console", "createTask") => crate::builtins::js_console_create_task(arg(0)),
        _ => NOT_RUN,
    }
}

// Certificate is callable with or without new. Both entries create
// a stateless object inheriting the current constructor prototype.
unsafe fn certificate_instance() -> f64 {
    let constructor = crate::object::native_module::crypto_certificate_export(0);
    let prototype = crate::object::js_function_prototype_value_for_read(constructor);
    crate::object::js_object_create(prototype)
}

#[inline(always)]
pub(crate) unsafe fn nm_ctor_crypto(
    module: &str,
    method: &str,
    args: *const f64,
    len: usize,
) -> Option<f64> {
    if module != "crypto" {
        return None;
    }
    match method {
        "Certificate" => Some(certificate_instance()),
        _ if method == "X509Certificate"
            || perry_dispatch::native_callable_exports::CRYPTO_HANDLE_CONSTRUCTORS
                .contains(&method) =>
        {
            Some(super::native_module_crypto_random::stdlib_crypto_call(
                method, args, len,
            ))
        }
        _ => None,
    }
}

#[allow(
    unused_variables,
    unused_mut,
    unused_unsafe,
    clippy::let_and_return,
    clippy::all
)]
#[inline(always)]
pub(crate) unsafe fn nm_dispatch_crypto(ctx: &NmCtx, module_name: &str, method_name: &str) -> f64 {
    let NmCtx {
        obj,
        args_ptr,
        args_len,
        assert_skip_prototype,
    } = *ctx;
    let _ = (obj, args_ptr, args_len, assert_skip_prototype);
    nm_general_closures!(
        obj,
        args_ptr,
        args_len,
        arg,
        i32_arg,
        bool_to_f64,
        str_to_f64,
        pack_args,
        pack_args_from,
        bool_tag,
        ptr_addr,
        optional_ptr_addr,
        _arg_event_ptr,
        arg_bits,
        _arg_closure_ptr,
        ptr_to_f64,
        typed_kind
    );
    match (module_name, method_name) {
        ("crypto", "randomBytes") => {
            super::native_module_crypto_random::random_bytes_call(arg(0), arg(1), args_len as usize)
        }
        ("crypto", "randomFillSync") if args_len >= 1 => {
            super::native_module_crypto_random::random_fill_sync(arg(0), arg(1), arg(2))
        }
        ("crypto", "KeyObject") => crate::fs::validate::throw_type_error_with_code(
            "Class constructor KeyObject cannot be invoked without 'new'",
            "ERR_CONSTRUCT_CALL_REQUIRED",
        ),
        ("crypto", "X509Certificate") => crate::fs::validate::throw_type_error_with_code(
            "Class constructor X509Certificate cannot be invoked without 'new'",
            "ERR_CONSTRUCT_CALL_REQUIRED",
        ),
        ("crypto", "Certificate") => certificate_instance(),
        ("crypto.KeyObject", "from") => {
            super::native_module_crypto_key_object::key_object_from(arg(0))
        }
        ("crypto" | "crypto.webcrypto", "getRandomValues") if args_len >= 1 => {
            let undefined = f64::from_bits(JSValue::undefined().bits());
            super::native_module_crypto_random::random_fill_sync(arg(0), undefined, undefined)
        }
        ("crypto", "createHash") => {
            super::native_module_crypto_random::create_hash_call(args_ptr, args_len)
        }
        ("crypto", "createHmac") => {
            super::native_module_crypto_random::create_hmac_call(args_ptr, args_len)
        }
        // node:vm (createContext via #4050; rest #4079/#4087)
        ("crypto" | "crypto.webcrypto", _) => forwarded(
            super::native_module_crypto_random::stdlib_crypto_call(method_name, args_ptr, args_len),
        ),
        ("crypto.subtle", _) => {
            let ptr = crate::value::JS_NATIVE_WEBCRYPTO_DISPATCH
                .load(std::sync::atomic::Ordering::SeqCst);
            if ptr.is_null() {
                NOT_RUN
            } else {
                let dispatch: unsafe extern "C" fn(*const u8, usize, *const f64, usize) -> f64 =
                    std::mem::transmute(ptr);
                forwarded(dispatch(
                    method_name.as_ptr(),
                    method_name.len(),
                    args_ptr,
                    args_len,
                ))
            }
        }
        // Captured-then-called zlib methods (`const f = zlib.gzip; await f(buf)`,
        // `util.promisify(zlib.gzip)`). Mirrors the crypto arm above — the
        // impls live in perry-stdlib which depends on this crate, so route
        // through the dispatcher stdlib registers at startup via
        // `js_set_native_zlib_dispatch`. Null when stdlib isn't linked.
        ("crypto.Certificate", _) => {
            let qualified: &[u8] = match method_name {
                "verifySpkac" => b"Certificate.verifySpkac",
                "exportPublicKey" => b"Certificate.exportPublicKey",
                "exportChallenge" => b"Certificate.exportChallenge",
                _ => return NOT_RUN,
            };
            let ptr =
                crate::value::JS_NATIVE_CRYPTO_DISPATCH.load(std::sync::atomic::Ordering::SeqCst);
            if ptr.is_null() {
                f64::from_bits(JSValue::undefined().bits())
            } else {
                let dispatch: unsafe extern "C" fn(*const u8, usize, *const f64, usize) -> f64 =
                    std::mem::transmute(ptr);
                dispatch(qualified.as_ptr(), qualified.len(), args_ptr, args_len)
            }
        }

        // #3906: top-level v8 helpers invoked through a bound callable
        // (`const s = v8.serialize; s(x)`). The method-call form
        // (`v8.serialize(x)`) already lowers through the codegen
        // NATIVE_MODULE_TABLE; these arms keep the value-read/bound-call form
        // coherent with the same FFI impls.
        _ => NOT_RUN,
    }
}
