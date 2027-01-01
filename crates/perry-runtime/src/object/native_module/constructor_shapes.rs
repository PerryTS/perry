//! Node class inheritance is stored on the constructor and prototype shapes.
//! No property resolver or instanceof path needs an inheritance side table.
use super::*;

// ZlibBase exposes codec lifetime separately from its Transform's lifetime.
extern "C" fn zlib_closed_getter(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(this.as_f64());
    let key = scope.root_nanbox_f64(f64::from_bits(
        JSValue::string_ptr(crate::string::intern_ascii_literal(b"_handle") as *mut _).bits(),
    ));
    let handle = unsafe {
        crate::object::js_object_get_property_key(receiver.get_nanbox_f64(), key.get_nanbox_f64())
    };
    f64::from_bits(if crate::value::js_is_truthy(handle) == 0 {
        crate::value::TAG_TRUE
    } else {
        crate::value::TAG_FALSE
    })
}

#[rustfmt::skip] fn install_zlib_closed_getter(proto: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let proto = scope.root_nanbox_f64(proto);
    let getter = scope.root_raw_mut_ptr(crate::closure::js_closure_alloc(
        crate::fn_info!(#[realm("node:zlib.Deflate.prototype.<prototype>.<prototype>._closed.<get>", spec = {name = "get"}, emit = metadata(realm_zlib_closed_get_name), effects = { returns(prim(bool)) })] export crate::object::native_module::constructor_shapes::zlib_closed_getter, 0; with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
        0,
    ));
    getter.with_mut_ptr(|p| callable_exports::set_bound_native_closure_name(p, realm_zlib_closed_get_name!(name)));
    crate::object::install_fresh_accessor_property(
        crate::value::js_nanbox_get_pointer(proto.get_nanbox_f64()) as usize,
        "_closed".to_string(),
        crate::object::AccessorDescriptor {
            get: getter.with_mut_ptr(|p: *mut crate::closure::ClosureHeader| {
                crate::value::js_nanbox_pointer(p as i64).to_bits()
            }),
            set: 0,
        },
        crate::object::PropertyAttrs::new(false, true, true),
    );
}

#[inline(always)]
fn native_parent(module: &str, name: &str) -> Option<fn() -> f64> {
    Some(match (module, name) {
        ("child_process", "ChildProcess")
        | ("cluster", "Worker")
        | ("dgram", "Socket")
        | ("domain", "Domain")
        | ("events", "EventEmitterAsyncResource")
        | ("fs", "Utf8Stream")
        | ("http", "Agent")
        | ("inspector", "Session")
        | ("net", "Server")
        | ("worker_threads", "Worker")
        | ("http2", "#Http2Session")
        | ("readline", "#InterfaceConstructor") => {
            || super::static_exports::js_native_export_6576656e7473_4576656e74456d6974746572(0)
        }
        ("stream", "Readable" | "Writable")
        | ("http", "OutgoingMessage")
        | ("http2", "Http2ServerResponse") => {
            || super::static_exports::js_native_export_73747265616d_53747265616d(0)
        }
        ("stream", "Duplex")
        | ("fs", "ReadStream")
        | ("http", "IncomingMessage")
        | ("http2", "Http2ServerRequest") => {
            || super::static_exports::js_native_export_73747265616d_5265616461626c65(0)
        }
        ("stream", "Transform") | ("net", "Socket") | ("http2", "#Http2Stream") => {
            || super::static_exports::js_native_export_73747265616d_4475706c6578(0)
        }
        ("stream", "PassThrough") | ("crypto", "#LazyTransform") | ("zlib", "#ZlibBase") => {
            || super::static_exports::js_native_export_73747265616d_5472616e73666f726d(0)
        }
        ("fs", "WriteStream") | ("crypto", "Sign" | "Verify") => {
            || super::static_exports::js_native_export_73747265616d_5772697461626c65(0)
        }
        ("crypto", "Cipheriv" | "Decipheriv" | "#Hash" | "#Hmac" | "#Mac") => || {
            private_parent_value("crypto", crate::realm_decl! { native_key "#LazyTransform"; realm { "node:crypto.Cipheriv.<prototype>", receiver = "%NativeNamespace:crypto%", kind = prototype, instance = "node:crypto.Cipheriv.prototype.<prototype>", extends = "node:stream.Transform"; } })
        },
        ("crypto", "#PublicKeyObject" | "#PrivateKeyObject") => {
            || private_parent_value("crypto", "#AsymmetricKeyObject")
        }
        ("crypto", "#AsymmetricKeyObject" | "#SecretKeyObject") => {
            || private_parent_value("crypto", "KeyObject")
        }
        ("crypto", "Hash") => || {
            private_parent_value("crypto", crate::realm_decl! { native_key "#Hash"; realm { "node:crypto.Hash.prototype.constructor", receiver = "%NativeNamespace:crypto%", kind = constructor, instance = "node:crypto.Hash.prototype", extends = "node:crypto.Cipheriv.<prototype>"; } })
        },
        ("crypto", "Hmac") => || {
            private_parent_value("crypto", crate::realm_decl! { native_key "#Hmac"; realm { "node:crypto.Hmac.prototype.constructor", receiver = "%NativeNamespace:crypto%", kind = constructor, instance = "node:crypto.Hmac.prototype", extends = "node:crypto.Cipheriv.<prototype>"; } })
        },
        ("http", "ClientRequest" | "ServerResponse") => {
            || super::static_exports::js_native_export_68747470_4f7574676f696e674d657373616765(0)
        }
        ("http", "Server") | ("tls", "Server") | ("http2", "#Http2Server") => {
            || super::static_exports::js_native_export_6e6574_536572766572(0)
        }
        ("https", "Agent") => || super::static_exports::js_native_export_68747470_4167656e74(0),
        ("https", "Server") | ("http2", "#Http2SecureServer") => {
            || super::static_exports::js_native_export_746c73_536572766572(0)
        }
        ("inspector/promises", "Session") => {
            || super::static_exports::js_native_export_696e73706563746f72_53657373696f6e(0)
        }
        ("tls", "TLSSocket") | ("tty", "ReadStream" | "WriteStream") => {
            || super::static_exports::js_native_export_6e6574_536f636b6574(0)
        }
        ("readline", "Interface" | "InterfacePromises") => || {
            private_parent_value("readline", crate::realm_decl! { native_key "#Interface"; realm { "node:readline/promises.Interface.<prototype>", receiver = "%NativeNamespace:readline%", kind = prototype, instance = "node:readline/promises.Interface.prototype.<prototype>", extends = "node:readline/promises.Interface.<prototype>.<prototype>"; } })
        },
        ("readline", "#Interface") => || {
            private_parent_value("readline", crate::realm_decl! { native_key "#InterfaceConstructor"; realm { "node:readline/promises.Interface.<prototype>.<prototype>", receiver = "%NativeNamespace:readline%", kind = prototype, instance = "node:readline/promises.Interface.prototype.<prototype>.<prototype>", extends = "node:events.EventEmitter"; } })
        },
        ("http2", "#ServerHttp2Session" | "#ClientHttp2Session") => {
            || private_parent_value("http2", "#Http2Session")
        }
        ("http2", "#ServerHttp2Stream" | "#ClientHttp2Stream") => {
            || private_parent_value("http2", "#Http2Stream")
        }
        ("repl", "REPLServer") => || private_parent_value("readline", "Interface"),
        (
            "zlib",
            "Deflate" | "Inflate" | "Gzip" | "Gunzip" | "DeflateRaw" | "InflateRaw" | "Unzip"
            | "#Brotli",
        ) => || {
            private_parent_value("zlib", crate::realm_decl! { native_key "#Zlib"; realm { "node:zlib.Deflate.<prototype>", receiver = "%NativeNamespace:zlib%", kind = prototype, instance = "node:zlib.Deflate.prototype.<prototype>", extends = "node:zlib.Deflate.<prototype>.<prototype>"; } })
        },
        ("zlib", "BrotliCompress" | "BrotliDecompress") => || {
            private_parent_value("zlib", crate::realm_decl! { native_key "#Brotli"; realm { "node:zlib.BrotliCompress.<prototype>", receiver = "%NativeNamespace:zlib%", kind = prototype, instance = "node:zlib.BrotliCompress.prototype.<prototype>", extends = "node:zlib.Deflate.<prototype>"; } })
        },
        ("zlib", "ZstdCompress" | "ZstdDecompress") => || {
            private_parent_value("zlib", crate::realm_decl! { native_key "#Zstd"; realm { "node:zlib.ZstdCompress.<prototype>", receiver = "%NativeNamespace:zlib%", kind = prototype, instance = "node:zlib.ZstdCompress.prototype.<prototype>", extends = "node:zlib.Deflate.<prototype>.<prototype>"; } })
        },
        ("zlib", "#Zlib" | "#Zstd") => || {
            private_parent_value("zlib", crate::realm_decl! { native_key "#ZlibBase"; realm { "node:zlib.Deflate.<prototype>.<prototype>", receiver = "%NativeNamespace:zlib%", kind = prototype, instance = "node:zlib.Deflate.prototype.<prototype>.<prototype>", extends = "node:stream.Transform"; } })
        },
        _ => return None,
    })
}

