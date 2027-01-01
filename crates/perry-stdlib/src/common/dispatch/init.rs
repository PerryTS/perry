use super::*;
use crate::common::feature_hooks::{HandleArm, Hook, PropertySetArm};

// An absent streams install cannot own any stream property bag.
static STREAM_PROPERTY_BAG: Hook<unsafe extern "C" fn(i64, u32, u64, *mut u64) -> bool> =
    Hook::empty();

// Slots for the optional-feature arms of the three hubs in this file; see
// `method_dispatch.rs` for the scheme.
static SET_EXTERNAL_NET: Hook<PropertySetArm> = Hook::empty();
static SET_HTTP_SERVER_STATUS: Hook<PropertySetArm> = Hook::empty();
static SET_HTTP_AGENT: Hook<PropertySetArm> = Hook::empty();
static SET_HTTP_SERVER_SOCKET: Hook<PropertySetArm> = Hook::empty();
static PROTOTYPE_CRYPTO_CLASS: Hook<HandleArm> = Hook::empty();
static PROTOTYPE_CRYPTO: Hook<HandleArm> = Hook::empty();
static PROTOTYPE_READLINE: Hook<HandleArm> = Hook::empty();

pub(super) fn install_readline(arm: HandleArm) {
    PROTOTYPE_READLINE.set(arm);
}

/// `try_arm!` for the property-set hub, whose arms answer "claimed".
macro_rules! try_set_arm {
    ($hook:expr_2021, $($arg:expr_2021),+ $(,)?) => {
        if let Some(arm) = $hook.get() {
            if arm($($arg),+) {
                return;
            }
        }
    };
}

