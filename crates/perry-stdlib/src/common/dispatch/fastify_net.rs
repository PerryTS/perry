/// Dispatch a method call on a perry-ext-net Socket handle via
/// extern "C" symbols that resolve to perry-ext-net's archive at link time.
/// (perry-stdlib's bundled `net` copy and its `dispatch_net_socket` twin
/// were deleted in tokio lane L4; perry-ext-net is the only provider.)
///
/// Closes issue #91 regression for the well-known-flipped path:
/// Map.get'd / struct-field / wrapper-function receivers where
/// the static type was lost get caught by HANDLE_METHOD_DISPATCH
/// and routed here.
#[cfg(all(
    feature = "external-net-pump",
    not(target_os = "ios"),
    not(target_os = "android")
))]
pub(crate) unsafe fn dispatch_external_net_socket(handle: i64, method: &str, args: &[f64]) -> f64 {
    // A string argument (event name, servername) for an ext-net native that
    // reads it as a `*const StringHeader` on entry: an inline SSO value goes
    // through `string_arg_ptr`'s scratch header, not a bare mask (#11519).
    fn str_arg(v: f64) -> i64 {
        perry_runtime::value::string_arg_ptr(v) as i64
    }
    fn nanbox_handle(h: i64) -> f64 {
        perry_runtime::value::js_nanbox_handle(h)
    }
    unsafe extern "C" {
        // #5021 — route write/end/destroy through perry-ext-net's DISTINCT
        // `js_ext_net_*` symbols, NOT the shared `js_net_socket_*` names. The
        // bundled stdlib net exports same-named twins, so in a workspace /
        // jsruntime build the shared names bind to the bundled twin's EMPTY
        // socket registry and the command (write bytes / FIN / teardown) is
        // silently dropped — no `write()` syscall ever fires. The distinct
        // symbols have no twin and always reach ext-net's own registry.
        // Mirrors how `js_ext_net_destroy_socket` was already split out (#5010).
        // #11111 — returns Node's boolean `write()` result.
        // Issue #1852 — `js_ext_net_socket_end` takes the optional final
        // chunk (NA_JSV bits) so `socket.end(data)` writes before FIN.
        // #5021 (listener half): the shared `js_net_socket_*` listener names
        // have bundled-stdlib twins that bind to an EMPTY registry in a
        // both-archives link — the registration is dropped and the socket's
        // 'data' events never reach JS. Use ext-net's distinct symbols.
        // Issue #2131 — lifecycle + EventEmitter surface beyond `on`.
        // Same FFIs the NATIVE_MODULE_TABLE typed path uses; the
        // dispatch arms below route any-typed receivers (e.g. the
        // socket arg of `server.on('connection', sock => …)` after
        // codegen loses the static class) to them.
        // Issue #2211 — listeners()/rawListeners() return a *mut ArrayHeader
        // cast to i64; NaN-box with POINTER_TAG to surface as a real JS array.
    }

    // Parse a runtime StringHeader pointer (`address` / `eventNames`
    // return value) into a NaN-boxed JS value via `js_json_parse_or_null`.
    // Mirrors the codegen's NR_OBJ_FROM_JSON_STR lowering so the
    // typed-path and any-typed-path return shapes match byte-for-byte.
    fn json_str_to_value(s: *mut perry_runtime::StringHeader) -> f64 {
        if s.is_null() {
            return f64::from_bits(0x7FFC_0000_0000_0002); // null
        }
        f64::from_bits(unsafe { perry_runtime::json::js_json_parse_or_null(s).bits() })
    }

    match method {
        "read" => crate::common::wrapper_imports::js_ext_net_socket_read(
            handle,
            args.first()
                .copied()
                .unwrap_or(f64::from_bits(0x7FFC_0000_0000_0001)),
        ),
        "write" if !args.is_empty() => {
            // Issue #1131 — pass the full NaN-box bits, not the
            // pre-stripped pointer. ext-net's write probes Buffer-vs-string
            // itself. #5021 — distinct symbol so the bytes can't be dropped
            // into the bundled twin's empty registry.
            crate::common::wrapper_imports::js_ext_net_socket_write(
                handle,
                args[0].to_bits() as i64,
            )
        }
        "end" => {
            // Issue #1852 — forward the optional `socket.end(data)` chunk;
            // pad with `undefined` for the no-arg `socket.end()` form.
            let chunk = args
                .first()
                .copied()
                .unwrap_or(f64::from_bits(0x7FFC_0000_0000_0001));
            crate::common::wrapper_imports::js_ext_net_socket_end(handle, chunk.to_bits() as i64);
            f64::from_bits(0x7FFC_0000_0000_0001)
        }
        "emit" if !args.is_empty() => {
            let event_ptr = str_arg(args[0]);
            let rest = args.get(1..).unwrap_or(&[]);
            crate::common::wrapper_imports::js_ext_net_socket_emit(
                handle,
                event_ptr,
                rest.as_ptr(),
                rest.len(),
            )
        }
        "destroy" | "destroySoon" => {
            crate::common::wrapper_imports::js_ext_net_destroy_socket(handle);
            f64::from_bits(0x7FFC_0000_0000_0001)
        }
        "on" | "addListener" if args.len() >= 2 => {
            let event_ptr = str_arg(args[0]);
            let cb_ptr = crate::common::dispatch_http::listener_address(args[1]);
            let _ = crate::common::wrapper_imports::js_ext_net_socket_on(handle, event_ptr, cb_ptr);
            nanbox_handle(handle)
        }
        "connect" if !args.is_empty() => {
            let undefined = f64::from_bits(0x7FFC_0000_0000_0001);
            let arg2 = args.get(1).copied().unwrap_or(undefined);
            let arg3 = args.get(2).copied().unwrap_or(undefined);
            crate::common::wrapper_imports::js_ext_net_socket_method_connect(
                handle, args[0], arg2, arg3,
            );
            nanbox_handle(handle)
        }
        // Issue #2131 — EventEmitter surface on any-typed receivers
        // (the accepted-socket arg of `server.on('connection', s => …)`
        // is the dominant case; the static class info is lost between
        // the connection event push and the user callback).
        "once" if args.len() >= 2 => {
            let event_ptr = str_arg(args[0]);
            let cb_ptr = crate::common::dispatch_http::listener_address(args[1]);
            crate::common::wrapper_imports::js_ext_net_socket_once(handle, event_ptr, cb_ptr);
            nanbox_handle(handle)
        }
        "off" | "removeListener" if args.len() >= 2 => {
            let event_ptr = str_arg(args[0]);
            let cb_ptr = crate::common::dispatch_http::listener_address(args[1]);
            crate::common::wrapper_imports::js_ext_net_socket_remove_listener(
                handle, event_ptr, cb_ptr,
            );
            nanbox_handle(handle)
        }
        "removeAllListeners" => {
            // Bare `removeAllListeners()` passes no event, padded as
            // `undefined`; the FFI treats a null/non-string ptr as
            // "drain every event".
            let event_ptr = args.first().copied().map(str_arg).unwrap_or(0);
            crate::common::wrapper_imports::js_ext_net_socket_remove_all_listeners(
                handle, event_ptr,
            );
            nanbox_handle(handle)
        }
        "listenerCount" if !args.is_empty() => {
            let event_ptr = str_arg(args[0]);
            crate::common::wrapper_imports::js_ext_net_socket_listener_count(handle, event_ptr)
        }
        "getMaxListeners" => {
            crate::common::wrapper_imports::js_ext_net_socket_get_max_listeners(handle)
        }
        "setMaxListeners" if !args.is_empty() => {
            crate::common::wrapper_imports::js_ext_net_socket_set_max_listeners(handle, args[0])
        }
        "eventNames" => json_str_to_value(
            crate::common::wrapper_imports::js_net_socket_event_names(handle),
        ),
        // Issue #2211 — `socket.listeners(event)` / `socket.rawListeners(event)`
        // for any-typed receivers. FFI returns a *mut ArrayHeader cast to i64;
        // NaN-box with POINTER_TAG (0x7FFD) so callers see a real JS array.
        "listeners" if !args.is_empty() => {
            let event_ptr = str_arg(args[0]);
            let arr =
                crate::common::wrapper_imports::js_ext_net_socket_listeners(handle, event_ptr);
            perry_runtime::value::js_nanbox_pointer(arr)
        }
        "rawListeners" if !args.is_empty() => {
            let event_ptr = str_arg(args[0]);
            let arr =
                crate::common::wrapper_imports::js_net_socket_raw_listeners(handle, event_ptr);
            perry_runtime::value::js_nanbox_pointer(arr)
        }
        "address" => json_str_to_value(crate::common::wrapper_imports::js_net_socket_address(
            handle,
        )),
        "getTypeOfService" => {
            crate::common::wrapper_imports::js_net_socket_get_type_of_service(handle)
        }
        "setTypeOfService" => {
            let value = args
                .first()
                .copied()
                .unwrap_or(f64::from_bits(0x7FFC_0000_0000_0001));
            crate::common::wrapper_imports::js_net_socket_set_type_of_service(handle, value);
            nanbox_handle(handle)
        }
        "resetAndDestroy" => {
            crate::common::wrapper_imports::js_net_socket_reset_and_destroy(handle);
            nanbox_handle(handle)
        }
        // Chainable Socket option setters — Node returns `this` from each
        // so feature-detect-and-call sites stay flowing on any-typed
        // receivers.
        "setNoDelay" | "setKeepAlive" | "setTimeout" | "setEncoding" | "pause" | "resume"
        | "ref" | "unref" | "cork" | "uncork" | "setDefaultEncoding" => nanbox_handle(handle),
        _ => f64::from_bits(0x7FFC_0000_0000_0001),
    }
}
