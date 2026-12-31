//! Build-time emission of independently linkable builtin export declarations.
use std::{fmt::Write, path::Path};
pub fn emit(out: &Path) {
    use perry_dispatch::native_callable_exports::{
        CALLABLE_EXPORT_TABLE, canonical_native_callable_module,
        canonical_native_callable_property, export_bucket, export_value_symbol,
    };
    let mut source = String::new();
    for &(module, properties) in CALLABLE_EXPORT_TABLE {
        let Some(bucket) = export_bucket(module) else {
            continue;
        };
        for &property in properties {
            let symbol = export_value_symbol(module, property).unwrap();
            let raw_module = module;
            let raw_property = property;
            let property = canonical_native_callable_property(module, property);
            let module = canonical_native_callable_module(module, property);
            let module = if module == "util/types" {
                "util.types"
            } else {
                module
            };
            let attach = match bucket {
                "child_process" | "cluster" | "crypto" | "dgram" | "domain" | "events" | "fs"
                | "http" | "inspector" | "net" | "readline" | "repl" | "stream" | "tls" | "tty"
                | "zlib" => format!("super::constructor_shapes::nm_attach_{bucket}"),
                "assert" | "async_hooks" | "module" | "perf" | "sqlite" | "util" | "wasi" => {
                    let name = if bucket == "perf" {
                        "perf_hooks"
                    } else {
                        bucket
                    };
                    format!("super::callable_exports::nm_attach_{name}")
                }
                "worker_threads" => "super::constructor_shapes::nm_attach_worker".to_string(),
                "process" => "super::callable_exports::nm_attach_process".to_string(),
                "dns" => "crate::dns::resolver::attach".to_string(),
                // Only the classes: the attach links the codec's install.
                "v8" if property == "GCProfiler" || property.ends_with("erializer") => {
                    "crate::node_v8::attach_v8_constructor".to_string()
                }
                "bun" if matches!(property, "hash" | "plugin") => {
                    "super::callable_exports::nm_attach_bun".to_string()
                }
                _ => "no_decoration".to_string(),
            };
            let constructor = match bucket {
                "fs" | "events" | "stream" | "child_process" | "cluster" | "readline" | "repl"
                | "tls" | "tty" | "vm" | "wasi" => format!(
                    "super::super::class_registry::nm_ctor_{bucket}({module:?}, {property:?}, args, len)"
                ),
                "crypto" | "net" => format!(
                    "super::super::native_module_dispatch::nm_ctor_{bucket}({module:?}, {property:?}, args, len)"
                ),
                "assert" => format!(
                    "super::super::assert::assert_export_construct({property:?}, args, len)"
                ),
                "v8" if matches!(
                    property,
                    "Serializer" | "DefaultSerializer" | "Deserializer" | "DefaultDeserializer"
                ) =>
                {
                    format!(
                        "crate::node_v8::serde_constructor({module:?}, {property:?}, args, len)"
                    )
                }
                _ => "None".to_string(),
            };
            let constructor = match stream_constructor_member(bucket, module, property) {
                Some(member) => format!(
                    "{{ let opts = if len > 0 && !args.is_null() {{ *args }} else {{ f64::from_bits(crate::value::TAG_UNDEFINED) }}; Some(crate::node_stream::{member}(opts)) }}"
                ),
                None => constructor,
            };
            let constructor = if constructor == "None" {
                constructor
            } else {
                format!("with_arguments(args, len, |args| {{ {constructor} }})")
            };
            // The initializer writes on the receiver of the call. The export's
            // captured namespace is only the holder used for module dispatch.
            let invoke = if (bucket, property) == ("events", "init") {
                "crate::node_stream::event_emitter_init(_this.as_f64(), if len == 0 { f64::from_bits(crate::value::TAG_UNDEFINED) } else { *args })".to_string()
            } else if bucket == "stream" {
                stream_export_invoke(module, property)
            } else if bucket == "worker_threads" {
                format!("super::worker_environment::dispatch(&_ctx, {module:?}, {property:?})")
            } else {
                format!(
                    "super::super::class_handles::handle_method_result(super::super::native_module_dispatch::nm_dispatch_{bucket}(&_ctx, {module:?}, {property:?}))"
                )
            };
            let receiver_init = match (bucket, property) {
                ("net", "Socket" | "Stream" | "Server") => format!(
                    "if let Some(done) = super::super::native_module_dispatch::net_init_receiver(callee, _this, args, len, {}) {{ return done; }}",
                    property == "Server"
                ),
                _ => String::new(),
            };
            let dependencies = if (bucket == "events"
                && matches!(property, "EventEmitter" | "EventEmitterAsyncResource"))
                || (bucket == "stream"
                    && matches!(
                        property,
                        "Stream" | "Readable" | "Writable" | "Duplex" | "Transform" | "PassThrough"
                    )) {
                if bucket == "stream" {
                    "super::install_nm_ee_ops(); crate::stream_hooks::install(); super::super::native_module_registry::install_stream_constructor_metadata();"
                } else {
                    "super::install_nm_ee_ops(); crate::stream_hooks::install_emitter();"
                }
            } else if bucket == "wasi" {
                "crate::wasi_hook_slots::install();"
            } else {
                ""
            };
            writeln!(
                source,
                r#"
#[unsafe(no_mangle)]
pub extern "C" fn {symbol}(observe_writes: i32) -> f64 {{
    {dependencies}
    unsafe extern "C" fn body(callee: *const crate::closure::ClosureHeader,
        _this: crate::closure::JsThis, args: *const f64, len: usize) -> f64 {{
        let ns = crate::closure::js_closure_get_capture_f64(callee, 0);
        with_arguments(args, len, |args| {{
        {receiver_init}
        let _ctx = super::super::native_module_dispatch::NmCtx {{
            obj: crate::value::js_nanbox_get_pointer(ns) as *const super::super::ObjectHeader,
            args_ptr: args, args_len: len, assert_skip_prototype: false,
        }};
        {invoke}
        }})
    }}
    unsafe fn construct(args: *const f64, len: usize) -> Option<f64> {{
        let _ = (args, len);
        {constructor}
    }}
    static INFO: NativeExportInfo = NativeExportInfo {{ function: {{
        let mut info = crate::closure::JsFunctionInfo::of_native_args(body, 0);
        info.flags |= crate::codegen_abi::FN_NATIVE_EXPORT | crate::codegen_abi::FN_BUILTIN;
        info
    }}, construct }};
    export_value({raw_module:?}, {raw_property:?}, &INFO.function, observe_writes != 0,
        |_name, value, addr| unsafe {{ {attach}({property:?}, value, addr) }})
}}
"#
            )
            .unwrap();
        }
    }
    // A stream constructor's actual prototype chain reaches Stream, whose
    // own function properties expose the whole stream surface in Node.
    writeln!(
        source,
        "#[inline(always)]\npub(crate) fn stream_export_value(name: &str) -> f64 {{ match name {{"
    )
    .unwrap();
    let (_, properties) = CALLABLE_EXPORT_TABLE
        .iter()
        .find(|(module, _)| *module == "stream")
        .unwrap();
    for property in *properties {
        let getter = export_value_symbol("stream", property).unwrap();
        writeln!(source, "{property:?} => {getter}(0),").unwrap();
    }
    writeln!(
        source,
        "_ => f64::from_bits(crate::value::TAG_UNDEFINED), }} }}"
    )
    .unwrap();
    let mut emitted = std::collections::BTreeSet::new();
    for entry in perry_api_manifest::API_MANIFEST {
        let (module, property) = (entry.module, entry.name);
        if property == "default"
            || !perry_api_manifest::is_node_core_module(module)
            || !perry_api_manifest::module_has_public_named_export(module, property)
            || export_bucket(module).is_none()
            || export_value_symbol(module, property).is_some()
            || !emitted.insert((module, property))
        {
            continue;
        }
        let symbol =
            perry_dispatch::native_callable_exports::constant_value_symbol(module, property);
        // These resolvers normally sit behind the whole-module install hook.
        // A statically named declaration calls its owner directly instead.
        let owner = match module {
            "process" => "constants::nm_const_process",
            "inspector" | "inspector/promises" => "constants::nm_const_inspector",
            "tls" => "constants::nm_const_tls",
            "zlib" => "constants::nm_const_zlib",
            "http" | "https" => "constants::nm_const_http",
            "cluster" => "constants::nm_const_cluster",
            _ => "constants::selected_native_module_constant",
        };
        let args = if owner.ends_with("selected_native_module_constant") {
            "0.0"
        } else {
            "0.0, false"
        };
        let mut children = String::new();
        let constants_install = match module {
            "assert" | "assert/strict" => Some("assert"),
            "async_hooks" => Some("async_hooks"),
            "buffer" => Some("buffer"),
            "bun:ffi" | "ffi" => Some("bun_ffi"),
            "crypto" => Some("crypto"),
            "dns" | "dns/promises" => Some("dns"),
            "domain" => Some("domain"),
            "events" => Some("events"),
            "fs" => Some("fs"),
            "module" => Some("module"),
            "net" => Some("net"),
            "os" => Some("os"),
            "path" => Some("path"),
            "perf_hooks" | "perf_histogram" => Some("perf"),
            "punycode" => Some("punycode"),
            "querystring" => Some("querystring"),
            "readline" => Some("readline"),
            "repl" => Some("repl"),
            "sqlite" => Some("sqlite"),
            "stream" => Some("stream"),
            "timers" => Some("timers"),
            "url" => Some("url"),
            "util" => Some("util"),
            "v8" => Some("v8"),
            "vm" => Some("vm"),
            "wasi" => Some("wasi"),
            "worker_threads" => Some("worker_threads"),
            "constants" => Some("constants"),
            _ => None,
        };
        let install = constants_install
            .map(|name| format!("super::constant_getters::{name}();"))
            .unwrap_or_default();

        let mut child_modules = vec![
            format!("{module}.{property}"),
            format!("{module}/{property}"),
        ];
        // `path.posix` / `path.win32` is `path` itself on the host whose
        // flavor it is (`normalize_native_module_alias`): its members are
        // `path`'s.
        if module == "path" && matches!(property, "posix" | "win32") {
            child_modules.push("path".to_string());
        }
        // Initialize the child through its own declaration. Prebinding its
        // methods directly would create a plain namespace before the owner
        // can give the instance its SubtleCrypto prototype.
        if (module, property) == ("crypto", "webcrypto") {
            let child =
                perry_dispatch::native_callable_exports::constant_value_symbol(module, "subtle");
            writeln!(children, "{child}(0);").unwrap();
        }
        for candidate in child_modules {
            if let Some((_, properties)) = CALLABLE_EXPORT_TABLE
                .iter()
                .find(|(name, _)| *name == candidate)
            {
                for child in *properties {
                    if let Some(getter) = export_value_symbol(&candidate, child) {
                        writeln!(children, "{getter}(0);").unwrap();
                    }
                }
            }
        }
        writeln!(
            source,
            r#"
#[unsafe(no_mangle)]
pub extern "C" fn {symbol}(observe_writes: i32) -> f64 {{
    {install}
    selected_value({module:?}, {property:?}, observe_writes != 0, || unsafe {{
        let scope = crate::gc::RuntimeHandleScope::new();
        let value = scope.root_nanbox_f64(super::{owner}({module:?}, {property:?}, {args})
            .unwrap_or_else(|| f64::from_bits(crate::value::TAG_UNDEFINED)));
        // An object-valued declaration owns its callable members. Mint their
        // existing identity cells from their own bodies, without a dispatcher.
        {children}
        value.get_nanbox_f64()
    }})
}}
"#
        )
        .unwrap();
    }
    std::fs::write(out.join("native_export_values.rs"), source).unwrap();
}