/// A native constructor by export name; a `#`-prefixed name is node's internal
/// constructor (no public export), minted and attached like a parent.
pub(crate) fn native_constructor_value(module: &str, name: &str) -> f64 {
    if name.starts_with('#') {
        private_parent_value(module, name)
    } else {
        bound_native_callable_export_value(module, name)
    }
}

#[inline(always)]
fn private_parent_value(module: &str, name: &str) -> f64 {
    let key = format!("{module}\0{name}");
    if let Some(value) = minted_native_callable_export(&key) {
        return value;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(bound_native_callable_export_value(module, name));
    let addr = crate::value::js_nanbox_get_pointer(value.get_nanbox_f64()) as usize;
    unsafe {
        match module {
            "crypto" => {
                nm_attach_crypto(name, value.get_nanbox_f64(), addr);
            }
            "zlib" => {
                nm_attach_zlib(name, value.get_nanbox_f64(), addr);
            }
            "readline" => {
                nm_attach_readline(name, value.get_nanbox_f64(), addr);
            }
            "http2" => {
                nm_attach_http(name, value.get_nanbox_f64(), addr);
            }
            _ => unreachable!("internal constructor declaration"),
        }
    }
    value.get_nanbox_f64()
}

fn finish_prototype(constructor: f64, proto: f64) -> f64 {
    // Minted function prototypes and internal aliases use Node's data
    // descriptors. Repeated parent visits reuse the attributes on the shape.
    let scope = crate::gc::RuntimeHandleScope::new();
    let constructor = scope.root_nanbox_f64(constructor);
    let proto = scope.root_nanbox_f64(proto);
    for (is_constructor, key, bits) in [(true, "prototype", 1), (false, "constructor", 5)] {
        let value = if is_constructor {
            constructor.get_nanbox_f64()
        } else {
            proto.get_nanbox_f64()
        };
        let addr = crate::value::js_nanbox_get_pointer(value) as usize;
        if crate::object::get_property_attrs(addr, key).is_none_or(|attrs| attrs.bits != bits) {
            crate::object::set_builtin_property_attrs(
                addr,
                key.to_string(),
                crate::object::PropertyAttrs { bits },
            );
        }
    }
    proto.get_nanbox_f64()
}

fn prototype(constructor: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let ctor = scope.root_nanbox_f64(constructor);
    let proto = crate::object::js_function_prototype_value_for_read(ctor.get_nanbox_f64());
    if proto.to_bits() != crate::value::TAG_UNDEFINED {
        return finish_prototype(ctor.get_nanbox_f64(), proto);
    }
    // Internal Node constructors have no public module export. Their actual
    // prototype shapes still participate in the same chain.
    let proto = scope.root_raw_mut_ptr(crate::realm_decl! { birth js_object_alloc_with_shape(
        0,
        1,
        c"constructor".as_ptr().cast(),
        12,
    ); realm { "node:readline/promises.Interface.prototype.<prototype>", extends = "node:readline/promises.Interface.prototype.<prototype>.<prototype>", members = { constructor = ref("node:readline/promises.Interface.<prototype>"); }; "node:readline/promises.Interface.prototype.<prototype>.<prototype>", extends = "node:events.EventEmitter.prototype", members = { constructor = ref("node:readline/promises.Interface.<prototype>.<prototype>"); }; "node:crypto.Cipheriv.prototype.<prototype>", extends = "node:stream.Transform.prototype", members = { constructor = ref("node:crypto.Cipheriv.<prototype>"); _readableState = accessor(get = "node:crypto.Cipheriv.prototype.<prototype>._readableState.<get>", set = "node:crypto.Cipheriv.prototype.<prototype>._readableState.<set>"); _writableState = accessor(get = "node:crypto.Cipheriv.prototype.<prototype>._writableState.<get>", set = "node:crypto.Cipheriv.prototype.<prototype>._writableState.<set>"); }; "node:crypto.Hash.prototype", extends = "node:crypto.Cipheriv.prototype.<prototype>", members = { constructor = ref("node:crypto.Hash.prototype.constructor"); copy, attrs = writable | enumerable | configurable; _transform, attrs = writable | enumerable | configurable; _flush, attrs = writable | enumerable | configurable; update, attrs = writable | enumerable | configurable; digest, attrs = writable | enumerable | configurable; }; "node:crypto.Hmac.prototype", extends = "node:crypto.Cipheriv.prototype.<prototype>", members = { constructor = ref("node:crypto.Hmac.prototype.constructor"); update, attrs = writable | enumerable | configurable; digest, attrs = writable | enumerable | configurable; _flush, attrs = writable | enumerable | configurable; _transform = ref("node:crypto.Hash.prototype._transform"), attrs = writable | enumerable | configurable; }; "node:zlib.BrotliCompress.prototype.<prototype>", extends = "node:zlib.Deflate.prototype.<prototype>", members = { constructor = ref("node:zlib.BrotliCompress.<prototype>"); }; "node:zlib.Deflate.prototype.<prototype>", extends = "node:zlib.Deflate.prototype.<prototype>.<prototype>", members = { constructor = ref("node:zlib.Deflate.<prototype>"); }; "node:zlib.Deflate.prototype.<prototype>.<prototype>", extends = "node:stream.Transform.prototype", members = { constructor = ref("node:zlib.Deflate.<prototype>.<prototype>"); _closed = accessor(get = "node:zlib.Deflate.prototype.<prototype>.<prototype>._closed.<get>"), attrs = enumerable | configurable; }; "node:zlib.ZstdCompress.prototype.<prototype>", extends = "node:zlib.Deflate.prototype.<prototype>.<prototype>", members = { constructor = ref("node:zlib.ZstdCompress.<prototype>"); }; "node:http2.Http2ServerRequest.prototype", extends = "node:stream.Readable.prototype", members = { constructor; aborted = accessor(get = "node:http2.Http2ServerRequest.prototype.aborted.<get>"); complete = accessor(get = "node:http2.Http2ServerRequest.prototype.complete.<get>"); stream = accessor(get = "node:http2.Http2ServerRequest.prototype.stream.<get>"); headers = accessor(get = "node:http2.Http2ServerRequest.prototype.headers.<get>"); rawHeaders = accessor(get = "node:http2.Http2ServerRequest.prototype.rawHeaders.<get>"); trailers = accessor(get = "node:http2.Http2ServerRequest.prototype.trailers.<get>"); rawTrailers = accessor(get = "node:http2.Http2ServerRequest.prototype.rawTrailers.<get>"); httpVersionMajor = accessor(get = "node:http2.Http2ServerRequest.prototype.httpVersionMajor.<get>"); httpVersionMinor = accessor(get = "node:http2.Http2ServerRequest.prototype.httpVersionMinor.<get>"); httpVersion = accessor(get = "node:http2.Http2ServerRequest.prototype.httpVersion.<get>"); socket = accessor(get = "node:http2.Http2ServerRequest.prototype.socket.<get>"); connection = accessor(get = "node:http2.Http2ServerRequest.prototype.connection.<get>"); authority = accessor(get = "node:http2.Http2ServerRequest.prototype.authority.<get>"); scheme = accessor(get = "node:http2.Http2ServerRequest.prototype.scheme.<get>"); method = accessor(get = "node:http2.Http2ServerRequest.prototype.method.<get>", set = "node:http2.Http2ServerRequest.prototype.method.<set>"); url = accessor(get = "node:http2.Http2ServerRequest.prototype.url.<get>", set = "node:http2.Http2ServerRequest.prototype.url.<set>"); _read; setTimeout; }; "node:http2.Http2ServerResponse.prototype", extends = "node:stream.Stream.prototype", members = { constructor; _header = accessor(get = "node:http2.Http2ServerResponse.prototype._header.<get>"); writableEnded = accessor(get = "node:http2.Http2ServerResponse.prototype.writableEnded.<get>"); finished = accessor(get = "node:http2.Http2ServerResponse.prototype.finished.<get>"); socket = accessor(get = "node:http2.Http2ServerResponse.prototype.socket.<get>"); connection = accessor(get = "node:http2.Http2ServerResponse.prototype.connection.<get>"); stream = accessor(get = "node:http2.Http2ServerResponse.prototype.stream.<get>"); headersSent = accessor(get = "node:http2.Http2ServerResponse.prototype.headersSent.<get>"); writableCorked = accessor(get = "node:http2.Http2ServerResponse.prototype.writableCorked.<get>"); writableHighWaterMark = accessor(get = "node:http2.Http2ServerResponse.prototype.writableHighWaterMark.<get>"); writableObjectMode = accessor(get = "node:http2.Http2ServerResponse.prototype.writableObjectMode.<get>"); writableFinished = accessor(get = "node:http2.Http2ServerResponse.prototype.writableFinished.<get>"); writableLength = accessor(get = "node:http2.Http2ServerResponse.prototype.writableLength.<get>"); writableNeedDrain = accessor(get = "node:http2.Http2ServerResponse.prototype.writableNeedDrain.<get>"); sendDate = accessor(get = "node:http2.Http2ServerResponse.prototype.sendDate.<get>", set = "node:http2.Http2ServerResponse.prototype.sendDate.<set>"); statusCode = accessor(get = "node:http2.Http2ServerResponse.prototype.statusCode.<get>", set = "node:http2.Http2ServerResponse.prototype.statusCode.<set>"); statusMessage = accessor(get = "node:http2.Http2ServerResponse.prototype.statusMessage.<get>", set = "node:http2.Http2ServerResponse.prototype.statusMessage.<set>"); setTrailer; addTrailers; getHeader; getHeaderNames; getHeaders; hasHeader; removeHeader; setHeader; appendHeader; flushHeaders; writeHead; cork; uncork; write; end; destroy; setTimeout; createPushResponse; writeInformation; writeContinue; writeEarlyHints; }; } });
    proto.with_mut_ptr(|p| js_object_set_field(p, 0, JSValue::from_bits(ctor.get_nanbox_u64())));
    let value =
        proto.with_mut_ptr(|p: *mut ObjectHeader| crate::value::js_nanbox_pointer(p as i64));
    crate::closure::closure_set_dynamic_prop(
        crate::value::js_nanbox_get_pointer(ctor.get_nanbox_f64()) as usize,
        "prototype",
        value,
    );
    finish_prototype(ctor.get_nanbox_f64(), value)
}

pub(crate) fn link_parent(value: f64, parent: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let ctor = scope.root_nanbox_f64(value);
    let parent = scope.root_nanbox_f64(parent);
    let proto = scope.root_nanbox_f64(prototype(ctor.get_nanbox_f64()));
    let parent_proto = scope.root_nanbox_f64(prototype(parent.get_nanbox_f64()));
    crate::object::js_object_set_prototype_of(ctor.get_nanbox_f64(), parent.get_nanbox_f64());
    // A prototype born on a layout naming its parent (`runtime_layouts::
    // node_prototypes`) already has it: no relink, which on a sealed
    // prototype would be a write.
    if proto.get_nanbox_u64() != parent_proto.get_nanbox_u64()
        && crate::object::js_object_get_prototype_of(proto.get_nanbox_f64()).to_bits()
            != parent_proto.get_nanbox_u64()
    {
        crate::object::js_object_set_prototype_of(
            proto.get_nanbox_f64(),
            parent_proto.get_nanbox_f64(),
        );
    }
    ctor.get_nanbox_f64()
}

#[inline(always)]
#[rustfmt::skip] unsafe fn attach(module: &str, name: &str, value: f64) -> f64 {
    if native_parent(module, name).is_none()
        && !matches!(
            (module, name),
            ("net", "BlockList" | "SocketAddress") | ("crypto", "ECDH") | ("repl", "Recoverable")
        )
    {
        return value;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let ctor = scope.root_nanbox_f64(value);
    if let Some(display) = name.strip_prefix('#') {
        callable_exports::set_bound_native_closure_name(
            crate::value::js_nanbox_get_pointer(ctor.get_nanbox_f64())
                as *mut crate::closure::ClosureHeader,
            display,
        );
    }
    if module == "crypto" && matches!(name, "Hash" | "Hmac") {
        callable_exports::set_bound_native_closure_name(
            crate::value::js_nanbox_get_pointer(ctor.get_nanbox_f64())
                as *mut crate::closure::ClosureHeader,
            realm_crypto_deprecated!(name),
        );
    }
    match (module, name) {
        ("net", "BlockList") => {
            own_static(ctor.get_nanbox_f64(), "isBlockList", 0, realm_native_predicate_public!(length));
        }
        ("net", "SocketAddress") => {
            own_static(ctor.get_nanbox_f64(), "isSocketAddress", 1, realm_native_predicate_public!(length));
            own_static(ctor.get_nanbox_f64(), "parse", 2, realm_native_predicate_public!(length));
        }
        ("crypto", "ECDH") => {
            own_static(ctor.get_nanbox_f64(), "convertKey", 3, 5);
        }
        _ => {}
    }
    if module == "repl" && name == "Recoverable" {
        let parent = crate::object::builtin_constructor_value("SyntaxError");
        return link_parent(ctor.get_nanbox_f64(), parent);
    }
    if (module, name) == ("tls", "Server") {
        crate::tls::server_prototype::install(prototype(ctor.get_nanbox_f64()));
    }
    if matches!((module, name), ("http" | "https", "Server" | "Agent")) {
        let proto = prototype(ctor.get_nanbox_f64());
        let proto = scope.root_nanbox_f64(proto);
        if (module, name) == ("http", "Server") {
            crate::object::builtin_proto::name_runtime_prototype(
                crate::value::js_nanbox_get_pointer(proto.get_nanbox_f64()) as *mut ObjectHeader,
                crate::closure::shape::INTRINSIC_SERIAL_HTTP_SERVER_PROTOTYPE,
            );
        }
        let provider = crate::value::JS_NATIVE_HTTP_DISPATCH.load(std::sync::atomic::Ordering::SeqCst);
        if !provider.is_null() {
            let dispatch: unsafe extern "C" fn(*const u8, usize, *const u8, usize, *const f64, usize) -> f64
                = std::mem::transmute(provider);
            let name: &[u8] =
                if name == "Agent" { b"#Agent.prototype" } else { b"#Server.prototype" };
            dispatch(module.as_ptr(), module.len(), name.as_ptr(), name.len(), &proto.get_nanbox_f64(), 1);
        }
    }
    if module == "http2" {
        // As above: perry-ext-http installs the members it implements.
        let proto = scope.root_nanbox_f64(prototype(ctor.get_nanbox_f64()));
        let provider = crate::value::JS_NATIVE_HTTP_DISPATCH.load(std::sync::atomic::Ordering::SeqCst);
        if !provider.is_null() {
            let dispatch: unsafe extern "C" fn(*const u8, usize, *const u8, usize, *const f64, usize) -> f64
                = std::mem::transmute(provider);
            let target = b"#prototype";
            let name = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
            let args = [proto.get_nanbox_f64(), crate::value::js_nanbox_string(name as i64)];
            dispatch(module.as_ptr(), module.len(), target.as_ptr(), target.len(), args.as_ptr(), args.len());
        }
    }
    if (module, name) == ("http", "Agent") {
        let agent = crate::value::js_nanbox_get_pointer(ctor.get_nanbox_f64()) as usize;
        crate::closure::closure_set_dynamic_prop(agent, "defaultMaxSockets", f64::INFINITY);
    }
    if let Some(parent_value) = native_parent(module, name) {
        let parent = scope.root_nanbox_f64(parent_value());
        if module == "crypto" && matches!(name, "Hash" | "Hmac") {
            // Deprecated wrappers share the original constructor's prototype.
            // Store the alias once; prototype reads use the actual own field.
            let proto = scope.root_nanbox_f64(prototype(parent.get_nanbox_f64()));
            crate::closure::closure_set_dynamic_prop(
                crate::value::js_nanbox_get_pointer(ctor.get_nanbox_f64()) as usize,
                "prototype",
                proto.get_nanbox_f64(),
            );
        }
        link_parent(ctor.get_nanbox_f64(), parent.get_nanbox_f64());
    }
    if module == "crypto" && matches!(name, "#Hash" | "#Hmac" | "#Mac") {
        // The internal Hash / Hmac / Mac constructors own the family prototype:
        // install its methods when the constructor is created, so reading
        // `crypto.Hash.prototype` before any `createHash` sees them.
        let proto = scope.root_nanbox_f64(prototype(ctor.get_nanbox_f64()));
        let ptr = crate::value::JS_NATIVE_CRYPTO_DISPATCH.load(std::sync::atomic::Ordering::SeqCst);
        if !ptr.is_null() {
            let dispatch: crate::value::JsNativeCryptoDispatchFn = std::mem::transmute(ptr);
            let args = [proto.get_nanbox_f64()];
            let method: &[u8] = match name {
                "#Hash" => b"__adopt_hash_prototype",
                "#Hmac" => b"__adopt_hmac_prototype",
                _ => b"__adopt_mac_prototype",
            };
            dispatch(method.as_ptr(), method.len(), args.as_ptr(), args.len());
            // Hmac copies the original stream functions before either
            // prototype is observable. A recursive visit reuses the export.
            if name == "#Hash" {
                private_parent_value(module, "#Hmac");
            }
        }
    }
    if (module, name) == ("worker_threads", "Worker") {
        let proto = scope.root_nanbox_f64(prototype(ctor.get_nanbox_f64()));
        crate::messaging::install_worker_metadata_getters(proto.get_nanbox_f64());
        crate::messaging::install_worker_async_dispose(proto.get_nanbox_f64());
    }
    if (module, name) == ("zlib", "#ZlibBase") {
        install_zlib_closed_getter(prototype(ctor.get_nanbox_f64()));
    }
    if (module, name) == ("crypto", "#AsymmetricKeyObject") {
        let proto = prototype(ctor.get_nanbox_f64());
        crate::key_object::install_asymmetric_prototype(
            crate::value::js_nanbox_get_pointer(proto) as *mut ObjectHeader,
        );
    }
    if (module, name) == ("crypto", "#LazyTransform") {
        let proto = prototype(ctor.get_nanbox_f64());
        crate::node_stream::native_hooks::install_lazy_state_getters(
            crate::value::js_nanbox_get_pointer(proto) as *mut ObjectHeader,
        );
    }
    ctor.get_nanbox_f64()
}

macro_rules! attach_handler {
    ($name:ident, $module:literal, $own:ident) => {
        #[inline(always)]
        pub(crate) unsafe fn $name(name: &str, value: f64, addr: usize) -> f64 {
            let scope = crate::gc::RuntimeHandleScope::new();
            let ctor = scope.root_nanbox_f64(value);
            // Decorators mutate this value; allocations may relocate it.
            // Reread our root rather than overwriting it with a raw return.
            callable_exports::$own(name, ctor.get_nanbox_f64(), addr);
            attach($module, name, ctor.get_nanbox_f64())
        }
    };
    ($name:ident, $module:literal) => {
        #[inline(always)]
        pub(crate) unsafe fn $name(name: &str, value: f64, _addr: usize) -> f64 {
            attach($module, name, value)
        }
    };
}
attach_handler!(
    nm_attach_child_process,
    "child_process",
    nm_attach_child_process
);
attach_handler!(nm_attach_cluster, "cluster", nm_attach_cluster);
attach_handler!(nm_attach_crypto, "crypto", nm_attach_crypto);
attach_handler!(nm_attach_events, "events", nm_attach_events);
attach_handler!(nm_attach_stream, "stream", nm_attach_stream);
attach_handler!(nm_attach_tls, "tls", nm_attach_tls);
attach_handler!(nm_attach_tty, "tty", nm_attach_tty);
attach_handler!(nm_attach_dgram, "dgram");
#[inline(always)]
pub(crate) unsafe fn nm_attach_domain(name: &str, value: f64, _addr: usize) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let ctor = scope.root_nanbox_f64(value);
    attach("domain", name, ctor.get_nanbox_f64());
    if name == "Domain" {
        let proto = scope.root_nanbox_f64(crate::object::js_function_prototype_value_for_read(
            ctor.get_nanbox_f64(),
        ));
        let ptr = crate::value::JS_NATIVE_DOMAIN_DISPATCH.load(std::sync::atomic::Ordering::SeqCst);
        if !ptr.is_null() {
            let dispatch: crate::value::JsNativeDomainDispatchFn = std::mem::transmute(ptr);
            let args = [proto.get_nanbox_f64()];
            let method = b"__adopt_prototype";
            dispatch(method.as_ptr(), method.len(), args.as_ptr(), args.len());
        }
    }
    ctor.get_nanbox_f64()
}
#[inline(always)]
pub(crate) unsafe fn nm_attach_fs(name: &str, value: f64, _addr: usize) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let ctor = scope.root_nanbox_f64(value);
    callable_exports::attach_fs_members(name, ctor.get_nanbox_f64());
    attach("fs", name, ctor.get_nanbox_f64());
    if name.ends_with("Stream") {
        crate::fs::install_stream_methods(name, prototype(ctor.get_nanbox_f64()));
    }
    ctor.get_nanbox_f64()
}
#[inline(always)]
pub(crate) unsafe fn nm_attach_inspector(name: &str, value: f64, _addr: usize) -> f64 {
    let (module, _) = callable_exports::bound_native_callable_module_and_method(value).unwrap();
    let scope = crate::gc::RuntimeHandleScope::new();
    let ctor = scope.root_nanbox_f64(attach(&module, name, value));
    if name == "Session" {
        crate::node_inspector::install_session_prototype(
            prototype(ctor.get_nanbox_f64()),
            module == "inspector/promises",
        );
    }
    ctor.get_nanbox_f64()
}

