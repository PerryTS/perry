//! net.Socket/net.Server method-value helpers for handle dispatch — all of
//! them for perry-ext-net handles (`external-net-pump`), the only net
//! provider since tokio lane L4 deleted perry-stdlib's bundled copy.

#[cfg(all(
    feature = "external-net-pump",
    not(target_os = "ios"),
    not(target_os = "android")
))]
fn nanbox_handle(handle: i64) -> f64 {
    perry_runtime::value::js_nanbox_pointer(handle)
}

#[cfg(all(
    feature = "external-net-pump",
    not(target_os = "ios"),
    not(target_os = "android")
))]
fn undefined() -> f64 {
    f64::from_bits(0x7FFC_0000_0000_0001)
}

#[cfg(all(
    feature = "external-net-pump",
    not(target_os = "ios"),
    not(target_os = "android")
))]
fn null() -> f64 {
    f64::from_bits(0x7FFC_0000_0000_0002)
}

#[cfg(all(
    feature = "external-net-pump",
    not(target_os = "ios"),
    not(target_os = "android")
))]
fn bind_handle_method(handle: i64, name: &'static [u8]) -> f64 {
    unsafe extern "C" {
        fn js_class_method_bind(
            instance: f64,
            method_name_ptr: *const u8,
            method_name_len: usize,
        ) -> f64;
    }
    unsafe { js_class_method_bind(nanbox_handle(handle), name.as_ptr(), name.len()) }
}

/// The closure address of an optional callback argument; 0 for any other value.
#[cfg(all(
    feature = "external-net-pump",
    not(target_os = "ios"),
    not(target_os = "android")
))]
fn callback_address(v: f64) -> i64 {
    perry_runtime::closure::extract_closure_ptr(v) as i64
}

/// A string argument (event name, address, family) for a net native that reads
/// it as a `*const StringHeader` on entry. An inline SSO value goes through
/// `string_arg_ptr`'s scratch header rather than a bare mask (#11519).
#[cfg(all(
    feature = "external-net-pump",
    not(target_os = "ios"),
    not(target_os = "android")
))]
fn str_arg(v: f64) -> i64 {
    perry_runtime::value::string_arg_ptr(v) as i64
}

#[cfg(all(
    feature = "external-net-pump",
    not(target_os = "ios"),
    not(target_os = "android")
))]
fn json_str_to_value(s: *mut perry_runtime::StringHeader) -> f64 {
    if s.is_null() {
        return null();
    }
    f64::from_bits(unsafe { perry_runtime::json::js_json_parse_or_null(s).bits() })
}

#[cfg(all(
    feature = "external-net-pump",
    not(target_os = "ios"),
    not(target_os = "android")
))]
fn net_socket_method_name(prop: &str) -> Option<&'static [u8]> {
    match prop {
        "address" => Some(b"address"),
        "connect" => Some(b"connect"),
        "destroy" => Some(b"destroy"),
        "destroySoon" => Some(b"destroySoon"),
        "end" => Some(b"end"),
        "emit" => Some(b"emit"),
        "pause" => Some(b"pause"),
        "read" => Some(b"read"),
        "ref" => Some(b"ref"),
        "resetAndDestroy" => Some(b"resetAndDestroy"),
        "resume" => Some(b"resume"),
        "setEncoding" => Some(b"setEncoding"),
        "setKeepAlive" => Some(b"setKeepAlive"),
        "setNoDelay" => Some(b"setNoDelay"),
        "getTypeOfService" => Some(b"getTypeOfService"),
        "setTypeOfService" => Some(b"setTypeOfService"),
        "setTimeout" => Some(b"setTimeout"),
        "unref" => Some(b"unref"),
        "write" => Some(b"write"),
        "on" => Some(b"on"),
        "addListener" => Some(b"addListener"),
        "once" => Some(b"once"),
        "off" => Some(b"off"),
        "removeListener" => Some(b"removeListener"),
        "removeAllListeners" => Some(b"removeAllListeners"),
        "listenerCount" => Some(b"listenerCount"),
        "eventNames" => Some(b"eventNames"),
        "listeners" => Some(b"listeners"),
        "rawListeners" => Some(b"rawListeners"),
        "setDefaultEncoding" => Some(b"setDefaultEncoding"),
        "cork" => Some(b"cork"),
        "uncork" => Some(b"uncork"),
        _ => None,
    }
}