/// Dispatch property set on a handle-based object.
/// Called from perry-runtime's js_object_set_field_by_name when it detects a handle.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_handle_property_set_dispatch(
    handle: i64,
    property_name_ptr: *const u8,
    property_name_len: usize,
    value: f64,
) {
    let property_name = if property_name_ptr.is_null() || property_name_len == 0 {
        ""
    } else {
        std::str::from_utf8(std::slice::from_raw_parts(
            property_name_ptr,
            property_name_len,
        ))
        .unwrap_or("")
    };
    let _ = property_name;
    let _ = handle;
    let _ = value;

    try_set_arm!(SET_EXTERNAL_NET, handle, property_name, value);

    try_set_arm!(SET_HTTP_SERVER_STATUS, handle, property_name, value);
    try_set_arm!(SET_HTTP_AGENT, handle, property_name, value);
    try_set_arm!(SET_HTTP_SERVER_SOCKET, handle, property_name, value);

    // Generic per-handle expando store: an ARBITRARY user-assigned own property
    // (`handle.colors = [...]`) that none of the typed setters above claimed.
    // Native HANDLE values are ordinary, extensible objects in Node; this gives
    // them the same string-keyed own-property storage closures get from
    // `CLOSURE_PROPS`. The read half (`js_handle_property_dispatch`) consults
    // this bag FIRST: an own property shadows the typed prototype members
    // (`res.writeHead = hook` reads back `hook`), while names a typed setter
    // claimed above never reach the bag. This is what
    // makes `debug`'s `createDebug.colors = [...]` persist and read back (the
    // wall: a Blob/Response-tagged `_` whose `.colors` write was silently
    // dropped, so `selectColor` read `undefined`).
    if !property_name.is_empty() {
        perry_runtime::object::handle_expando::handle_expando_set(handle, property_name, value);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_handle_prototype_dispatch(handle: i64, for_method_call: bool) -> f64 {
    unsafe {
        if crate::string_decoder::is_string_decoder_handle(handle) {
            return crate::string_decoder::string_decoder_prototype_value();
        }
        // A Web Streams handle's prototype is its interface's (the lazy stream
        // families are born on first observation).
        let proto = perry_runtime::object::web_stream_prototype_value(handle as usize);
        if proto.to_bits() != perry_runtime::JSValue::undefined().bits() {
            return proto;
        }
        if !for_method_call {
            try_arm!(PROTOTYPE_CRYPTO_CLASS, handle);
        }
        try_arm!(PROTOTYPE_CRYPTO, handle);
        try_arm!(PROTOTYPE_READLINE, handle);
        f64::from_bits(perry_runtime::JSValue::undefined().bits())
    }
}

/// Initialize the handle method and property dispatch systems.
/// This registers our dispatch functions with perry-runtime.
/// Must be called before any user code runs.
#[unsafe(no_mangle)]
pub extern "C" fn js_stdlib_init_dispatch() {
    unsafe {
        unsafe extern "C" {
            fn js_register_handle_method_dispatch(
                f: unsafe extern "C" fn(i64, *const u8, usize, *const f64, usize) -> f64,
            );
            fn js_register_handle_method_missing_probe(
                f: unsafe extern "C" fn(i64, *const u8, usize) -> i32,
            );
            fn js_register_handle_property_dispatch(
                f: unsafe extern "C" fn(i64, *const u8, usize) -> f64,
            );
            fn js_register_handle_property_set_dispatch(
                f: unsafe extern "C" fn(i64, *const u8, usize, f64),
            );
            fn js_register_handle_prototype_dispatch(f: unsafe extern "C" fn(i64, bool) -> f64);
            fn js_register_native_property_bag_dispatch(
                f: unsafe extern "C" fn(i64, u32, u64, *mut u64) -> bool,
            );
            fn js_register_native_export_birth_dispatch(
                f: unsafe extern "C" fn(*const u8, usize, *const u8, usize, f64),
            );
            fn js_register_worker_threads_namespace_getters(
                worker_data: extern "C" fn() -> f64,
                is_main_thread: extern "C" fn() -> f64,
                parent_port: extern "C" fn() -> f64,
                thread_name: extern "C" fn() -> f64,
                resource_limits: extern "C" fn() -> f64,
                thread_id: extern "C" fn() -> f64,
            );
            fn js_register_worker_threads_callable_dispatch(
                dispatch: unsafe extern "C" fn(
                    *const u8,
                    usize,
                    *const f64,
                    usize,
                    *mut f64,
                ) -> bool,
            );
            fn js_register_worker_threads_environment_data(
                get: extern "C" fn(f64) -> f64,
                set: extern "C" fn(f64, f64) -> f64,
            );
            fn js_register_worker_threads_worker_constructor(
                construct: extern "C" fn(f64, f64) -> f64,
            );
            fn js_register_worker_threads_messaging_constructors(
                message_channel: extern "C" fn() -> f64,
                broadcast_channel: extern "C" fn(f64) -> f64,
            );
        }
        js_register_handle_method_dispatch(js_handle_method_dispatch);
        js_register_handle_method_missing_probe(js_handle_method_missing);
        js_register_handle_property_dispatch(js_handle_property_dispatch);
        js_register_handle_property_set_dispatch(js_handle_property_set_dispatch);
        js_register_handle_prototype_dispatch(js_handle_prototype_dispatch);
        js_register_native_property_bag_dispatch(native_property_bag_dispatch);
        // R-STDLIB-BIRTH: stdlib init builds no object. `StringDecoder.prototype`
        // is born with its constructor, when the runtime first mints that export.
        js_register_native_export_birth_dispatch(native_export_birth_dispatch);
        // Dynamic `new <bound async_hooks ctor>()` -> real handle. Next.js does
        // `globalThis.AsyncLocalStorage = AsyncLocalStorage` then
        // `new maybeGlobalAsyncLocalStorage()`; the dynamic callee misses the static
        // `new AsyncLocalStorage()` codegen arm, so the runtime construct path must
        // build the handle here (else `.getStore` is undefined at server startup).
        unsafe extern "C" fn async_hooks_native_construct(
            method_ptr: *const u8,
            method_len: usize,
            args_ptr: *const f64,
            args_len: usize,
        ) -> f64 {
            let method = std::slice::from_raw_parts(method_ptr, method_len);
            match method {
                b"AsyncLocalStorage" => crate::async_local_storage::js_async_local_storage_new(),
                b"AsyncResource" => {
                    let type_value = if !args_ptr.is_null() && args_len > 0 {
                        *args_ptr
                    } else {
                        TAG_UNDEFINED_F64
                    };
                    let options = if !args_ptr.is_null() && args_len > 1 {
                        *args_ptr.add(1)
                    } else {
                        TAG_UNDEFINED_F64
                    };
                    perry_runtime::async_hook_slots::js_async_resource_new(type_value, options)
                }
                // `new sd.StringDecoder(enc)` where `StringDecoder` was read off the
                // `string_decoder` namespace as a value: the same handle the static
                // `new StringDecoder(enc)` arm allocates.
                b"StringDecoder" => {
                    let encoding = if !args_ptr.is_null() && args_len > 0 {
                        (*args_ptr).to_bits()
                    } else {
                        TAG_UNDEFINED_F64.to_bits()
                    };
                    let handle = crate::string_decoder::js_string_decoder_new(encoding as i64);
                    if handle == 0 {
                        f64::from_bits(0x7FFC_0000_0000_0002)
                    } else {
                        f64::from_bits(
                            perry_runtime::value::HANDLE_TAG
                                | ((handle as u64) & 0x0000_FFFF_FFFF_FFFF),
                        )
                    }
                }
                _ => TAG_UNDEFINED_F64,
            }
        }
        perry_runtime::js_set_native_async_hooks_construct(async_hooks_native_construct);
        // #10625: register the AsyncLocalStorage subclass-init dispatcher so
        // `class X extends <bound async_hooks.AsyncLocalStorage export>` reached
        // through a local alias, namespace member, or CJS destructured `require()`
        // reaches the real handle at `super()` time — not just the canonical bare
        // import shape codegen already routes statically. See
        // `js_fetch_or_value_super` in perry-runtime for why this indirection
        // exists (perry-runtime cannot depend on perry-stdlib, where
        // `js_async_local_storage_subclass_init` and the `Handle` registry it uses
        // live).
        perry_runtime::js_set_native_async_local_storage_subclass_init(
            crate::async_local_storage::js_async_local_storage_subclass_init,
        );
        js_register_worker_threads_namespace_getters(
            crate::worker_threads::js_worker_threads_get_worker_data,
            crate::worker_threads::js_worker_threads_is_main_thread,
            crate::worker_threads::js_worker_threads_parent_port,
            crate::worker_threads::js_worker_threads_thread_name,
            crate::worker_threads::js_worker_threads_resource_limits,
            crate::worker_threads::js_worker_threads_thread_id,
        );
        js_register_worker_threads_callable_dispatch(
            crate::worker_threads::dispatch_worker_threads_callable,
        );
        js_register_worker_threads_environment_data(
            crate::worker_threads::js_worker_threads_get_environment_data,
            crate::worker_threads::js_worker_threads_set_environment_data,
        );
        js_register_worker_threads_worker_constructor(
            crate::worker_threads::js_worker_threads_worker_new_by_spec,
        );
        js_register_worker_threads_messaging_constructors(
            crate::worker_threads::js_worker_threads_message_channel_new,
            crate::worker_threads::js_worker_threads_broadcast_channel_new,
        );
        perry_runtime::messaging::register_broadcast_channel_dispatch(
            crate::worker_threads::dispatch_broadcast_channel_operation,
        );
        crate::worker_threads::register_message_port_codec();
        perry_runtime::messaging::js_register_worker_threads_message_port_dispatch(
            crate::worker_threads::dispatch_message_port_core_operation,
        );
        perry_runtime::js_set_native_querystring_dispatch(
            crate::querystring::js_querystring_native_dispatch,
        );
        perry_runtime::js_set_native_domain_dispatch(crate::domain::js_domain_native_dispatch);
        perry_runtime::js_set_native_subclass_init(base_subclass_init);

        // Optional features register from their own install entry points; the
        // program's generated installer names the ones it needs (see
        // `crate::common::feature_hooks`).
        crate::common::feature_hooks::run_feature_installer();
    }
}

// ---- per-feature registrations ----

#[cfg(feature = "web-fetch")]
pub(super) unsafe fn install_fetch_registrations() {
    unsafe extern "C" {
        fn js_sea_install_blob_factory(factory: usize);
        fn js_register_global_fetch_with_options(
            f: unsafe extern "C" fn(
                *const perry_runtime::StringHeader,
                *const perry_runtime::StringHeader,
                *const perry_runtime::StringHeader,
            ) -> *mut perry_runtime::Promise,
        );
        fn js_register_global_fetch_notify_abort(f: extern "C" fn(i64));
        fn js_register_global_fetch_constructors(
            blob_new: unsafe extern "C" fn(f64, f64, f64) -> f64,
            file_new: unsafe extern "C" fn(f64, f64, f64, f64, f64) -> f64,
            headers_new: extern "C" fn() -> f64,
            headers_init_from_value: unsafe extern "C" fn(f64, f64) -> f64,
            request_new: unsafe extern "C" fn(f64, f64) -> f64,
            response_new: unsafe extern "C" fn(
                *const perry_runtime::StringHeader,
                f64,
                *const perry_runtime::StringHeader,
                f64,
            ) -> f64,
            response_static_json: unsafe extern "C" fn(
                f64,
                f64,
                *const perry_runtime::StringHeader,
                f64,
            ) -> f64,
            response_static_redirect: unsafe extern "C" fn(
                *const perry_runtime::StringHeader,
                f64,
            ) -> f64,
            response_static_error: extern "C" fn() -> f64,
        );
        fn js_register_global_fetch_body_init_ptr(
            init_ptr: extern "C" fn(f64) -> i64,
            convert: extern "C" fn(f64) -> f64,
        );
        fn js_register_object_url_fns(
            create: unsafe extern "C" fn(f64) -> *mut perry_runtime::StringHeader,
            resolve: unsafe extern "C" fn(f64) -> f64,
            revoke: unsafe extern "C" fn(f64),
        );
        // #4965: Headers → `res.setHeaders` entries-JSON producer.
        fn js_register_global_headers_entries_json(
            f: extern "C" fn(f64) -> *mut perry_runtime::StringHeader,
        );
        fn js_register_global_headers_prototype(f: extern "C" fn(*mut perry_runtime::ObjectHeader));
    }
    js_sea_install_blob_factory(crate::fetch_blob::js_blob_from_raw_bytes_v1 as *const () as usize);
    js_register_global_fetch_with_options(crate::fetch::js_fetch_with_options);
    // turnloop P6: the abort hook has to be registered next to the fetch hook.
    // Before this, `notify_fetch_abort` only reached the stdlib through a
    // linked `extern` compiled in under `external-fetch-symbols`, so in a
    // default build `controller.abort()` reached nothing at all.
    js_register_global_fetch_notify_abort(crate::fetch::js_fetch_notify_signal_aborted);
    js_register_global_fetch_constructors(
        crate::fetch_blob::js_blob_new,
        crate::fetch_blob::js_file_new,
        crate::fetch::js_headers_new,
        crate::fetch::js_headers_init_from_value,
        crate::fetch::js_request_new_from_input,
        crate::fetch::js_response_new,
        crate::fetch::js_response_static_json,
        crate::fetch::js_response_static_redirect,
        crate::fetch::js_response_static_error,
    );
    js_register_global_fetch_body_init_ptr(
        crate::fetch::js_response_body_init_ptr,
        crate::fetch::js_response_body_convert,
    );
    js_register_object_url_fns(
        crate::fetch_blob::js_url_create_object_url,
        crate::fetch_blob::js_buffer_resolve_object_url,
        crate::fetch_blob::js_url_revoke_object_url,
    );
    js_register_global_headers_entries_json(crate::fetch::js_headers_setheaders_entries_json);
    js_register_global_headers_prototype(crate::fetch::install_headers_prototype);
    perry_runtime::builtins::INSPECT_FETCH_OBJECT.set(crate::fetch::inspect::describe);
    // A response's body prints as a stream, streams install or not.
    perry_runtime::builtins::INSPECT_WEB_STREAM.set(crate::streams::inspect::describe);
    perry_runtime::object::register_blob_prototype(crate::fetch::blob::install_prototype);
    perry_runtime::object::register_fetch_prototypes(
        crate::fetch::prototypes::install_prototype,
        crate::fetch::js_form_data_new,
    );
    // `instanceof` for WHATWG fetch handles
    // (Response/Request/Headers/Blob/File).
    // They are pointer-tagged small-integer ids, not heap objects, so the
    // runtime can't walk a prototype chain — register a kind-probe so
    // `x instanceof Response` (Hono's route-fallback guard) resolves. Gated on
    // `web-fetch` — the feature that actually compiles the fetch module and
    // `js_fetch_handle_kind`.
    {
        unsafe extern "C" {
            fn js_register_fetch_handle_kind_probe(f: unsafe extern "C" fn(usize) -> u8);
            fn js_fetch_handle_kind(id: usize) -> u8;
        }
        js_register_fetch_handle_kind_probe(js_fetch_handle_kind);
    }
}

#[cfg(feature = "bundled-events")]
pub(super) unsafe fn install_events_registrations() {
    // Module-level `events.*` helpers reached indirectly (captured value,
    // type-erased receiver, spread call) — see `js_events_native_dispatch`.
    // An emitter itself is an ordinary object whose methods live on
    // `EventEmitter.prototype` (#10508), so there is nothing else to register.
    perry_runtime::js_set_native_events_dispatch(crate::events::js_events_native_dispatch);
}

#[cfg(feature = "external-http-client-pump")]
pub(super) unsafe fn install_http_client_registrations() {
    SET_HTTP_AGENT.set(set_http_agent);
}

#[cfg(all(
    feature = "tls-runtime",
    not(target_os = "ios"),
    not(target_os = "android")
))]
pub(super) unsafe fn install_tls_registrations() {
    {
        unsafe extern "C" fn tls_handle_kind_probe(handle: i64) -> u8 {
            if crate::tls::is_tls_server_handle(handle) {
                1
            } else if crate::tls::is_tls_socket_handle(handle) {
                2
            } else {
                0
            }
        }
        perry_runtime::object::js_register_tls_handle_kind_probe(tls_handle_kind_probe);
        unsafe extern "C" {
            fn js_register_readable_handle_predicate(f: unsafe extern "C" fn(i64) -> i32);
        }
        unsafe extern "C" fn is_readable_handle(handle: i64) -> i32 {
            crate::tls::is_accepted_socket(handle) as i32
        }
        js_register_readable_handle_predicate(is_readable_handle);
    }
    perry_runtime::js_set_native_tls_dispatch(crate::tls::js_tls_native_dispatch);
}