#[inline(always)]
pub(crate) unsafe fn nm_attach_net(name: &str, value: f64, _addr: usize) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let ctor = scope.root_nanbox_f64(attach("net", name, value));
    // The constructor is already published. Adoption therefore finds this
    // exact prototype, even when the first read precedes any allocation.
    if let Some(class) = crate::native_payload::export_class_id("net", name) {
        crate::object::native_module_dispatch::net_provider_call(
            "adoptPrototype",
            &[f64::from(class)],
        );
    }
    ctor.get_nanbox_f64()
}
attach_handler!(nm_attach_readline, "readline");
attach_handler!(nm_attach_repl, "repl");
attach_handler!(nm_attach_zlib, "zlib");
attach_handler!(nm_attach_worker, "worker_threads");

// These two existing buckets serve multiple module namespaces. Their parent
// differs with the namespace, so read the constructor's captured namespace.
#[inline(always)]
pub(crate) unsafe fn nm_attach_http(name: &str, value: f64, addr: usize) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let ctor = scope.root_nanbox_f64(value);
    callable_exports::nm_attach_http(name, ctor.get_nanbox_f64(), addr);
    let (module, _) =
        callable_exports::bound_native_callable_module_and_method(ctor.get_nanbox_f64()).unwrap();
    attach(&module, name, ctor.get_nanbox_f64())
}

