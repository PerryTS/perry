use super::*;
use std::sync::atomic::Ordering;
/// Create a NativeModuleRef sub-namespace (e.g. "fs.constants", "path.posix").
/// The compiled code treats the result as another NativeModuleRef, so chained
/// property accesses like `fs.constants.O_RDONLY` work through the dispatch table.
pub(crate) fn create_sub_namespace(name: &str) -> f64 {
    if name == "vm.constants" {
        // One object per realm, kept where the namespace was kept before.
        if let Some(bits) = NATIVE_MODULE_NAMESPACES.with(|cache| cache.borrow().get(name).copied())
        {
            return f64::from_bits(bits);
        }
        let value = vm_constants_value();
        NATIVE_MODULE_NAMESPACES.with(|cache| {
            cache.borrow_mut().insert(name.to_string(), value.to_bits());
        });
        return value;
    }
    js_create_native_module_namespace(name.as_ptr(), name.len())
}

/// `vm.constants`: as in Node, an ordinary frozen object with a null
/// prototype holding two registered symbols, written in Node's order.
fn vm_constants_value() -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let object = scope.root_raw_mut_ptr(crate::realm_decl! { birth crate::object::js_object_alloc_null_proto(0, 2); realm { "node:vm.constants", kind = namespace, members = { USE_MAIN_CONTEXT_DEFAULT_LOADER = Symbol.for("vm_dynamic_import_main_context_default"), attrs = writable | enumerable | configurable; DONT_CONTEXTIFY = Symbol.for("vm_context_no_contextify"), attrs = writable | enumerable | configurable; }, integrity = frozen } });
    let store = |key: &str, description: &str| {
        let symbol = scope
            .root_nanbox_f64(unsafe { crate::symbol::js_symbol_for(string_value(description)) });
        let key = scope.root_string_ptr(crate::string::js_string_from_bytes(
            key.as_ptr(),
            key.len() as u32,
        ));
        object.with_mut_ptr::<ObjectHeader, _>(|object| {
            key.with_const_ptr::<crate::StringHeader, _>(|key| {
                super::super::js_object_set_field_by_name(object, key, symbol.get_nanbox_f64())
            })
        });
    };
    store(
        "USE_MAIN_CONTEXT_DEFAULT_LOADER",
        "vm_dynamic_import_main_context_default",
    );
    store("DONT_CONTEXTIFY", "vm_context_no_contextify");
    let value = object
        .with_mut_ptr::<ObjectHeader, _>(|object| crate::value::js_nanbox_pointer(object as i64));
    super::super::js_object_freeze(value);
    value
}

pub(crate) fn native_namespace_or_create(module_name: &str, namespace_obj: f64) -> f64 {
    let value = JSValue::from_bits(namespace_obj.to_bits());
    if value.is_pointer() {
        let obj = value.as_pointer::<ObjectHeader>();
        if !obj.is_null() {
            let is_matching_namespace = unsafe {
                (*obj).class_id == NATIVE_MODULE_CLASS_ID
                    && read_native_module_name(obj).as_deref() == Some(module_name)
            };
            if is_matching_namespace {
                return namespace_obj;
            }
        }
    }
    js_create_native_module_namespace(module_name.as_ptr(), module_name.len())
}

pub(crate) fn create_cached_sub_namespace(
    name: &str,
    cache: super::super::RealmAtomicU64Ref,
) -> f64 {
    let cached = cache.load(Ordering::Relaxed);
    if cached != 0 {
        return f64::from_bits(cached);
    }

    let result = create_sub_namespace(name);
    // GC_STORE_AUDIT(ROOT): os constants caches are mutable roots visited by scan_object_cache_roots_mut.
    cache.with_slot(|slot| {
        crate::gc::runtime_store_root_atomic_nanbox_u64(slot, result.to_bits(), Ordering::Relaxed);
    });
    result
}