#[cfg(feature = "crypto")]
pub(super) unsafe fn install_crypto_registrations() {
    // #1577: route captured-then-called `crypto.*` methods (which reach the
    // runtime's native-module dispatch) back to the stdlib crypto impls.
    #[cfg(feature = "crypto")]
    perry_runtime::js_set_native_crypto_dispatch(crate::crypto::js_crypto_native_dispatch);
    #[cfg(feature = "crypto")]
    perry_runtime::js_set_native_webcrypto_dispatch(crate::webcrypto::js_webcrypto_native_dispatch);
    PROTOTYPE_CRYPTO_CLASS.set(crate::crypto::handle_prototype);
    PROTOTYPE_CRYPTO.set(crate::crypto::certificate_prototype);
}

/// `super(...args)` into a bound native module constructor reached at run
/// time (perry-runtime's `js_fetch_or_value_super`): run the constructor's
/// in-place form on the subclass receiver. One router for every module whose
/// instances carry native state; an export without an in-place form answers
/// undefined and the runtime keeps its other paths.
#[cfg(any(feature = "compression-gzip", feature = "external-zlib-pump"))]
unsafe extern "C" fn native_subclass_init(
    module: *const u8,
    module_len: usize,
    name: *const u8,
    name_len: usize,
    owner: f64,
    args: *const f64,
    args_len: usize,
) -> f64 {
    let module = std::slice::from_raw_parts(module, module_len);
    let options = if args_len != 0 && !args.is_null() {
        *args
    } else {
        TAG_UNDEFINED_F64
    };
    match module {
        b"zlib" => zlib_subclass_init(name, name_len, owner, options),
        _ => base_subclass_init(
            module.as_ptr(),
            module_len,
            name,
            name_len,
            owner,
            args,
            args_len,
        ),
    }
}