extern "C" fn own_static_thunk(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    a: f64,
    b: f64,
    c: f64,
    d: f64,
    e: f64,
) -> f64 {
    let kind = crate::closure::js_closure_get_capture_f64(closure, 0) as u8;
    let (provider, method) = if kind == 3 {
        (&crate::value::JS_NATIVE_CRYPTO_DISPATCH, "convertKey")
    } else {
        (
            &crate::value::JS_NATIVE_NET_DISPATCH,
            match kind {
                0 => "BlockList.isBlockList",
                1 => "SocketAddress.isSocketAddress",
                _ => "SocketAddress.parse",
            },
        )
    };
    let ptr = provider.load(std::sync::atomic::Ordering::SeqCst);
    if ptr.is_null() {
        let (module, method) = if kind == 3 {
            ("crypto", "ECDH.convertKey")
        } else {
            ("net", method)
        };
        return crate::object::native_module_dispatch::missing_provider(module, method);
    }
    // The provider reads these slots across allocations; expose rewriteable
    // argument cells to the collector rather than copying unrooted doubles.
    let args = [a, b, c, d, e].map(std::cell::UnsafeCell::new);
    let result = {
        let argument_scope = crate::gc::RuntimeHandleScope::new();
        // SAFETY: the cells outlive the guard.
        let _argument_roots = unsafe { argument_scope.root_cells(&args) };
        crate::exception::catch_thrown(|| unsafe {
            let dispatch: crate::value::JsNativeNetDispatchFn = std::mem::transmute(ptr);
            dispatch(
                method.as_ptr(),
                method.len(),
                args.as_ptr().cast(),
                args.len(),
            )
        })
    };
    match result {
        Ok(value) => value,
        Err(error) => crate::exception::rethrow_caught(error),
    }
}