#[cfg(all(
    feature = "external-net-pump",
    not(target_os = "ios"),
    not(target_os = "android")
))]
fn net_server_method_name(prop: &str) -> Option<&'static [u8]> {
    match prop {
        "address" => Some(b"address"),
        "close" => Some(b"close"),
        "getConnections" => Some(b"getConnections"),
        "listen" => Some(b"listen"),
        "ref" => Some(b"ref"),
        "unref" => Some(b"unref"),
        "@@__perry_wk_asyncDispose" => Some(b"@@__perry_wk_asyncDispose"),
        "on" => Some(b"on"),
        "addListener" => Some(b"addListener"),
        "once" => Some(b"once"),
        "off" => Some(b"off"),
        "removeListener" => Some(b"removeListener"),
        "removeAllListeners" => Some(b"removeAllListeners"),
        "listenerCount" => Some(b"listenerCount"),
        "eventNames" => Some(b"eventNames"),
        "listeners" => Some(b"listeners"),
        "rawListeners" => Some(b"rawListeners"),
        _ => None,
    }
}

#[cfg(all(
    feature = "external-net-pump",
    not(target_os = "ios"),
    not(target_os = "android")
))]
fn net_block_list_method_name(prop: &str) -> Option<&'static [u8]> {
    match prop {
        "addAddress" => Some(b"addAddress"),
        "addRange" => Some(b"addRange"),
        "addSubnet" => Some(b"addSubnet"),
        "check" => Some(b"check"),
        "toJSON" => Some(b"toJSON"),
        "fromJSON" => Some(b"fromJSON"),
        _ => None,
    }
}

#[cfg(all(
    feature = "external-net-pump",
    not(target_os = "ios"),
    not(target_os = "android")
))]
pub(crate) fn dispatch_property(handle: i64, property_name: &str) -> Option<f64> {
    if let Some(name) = net_socket_method_name(property_name)
        && unsafe { crate::common::wrapper_imports::js_ext_net_is_socket_handle(handle) } != 0
    {
        return Some(bind_handle_method(handle, name));
    }

    if let Some(name) = net_server_method_name(property_name)
        && unsafe { crate::common::wrapper_imports::js_ext_net_is_server_handle(handle) } != 0
    {
        return Some(bind_handle_method(handle, name));
    }

    if let Some(name) = net_block_list_method_name(property_name)
        && unsafe { crate::common::wrapper_imports::js_ext_net_is_block_list_handle(handle) } != 0
    {
        return Some(bind_handle_method(handle, name));
    }

    if property_name == "listening"
        && unsafe { crate::common::wrapper_imports::js_ext_net_is_server_handle(handle) } != 0
    {
        return Some(unsafe {
            crate::common::wrapper_imports::js_net_server_get_listening(handle)
        });
    }

    if matches!(property_name, "maxConnections" | "dropMaxConnection")
        && unsafe { crate::common::wrapper_imports::js_ext_net_is_server_handle(handle) } != 0
    {
        return Some(match property_name {
            "maxConnections" => unsafe {
                crate::common::wrapper_imports::js_net_server_get_max_connections(handle)
            },
            _ => unsafe {
                crate::common::wrapper_imports::js_net_server_get_drop_max_connection(handle)
            },
        });
    }

    if property_name == "rules"
        && unsafe { crate::common::wrapper_imports::js_ext_net_is_block_list_handle(handle) } != 0
    {
        let arr = unsafe { crate::common::wrapper_imports::js_net_block_list_rules(handle) };
        return Some(perry_runtime::js_nanbox_pointer(arr as i64));
    }

    if matches!(property_name, "address" | "family" | "port" | "flowlabel")
        && unsafe { crate::common::wrapper_imports::js_ext_net_is_socket_address_handle(handle) }
            != 0
    {
        return Some(match property_name {
            "address" => unsafe {
                perry_runtime::value::js_nanbox_string(
                    crate::common::wrapper_imports::js_net_socket_address_get_address(handle)
                        as i64,
                )
            },
            "family" => unsafe {
                perry_runtime::value::js_nanbox_string(
                    crate::common::wrapper_imports::js_net_socket_address_get_family(handle) as i64,
                )
            },
            "port" => unsafe {
                crate::common::wrapper_imports::js_net_socket_address_get_port(handle)
            },
            _ => unsafe {
                crate::common::wrapper_imports::js_net_socket_address_get_flowlabel(handle)
            },
        });
    }

    None
}

#[cfg(all(
    feature = "external-net-pump",
    not(target_os = "ios"),
    not(target_os = "android")
))]
pub(crate) unsafe fn dispatch_property_set(handle: i64, property_name: &str, value: f64) -> bool {
    if !matches!(property_name, "maxConnections" | "dropMaxConnection") {
        return false;
    }

    if crate::common::wrapper_imports::js_ext_net_is_server_handle(handle) == 0 {
        return false;
    }

    match property_name {
        "maxConnections" => {
            crate::common::wrapper_imports::js_net_server_set_max_connections(handle, value);
        }
        "dropMaxConnection" => {
            crate::common::wrapper_imports::js_net_server_set_drop_max_connection(handle, value);
        }
        _ => {}
    }
    true
}