/// [`native_subclass_init`] without the modules of a feature.
unsafe extern "C" fn base_subclass_init(
    module: *const u8,
    module_len: usize,
    name: *const u8,
    name_len: usize,
    owner: f64,
    args: *const f64,
    args_len: usize,
) -> f64 {
    let module = std::slice::from_raw_parts(module, module_len);
    let name = std::slice::from_raw_parts(name, name_len);
    let first = if args_len != 0 && !args.is_null() {
        *args
    } else {
        TAG_UNDEFINED_F64
    };
    match (module, name) {
        (b"string_decoder", b"StringDecoder") => crate::string_decoder::init_subclass(owner, first),
        _ => TAG_UNDEFINED_F64,
    }
}

#[cfg(feature = "compression-gzip")]
unsafe fn zlib_subclass_init(name: *const u8, name_len: usize, owner: f64, options: f64) -> f64 {
    perry_ext_zlib::js_ext_zlib_subclass_init(name, name_len, owner, options)
}

#[cfg(all(feature = "external-zlib-pump", not(feature = "compression-gzip")))]
unsafe fn zlib_subclass_init(name: *const u8, name_len: usize, owner: f64, options: f64) -> f64 {
    unsafe extern "C" {
        fn js_ext_zlib_subclass_init(
            name: *const u8,
            name_len: usize,
            owner: f64,
            opts: f64,
        ) -> f64;
    }
    js_ext_zlib_subclass_init(name, name_len, owner, options)
}

