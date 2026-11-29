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
pub(crate) unsafe fn nm_dispatch_module(ctx: &NmCtx, module_name: &str, method_name: &str) -> f64 {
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
        ("module", "createRequire") => crate::module_require::js_module_create_require(arg(0)),
        ("module", "enableCompileCache") => crate::process::js_module_enable_compile_cache(arg(0)),
        ("module", "flushCompileCache") => crate::process::js_module_flush_compile_cache(),
        ("module", "getCompileCacheDir") => crate::process::js_module_get_compile_cache_dir(),
        ("module", "getSourceMapsSupport") => crate::process::js_module_get_source_maps_support(),
        ("module", "findSourceMap") => crate::process::js_module_find_source_map(arg(0)),
        ("module", "isBuiltin") => crate::process::js_module_is_builtin(arg(0)),
        ("module", "Module") => crate::process::js_module_module_new(arg(0), arg(1)),
        ("module", "SourceMap") => crate::process::js_module_source_map_new(arg(0), arg(1)),
        ("module", "_findPath") => crate::process::js_module_find_path(arg(0), arg(1), arg(2)),
        ("module", "_initPaths") => crate::process::js_module_init_paths(),
        ("module", "_load") => crate::process::js_module_load(arg(0), arg(1), arg(2)),
        ("module", "_nodeModulePaths") => crate::process::js_module_node_module_paths(arg(0)),
        ("module", "_preloadModules") => crate::process::js_module_preload_modules(arg(0)),
        ("module", "_resolveFilename") => {
            crate::process::js_module_resolve_filename(arg(0), arg(1), arg(2), arg(3))
        }
        ("module", "_resolveLookupPaths") => {
            crate::process::js_module_resolve_lookup_paths(arg(0), arg(1))
        }
        ("module", "register") => crate::process::js_module_register(arg(0), arg(1), arg(2)),
        ("module", "registerHooks") => crate::process::js_module_register_hooks(arg(0)),
        ("module", "runMain") => crate::object::js_module_run_main(),
        ("module", "setSourceMapsSupport") => {
            crate::process::js_module_set_source_maps_support(arg(0), arg(1))
        }
        ("module", "stripTypeScriptTypes") => {
            crate::process::js_module_strip_typescript_types(arg(0), arg(1))
        }
        ("module", "syncBuiltinESMExports") => crate::object::js_module_sync_builtin_esm_exports(),
        _ => f64::from_bits(JSValue::undefined().bits()),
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
pub(crate) unsafe fn nm_dispatch_net(ctx: &NmCtx, module_name: &str, method_name: &str) -> f64 {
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
        // node:net exports reached as VALUES — `require('net').connect(...)`,
        // `const n = net; n.isIP(...)`, ioredis' `(0, net_1.createConnection)(...)`.
        // Sockets, servers and the IP helpers live in perry-ext-net, which registers
        // this dispatcher from its `net` namespace install (#10429).
        ("net", name) if net_export_routes_to_provider(name) => net_provider_dispatch(ctx, name),
        ("net", "_normalizeArgs") => crate::net_validate::js_net_normalize_args(arg(0)),
        ("net", "_createServerHandle") => crate::net_validate::js_net_create_server_handle_stub(
            arg(0),
            arg(1),
            arg(2),
            arg(3),
            arg(4),
        ),

        // ── perf_hooks module (performance.*) ──
        // Statically lowered at call sites (module_static.rs); these arms
        // also serve the generic namespace-object method-dispatch path.
        _ => f64::from_bits(JSValue::undefined().bits()),
    }
}

/// node:net exports implemented by perry-ext-net (see `nm_dispatch_net`).
fn net_export_routes_to_provider(name: &str) -> bool {
    matches!(
        name,
        "connect"
            | "createConnection"
            | "createServer"
            | "Server"
            | "Socket"
            | "Stream"
            | "isIP"
            | "isIPv4"
            | "isIPv6"
            | "getDefaultAutoSelectFamily"
            | "setDefaultAutoSelectFamily"
            | "getDefaultAutoSelectFamilyAttemptTimeout"
            | "setDefaultAutoSelectFamilyAttemptTimeout"
            | "BlockList"
            | "SocketAddress"
    )
}

/// Forward a node:net export to perry-ext-net's registered dispatcher, or
/// `undefined` when no net provider is linked.
unsafe fn net_provider_dispatch(ctx: &NmCtx, name: &str) -> f64 {
    let ptr = crate::value::JS_NATIVE_NET_DISPATCH.load(std::sync::atomic::Ordering::SeqCst);
    if ptr.is_null() {
        return f64::from_bits(JSValue::undefined().bits());
    }
    let dispatch: crate::value::JsNativeNetDispatchFn = std::mem::transmute(ptr);
    dispatch(name.as_ptr(), name.len(), ctx.args_ptr, ctx.args_len)
}