fn own_static(ctor: f64, name: &str, kind: u8, length: u32) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let ctor = scope.root_nanbox_f64(ctor);
    let method = scope.root_raw_mut_ptr(crate::closure::js_closure_alloc(
        crate::fn_info!(#[realm(realm_decl! { "node:crypto.ECDH.convertKey", capture = [number_argument(own_static, kind)], constructible = true; "node:net.BlockList.isBlockList", capture = [number_argument(own_static, kind)], spec = {length = 1}, emit = metadata(realm_native_predicate_public); "node:net.SocketAddress.isSocketAddress", capture = [number_argument(own_static, kind)], spec = {length = 1}, emit = metadata(realm_native_predicate_public); "node:net.SocketAddress.parse", capture = [number_argument(own_static, kind)], spec = {length = 1}, emit = metadata(realm_native_predicate_public); })] export crate::object::native_module::constructor_shapes::own_static_thunk, 5; with_declared(5)),
        1,
    ));
    method.with_mut_ptr(|p| crate::closure::js_closure_set_capture_f64(p, 0, kind as f64));
    method.with_mut_ptr(|p| callable_exports::set_bound_native_closure_name(p, name));
    method.with_mut_ptr(|p: *mut crate::closure::ClosureHeader| {
        callable_exports::set_builtin_closure_length(p as usize, length);
        if kind != 3 {
            callable_exports::set_builtin_closure_non_constructable(p as usize);
        }
    });
    crate::closure::closure_set_dynamic_prop(
        crate::value::js_nanbox_get_pointer(ctor.get_nanbox_f64()) as usize,
        name,
        method.with_mut_ptr(|p: *mut crate::closure::ClosureHeader| {
            crate::value::js_nanbox_pointer(p as i64)
        }),
    );
    crate::object::set_builtin_property_attrs(
        crate::value::js_nanbox_get_pointer(ctor.get_nanbox_f64()) as usize,
        name.to_string(),
        crate::object::PropertyAttrs::new(true, kind == 3, true),
    );
    ctor.get_nanbox_f64()
}