#[cfg(feature = "compression-gzip")]
pub(super) unsafe fn install_zlib_registrations() {
    perry_runtime::js_set_native_zlib_dispatch(perry_ext_zlib::js_ext_zlib_native_dispatch);
    perry_runtime::js_set_native_subclass_init(native_subclass_init);
}

#[cfg(feature = "external-zlib-pump")]
pub(super) unsafe fn install_external_zlib_registrations() {
    // `node:zlib` routed to perry-ext-zlib: captured exports
    // (`const gzip = zlib.gzip`) and `util.promisify(zlib.gzip)` still enter
    // the runtime's by-name dispatcher, so install the wrapper's mirror.
    {
        unsafe extern "C" {
            fn js_ext_zlib_native_dispatch(
                method: *const u8,
                method_len: usize,
                args: *const f64,
                args_len: usize,
            ) -> f64;
        }
        perry_runtime::js_set_native_zlib_dispatch(js_ext_zlib_native_dispatch);
    }
    perry_runtime::js_set_native_subclass_init(native_subclass_init);
}

#[cfg(all(
    feature = "external-net-pump",
    not(target_os = "ios"),
    not(target_os = "android")
))]
pub(super) unsafe fn install_external_net_registrations() {
    SET_EXTERNAL_NET.set(crate::common::net_method_values::dispatch_property_set);
    super::super::net_socket_bridge::register_net_socket_handle_probe();
}