/// Call a node:net provider entry from the runtime itself (a child
/// process's stdio pipe sockets), or `None` when no net provider is linked.
#[cfg(unix)]
pub(crate) unsafe fn net_provider_call(name: &str, args: &[f64]) -> Option<f64> {
    if crate::value::JS_NATIVE_NET_DISPATCH
        .load(std::sync::atomic::Ordering::SeqCst)
        .is_null()
    {
        return None;
    }
    let ctx = NmCtx {
        obj: std::ptr::null(),
        args_ptr: args.as_ptr(),
        args_len: args.len(),
        assert_skip_prototype: false,
    };
    Some(net_provider_dispatch(&ctx, name))
}

/// Initialize a proven native net base on its existing derived receiver.
/// Only constructor export metadata chooses the family; no receiver name or
/// transport id participates in attachment.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_net_subclass_init(
    receiver: f64,
    options: f64,
    callback: f64,
    server: u32,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver);
    let options = scope.root_nanbox_f64(options);
    let callback = scope.root_nanbox_f64(callback);
    let args = [
        receiver.get_nanbox_f64(),
        options.get_nanbox_f64(),
        callback.get_nanbox_f64(),
    ];
    let ctx = NmCtx {
        obj: std::ptr::null(),
        args_ptr: args.as_ptr(),
        args_len: args.len(),
        assert_skip_prototype: false,
    };
    net_provider_dispatch(
        &ctx,
        if server != 0 {
            "Server.init"
        } else {
            "Socket.init"
        },
    )
}

/// node's `Socket`/`Server` called with a `this` that is an instance (`if
/// (!(this instanceof Socket)) return new Socket(…)` is false): the
/// constructor initializes that receiver and the call returns `undefined`.
/// `None` for any other receiver, which the call answers with a new instance.
///
/// # Safety
/// `callee` is the constructor's live closure; `args` points at `len` rooted
/// argument words.
pub(crate) unsafe fn net_init_receiver(
    callee: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    args: *const f64,
    len: usize,
    server: bool,
) -> Option<f64> {
    let receiver = this.as_f64();
    if !JSValue::from_bits(receiver.to_bits()).is_pointer() {
        return None;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver);
    let constructor = crate::value::js_nanbox_pointer(callee as i64);
    if crate::object::js_instanceof_dynamic(receiver.get_nanbox_f64(), constructor).to_bits()
        != crate::value::TAG_TRUE
    {
        return None;
    }
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    let arg = |n: usize| if n < len { *args.add(n) } else { undefined };
    js_net_subclass_init(receiver.get_nanbox_f64(), arg(0), arg(1), u32::from(server));
    Some(undefined)
}

/// `new` on a bound node:net class value (`const Sock = net.Socket; new Sock()`,
/// pg's function-local `new (require('net')).Socket()`). Registered by
/// `js_nm_install_net`; the classes are provider-owned like the factories.
#[inline(always)]
pub(crate) unsafe fn nm_ctor_net(
    _module: &str,
    method: &str,
    args_ptr: *const f64,
    args_len: usize,
) -> Option<f64> {
    if !matches!(
        method,
        "Socket" | "Stream" | "Server" | "BlockList" | "SocketAddress"
    ) {
        return None;
    }
    let ctx = NmCtx {
        obj: std::ptr::null(),
        args_ptr,
        args_len,
        assert_skip_prototype: false,
    };
    Some(net_provider_dispatch(&ctx, method))
}