extern "C" fn default_max_listeners_get(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    crate::closure::js_closure_get_capture_f64(closure, 0)
}
extern "C" fn default_max_listeners_set(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    let js = JSValue::from_bits(value.to_bits());
    if !js.is_number() || value.is_nan() || value < 0.0 {
        crate::fs::validate::throw_range_error_with_code(
            "The value of defaultMaxListeners is out of range. It must be a non-negative number.",
        );
    }
    let getter = crate::closure::js_closure_get_capture_f64(closure, 0);
    crate::closure::js_closure_set_capture_f64(
        crate::value::js_nanbox_get_pointer(getter) as *mut crate::closure::ClosureHeader,
        0,
        value,
    );
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

pub(crate) extern "C" fn capture_rejections_get(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let ctor = scope.root_nanbox_f64(crate::closure::js_closure_get_capture_f64(closure, 0));
    let key = scope.root_nanbox_f64(crate::closure::js_closure_get_capture_f64(closure, 1));
    let proto = scope.root_nanbox_f64(
        crate::node_stream::own_prototype_by_bag(ctor.get_nanbox_f64()).unwrap_or_else(|| {
            crate::object::js_function_prototype_value_for_read(ctor.get_nanbox_f64())
        }),
    );
    capture_property_get(proto.get_nanbox_f64(), key.get_nanbox_f64())
}
pub(crate) fn capture_property_get(proto: f64, key: f64) -> f64 {
    if proto.to_bits() == crate::value::TAG_NULL || proto.to_bits() == crate::value::TAG_UNDEFINED {
        crate::collection_iter::throw_type_error(
            "Cannot read capture property of null or undefined",
        );
    }
    unsafe { crate::object::js_object_get_property_key(proto, key) }
}
extern "C" fn capture_rejections_set(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    if value.to_bits() != crate::value::TAG_TRUE && value.to_bits() != crate::value::TAG_FALSE {
        crate::fs::validate::throw_type_error_with_code(
            &format!(
                "The \"captureRejections\" property must be of type boolean. Received {}",
                crate::fs::validate::describe_received(value)
            ),
            "ERR_INVALID_ARG_TYPE",
        );
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let ctor = scope.root_nanbox_f64(crate::closure::js_closure_get_capture_f64(closure, 0));
    let key = scope.root_nanbox_f64(crate::closure::js_closure_get_capture_f64(closure, 1));
    let proto = scope.root_nanbox_f64(
        crate::node_stream::own_prototype_by_bag(ctor.get_nanbox_f64()).unwrap_or_else(|| {
            crate::object::js_function_prototype_value_for_read(ctor.get_nanbox_f64())
        }),
    );
    let result = crate::proxy::reflect_ordinary_set_with_receiver(
        proto.get_nanbox_f64(),
        key.get_nanbox_f64(),
        value,
        proto.get_nanbox_f64(),
    );
    if result.to_bits() == crate::value::TAG_FALSE {
        crate::collection_iter::throw_type_error("Cannot assign to read only capture property");
    }
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

pub(crate) fn install_event_emitter_statics(value: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let ctor = scope.root_nanbox_f64(value);
    for (method, export) in [
        (
            "addAbortListener",
            super::static_exports::js_native_export_6576656e7473_61646441626f72744c697374656e6572
                as extern "C" fn(i32) -> f64,
        ),
        (
            "once",
            super::static_exports::js_native_export_6576656e7473_6f6e6365
                as extern "C" fn(i32) -> f64,
        ),
        (
            "on",
            super::static_exports::js_native_export_6576656e7473_6f6e as extern "C" fn(i32) -> f64,
        ),
        (
            "getEventListeners",
            super::static_exports::js_native_export_6576656e7473_6765744576656e744c697374656e657273
                as extern "C" fn(i32) -> f64,
        ),
        (
            "getMaxListeners",
            super::static_exports::js_native_export_6576656e7473_6765744d61784c697374656e657273
                as extern "C" fn(i32) -> f64,
        ),
        (
            "listenerCount",
            super::static_exports::js_native_export_6576656e7473_6c697374656e6572436f756e74
                as extern "C" fn(i32) -> f64,
        ),
        (
            "setMaxListeners",
            super::static_exports::js_native_export_6576656e7473_7365744d61784c697374656e657273
                as extern "C" fn(i32) -> f64,
        ),
        (
            "init",
            super::static_exports::js_native_export_6576656e7473_696e6974
                as extern "C" fn(i32) -> f64,
        ),
    ] {
        let method_value = scope.root_nanbox_f64(export(0));
        crate::closure::closure_set_dynamic_prop(
            crate::value::js_nanbox_get_pointer(ctor.get_nanbox_f64()) as usize,
            method,
            method_value.get_nanbox_f64(),
        );
    }
    for (name, val) in [
        ("EventEmitter", ctor.get_nanbox_f64()),
        ("usingDomains", f64::from_bits(crate::value::TAG_FALSE)),
    ] {
        crate::closure::closure_set_dynamic_prop(
            crate::value::js_nanbox_get_pointer(ctor.get_nanbox_f64()) as usize,
            name,
            val,
        );
    }
    for (name, symbol) in [
        ("captureRejectionSymbol", "nodejs.rejection"),
        ("errorMonitor", "events.errorMonitor"),
    ] {
        let text = crate::string::js_string_from_bytes(symbol.as_ptr(), symbol.len() as u32);
        let sym =
            unsafe { crate::symbol::js_symbol_for(crate::value::js_nanbox_string(text as i64)) };
        crate::closure::closure_set_dynamic_prop(
            crate::value::js_nanbox_get_pointer(ctor.get_nanbox_f64()) as usize,
            name,
            sym,
        );
    }
    // Node exposes this as a lazy accessor. Besides preserving its shape,
    // laziness avoids eagerly materializing EventEmitter.prototype just to
    // link a child which the program may never request.
    let async_get = scope.root_raw_mut_ptr(crate::closure::js_closure_alloc(
        crate::fn_info!(#[realm("node:events.EventEmitter.EventEmitterAsyncResource.<get>", spec = {name = "lazyEventEmitterAsyncResource"}, emit = metadata(realm_event_resource_get_name))] export crate::object::native_module::constructor_shapes::event_async_resource_get, 0; with_name("get EventEmitterAsyncResource"), with_declared(0)),
        0,
    ));
    async_get.with_mut_ptr(|p| {
        callable_exports::set_bound_native_closure_name(p, realm_event_resource_get_name!(name))
    });
    async_get.with_mut_ptr(|p: *mut crate::closure::ClosureHeader| {
        callable_exports::set_builtin_closure_non_constructable(p as usize)
    });
    let addr = crate::value::js_nanbox_get_pointer(ctor.get_nanbox_f64()) as usize;
    crate::closure::closure_set_dynamic_prop(
        addr,
        "EventEmitterAsyncResource",
        f64::from_bits(crate::value::TAG_UNDEFINED),
    );
    crate::object::set_builtin_accessor_descriptor(
        addr,
        "EventEmitterAsyncResource".to_string(),
        crate::object::AccessorDescriptor {
            get: async_get
                .with_mut_ptr(|p: *mut crate::closure::ClosureHeader| {
                    crate::value::js_nanbox_pointer(p as i64)
                })
                .to_bits(),
            set: 0,
        },
        crate::object::PropertyAttrs::new(false, true, true),
    );
    for (name, initial, setter) in [
        (
            "defaultMaxListeners",
            10.0,
            crate::fn_info!(#[realm("node:events.EventEmitter.defaultMaxListeners.<set>", provider = closure, capture = [ref("node:events.EventEmitter.defaultMaxListeners.<get>")])] export crate::object::native_module::constructor_shapes::default_max_listeners_set, 1; with_name("set defaultMaxListeners"), with_declared(1), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
        ),
        (
            "captureRejections",
            f64::from_bits(crate::value::TAG_FALSE),
            crate::fn_info!(#[realm("node:events.EventEmitter.captureRejections.<set>", provider = closure, capture = [ref("node:events.EventEmitter"), symbol(NP_SYMBOL_K_CAPTURE)])] export crate::object::native_module::constructor_shapes::capture_rejections_set, 1; with_name("set captureRejections"), with_declared(1), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
        ),
    ] {
        // node's `kCapture`: the key `EventEmitter.prototype`'s layout lists
        // (`runtime_layouts::NP_SYMBOL_K_CAPTURE`), born `false` there.
        let capture_key = if name == "captureRejections" {
            Some(
                scope.root_nanbox_f64(crate::object::runtime_layouts::runtime_symbol_value(
                    &crate::object::runtime_layouts::NP_SYMBOL_K_CAPTURE,
                )),
            )
        } else {
            None
        };
        let get = scope.root_raw_mut_ptr(crate::closure::js_closure_alloc(
            if name == "captureRejections" {
                crate::fn_info!(#[realm("node:events.EventEmitter.captureRejections.<get>", capture = [ref("node:events.EventEmitter"), symbol(NP_SYMBOL_K_CAPTURE)])] export crate::object::native_module::constructor_shapes::capture_rejections_get, 0; with_name("get captureRejections"), with_declared(0))
            } else {
                crate::fn_info!(#[realm("node:events.EventEmitter.defaultMaxListeners.<get>", capture = [number_property], effects = { returns(prim(num)) })] export crate::object::native_module::constructor_shapes::default_max_listeners_get, 0; with_name("get defaultMaxListeners"), with_declared(0))
            },
            if capture_key.is_some() { 2 } else { 1 },
        ));
        get.with_mut_ptr(|p| {
            crate::closure::js_closure_set_capture_f64(
                p,
                0,
                if capture_key.is_some() {
                    ctor.get_nanbox_f64()
                } else {
                    initial
                },
            );
            if let Some(key) = &capture_key {
                crate::closure::js_closure_set_capture_f64(p, 1, key.get_nanbox_f64());
            }
        });
        get.with_mut_ptr(|p| {
            callable_exports::set_bound_native_closure_name(p, &format!("get {name}"))
        });
        get.with_mut_ptr(|p: *mut crate::closure::ClosureHeader| {
            callable_exports::set_builtin_closure_non_constructable(p as usize)
        });
        let set = scope.root_raw_mut_ptr(crate::closure::js_closure_alloc(
            setter,
            if name == "captureRejections" { 2 } else { 1 },
        ));
        set.with_mut_ptr(|p| {
            if let Some(key) = &capture_key {
                crate::closure::js_closure_set_capture_f64(p, 0, ctor.get_nanbox_f64());
                crate::closure::js_closure_set_capture_f64(p, 1, key.get_nanbox_f64());
            } else {
                crate::closure::js_closure_set_capture_f64(
                    p,
                    0,
                    get.with_mut_ptr(|g: *mut crate::closure::ClosureHeader| {
                        crate::value::js_nanbox_pointer(g as i64)
                    }),
                );
            }
        });
        let addr = crate::value::js_nanbox_get_pointer(ctor.get_nanbox_f64()) as usize;
        // The accessor pair lives in the constructor's own property shape.
        crate::closure::closure_set_dynamic_prop(
            addr,
            name,
            f64::from_bits(crate::value::TAG_UNDEFINED),
        );
        crate::object::set_builtin_accessor_descriptor(
            addr,
            name.to_string(),
            crate::object::AccessorDescriptor {
                get: get
                    .with_mut_ptr(|p: *mut crate::closure::ClosureHeader| {
                        crate::value::js_nanbox_pointer(p as i64)
                    })
                    .to_bits(),
                set: set
                    .with_mut_ptr(|p: *mut crate::closure::ClosureHeader| {
                        crate::value::js_nanbox_pointer(p as i64)
                    })
                    .to_bits(),
            },
            crate::object::PropertyAttrs::new(false, true, false),
        );
    }
    ctor.get_nanbox_f64()
}

extern "C" fn event_async_resource_get(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    super::static_exports::js_native_export_6576656e7473_4576656e74456d69747465724173796e635265736f75726365(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn constructor_statics2_parents_live_on_shapes() {
        crate::object::native_module_registry::js_nm_install_stream();
        crate::object::native_module_registry::js_nm_install_net();
        crate::object::native_module_registry::js_nm_install_worker_threads();
        for (module, name, pm, pn) in [
            ("stream", "Readable", "stream", "Stream"),
            ("stream", "Writable", "stream", "Stream"),
            ("stream", "Duplex", "stream", "Readable"),
            ("stream", "Transform", "stream", "Duplex"),
            ("stream", "PassThrough", "stream", "Transform"),
            ("net", "Socket", "stream", "Duplex"),
            ("net", "Server", "events", "EventEmitter"),
            ("worker_threads", "Worker", "events", "EventEmitter"),
        ] {
            let scope = crate::gc::RuntimeHandleScope::new();
            let ctor = scope.root_nanbox_f64(bound_native_callable_export_value(module, name));
            let parent = scope.root_nanbox_f64(bound_native_callable_export_value(pm, pn));
            assert_eq!(
                crate::object::js_object_get_prototype_of(ctor.get_nanbox_f64()).to_bits(),
                parent.get_nanbox_u64(),
                "{module}.{name}"
            );
            let proto = scope.root_nanbox_f64(prototype(ctor.get_nanbox_f64()));
            let pp = scope.root_nanbox_f64(prototype(parent.get_nanbox_f64()));
            assert_eq!(
                crate::object::js_object_get_prototype_of(proto.get_nanbox_f64()).to_bits(),
                pp.get_nanbox_u64()
            );
            let key = crate::string::js_string_from_bytes(b"defaultMaxListeners".as_ptr(), 19);
            assert_eq!(
                crate::object::js_object_get_field_by_name(
                    crate::value::js_nanbox_get_pointer(ctor.get_nanbox_f64())
                        as *const ObjectHeader,
                    key
                )
                .as_number(),
                10.0
            );
        }
    }
    #[test]
    fn constructor_statics2_stream_statics_share_inherited_identity() {
        crate::object::native_module_registry::js_nm_install_stream();
        let scope = crate::gc::RuntimeHandleScope::new();
        let duplex = scope.root_nanbox_f64(bound_native_callable_export_value("stream", "Duplex"));
        let pass =
            scope.root_nanbox_f64(bound_native_callable_export_value("stream", "PassThrough"));
        let da = crate::value::js_nanbox_get_pointer(duplex.get_nanbox_f64()) as usize;
        let pa = crate::value::js_nanbox_get_pointer(pass.get_nanbox_f64()) as usize;
        for name in ["from", "fromWeb", "toWeb"] {
            assert_eq!(
                crate::closure::closure_get_dynamic_prop(da, name).to_bits(),
                crate::closure::closure_get_dynamic_prop(pa, name).to_bits()
            );
            assert!(!crate::closure::closure_has_own_dynamic_prop(pa, name));
        }
    }
    #[test]
    fn constructor_statics2_native_brands_also_follow_prototypes() {
        crate::object::native_module_registry::js_nm_install_crypto();
        crate::object::native_module_registry::js_nm_install_http();
        for (module, name) in [
            ("crypto", "Hash"),
            ("crypto", "Hmac"),
            ("crypto", "Cipheriv"),
            ("crypto", "Decipheriv"),
            ("http", "Agent"),
            ("https", "Agent"),
        ] {
            let scope = crate::gc::RuntimeHandleScope::new();
            let ctor = scope.root_nanbox_f64(bound_native_callable_export_value(module, name));
            let proto = scope.root_nanbox_f64(prototype(ctor.get_nanbox_f64()));
            let instance = scope.root_raw_mut_ptr(js_object_alloc(0, 0));
            let value = instance
                .with_mut_ptr(|p: *mut ObjectHeader| crate::value::js_nanbox_pointer(p as i64));
            crate::object::js_object_set_prototype_of(value, proto.get_nanbox_f64());
            assert_eq!(
                crate::object::js_instanceof_dynamic(
                    instance.with_mut_ptr(|p: *mut ObjectHeader| crate::value::js_nanbox_pointer(
                        p as i64
                    )),
                    ctor.get_nanbox_f64()
                )
                .to_bits(),
                crate::value::TAG_TRUE,
                "{module}.{name}"
            );
        }
    }
    #[test]
    fn constructor_statics2_user_class_keeps_its_native_static_parent() {
        const CHILD: u32 = 0x7611_0021;
        crate::object::native_module_registry::js_nm_install_stream();
        let scope = crate::gc::RuntimeHandleScope::new();
        let parent =
            scope.root_nanbox_f64(bound_native_callable_export_value("stream", "Transform"));
        unsafe {
            crate::object::js_register_class_name(CHILD, b"Statics2Child".as_ptr(), 13);
        }
        crate::object::js_register_class_parent_dynamic(CHILD, parent.get_nanbox_f64());
        let child = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(
            crate::object::class_value::class_value_ptr(CHILD) as i64,
        ));
        assert_eq!(
            crate::object::js_object_get_prototype_of(child.get_nanbox_f64()).to_bits(),
            parent.get_nanbox_u64()
        );
        let key = crate::string::js_string_from_bytes(b"getMaxListeners".as_ptr(), 15);
        let method = crate::object::js_object_get_field_by_name(
            crate::value::js_nanbox_get_pointer(child.get_nanbox_f64()) as *const ObjectHeader,
            key,
        );
        assert!(crate::closure::is_closure_ptr(
            crate::value::js_nanbox_get_pointer(f64::from_bits(method.bits())) as usize
        ));
    }
    #[test]
    fn constructor_statics2_undefined_getter_is_invoked_once_by_the_slow_entry() {
        const CHILD: u32 = 0x7611_0024;
        per_test_global! {
            static READS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        }
        extern "C" fn getter() -> f64 {
            READS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            f64::from_bits(crate::value::TAG_UNDEFINED)
        }
        READS.store(0, std::sync::atomic::Ordering::Relaxed);
        unsafe {
            crate::object::js_register_class_name(CHILD, b"UndefinedChild".as_ptr(), 14);
            crate::object::class_registry::js_register_class_static_getter(
                CHILD as i64,
                b"undefinedStatic".as_ptr(),
                15,
                getter as *const () as usize as i64,
            );
        }
        let child = crate::object::class_value::class_value_ptr(CHILD);
        let key = crate::string::js_string_from_bytes(b"undefinedStatic".as_ptr(), 15);
        let value = crate::object::field_get_set::js_object_get_field_slow(child as i64, key);
        assert_eq!(value.to_bits(), crate::value::TAG_UNDEFINED);
        assert_eq!(READS.load(std::sync::atomic::Ordering::Relaxed), 1);
    }
    #[test]
    fn constructor_statics2_reserved_native_parent_is_the_reflected_parent() {
        const CHILD: u32 = 0x7611_0023;
        crate::object::native_module_registry::js_nm_install_stream();
        let scope = crate::gc::RuntimeHandleScope::new();
        let parent =
            scope.root_nanbox_f64(bound_native_callable_export_value("stream", "Transform"));
        unsafe {
            crate::object::js_register_class_name(CHILD, b"ReservedChild".as_ptr(), 13);
        }
        crate::object::register_class(CHILD, 0xFFFF0074);
        let child = crate::object::class_value::class_value(CHILD);
        assert_eq!(
            crate::object::js_object_get_prototype_of(child).to_bits(),
            parent.get_nanbox_u64(),
        );
    }
    #[test]
    fn constructor_statics2_subclass_own_values_and_live_parent_win() {
        const CHILD: u32 = 0x7611_0022;
        crate::object::native_module_registry::js_nm_install_stream();
        let scope = crate::gc::RuntimeHandleScope::new();
        let parent =
            scope.root_nanbox_f64(bound_native_callable_export_value("stream", "Transform"));
        unsafe {
            crate::object::js_register_class_name(CHILD, b"Statics2Mutation".as_ptr(), 16);
        }
        crate::object::js_register_class_parent_dynamic(CHILD, parent.get_nanbox_f64());
        let child = crate::object::class_value::class_value_ptr(CHILD) as usize;
        let key = scope.root_string_ptr(crate::string::js_string_from_bytes(
            b"getMaxListeners".as_ptr(),
            15,
        ));
        let read = || {
            key.with_const_ptr::<crate::StringHeader, _>(|key| {
                crate::object::js_object_get_field_by_name(child as *const ObjectHeader, key).bits()
            })
        };
        let original = scope.root_nanbox_u64(read());
        assert!(crate::closure::is_closure_ptr(
            (original.get_nanbox_u64() & crate::value::POINTER_MASK) as usize,
        ));
        for bits in [
            crate::value::TAG_UNDEFINED,
            crate::value::TAG_NULL,
            41.0f64.to_bits(),
        ] {
            crate::closure::closure_set_dynamic_prop(
                child,
                "getMaxListeners",
                f64::from_bits(bits),
            );
            assert_eq!(read(), bits, "an own value is a complete Get");
        }
        assert!(crate::closure::closure_delete_own_dynamic_prop(
            child,
            "getMaxListeners"
        ));
        assert_eq!(
            read(),
            original.get_nanbox_u64(),
            "delete exposes the native ancestor"
        );
        let replacement = scope.root_raw_mut_ptr(crate::object::js_object_alloc_null_proto(0, 0));
        let replacement_value = replacement
            .with_mut_ptr(|p: *mut ObjectHeader| crate::value::js_nanbox_pointer(p as i64));
        crate::object::js_object_set_prototype_of(
            crate::value::js_nanbox_pointer(child as i64),
            replacement_value,
        );
        assert_eq!(
            read(),
            crate::value::TAG_UNDEFINED,
            "the definition parent is detached"
        );
        crate::object::js_object_set_prototype_of(
            crate::value::js_nanbox_pointer(child as i64),
            f64::from_bits(crate::value::TAG_NULL),
        );
        assert_eq!(
            read(),
            crate::value::TAG_UNDEFINED,
            "null ends the static chain"
        );
        crate::object::js_object_set_prototype_of(
            crate::value::js_nanbox_pointer(child as i64),
            parent.get_nanbox_f64(),
        );
        assert_eq!(read(), original.get_nanbox_u64());
    }
    #[test]
    fn constructor_statics2_deprecated_wrappers_share_parent_prototypes() {
        crate::object::native_module_registry::js_nm_install_crypto();
        for name in ["Hash", "Hmac"] {
            let scope = crate::gc::RuntimeHandleScope::new();
            let ctor = scope.root_nanbox_f64(bound_native_callable_export_value("crypto", name));
            let parent = scope.root_nanbox_f64(crate::object::js_object_get_prototype_of(
                ctor.get_nanbox_f64(),
            ));
            let cp = scope.root_nanbox_f64(prototype(ctor.get_nanbox_f64()));
            assert_eq!(
                cp.get_nanbox_u64(),
                prototype(parent.get_nanbox_f64()).to_bits()
            );
            let key = crate::string::js_string_from_bytes(b"constructor".as_ptr(), 11);
            assert_eq!(
                crate::object::js_object_get_field_by_name(
                    crate::value::js_nanbox_get_pointer(cp.get_nanbox_f64()) as *const ObjectHeader,
                    key
                )
                .bits(),
                parent.get_nanbox_u64()
            );
        }
    }
    #[test]
    fn constructor_statics2_prototype_descriptors_match_node() {
        crate::object::native_module_registry::js_nm_install_crypto();
        crate::object::native_module_registry::js_nm_install_stream();
        for (module, name, parent) in [
            ("crypto", "Hash", false),
            ("crypto", "Hash", true),
            ("crypto", "Hmac", false),
            ("crypto", "Hmac", true),
            ("stream", "Transform", false),
        ] {
            let scope = crate::gc::RuntimeHandleScope::new();
            let ctor = scope.root_nanbox_f64(bound_native_callable_export_value(module, name));
            let ctor = scope.root_nanbox_f64(if parent {
                crate::object::js_object_get_prototype_of(ctor.get_nanbox_f64())
            } else {
                ctor.get_nanbox_f64()
            });
            let proto = scope.root_nanbox_f64(prototype(ctor.get_nanbox_f64()));
            for (value, key, bits) in [
                (ctor.get_nanbox_f64(), "prototype", 1),
                (proto.get_nanbox_f64(), "constructor", 5),
            ] {
                assert_eq!(
                    crate::object::get_property_attrs(
                        crate::value::js_nanbox_get_pointer(value) as usize,
                        key
                    )
                    .expect("Node descriptor")
                    .bits,
                    bits
                );
            }
        }
    }
    #[test]
    fn constructor_statics2_own_static_descriptors_match_node() {
        crate::object::native_module_registry::js_nm_install_net();
        crate::object::native_module_registry::js_nm_install_crypto();
        for (module, name, method, bits) in [
            ("net", "BlockList", "isBlockList", 5),
            ("net", "SocketAddress", "isSocketAddress", 5),
            ("net", "SocketAddress", "parse", 5),
            ("crypto", "ECDH", "convertKey", 7),
        ] {
            let scope = crate::gc::RuntimeHandleScope::new();
            let ctor = scope.root_nanbox_f64(bound_native_callable_export_value(module, name));
            assert_eq!(
                crate::object::get_property_attrs(
                    crate::value::js_nanbox_get_pointer(ctor.get_nanbox_f64()) as usize,
                    method
                )
                .expect("own descriptor")
                .bits,
                bits
            );
        }
    }
    #[test]
    fn constructor_statics2_assignments_follow_constructor_setters() {
        crate::object::native_module_registry::js_nm_install_stream();
        let scope = crate::gc::RuntimeHandleScope::new();
        let ee =
            scope.root_nanbox_f64(bound_native_callable_export_value("events", "EventEmitter"));
        let child = scope.root_nanbox_f64(bound_native_callable_export_value("stream", "Readable"));
        let before = crate::closure::closure_get_dynamic_prop(
            crate::value::js_nanbox_get_pointer(ee.get_nanbox_f64()) as usize,
            "defaultMaxListeners",
        );
        let key = scope.root_raw_mut_ptr(crate::string::js_string_from_bytes(
            b"defaultMaxListeners".as_ptr(),
            19,
        ));
        crate::object::js_object_set_field_by_name(
            crate::value::js_nanbox_get_pointer(child.get_nanbox_f64()) as *mut ObjectHeader,
            key.get_raw_mut_ptr(),
            23.0,
        );
        assert_eq!(
            crate::closure::closure_get_dynamic_prop(
                crate::value::js_nanbox_get_pointer(ee.get_nanbox_f64()) as usize,
                "defaultMaxListeners"
            ),
            23.0
        );
        assert!(!crate::closure::closure_has_own_dynamic_prop(
            crate::value::js_nanbox_get_pointer(child.get_nanbox_f64()) as usize,
            "defaultMaxListeners"
        ));
        crate::object::js_object_set_field_by_name(
            crate::value::js_nanbox_get_pointer(ee.get_nanbox_f64()) as *mut ObjectHeader,
            key.get_raw_mut_ptr(),
            before,
        );
        assert_eq!(
            crate::closure::closure_get_dynamic_prop(
                crate::value::js_nanbox_get_pointer(ee.get_nanbox_f64()) as usize,
                "defaultMaxListeners"
            ),
            before
        );
    }
    #[test]
    fn constructor_statics2_async_statics_are_class_methods() {
        crate::object::native_module_registry::js_nm_install_async_hooks();
        for (name, method) in [
            ("AsyncResource", "bind"),
            ("AsyncLocalStorage", "bind"),
            ("AsyncLocalStorage", "snapshot"),
        ] {
            let scope = crate::gc::RuntimeHandleScope::new();
            let ctor =
                scope.root_nanbox_f64(bound_native_callable_export_value("async_hooks", name));
            let addr = crate::value::js_nanbox_get_pointer(ctor.get_nanbox_f64()) as usize;
            assert_eq!(
                crate::object::get_property_attrs(addr, method)
                    .expect("class static descriptor")
                    .bits,
                5
            );
            let value = scope.root_nanbox_f64(
                crate::closure::closure_get_own_dynamic_prop(addr, method).expect("own static"),
            );
            assert_eq!(
                crate::object::js_function_prototype_value_for_read(value.get_nanbox_f64())
                    .to_bits(),
                crate::value::TAG_UNDEFINED
            );
        }
    }
    #[test]
    fn constructor_statics2_shared_default_accessor() {
        crate::object::native_module_registry::js_nm_install_stream();
        let scope = crate::gc::RuntimeHandleScope::new();
        let ee =
            scope.root_nanbox_f64(bound_native_callable_export_value("events", "EventEmitter"));
        let child = scope.root_nanbox_f64(bound_native_callable_export_value("stream", "Readable"));
        let addr = crate::value::js_nanbox_get_pointer(ee.get_nanbox_f64()) as usize;
        let descriptor = crate::object::get_accessor_descriptor(addr, "defaultMaxListeners")
            .expect("Node shared default is an accessor");
        let setter = scope.root_nanbox_u64(descriptor.set);
        let before = crate::closure::closure_get_dynamic_prop(addr, "defaultMaxListeners");
        crate::closure::js_closure_call1(
            crate::value::js_nanbox_get_pointer(setter.get_nanbox_f64())
                as *const crate::closure::ClosureHeader,
            crate::closure::JsThis::from_f64(child.get_nanbox_f64()),
            23.0,
        );
        assert_eq!(
            crate::closure::closure_get_dynamic_prop(
                crate::value::js_nanbox_get_pointer(child.get_nanbox_f64()) as usize,
                "defaultMaxListeners"
            ),
            23.0
        );
        assert!(!crate::closure::closure_has_own_dynamic_prop(
            crate::value::js_nanbox_get_pointer(child.get_nanbox_f64()) as usize,
            "defaultMaxListeners"
        ));
        crate::closure::js_closure_call1(
            crate::value::js_nanbox_get_pointer(setter.get_nanbox_f64())
                as *const crate::closure::ClosureHeader,
            crate::closure::JsThis::from_f64(ee.get_nanbox_f64()),
            before,
        );
    }
    #[test]
    fn constructor_statics2_own_values_are_functions() {
        crate::object::native_module_registry::js_nm_install_net();
        crate::object::native_module_registry::js_nm_install_crypto();
        for (module, name, method) in [
            ("net", "BlockList", "isBlockList"),
            ("net", "SocketAddress", "isSocketAddress"),
            ("net", "SocketAddress", "parse"),
            ("crypto", "ECDH", "convertKey"),
        ] {
            let scope = crate::gc::RuntimeHandleScope::new();
            let ctor = scope.root_nanbox_f64(bound_native_callable_export_value(module, name));
            let addr = crate::value::js_nanbox_get_pointer(ctor.get_nanbox_f64()) as usize;
            let value = crate::closure::closure_get_dynamic_prop(addr, method);
            assert!(
                crate::closure::is_closure_ptr(crate::value::js_nanbox_get_pointer(value) as usize),
                "{module}.{name}.{method}"
            );
            assert_eq!(
                callable_exports::builtin_closure_is_non_constructable_value(value),
                module != "crypto"
            );
        }
    }
}