#[cfg(feature = "database-sqlite")]
pub(super) unsafe fn install_sqlite_registrations() {
    perry_runtime::js_set_native_sqlite_dispatch(crate::sqlite::js_node_sqlite_native_dispatch);
}

#[cfg(feature = "external-http-server-pump")]
pub(super) unsafe fn install_http_server_registrations() {
    // #2533: route captured / aliased http/https/http2 exports back to
    // perry-ext-http. The dispatcher lives in that crate (#10428), which also
    // registers it from its namespace install so the prebuilt no-auto archives
    // work too; registering here keeps value forms that never materialize an
    // http namespace (`bun.serve`, `class extends http.Server`) covered when
    // the feature guarantees the crate is linked.
    #[cfg(feature = "external-http-server-pump")]
    {
        perry_runtime::js_set_native_http_dispatch(
            crate::common::wrapper_imports::js_ext_http_native_dispatch,
        );
    }
    SET_HTTP_SERVER_STATUS.set(set_http_server_status);
    SET_HTTP_SERVER_SOCKET.set(set_http_server_socket);
}

#[cfg(feature = "bundled-streams")]
pub(super) unsafe fn install_streams_registrations() {
    unsafe extern "C" fn stream_property_bag(
        handle: i64,
        operation: u32,
        bits: u64,
        out: *mut u64,
    ) -> bool {
        if let Some(previous) = crate::streams::native_property_bag(handle as usize) {
            *out = previous;
            return operation == 0
                || crate::streams::set_native_property_bag(handle as usize, bits);
        }
        false
    }
    STREAM_PROPERTY_BAG.set(stream_property_bag);
    perry_runtime::builtins::INSPECT_WEB_STREAM.set(crate::streams::inspect::describe);

    // RSTREAM R5: the ReadableStream families' prototype members and
    // `ReadableStream.from`, both installed by the family's lazy birth.
    crate::streams::install_stream_prototypes();
    // #1545: register the Web Streams numeric-handle probe so method calls on
    // stream handles whose static type the codegen lost route to the stream
    // dispatch arms in `js_handle_method_dispatch`.
    {
        unsafe extern "C" {
            fn js_register_stream_handle_probe(f: unsafe extern "C" fn(usize) -> bool);
            fn js_register_stream_handle_kind_probe(f: unsafe extern "C" fn(usize) -> u8);
        }
        unsafe extern "C" fn stream_probe(id: usize) -> bool {
            crate::streams::js_stream_handle_is_registered(id)
        }
        unsafe extern "C" fn stream_kind_probe(id: usize) -> u8 {
            crate::streams::js_stream_handle_kind(id)
        }
        js_register_stream_handle_probe(stream_probe);
        js_register_stream_handle_kind_probe(stream_kind_probe);
        // #1671: back `hono/jsx/streaming`'s `renderToReadableStream` with a
        // real single-chunk Web stream when streams are linked.
        perry_runtime::node_submodules::js_register_jsx_render_stream(
            crate::streams::js_jsx_render_stream_from_value,
        );
        perry_runtime::fs::js_register_filehandle_readable_web_stream_factory(
            crate::streams::js_readable_stream_deferred_byte_source,
        );
        perry_runtime::node_stream::js_register_node_stream_web_adapter_callbacks(
            crate::streams::js_readable_stream_new,
            crate::streams::js_readable_stream_controller_enqueue,
            crate::streams::js_readable_stream_controller_close,
            crate::streams::js_readable_stream_controller_error,
            crate::streams::js_writable_stream_new,
            crate::streams::js_readable_stream_get_reader,
            crate::streams::js_reader_read,
            crate::streams::js_reader_cancel,
            crate::streams::js_writable_stream_get_writer,
            crate::streams::js_writer_write,
            crate::streams::js_writer_close,
            crate::streams::js_writer_abort,
        );
        perry_runtime::node_stream::js_register_web_stream_constructors(
            crate::streams::js_readable_stream_new_from_source_object,
            crate::streams::js_writable_stream_new_from_sink_object,
            crate::streams::js_transform_stream_new_from_transformer_object,
        );
    }
}