/// Issue #912 (#909 follow-up): cached `http.METHODS` array. Matches
/// Node 22's exposed list (alphabetically sorted, derived from llhttp's
/// HTTP method table). The array is allocated in the longlived arena so
/// it survives every GC sweep — the cached pointer is shared across
/// every `http.METHODS` / `https.METHODS` / `http2.METHODS` read.
pub(crate) unsafe fn http_methods_array() -> f64 {
    let cached = crate::object::HTTP_METHODS_CACHE.load(Ordering::Relaxed);
    if cached != 0 {
        return f64::from_bits(cached);
    }
    // Node 22 `require('node:http').METHODS` snapshot.
    const METHODS: &[&str] = &[
        "ACL",
        "BIND",
        "CHECKOUT",
        "CONNECT",
        "COPY",
        "DELETE",
        "GET",
        "HEAD",
        "LINK",
        "LOCK",
        "M-SEARCH",
        "MERGE",
        "MKACTIVITY",
        "MKCALENDAR",
        "MKCOL",
        "MOVE",
        "NOTIFY",
        "OPTIONS",
        "PATCH",
        "POST",
        "PROPFIND",
        "PROPPATCH",
        "PURGE",
        "PUT",
        "QUERY",
        "REBIND",
        "REPORT",
        "SEARCH",
        "SOURCE",
        "SUBSCRIBE",
        "TRACE",
        "UNBIND",
        "UNLINK",
        "UNLOCK",
        "UNSUBSCRIBE",
    ];
    // Born in the longlived arena with its pointer layout, filled in order.
    let value = crate::realm_decl! { birth crate::array::realm_string_array(METHODS, true); realm { "node:http.METHODS", elements_source = METHODS } };
    // GC_STORE_AUDIT(ROOT): HTTP_METHODS_CACHE is a mutable root visited by scan_object_cache_roots_mut.
    crate::object::HTTP_METHODS_CACHE.with_slot(|slot| {
        crate::gc::runtime_store_root_atomic_nanbox_u64(slot, value.to_bits(), Ordering::Relaxed);
    });
    value
}

fn string_value(s: &str) -> f64 {
    let ptr = crate::string::js_string_from_bytes(s.as_ptr(), s.len() as u32);
    f64::from_bits(JSValue::string_ptr(ptr).bits())
}