/// #6563: node-pty / @lydell/node-pty — one shared bucket (the namespace name
/// is normalized to `node-pty` at creation, and the `.default` alias to the
/// base name in `dispatch_native_module_method`). Only `spawn` is a module
/// export; every other operation is a method on the returned IPty object,
/// dispatched through the generic closure-field path.
#[allow(
    unused_variables,
    unused_mut,
    unused_unsafe,
    clippy::let_and_return,
    clippy::all
)]
#[inline(always)]
pub(crate) unsafe fn nm_dispatch_node_pty(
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
        ("node-pty", "spawn") => crate::pty::js_pty_spawn(arg_bits(0), arg_bits(1), arg_bits(2)),
        _ => f64::from_bits(JSValue::undefined().bits()),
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
pub(crate) unsafe fn nm_dispatch_os(ctx: &NmCtx, module_name: &str, method_name: &str) -> f64 {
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
        ("os", "tmpdir") => str_to_f64(crate::os::js_os_tmpdir()),
        ("os", "homedir") => str_to_f64(crate::os::js_os_homedir()),
        ("os", "platform") => str_to_f64(crate::os::js_os_platform()),
        ("os", "arch") => str_to_f64(crate::os::js_os_arch()),
        ("os", "hostname") => str_to_f64(crate::os::js_os_hostname()),
        ("os", "type") => str_to_f64(crate::os::js_os_type()),
        ("os", "release") => str_to_f64(crate::os::js_os_release()),
        ("os", "eol") => str_to_f64(crate::os::js_os_eol()),
        ("os", "devNull") => str_to_f64(crate::os::js_os_dev_null()),
        ("os", "totalmem") => crate::os::js_os_totalmem(),
        ("os", "freemem") => crate::os::js_os_freemem(),
        ("os", "uptime") => crate::os::js_os_uptime(),
        ("os", "availableParallelism") => crate::os::js_os_available_parallelism(),
        ("os", "endianness") => str_to_f64(crate::os::js_os_endianness()),
        ("os", "machine") => str_to_f64(crate::os::js_os_machine()),
        ("os", "loadavg") => {
            f64::from_bits(JSValue::pointer(crate::os::js_os_loadavg() as *const u8).bits())
        }
        ("os", "version") => str_to_f64(crate::os::js_os_version()),
        ("os", "cpus") => {
            f64::from_bits(JSValue::pointer(crate::os::js_os_cpus() as *const u8).bits())
        }
        ("os", "networkInterfaces") => f64::from_bits(
            JSValue::pointer(crate::os::js_os_network_interfaces() as *const u8).bits(),
        ),
        ("os", "userInfo") => {
            // #3004 — honor a runtime `options.encoding === "buffer"` value
            // (variable / function-return / computed-key options object).
            let opts_bits = arg(0).to_bits() as i64;
            f64::from_bits(
                JSValue::pointer(crate::os::js_os_user_info_options(opts_bits) as *const u8).bits(),
            )
        }
        ("os", "getPriority") => crate::os::js_os_get_priority(arg(0)),
        ("os", "setPriority") => crate::os::js_os_set_priority(arg(0), arg(1)),

        // ── path module (args are NaN-boxed strings → extract raw StringHeader ptr) ──
        _ => f64::from_bits(JSValue::undefined().bits()),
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
pub(crate) unsafe fn nm_dispatch_path(ctx: &NmCtx, module_name: &str, method_name: &str) -> f64 {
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
    let require_path_str_ptr = |n: usize| -> *const crate::StringHeader {
        if n < args_len {
            let v = arg(n);
            let ptr = crate::string::js_string_materialize_to_heap(v);
            if !ptr.is_null() {
                return ptr;
            }
        }
        crate::path::throw_invalid_path_arg_type()
    };
    let optional_path_str_ptr = |n: usize| -> *const crate::StringHeader {
        if n >= args_len {
            return std::ptr::null();
        }
        let v = arg(n);
        let jsv = JSValue::from_bits(v.to_bits());
        if jsv.is_undefined() {
            return std::ptr::null();
        }
        let ptr = crate::string::js_string_materialize_to_heap(v);
        if !ptr.is_null() {
            return ptr;
        }
        crate::path::throw_invalid_path_arg_type()
    };
    let path_join_value = |win32: bool| -> f64 {
        let args: &[f64] = if args_len == 0 || args_ptr.is_null() {
            &[]
        } else {
            std::slice::from_raw_parts(args_ptr, args_len)
        };
        str_to_f64(if win32 {
            crate::path::join::win32_join_values(args)
        } else {
            crate::path::join::posix_join_values(args)
        })
    };
    let path_resolve_value = |win32: bool| -> f64 {
        let mut result = if args_len == 0 {
            crate::string::js_string_from_bytes(b".".as_ptr(), 1)
        } else {
            require_path_str_ptr(0) as *mut crate::StringHeader
        };
        for i in 1..args_len {
            let segment = require_path_str_ptr(i);
            result = if win32 {
                crate::path::js_path_win32_resolve_join(result, segment)
            } else {
                crate::path::js_path_posix_resolve_join(result, segment)
            };
        }
        if win32 {
            str_to_f64(crate::path::js_path_win32_resolve(result))
        } else {
            str_to_f64(crate::path::js_path_posix_resolve(result))
        }
    };
    let path_basename_value = |win32: bool| -> f64 {
        let path = require_path_str_ptr(0);
        let ext = optional_path_str_ptr(1);
        if win32 {
            if ext.is_null() {
                str_to_f64(crate::path::js_path_win32_basename(path))
            } else {
                str_to_f64(crate::path::js_path_win32_basename_ext(path, ext))
            }
        } else if ext.is_null() {
            str_to_f64(crate::path::js_path_posix_basename(path))
        } else {
            str_to_f64(crate::path::js_path_posix_basename_ext(path, ext))
        }
    };
    match (module_name, method_name) {
        // Default `path.*` — platform semantics (Node: `path === path.win32`
        // on Windows). The direct `crate::path::js_path_*` calls below are
        // themselves platform-dispatching; the closure-based arms select the
        // family with `cfg!(windows)`.
        ("path", "dirname") => str_to_f64(crate::path::js_path_dirname(require_path_str_ptr(0))),
        ("path", "basename") => path_basename_value(cfg!(windows)),
        ("path", "extname") => str_to_f64(crate::path::js_path_extname(require_path_str_ptr(0))),
        ("path", "normalize") => {
            str_to_f64(crate::path::js_path_normalize(require_path_str_ptr(0)))
        }
        ("path", "resolve") => path_resolve_value(cfg!(windows)),
        ("path", "join") => path_join_value(cfg!(windows)),
        ("path", "relative") => str_to_f64(crate::path::js_path_relative(
            require_path_str_ptr(0),
            require_path_str_ptr(1),
        )),
        ("path", "isAbsolute") => {
            bool_to_f64(crate::path::js_path_is_absolute(require_path_str_ptr(0)))
        }
        ("path", "toNamespacedPath") => crate::path::js_path_to_namespaced_path_value(arg(0)),
        ("path", "_makeLong") => crate::path::js_path_to_namespaced_path_value(arg(0)),
        ("path", "matchesGlob") => bool_to_f64(crate::path::js_path_matches_glob(
            require_path_str_ptr(0),
            require_path_str_ptr(1),
        )),
        ("path", "parse") => f64::from_bits(
            JSValue::pointer(crate::path::js_path_parse(require_path_str_ptr(0)) as *const u8)
                .bits(),
        ),
        ("path", "format") => str_to_f64(crate::path::js_path_format(arg(0))),

        // #1740: dynamic sub-namespace method dispatch — `path[k].method(...)`
        // where `k` resolves to "win32"/"posix" at runtime. `path[k].sep`
        // (property reads) already worked, but method calls landed here with
        // module_name "path.win32" / "path.posix" and no matching arm, so they
        // returned undefined. win32 routes to the `js_path_win32_*` family;
        // posix routes to the pinned `js_path_posix_*` family (the base
        // `js_path_*` family is platform-dispatching, so it can no longer
        // stand in for explicit posix). On Windows targets the static
        // `path.posix.X()` forms also lower to these arms (see
        // `dispatch_path_subnamespace` in perry-hir).
        ("path.win32", "dirname") => {
            str_to_f64(crate::path::js_path_win32_dirname(require_path_str_ptr(0)))
        }
        ("path.win32", "basename") => path_basename_value(true),
        ("path.win32", "extname") => {
            str_to_f64(crate::path::js_path_win32_extname(require_path_str_ptr(0)))
        }
        ("path.win32", "normalize") => str_to_f64(crate::path::js_path_win32_normalize(
            require_path_str_ptr(0),
        )),
        ("path.win32", "resolve") => path_resolve_value(true),
        ("path.win32", "join") => path_join_value(true),
        ("path.win32", "relative") => str_to_f64(crate::path::js_path_win32_relative(
            require_path_str_ptr(0),
            require_path_str_ptr(1),
        )),
        ("path.win32", "toNamespacedPath") => {
            crate::path::js_path_win32_to_namespaced_path_value(arg(0))
        }
        ("path.win32", "_makeLong") => crate::path::js_path_win32_to_namespaced_path_value(arg(0)),
        ("path.win32", "isAbsolute") => bool_to_f64(crate::path::js_path_win32_is_absolute(
            require_path_str_ptr(0),
        )),
        ("path.win32", "matchesGlob") => bool_to_f64(crate::path::js_path_win32_matches_glob(
            require_path_str_ptr(0),
            require_path_str_ptr(1),
        )),
        ("path.win32", "parse") => {
            ptr_to_f64(crate::path::js_path_win32_parse(require_path_str_ptr(0)) as *const u8)
        }
        ("path.win32", "format") => str_to_f64(crate::path::js_path_win32_format(arg(0))),
        ("path.posix", "dirname") => {
            str_to_f64(crate::path::js_path_posix_dirname(require_path_str_ptr(0)))
        }
        ("path.posix", "basename") => path_basename_value(false),
        ("path.posix", "extname") => {
            str_to_f64(crate::path::js_path_posix_extname(require_path_str_ptr(0)))
        }
        ("path.posix", "normalize") => str_to_f64(crate::path::js_path_posix_normalize(
            require_path_str_ptr(0),
        )),
        ("path.posix", "resolve") => path_resolve_value(false),
        ("path.posix", "join") => path_join_value(false),
        ("path.posix", "relative") => str_to_f64(crate::path::js_path_posix_relative(
            require_path_str_ptr(0),
            require_path_str_ptr(1),
        )),
        ("path.posix", "toNamespacedPath") => {
            crate::path::js_path_posix_to_namespaced_path_value(arg(0))
        }
        ("path.posix", "_makeLong") => crate::path::js_path_posix_to_namespaced_path_value(arg(0)),
        ("path.posix", "isAbsolute") => bool_to_f64(crate::path::js_path_posix_is_absolute(
            require_path_str_ptr(0),
        )),
        ("path.posix", "matchesGlob") => bool_to_f64(crate::path::js_path_posix_matches_glob(
            require_path_str_ptr(0),
            require_path_str_ptr(1),
        )),
        ("path.posix", "parse") => {
            ptr_to_f64(crate::path::js_path_posix_parse(require_path_str_ptr(0)) as *const u8)
        }
        ("path.posix", "format") => str_to_f64(crate::path::js_path_posix_format(arg(0))),

        // ── util module ──
        _ => f64::from_bits(JSValue::undefined().bits()),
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
pub(crate) unsafe fn nm_dispatch_perf(ctx: &NmCtx, module_name: &str, method_name: &str) -> f64 {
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
        ("perf_hooks", "now") => crate::date::js_performance_now(),
        ("perf_hooks", "mark") => crate::perf_hook_slots::js_perf_mark(arg(0), arg(1)),
        ("perf_hooks", "measure") => {
            crate::perf_hook_slots::js_perf_measure(arg(0), arg(1), arg(2))
        }
        ("perf_hooks", "getEntries") => crate::perf_hook_slots::js_perf_get_entries(),
        ("perf_hooks", "getEntriesByType") => {
            crate::perf_hook_slots::js_perf_get_entries_by_type(arg(0))
        }
        ("perf_hooks", "getEntriesByName") => {
            crate::perf_hook_slots::js_perf_get_entries_by_name(arg(0), arg(1))
        }
        ("perf_hooks", "clearMarks") => crate::perf_hook_slots::js_perf_clear_marks(arg(0)),
        ("perf_hooks", "clearMeasures") => crate::perf_hook_slots::js_perf_clear_measures(arg(0)),
        ("perf_hooks", "eventLoopUtilization") => {
            crate::perf_hook_slots::js_perf_event_loop_utilization(arg(0), arg(1))
        }
        ("perf_hooks", "toJSON") => crate::perf_hook_slots::js_perf_to_json(),
        ("perf_hooks", "clearResourceTimings") => {
            crate::perf_hook_slots::js_perf_clear_resource_timings()
        }
        ("perf_hooks", "setResourceTimingBufferSize") => {
            crate::perf_hook_slots::js_perf_set_resource_timing_buffer_size(arg(0))
        }
        ("perf_hooks", "markResourceTiming") => {
            crate::perf_hook_slots::js_perf_mark_resource_timing(
                arg(0),
                arg(1),
                arg(2),
                arg(3),
                arg(4),
                arg(5),
                arg(6),
                arg(7),
            )
        }
        ("perf_hooks", "timerify") => crate::perf_hook_slots::js_perf_timerify(arg(0), arg(1)),
        ("perf_hooks", "monitorEventLoopDelay") => {
            crate::perf_hook_slots::js_perf_monitor_event_loop_delay(arg(0))
        }
        ("perf_hooks", "createHistogram") => {
            crate::perf_hook_slots::js_perf_create_histogram(arg(0))
        }

        // ── PerformanceObserver instance (perf_observer) ──
        // The registry index lives in field[1] of the namespace object; the
        // runtime fns re-derive it from the object value.
        ("perf_observer", "observe") => {
            let obs_val = crate::value::js_nanbox_pointer(obj as i64);
            crate::perf_hook_slots::js_perf_observer_observe(obs_val, arg(0))
        }
        ("perf_observer", "disconnect") => {
            let obs_val = crate::value::js_nanbox_pointer(obj as i64);
            crate::perf_hook_slots::js_perf_observer_disconnect(obs_val)
        }
        ("perf_observer", "takeRecords") => {
            let obs_val = crate::value::js_nanbox_pointer(obj as i64);
            crate::perf_hook_slots::js_perf_observer_take_records(obs_val)
        }

        // ── PerformanceObserverEntryList (the callback `list` arg) ──
        ("perf_observer_list", "getEntries") => crate::perf_hook_slots::current_list_get_entries(),
        ("perf_observer_list", "getEntriesByType") => {
            crate::perf_hook_slots::validate_perf_list_filter_arg(arg(0), "type", args_len == 0);
            crate::perf_hook_slots::current_list_get_by_type(arg(0))
        }
        ("perf_observer_list", "getEntriesByName") => {
            crate::perf_hook_slots::validate_perf_list_filter_arg(arg(0), "name", args_len == 0);
            crate::perf_hook_slots::current_list_get_by_name(arg(0))
        }

        // ── Histogram instance methods ──
        // `record`/`recordDelta`/`add`/`reset`/`percentile*`/`toJSON`, plus the
        // ELD `enable`/`disable` lifecycle, all re-derive the instance from the
        // receiver (`perf_histogram::histogram_method`).
        ("perf_histogram", _) => {
            let args: &[f64] = if args_ptr.is_null() || args_len == 0 {
                &[]
            } else {
                std::slice::from_raw_parts(args_ptr, args_len)
            };
            crate::perf_hook_slots::histogram_method(obj, method_name, args)
                .unwrap_or_else(|| f64::from_bits(JSValue::undefined().bits()))
        }

        // ── timers module ──
        _ => f64::from_bits(JSValue::undefined().bits()),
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
pub(crate) unsafe fn nm_dispatch_process(ctx: &NmCtx, module_name: &str, method_name: &str) -> f64 {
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
        ("process", "on") => crate::os_hook_slots::js_process_on(arg_bits(0), arg_bits(1)),
        ("process", "addListener") => {
            crate::os_hook_slots::js_process_add_listener(arg_bits(0), arg_bits(1))
        }
        ("process", "once") => crate::os_hook_slots::js_process_once(arg_bits(0), arg_bits(1)),
        ("process", "prependListener") => {
            crate::os_hook_slots::js_process_prepend_listener(arg_bits(0), arg_bits(1))
        }
        ("process", "prependOnceListener") => {
            crate::os_hook_slots::js_process_prepend_once_listener(arg_bits(0), arg_bits(1))
        }
        ("process", "emit") => {
            crate::os_hook_slots::js_process_emit(arg_bits(0), pack_args_from(1))
        }
        ("process", "removeListener") => {
            crate::os_hook_slots::js_process_remove_listener(arg_bits(0), arg_bits(1))
        }
        ("process", "off") => crate::os_hook_slots::js_process_off(arg_bits(0), arg_bits(1)),
        ("process", "removeAllListeners") => {
            crate::os_hook_slots::js_process_remove_all_listeners(arg_bits(0))
        }
        ("process", "listenerCount") => {
            crate::os_hook_slots::js_process_listener_count(arg_bits(0), arg_bits(1))
        }
        ("process", "listeners") => {
            ptr_to_f64(crate::os_hook_slots::js_process_listeners(arg_bits(0)) as *const u8)
        }
        ("process", "rawListeners") => {
            ptr_to_f64(crate::os_hook_slots::js_process_raw_listeners(arg_bits(0)) as *const u8)
        }
        ("process", "eventNames") => {
            ptr_to_f64(crate::os_hook_slots::js_process_event_names() as *const u8)
        }
        ("process", "setMaxListeners") => {
            crate::os_hook_slots::js_process_set_max_listeners(arg(0))
        }
        ("process", "getMaxListeners") => crate::os_hook_slots::js_process_get_max_listeners(),
        ("process", "send") => {
            crate::process::process_ipc_send_call(arg(0), arg(1), arg(2), arg(3))
        }
        ("process", "disconnect") => crate::process::process_ipc_disconnect_call(),
        ("process", "emitWarning") => {
            crate::process::js_process_emit_warning(arg(0), arg(1), arg(2));
            f64::from_bits(crate::value::TAG_UNDEFINED)
        }
        ("process", "getBuiltinModule") => crate::process::js_process_get_builtin_module(arg(0)),
        ("process", "execve") => crate::process::js_process_execve(arg(0), arg(1), arg(2)),
        ("process", "cwd") => str_to_f64(crate::os::js_process_cwd()),
        ("process", "uptime") => crate::os::js_process_uptime(),
        ("process", "memoryUsage") => crate::process::js_process_memory_usage(),
        ("process", "threadCpuUsage") => crate::process::js_process_thread_cpu_usage(arg(0)),
        ("process", "availableMemory") => crate::process::js_process_available_memory(),
        ("process", "constrainedMemory") => crate::process::js_process_constrained_memory(),
        ("process", "resourceUsage") => crate::process::js_process_resource_usage(),
        ("process", "getActiveResourcesInfo") => crate::process::js_process_active_resources_info(),
        ("process", "binding") => crate::process::js_process_binding(arg(0)),
        ("process", "_linkedBinding") => crate::process::js_process_linked_binding(arg(0)),
        ("process", "dlopen") => crate::process::js_process_dlopen(arg(0), arg(1), arg(2)),
        ("process", "_rawDebug") => crate::process::js_process_raw_debug(),
        ("process", "_debugProcess") => crate::process::js_process_debug_process(),
        ("process", "_debugEnd") => crate::process::js_process_debug_end(),
        ("process", "_startProfilerIdleNotifier") => {
            crate::process::js_process_start_profiler_idle_notifier()
        }
        ("process", "_stopProfilerIdleNotifier") => {
            crate::process::js_process_stop_profiler_idle_notifier()
        }
        ("process", "reallyExit") => crate::process::js_process_really_exit(),
        ("process", "_fatalException") => {
            crate::process::js_process_fatal_exception(arg(0), arg(1))
        }
        ("process", "_tickCallback") => crate::process::js_process_tick_callback(),
        ("process", "_getActiveHandles") => crate::process::js_process_get_active_handles(),
        ("process", "_getActiveRequests") => crate::process::js_process_get_active_requests(),
        ("process", "openStdin") => crate::process::js_process_open_stdin(),
        ("process", "_kill") => crate::process::js_process_internal_kill(),
        ("process", "getuid") => crate::process::js_process_getuid(),
        ("process", "geteuid") => crate::process::js_process_geteuid(),
        ("process", "getgid") => crate::process::js_process_getgid(),
        ("process", "getegid") => crate::process::js_process_getegid(),
        ("process", "sourceMapsEnabled") => crate::process::js_process_source_maps_enabled(),
        ("process", "setSourceMapsEnabled") => {
            crate::process::js_process_set_source_maps_enabled(arg(0))
        }
        ("process", "ref") => crate::process::js_process_ref(arg(0)),
        ("process", "unref") => crate::process::js_process_unref(arg(0)),
        ("process", "hasUncaughtExceptionCaptureCallback") => {
            crate::process::js_process_has_uncaught_exception_capture_callback()
        }
        ("process", "setUncaughtExceptionCaptureCallback") => {
            crate::process::js_process_set_uncaught_exception_capture_callback(arg(0))
        }
        ("process", "addUncaughtExceptionCaptureCallback") => {
            crate::process::js_process_add_uncaught_exception_capture_callback(arg(0))
        }
        ("process", "nextTick") => {
            // Validate the callback and forward trailing args (#3046).
            unsafe {
                crate::process::tick_args::js_process_next_tick(arg_bits(0), pack_args_from(1))
            };
            f64::from_bits(crate::value::TAG_UNDEFINED)
        }
        ("process", "chdir") => {
            // #3043 — route dynamic/method-value chdir calls through the
            // full-value validator (matching the static codegen path) so a
            // non-string argument throws TypeError [ERR_INVALID_ARG_TYPE]
            // instead of silently no-oping on a null string pointer.
            unsafe {
                crate::process::js_process_chdir_jsv(arg(0));
            }
            f64::from_bits(crate::value::TAG_UNDEFINED)
        }
        ("process", "loadEnvFile") => {
            crate::process::js_process_load_env_file(arg(0));
            f64::from_bits(crate::value::TAG_UNDEFINED)
        }
        // #3712: node:http module-level header validation helpers. These mirror
        // Node's `validateHeaderName` / `validateHeaderValue` (lib/_http_common
        // + lib/_http_outgoing): on invalid input they throw the matching error
        // codes, otherwise they return undefined.
        ("process", "getgroups") => crate::process::js_process_getgroups(),
        ("process", "setuid") => {
            crate::process::js_process_setuid(arg(0));
            f64::from_bits(crate::value::TAG_UNDEFINED)
        }
        ("process", "seteuid") => {
            crate::process::js_process_seteuid(arg(0));
            f64::from_bits(crate::value::TAG_UNDEFINED)
        }
        ("process", "setgid") => {
            crate::process::js_process_setgid(arg(0));
            f64::from_bits(crate::value::TAG_UNDEFINED)
        }
        ("process", "setegid") => {
            crate::process::js_process_setegid(arg(0));
            f64::from_bits(crate::value::TAG_UNDEFINED)
        }
        ("process", "setgroups") => {
            crate::process::js_process_setgroups(arg(0));
            f64::from_bits(crate::value::TAG_UNDEFINED)
        }
        ("process", "initgroups") => {
            crate::process::js_process_initgroups(arg(0), arg(1));
            f64::from_bits(crate::value::TAG_UNDEFINED)
        }
        ("process", "kill") => crate::os_hook_slots::js_process_kill(arg(0), arg(1)),
        ("process", "exit") => {
            crate::process::js_process_exit(arg(0));
            f64::from_bits(crate::value::TAG_UNDEFINED)
        }
        ("process", "abort") => {
            crate::process::js_process_abort();
            f64::from_bits(crate::value::TAG_UNDEFINED)
        }
        ("process", "umask") => {
            let mask = arg(0);
            let mask_value = JSValue::from_bits(mask.to_bits());
            if mask_value.is_undefined() {
                crate::process::js_process_umask()
            } else {
                crate::process::js_process_umask_set(mask)
            }
        }
        ("process", "hrtime") => crate::os::js_process_hrtime(arg(0)),
        // `process.hrtime.bigint`, the member `nm_attach_process` installs.
        ("process", "hrtime.bigint") => crate::os::js_process_hrtime_bigint(),
        ("process", "cpuUsage") => crate::process::js_process_cpu_usage(arg(0)),
        // ── crypto module ──
        _ => f64::from_bits(JSValue::undefined().bits()),
    }
}

#[cfg(test)]
mod net_provider_dispatch_tests {
    use super::*;
    use std::sync::atomic::Ordering;
    use std::sync::Mutex;

    static LAST_CALL: Mutex<Option<(String, usize)>> = Mutex::new(None);

    unsafe extern "C" fn recording_provider(
        method_ptr: *const u8,
        method_len: usize,
        _args_ptr: *const f64,
        args_len: usize,
    ) -> f64 {
        let method = std::str::from_utf8(std::slice::from_raw_parts(method_ptr, method_len))
            .expect("method name is UTF-8");
        *LAST_CALL.lock().unwrap() = Some((method.to_string(), args_len));
        42.0
    }

    fn take_last_call() -> Option<(String, usize)> {
        LAST_CALL.lock().unwrap().take()
    }

    /// #10429: every node:net export perry-ext-net implements must reach the
    /// registered provider from the namespace-method path (`n.connect(...)`,
    /// a bound `createConnection`) and, for the classes, from the ctor
    /// registry `js_nm_install_net` fills (`new (net.Socket)()`). Before the
    /// fix only connect/createConnection were forwarded, through a dispatcher
    /// registered solely by an auto-optimized http build.
    #[test]
    fn net_exports_reach_the_registered_provider() {
        crate::value::js_set_native_net_dispatch(recording_provider);
        crate::object::native_module_registry::js_nm_install_net();
        let ns = crate::object::js_create_native_module_namespace(b"node:net".as_ptr(), 8);
        let ns = (ns.to_bits() & crate::value::POINTER_MASK) as *const ObjectHeader;
        let args = [f64::from_bits(crate::value::TAG_UNDEFINED); 2];
        for method in [
            "connect",
            "createConnection",
            "createServer",
            "Server",
            "Socket",
            "Stream",
            "isIP",
            "isIPv4",
            "isIPv6",
            "getDefaultAutoSelectFamily",
            "setDefaultAutoSelectFamilyAttemptTimeout",
            "BlockList",
            "SocketAddress",
        ] {
            let got = unsafe { dispatch_native_module_method(ns, method, args.as_ptr(), 2) };
            assert_eq!(got, 42.0, "net.{method}(...) did not reach the provider");
            assert_eq!(take_last_call(), Some((method.to_string(), 2)));
        }

        let ctor = crate::object::nm_ctor_lookup("net")
            .expect("js_nm_install_net must register the net class constructors");
        for class in ["Socket", "Stream", "Server", "BlockList", "SocketAddress"] {
            assert_eq!(unsafe { ctor("net", class, args.as_ptr(), 1) }, Some(42.0));
            assert_eq!(take_last_call(), Some((class.to_string(), 1)));
        }
        assert_eq!(unsafe { ctor("net", "connect", args.as_ptr(), 0) }, None);
        assert_eq!(take_last_call(), None);

        // No provider linked: the value forms stay `undefined`.
        crate::value::JS_NATIVE_NET_DISPATCH.store(std::ptr::null_mut(), Ordering::SeqCst);
        let got = unsafe { dispatch_native_module_method(ns, "isIP", args.as_ptr(), 1) };
        assert_eq!(got.to_bits(), crate::value::TAG_UNDEFINED);
        assert_eq!(take_last_call(), None);
    }

    /// #10428: `require('node:http') === require('http')` in Node; the
    /// provider-owned namespaces are cached like `fs` / `path` so both
    /// spellings (and repeated requires) yield one object.
    #[test]
    fn prefixed_and_bare_provider_namespaces_are_one_object() {
        for (prefixed, bare) in [
            ("node:http", "http"),
            ("node:https", "https"),
            ("node:http2", "http2"),
            ("node:net", "net"),
        ] {
            let a =
                crate::object::js_create_native_module_namespace(prefixed.as_ptr(), prefixed.len());
            let b = crate::object::js_create_native_module_namespace(bare.as_ptr(), bare.len());
            assert_eq!(
                a.to_bits(),
                b.to_bits(),
                "require('{prefixed}') !== require('{bare}')"
            );
        }
    }
}