/// The `node:stream` constructors that are born by their own native function.
fn stream_constructor_member(bucket: &str, module: &str, property: &str) -> Option<&'static str> {
    if (bucket, module) != ("stream", "stream") {
        return None;
    }
    Some(match property {
        "Readable" => "js_node_stream_readable_new",
        "Writable" => "js_node_stream_writable_new",
        "Duplex" => "js_node_stream_duplex_new",
        "Transform" => "js_node_stream_transform_new",
        "PassThrough" => "js_node_stream_passthrough_new",
        _ => return None,
    })
}

/// The body of one `node:stream` export: the export calls its own member
/// directly, so the export's body names nothing but that member.
fn stream_export_invoke(module: &str, property: &str) -> String {
    let arg = |n: usize| {
        format!(
            "if len > {n} && !args.is_null() {{ *args.add({n}) }} else {{ f64::from_bits(crate::value::TAG_UNDEFINED) }}"
        )
    };
    let pack = "{ let mut arr = crate::array::js_array_alloc(len as u32); for i in 0..len { arr = crate::array::js_array_push_f64(arr, *args.add(i)); } arr }";
    let undefined = "f64::from_bits(crate::value::TAG_UNDEFINED)".to_string();
    if module != "stream" {
        return undefined;
    }
    let one = |f: &str| format!("crate::node_stream::{f}({})", arg(0));
    match property {
        "compose" => format!("crate::node_stream::js_node_stream_compose_args({pack})"),
        "duplexPair" => one("js_node_stream_duplex_pair"),
        "pipeline" => format!("crate::node_stream::js_node_stream_pipeline({pack})"),
        "finished" => format!("crate::node_stream::js_node_stream_finished({pack})"),
        "isDisturbed" => one("js_node_stream_is_disturbed"),
        "isErrored" => one("js_node_stream_is_errored"),
        "isReadable" => one("js_node_stream_is_readable"),
        "isWritable" => one("js_node_stream_is_writable"),
        "getDefaultHighWaterMark" => one("js_node_stream_get_default_hwm"),
        "setDefaultHighWaterMark" => format!(
            "crate::node_stream::js_node_stream_set_default_hwm({}, {})",
            arg(0),
            arg(1)
        ),
        "addAbortSignal" => format!(
            "crate::node_stream::js_node_stream_add_abort_signal({}, {})",
            arg(0),
            arg(1)
        ),
        "_isArrayBufferView" => one("js_node_stream_is_array_buffer_view"),
        "_isUint8Array" => one("js_node_stream_is_uint8_array"),
        "_uint8ArrayToBuffer" => one("js_node_stream_uint8_array_to_buffer"),
        "isDestroyed" => one("js_node_stream_is_destroyed"),
        "Readable" => one("js_node_stream_readable_new"),
        "Writable" => one("js_node_stream_writable_new"),
        "Duplex" => one("js_node_stream_duplex_new"),
        "Transform" => one("js_node_stream_transform_new"),
        "PassThrough" => one("js_node_stream_passthrough_new"),
        _ => undefined,
    }
}