/// `http.globalAgent` or `https.globalAgent`: an Agent as `new Agent({keepAlive:
/// true, scheduling: 'lifo', timeout: 5000})` leaves it, on the class's own
/// prototype, so it is a pool like any other Agent.
unsafe fn global_agent_object(is_https: bool) -> f64 {
    let (module, name) = if is_https {
        ("https", "https.globalAgent")
    } else {
        ("http", "http.globalAgent")
    };
    if let Some(bits) = NATIVE_MODULE_NAMESPACES.with(|cache| cache.borrow().get(name).copied()) {
        return f64::from_bits(bits);
    }

    // The class is born first; the raw addresses below then outlive no move.
    let scope = crate::gc::RuntimeHandleScope::new();
    let prototype = scope.root_nanbox_f64(
        crate::object::object_ops::native_export_prototype_value(module, "Agent"),
    );
    let agent = {
        let _no_move = crate::gc::GcSuppressScope::new();
        let object = |object: *mut ObjectHeader| crate::value::js_nanbox_pointer(object as i64);
        let set = |target: *mut ObjectHeader, name: &str, value: f64| {
            let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
            js_object_set_field_by_name(target, key, value);
        };
        let enabled = f64::from_bits(JSValue::bool(true).bits());
        let (port, protocol) = if is_https {
            (443.0, "https:")
        } else {
            (80.0, "http:")
        };

        let options = crate::realm_decl! { birth crate::object::js_object_alloc_null_proto(0, 0); realm { "node:http.globalAgent.options", kind = namespace, members = { keepAlive = true, attrs = writable | enumerable | configurable; scheduling = "lifo", attrs = writable | enumerable | configurable; timeout = 5000.0, attrs = writable | enumerable | configurable; proxyEnv = undefined, attrs = writable | enumerable | configurable; noDelay = true, attrs = writable | enumerable | configurable; path = null, attrs = writable | enumerable | configurable; }; "node:https.globalAgent.options", kind = namespace, members = { keepAlive = true, attrs = writable | enumerable | configurable; scheduling = "lifo", attrs = writable | enumerable | configurable; timeout = 5000.0, attrs = writable | enumerable | configurable; proxyEnv = undefined, attrs = writable | enumerable | configurable; defaultPort = 443.0, attrs = writable | enumerable | configurable; protocol = "https:", attrs = writable | enumerable | configurable; noDelay = true, attrs = writable | enumerable | configurable; path = null, attrs = writable | enumerable | configurable; }; } };
        set(options, "keepAlive", enabled);
        set(options, "scheduling", string_value("lifo"));
        set(options, "timeout", 5000.0);
        set(
            options,
            "proxyEnv",
            f64::from_bits(crate::value::TAG_UNDEFINED),
        );
        if is_https {
            set(options, "defaultPort", port);
            set(options, "protocol", string_value(protocol));
        }
        set(options, "noDelay", enabled);
        set(options, "path", f64::from_bits(crate::value::TAG_NULL));

        let agent = crate::realm_decl! { birth js_object_alloc(0, 0); realm { "node:http.globalAgent", kind = namespace, extends = "node:http.Agent.prototype", members = { _events = runtime(http.globalAgent._events, any), attrs = writable | enumerable | configurable; _eventsCount = runtime(http.globalAgent._eventsCount, number), attrs = writable | enumerable | configurable; _maxListeners = runtime(http.globalAgent._maxListeners, any), attrs = writable | enumerable | configurable; options, attrs = writable | enumerable | configurable; defaultPort = 80.0, attrs = writable | enumerable | configurable; protocol = "http:", attrs = writable | enumerable | configurable; requests, attrs = writable | enumerable | configurable; sockets, attrs = writable | enumerable | configurable; freeSockets, attrs = writable | enumerable | configurable; keepAliveMsecs = 1000.0, attrs = writable | enumerable | configurable; keepAlive = true, attrs = writable | enumerable | configurable; maxSockets = Infinity, attrs = writable | enumerable | configurable; maxFreeSockets = 256.0, attrs = writable | enumerable | configurable; scheduling = "lifo", attrs = writable | enumerable | configurable; maxTotalSockets = Infinity, attrs = writable | enumerable | configurable; totalSocketCount = 0.0, attrs = writable | enumerable | configurable; agentKeepAliveTimeoutBuffer = 1000.0, attrs = writable | enumerable | configurable; }; "node:https.globalAgent", kind = namespace, extends = "node:https.Agent.prototype", members = { _events = runtime(https.globalAgent._events, any), attrs = writable | enumerable | configurable; _eventsCount = runtime(https.globalAgent._eventsCount, number), attrs = writable | enumerable | configurable; _maxListeners = runtime(https.globalAgent._maxListeners, any), attrs = writable | enumerable | configurable; options, attrs = writable | enumerable | configurable; defaultPort = 443.0, attrs = writable | enumerable | configurable; protocol = "https:", attrs = writable | enumerable | configurable; requests, attrs = writable | enumerable | configurable; sockets, attrs = writable | enumerable | configurable; freeSockets, attrs = writable | enumerable | configurable; keepAliveMsecs = 1000.0, attrs = writable | enumerable | configurable; keepAlive = true, attrs = writable | enumerable | configurable; maxSockets = Infinity, attrs = writable | enumerable | configurable; maxFreeSockets = 256.0, attrs = writable | enumerable | configurable; scheduling = "lifo", attrs = writable | enumerable | configurable; maxTotalSockets = Infinity, attrs = writable | enumerable | configurable; totalSocketCount = 0.0, attrs = writable | enumerable | configurable; agentKeepAliveTimeoutBuffer = 1000.0, attrs = writable | enumerable | configurable; maxCachedSessions = 100.0, attrs = writable | enumerable | configurable; _sessionCache, attrs = writable | enumerable | configurable; }; } };
        let value = object(agent);
        crate::object::js_object_set_prototype_of(value, prototype.get_nanbox_f64());
        crate::node_stream::init_event_emitter_state(value);
        set(agent, "options", object(options));
        set(agent, "defaultPort", port);
        set(agent, "protocol", string_value(protocol));
        for name in ["requests", "sockets", "freeSockets"] {
            let list = crate::realm_decl! { birth crate::object::js_object_alloc_null_proto(0, 0); realm { "node:http.globalAgent.freeSockets", kind = namespace, members = { }; "node:http.globalAgent.requests", kind = namespace, members = { }; "node:http.globalAgent.sockets", kind = namespace, members = { }; "node:https.globalAgent.freeSockets", kind = namespace, members = { }; "node:https.globalAgent.requests", kind = namespace, members = { }; "node:https.globalAgent.sockets", kind = namespace, members = { }; } };
            set(agent, name, object(list));
        }
        set(agent, "keepAliveMsecs", 1000.0);
        set(agent, "keepAlive", enabled);
        set(agent, "maxSockets", f64::INFINITY);
        set(agent, "maxFreeSockets", 256.0);
        set(agent, "scheduling", string_value("lifo"));
        set(agent, "maxTotalSockets", f64::INFINITY);
        set(agent, "totalSocketCount", 0.0);
        set(agent, "agentKeepAliveTimeoutBuffer", 1000.0);
        if is_https {
            let cache = crate::realm_decl! { birth js_object_alloc(0, 0); realm { "node:https.globalAgent._sessionCache", kind = namespace, members = { map, attrs = writable | enumerable | configurable; list, attrs = writable | enumerable | configurable; }; } };
            let map = crate::realm_decl! { birth js_object_alloc(0, 0); realm { "node:https.globalAgent._sessionCache.map", kind = namespace, members = { }; } };
            let list = crate::realm_decl! { birth crate::array::realm_string_array(&[], false); realm { "node:https.globalAgent._sessionCache.list", value = dynamic, elements = string } };
            set(cache, "map", object(map));
            set(cache, "list", list);
            set(agent, "maxCachedSessions", 100.0);
            set(agent, "_sessionCache", object(cache));
        }
        NATIVE_MODULE_NAMESPACES.with(|cache| {
            cache.borrow_mut().insert(name.to_string(), value.to_bits());
        });
        scope.root_nanbox_f64(value)
    };
    crate::object::native_this_alias::listen_on_agent(module, agent.get_nanbox_f64());
    agent.get_nanbox_f64()
}