#[cfg(all(
    feature = "external-net-pump",
    not(target_os = "ios"),
    not(target_os = "android")
))]
pub(crate) unsafe fn dispatch_external_block_list_method(
    handle: i64,
    method: &str,
    args: &[f64],
) -> Option<f64> {
    if method != "rules" && net_block_list_method_name(method).is_none() {
        return None;
    }

    if crate::common::wrapper_imports::js_ext_net_is_block_list_handle(handle) == 0 {
        return None;
    }

    let result = match method {
        "addAddress" | "addRange" | "addSubnet" | "check" => {
            unsafe extern "C-unwind" {
                fn js_native_call_method(
                    object: f64,
                    method_name: *const i8,
                    method_name_len: usize,
                    args: *const f64,
                    args_len: usize,
                ) -> f64;
            }
            let scope = perry_runtime::gc::RuntimeHandleScope::new();
            let owner = scope.root_nanbox_f64(nanbox_handle(handle));
            let rooted_args = scope.root_nanbox_f64_slice(args);
            let args =
                perry_runtime::gc::RuntimeHandleScope::refreshed_nanbox_f64_slice(&rooted_args);
            js_native_call_method(
                owner.get_nanbox_f64(),
                method.as_ptr().cast(),
                method.len(),
                args.as_ptr(),
                args.len(),
            )
        }
        "rules" | "toJSON" => crate::common::wrapper_imports::js_net_block_list_to_json(handle),
        "fromJSON" => {
            let value = args.first().copied().unwrap_or_else(undefined);
            crate::common::wrapper_imports::js_net_block_list_from_json(handle, value)
        }
        _ => undefined(),
    };
    Some(result)
}

#[cfg(all(
    feature = "external-net-pump",
    not(target_os = "ios"),
    not(target_os = "android")
))]
pub(crate) unsafe fn dispatch_external_server_method(
    handle: i64,
    method: &str,
    args: &[f64],
) -> Option<f64> {
    net_server_method_name(method)?;

    if crate::common::wrapper_imports::js_ext_net_is_server_handle(handle) == 0 {
        return None;
    }

    let result = match method {
        "listen" => crate::common::wrapper_imports::js_ext_net_server_listen_args(
            handle,
            args.as_ptr(),
            args.len(),
        ),
        "close" => {
            let callback = args.first().copied().map(callback_address).unwrap_or(0);
            crate::common::wrapper_imports::js_net_server_close(handle, callback);
            nanbox_handle(handle)
        }
        "@@__perry_wk_asyncDispose" => {
            crate::common::wrapper_imports::js_net_server_close(handle, 0);
            let promise = perry_runtime::js_promise_resolved(undefined());
            perry_runtime::js_nanbox_pointer(promise as i64)
        }
        "address" => json_str_to_value(crate::common::wrapper_imports::js_net_server_address(
            handle,
        )),
        "on" | "addListener" if args.len() >= 2 => {
            crate::common::wrapper_imports::js_net_server_on(
                handle,
                str_arg(args[0]),
                crate::common::dispatch_http::listener_address(args[1]),
            );
            nanbox_handle(handle)
        }
        "once" if args.len() >= 2 => {
            crate::common::wrapper_imports::js_net_server_once(
                handle,
                str_arg(args[0]),
                crate::common::dispatch_http::listener_address(args[1]),
            );
            nanbox_handle(handle)
        }
        "off" | "removeListener" if args.len() >= 2 => {
            crate::common::wrapper_imports::js_net_server_remove_listener(
                handle,
                str_arg(args[0]),
                crate::common::dispatch_http::listener_address(args[1]),
            );
            nanbox_handle(handle)
        }
        "removeAllListeners" => {
            let event = args.first().copied().map(str_arg).unwrap_or(0);
            crate::common::wrapper_imports::js_net_server_remove_all_listeners(handle, event);
            nanbox_handle(handle)
        }
        "listenerCount" if !args.is_empty() => {
            crate::common::wrapper_imports::js_net_server_listener_count(handle, str_arg(args[0]))
        }
        "eventNames" => json_str_to_value(
            crate::common::wrapper_imports::js_net_server_event_names(handle),
        ),
        "listeners" if !args.is_empty() => {
            let arr =
                crate::common::wrapper_imports::js_net_server_listeners(handle, str_arg(args[0]));
            nanbox_handle(arr)
        }
        "rawListeners" if !args.is_empty() => {
            let arr = crate::common::wrapper_imports::js_net_server_raw_listeners(
                handle,
                str_arg(args[0]),
            );
            nanbox_handle(arr)
        }
        "ref" | "unref" => nanbox_handle(handle),
        "getConnections" => {
            if let Some(callback) = args.first().copied().map(callback_address)
                && callback >= 0x1000
            {
                perry_runtime::closure::js_closure_call2(
                    callback as *const perry_runtime::ClosureHeader,
                    perry_runtime::closure::plain_call_receiver(),
                    null(),
                    crate::common::wrapper_imports::js_net_server_get_connections(handle),
                );
            }
            undefined()
        }
        _ => undefined(),
    };
    Some(result)
}