/// By-value `CompressionStream` / `DecompressionStream` construction. Its own
/// install: the constructors reach every codec (the Brotli encoder alone is
/// ~820 KB), so a program that uses Web streams but cannot name either class
/// must not reference them.
#[cfg(feature = "streams-compression")]
pub(super) unsafe fn install_stream_compression_registrations() {
    unsafe {
        perry_runtime::node_stream::js_register_web_compression_stream_constructors(
            crate::streams::js_stream_web_compression_stream_new,
            crate::streams::js_stream_web_decompression_stream_new,
        );
    }
}

#[cfg(feature = "external-http-server-pump")]
unsafe fn set_http_server_status(handle: i64, property_name: &str, value: f64) -> bool {
    if matches!(
        property_name,
        "statusCode" | "statusMessage" | "sendDate" | "strictContentLength"
    ) && unsafe { crate::common::wrapper_imports::js_ext_http_server_response_is_handle(handle) }
        != 0
    {
        unsafe {
            crate::common::wrapper_imports::js_ext_http_server_response_dispatch_property_set(
                handle,
                property_name.as_ptr(),
                property_name.len(),
                value,
            );
        }
        // Claimed by the typed setter — don't also write a stale expando copy.
        return true;
    }
    false
}

#[cfg(feature = "external-http-client-pump")]
unsafe fn set_http_agent(handle: i64, property_name: &str, value: f64) -> bool {
    // #4904: Agent settings its native record keeps (`agent.maxSockets = 4`).
    if matches!(
        property_name,
        "maxSockets"
            | "maxFreeSockets"
            | "maxTotalSockets"
            | "totalSocketCount"
            | "scheduling"
            | "keepAliveMsecs"
            | "agentKeepAliveTimeoutBuffer"
            | "keepAlive"
    ) && unsafe { crate::common::wrapper_imports::js_ext_http_agent_is_handle(handle) } != 0
    {
        unsafe {
            crate::common::wrapper_imports::js_ext_http_agent_dispatch_property_set(
                handle,
                property_name.as_ptr(),
                property_name.len(),
                value,
            );
        }
        return true;
    }
    false
}