pub(crate) unsafe fn https_global_agent_object() -> f64 {
    global_agent_object(true)
}

pub(crate) unsafe fn http_global_agent_object() -> f64 {
    global_agent_object(false)
}

/// #2519: `http.STATUS_CODES` — the standard HTTP status-code → reason-phrase
/// map. Keys are the numeric codes as strings (so `STATUS_CODES[200]` resolves
/// via the usual number→string index coercion). Cached as a scanned root in
/// `NATIVE_MODULE_NAMESPACES` (mirrors `http_global_agent_object`).
pub(crate) unsafe fn http_status_codes_object() -> f64 {
    if let Some(bits) =
        NATIVE_MODULE_NAMESPACES.with(|cache| cache.borrow().get("http.STATUS_CODES").copied())
    {
        return f64::from_bits(bits);
    }

    // Node 22 `require('node:http').STATUS_CODES` snapshot (63 entries).
    const STATUS_CODES: &[(u32, &str)] = &[
        (100, "Continue"),
        (101, "Switching Protocols"),
        (102, "Processing"),
        (103, "Early Hints"),
        (200, "OK"),
        (201, "Created"),
        (202, "Accepted"),
        (203, "Non-Authoritative Information"),
        (204, "No Content"),
        (205, "Reset Content"),
        (206, "Partial Content"),
        (207, "Multi-Status"),
        (208, "Already Reported"),
        (226, "IM Used"),
        (300, "Multiple Choices"),
        (301, "Moved Permanently"),
        (302, "Found"),
        (303, "See Other"),
        (304, "Not Modified"),
        (305, "Use Proxy"),
        (307, "Temporary Redirect"),
        (308, "Permanent Redirect"),
        (400, "Bad Request"),
        (401, "Unauthorized"),
        (402, "Payment Required"),
        (403, "Forbidden"),
        (404, "Not Found"),
        (405, "Method Not Allowed"),
        (406, "Not Acceptable"),
        (407, "Proxy Authentication Required"),
        (408, "Request Timeout"),
        (409, "Conflict"),
        (410, "Gone"),
        (411, "Length Required"),
        (412, "Precondition Failed"),
        (413, "Payload Too Large"),
        (414, "URI Too Long"),
        (415, "Unsupported Media Type"),
        (416, "Range Not Satisfiable"),
        (417, "Expectation Failed"),
        (418, "I'm a Teapot"),
        (421, "Misdirected Request"),
        (422, "Unprocessable Entity"),
        (423, "Locked"),
        (424, "Failed Dependency"),
        (425, "Too Early"),
        (426, "Upgrade Required"),
        (428, "Precondition Required"),
        (429, "Too Many Requests"),
        (431, "Request Header Fields Too Large"),
        (451, "Unavailable For Legal Reasons"),
        (500, "Internal Server Error"),
        (501, "Not Implemented"),
        (502, "Bad Gateway"),
        (503, "Service Unavailable"),
        (504, "Gateway Timeout"),
        (505, "HTTP Version Not Supported"),
        (506, "Variant Also Negotiates"),
        (507, "Insufficient Storage"),
        (508, "Loop Detected"),
        (509, "Bandwidth Limit Exceeded"),
        (510, "Not Extended"),
        (511, "Network Authentication Required"),
    ];

    let keys: Vec<String> = STATUS_CODES.iter().map(|(c, _)| c.to_string()).collect();
    let packed = keys.join("\0");
    let obj = crate::realm_decl! { birth js_object_alloc_with_shape(
        0x7FFF_FF13,
        keys.len() as u32,
        packed.as_ptr(),
        packed.len() as u32,
    ); realm { "node:http.STATUS_CODES", kind = namespace, members = pairs(STATUS_CODES); } };
    if obj.is_null() {
        return f64::from_bits(JSValue::undefined().bits());
    }
    for (i, (_, msg)) in STATUS_CODES.iter().enumerate() {
        let str_ptr = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
        js_object_set_field(obj, i as u32, JSValue::string_ptr(str_ptr));
    }

    let result = crate::value::js_nanbox_pointer(obj as i64);
    NATIVE_MODULE_NAMESPACES.with(|cache| {
        cache
            .borrow_mut()
            .insert("http.STATUS_CODES".to_string(), result.to_bits());
    });
    result
}