#[cfg(feature = "external-http-server-pump")]
unsafe fn set_http_server_socket(handle: i64, property_name: &str, value: f64) -> bool {
    // #4904: `req.connection = v` / `req.socket = v` on an IncomingMessage —
    // Node's `connection` accessor writes `this.socket`.
    if matches!(property_name, "socket" | "connection")
        && unsafe { crate::common::wrapper_imports::js_ext_http_incoming_message_is_handle(handle) }
            != 0
    {
        unsafe {
            crate::common::wrapper_imports::js_ext_http_incoming_message_dispatch_property_set(
                handle,
                property_name.as_ptr(),
                property_name.len(),
                value,
            );
        }
        return true;
    }
    false
}

/// R-STDLIB-BIRTH: the objects a native export owns are born with it. The
/// runtime calls this once per export, right after minting it.
unsafe extern "C" fn native_export_birth_dispatch(
    module_ptr: *const u8,
    module_len: usize,
    property_ptr: *const u8,
    property_len: usize,
    value: f64,
) {
    let module = std::slice::from_raw_parts(module_ptr, module_len);
    let property = std::slice::from_raw_parts(property_ptr, property_len);
    if module == b"string_decoder" && property == b"StringDecoder" {
        crate::string_decoder::string_decoder_constructor_born(value);
    }
}

/// Bridge to bag slots on the existing native records. GC allocation remains
/// in the runtime, outside every native-registry borrow.
unsafe extern "C" fn native_property_bag_dispatch(
    handle: i64,
    operation: u32,
    bits: u64,
    out: *mut u64,
) -> bool {
    if out.is_null() || operation > 1 {
        return false;
    }
    if let Some(previous) = crate::common::handle::native_property_bag(handle) {
        *out = previous;
        return operation == 0 || crate::common::handle::set_native_property_bag(handle, bits);
    }
    if let Some(previous) = perry_ffi::native_handle_props(handle) {
        *out = previous;
        if operation == 0 {
            return true;
        }
        if bits != 0 {
            perry_runtime::arena::thread_exit::register_thread_exit_range_hook(
                crate::common::handle::release_handle_payloads_in_freed_ranges,
            );
        }
        return perry_ffi::set_native_handle_props(handle, bits);
    }
    #[cfg(feature = "web-fetch")]
    if let Some(previous) = crate::fetch::native_property_bag(handle as usize) {
        *out = previous;
        return operation == 0 || crate::fetch::set_native_property_bag(handle as usize, bits);
    }
    STREAM_PROPERTY_BAG
        .get()
        .is_some_and(|dispatch| dispatch(handle, operation, bits, out))
}