/// Create (and cache) the fs.constants object with POSIX file system constants.
// #854: fs.constants object builder retained for the native fs module
#[cfg(test)]
pub(crate) unsafe fn create_fs_constants_object() -> f64 {
    let cached = crate::object::FS_CONSTANTS_CACHE.load(Ordering::Relaxed);
    if cached != 0 {
        return f64::from_bits(cached);
    }

    // POSIX file-access/open/copy/mode constants mirrored from Node's
    // fs.constants surface. Keep this in sync with `fs_const` above so
    // both `fs.constants.X` and destructured constant reads agree.
    let field_names: &[&str] = &[
        "F_OK",
        "R_OK",
        "W_OK",
        "X_OK",
        "O_RDONLY",
        "O_WRONLY",
        "O_RDWR",
        "O_NOFOLLOW",
        "O_CREAT",
        "O_TRUNC",
        "O_APPEND",
        "O_EXCL",
        "COPYFILE_EXCL",
        "COPYFILE_FICLONE",
        "COPYFILE_FICLONE_FORCE",
        "S_IRUSR",
        "S_IWUSR",
        "S_IXUSR",
        "S_IRGRP",
        "S_IWGRP",
        "S_IXGRP",
        "S_IROTH",
        "S_IWOTH",
        "S_IXOTH",
    ];
    let o_nofollow: f64 = {
        #[cfg(target_os = "macos")]
        {
            0x0100 as f64
        }
        #[cfg(target_os = "linux")]
        {
            0x20000 as f64
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        {
            0x0100 as f64
        }
    };
    let field_values: &[f64] = &[
        0.0,
        4.0,
        2.0,
        1.0, // F_OK, R_OK, W_OK, X_OK
        0.0,
        1.0,
        2.0,          // O_RDONLY, O_WRONLY, O_RDWR
        o_nofollow,   // O_NOFOLLOW
        0x200 as f64, // O_CREAT
        0x400 as f64, // O_TRUNC
        0x8 as f64,   // O_APPEND
        0x800 as f64, // O_EXCL
        1.0,
        2.0,
        4.0, // COPYFILE_*
        0o400 as f64,
        0o200 as f64,
        0o100 as f64, // S_I*USR
        0o040 as f64,
        0o020 as f64,
        0o010 as f64, // S_I*GRP
        0o004 as f64,
        0o002 as f64,
        0o001 as f64, // S_I*OTH
    ];

    // Build null-separated packed keys: "F_OK\0R_OK\0..."
    let packed = field_names.join("\0");
    let obj = js_object_alloc_with_shape(
        0x7FFF_FF01, // unique shape_id for fs.constants
        field_names.len() as u32,
        packed.as_ptr(),
        packed.len() as u32,
    );

    for (i, &val) in field_values.iter().enumerate() {
        js_object_set_field(obj, i as u32, JSValue::number(val));
    }

    let result = crate::value::js_nanbox_pointer(obj as i64);
    // GC_STORE_AUDIT(ROOT): FS_CONSTANTS_CACHE is a mutable root visited by scan_object_cache_roots_mut.
    crate::object::FS_CONSTANTS_CACHE.with_slot(|slot| {
        crate::gc::runtime_store_root_atomic_nanbox_u64(slot, result.to_bits(), Ordering::Relaxed);
    });
    result
}
