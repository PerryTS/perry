//! Handle-based method and property dispatch for the `node:tls` server and
//! socket surfaces.
//!
//! Split out of `tls.rs` to keep that file under the 2000-line lint cap
//! (`scripts/check/check_file_size.sh`). Items are moved verbatim; the three `pub`
//! entry points are re-exported from the parent module so
//! `crate::tls::should_dispatch_tls_handle` / `dispatch_tls_handle` /
//! `dispatch_tls_property` keep resolving unchanged.

use perry_runtime::JSValue;

use super::{
    TAG_UNDEFINED_BITS, dispatch_event, flow, is_closed_tls_handle, is_tls_server_handle,
    is_tls_socket_handle, js_tls_server_add_context, js_tls_server_address, js_tls_server_close,
    js_tls_server_get_ticket_keys, js_tls_server_set_secure_context, js_tls_server_set_ticket_keys,
    js_tls_socket_export_keying_material, js_tls_socket_get_certificate, js_tls_socket_get_cipher,
    js_tls_socket_get_ephemeral_key_info, js_tls_socket_get_finished,
    js_tls_socket_get_peer_certificate, js_tls_socket_get_peer_finished,
    js_tls_socket_get_peer_x509_certificate, js_tls_socket_get_protocol, js_tls_socket_get_session,
    js_tls_socket_get_shared_sigalgs, js_tls_socket_get_x509_certificate,
    js_tls_socket_is_session_reused, js_tls_socket_set_key_cert,
    js_tls_socket_set_max_send_fragment, listen_server, nanbox_handle, nanbox_str, servers,
    sockets, undefined,
};

/// Whether `handle` is an established server-side connection.
fn has_live_transport(handle: i64) -> bool {
    sockets()
        .lock()
        .unwrap()
        .get(&handle)
        .is_some_and(|socket| socket.live_transport)
}

fn event_method_name_static(method: &str) -> Option<&'static [u8]> {
    match method {
        "on" => Some(b"on"),
        "addListener" => Some(b"addListener"),
        "once" => Some(b"once"),
        "off" => Some(b"off"),
        "removeListener" => Some(b"removeListener"),
        "removeAllListeners" => Some(b"removeAllListeners"),
        "listenerCount" => Some(b"listenerCount"),
        "eventNames" => Some(b"eventNames"),
        "prependListener" => Some(b"prependListener"),
        "prependOnceListener" => Some(b"prependOnceListener"),
        "emit" => Some(b"emit"),
        _ => None,
    }
}

fn tls_server_method_name_static(method: &str) -> Option<&'static [u8]> {
    match method {
        "listen" => Some(b"listen"),
        "close" => Some(b"close"),
        "address" => Some(b"address"),
        "setSecureContext" => Some(b"setSecureContext"),
        "addContext" => Some(b"addContext"),
        "getTicketKeys" => Some(b"getTicketKeys"),
        "setTicketKeys" => Some(b"setTicketKeys"),
        "_getServerData" => Some(b"_getServerData"),
        "_setServerData" => Some(b"_setServerData"),
        "getConnections" => Some(b"getConnections"),
        "ref" => Some(b"ref"),
        "unref" => Some(b"unref"),
        _ => event_method_name_static(method),
    }
}

fn tls_socket_introspection_method_name_static(method: &str) -> Option<&'static [u8]> {
    match method {
        "getProtocol" => Some(b"getProtocol"),
        "getCipher" => Some(b"getCipher"),
        "getPeerCertificate" => Some(b"getPeerCertificate"),
        "getCertificate" => Some(b"getCertificate"),
        "getSession" => Some(b"getSession"),
        "isSessionReused" => Some(b"isSessionReused"),
        "exportKeyingMaterial" => Some(b"exportKeyingMaterial"),
        "setMaxSendFragment" => Some(b"setMaxSendFragment"),
        "getEphemeralKeyInfo" => Some(b"getEphemeralKeyInfo"),
        "getFinished" => Some(b"getFinished"),
        "getPeerFinished" => Some(b"getPeerFinished"),
        "getSharedSigalgs" => Some(b"getSharedSigalgs"),
        "getX509Certificate" => Some(b"getX509Certificate"),
        "getPeerX509Certificate" => Some(b"getPeerX509Certificate"),
        "setKeyCert" => Some(b"setKeyCert"),
        "ref" => Some(b"ref"),
        "unref" => Some(b"unref"),
        _ => None,
    }
}

fn tls_socket_server_method_name_static(method: &str) -> Option<&'static [u8]> {
    tls_socket_introspection_method_name_static(method)
        .or_else(|| flow::method_name(method))
        .or_else(|| event_method_name_static(method))
}

/// `js_class_method_bind` retains the name pointer in the closure, so make a
/// non-static forwarded property slice impossible to pass accidentally.
///
/// The closure names the handle with its tag: the collector must see it, or
/// the id would be reused while the program still holds the method.
unsafe fn bind_static_handle_method(handle: i64, method: &'static [u8]) -> f64 {
    perry_runtime::object::js_class_method_bind(
        nanbox_handle(handle),
        method.as_ptr(),
        method.len(),
    )
}

pub fn should_dispatch_tls_handle(handle: i64, method: &str) -> bool {
    // A program can count until the last connection of a closed server ends.
    // `null` ends the loop of a program that reads a closed socket.
    if matches!(method, "getConnections" | "read" | "_perryIteratorState")
        && is_closed_tls_handle(handle)
    {
        return true;
    }
    if matches!(method, "write" | "end") && flow::was_accepted(handle) {
        return true;
    }
    if is_tls_server_handle(handle) {
        return tls_server_method_name_static(method).is_some();
    }
    if perry_runtime::tls::is_tls_client_handle(handle) {
        return tls_socket_introspection_method_name_static(method).is_some();
    }
    sockets()
        .lock()
        .unwrap()
        .get(&handle)
        .map(|socket| {
            if socket.server_side || socket.locally_constructed {
                tls_socket_server_method_name_static(method).is_some()
            } else {
                tls_socket_introspection_method_name_static(method).is_some()
            }
        })
        .unwrap_or(false)
}

unsafe fn callback_bits(args: &[f64], idx: usize) -> i64 {
    args.get(idx)
        .copied()
        .map(|v| v.to_bits() as i64)
        .unwrap_or(TAG_UNDEFINED_BITS as i64)
}

/// # Safety
/// `args` holds live values of the calling agent.
pub unsafe fn dispatch_tls_handle(handle: i64, method: &str, args: &[f64]) -> f64 {
    if method == "getConnections" {
        let connections = |server: &super::TlsServerState| server.active_connections;
        let count = servers().lock().unwrap().get(&handle).map(connections);
        let callback = args.first().copied().unwrap_or(undefined());
        let count = count.unwrap_or(0) as f64;
        perry_ext_net::native_transport::report_connections(undefined(), callback, count);
        return nanbox_handle(handle);
    }
    if method == "read" && is_closed_tls_handle(handle) {
        return flow::null();
    }
    if method == "_perryIteratorState" && is_closed_tls_handle(handle) {
        return flow::CUT;
    }
    if is_tls_server_handle(handle) {
        match method {
            "listen" => {
                listen_server(handle, args);
                return nanbox_handle(handle);
            }
            "close" => {
                js_tls_server_close(handle, callback_bits(args, 0));
                return nanbox_handle(handle);
            }
            "address" => {
                let ptr = js_tls_server_address(handle);
                return f64::from_bits(perry_runtime::json::js_json_parse_or_null(ptr).bits());
            }
            "setSecureContext" => {
                js_tls_server_set_secure_context(handle, callback_bits(args, 0));
                return undefined();
            }
            "addContext" => {
                return js_tls_server_add_context(
                    handle,
                    args.first().copied().unwrap_or(undefined()),
                    args.get(1).copied().unwrap_or(undefined()),
                );
            }
            "getTicketKeys" => return js_tls_server_get_ticket_keys(handle),
            "setTicketKeys" => {
                js_tls_server_set_ticket_keys(handle, callback_bits(args, 0));
                return undefined();
            }
            "_getServerData" => {
                return perry_runtime::tls::js_tls_server_get_data(nanbox_handle(handle));
            }
            "_setServerData" => {
                let data = args.first().copied().unwrap_or(undefined());
                return perry_runtime::tls::js_tls_server_set_data(nanbox_handle(handle), data);
            }
            "ref" | "unref" => return nanbox_handle(handle),
            _ => return dispatch_event(handle, method, args),
        }
    }

    if matches!(method, "write" | "end") && flow::was_accepted(handle) {
        return flow::after_close(handle, method, args);
    }
    if is_tls_socket_handle(handle) {
        // Client TLSSockets returned by tls.connect are backed by perry-ext-net
        // (the only net provider since tokio lane L4). Keep their stream/event
        // methods in that provider's listener and command maps; the TLS-local
        // maps below belong to accepted/server-side and directly constructed
        // TLS sockets. The ext-net arm is installed with the adapters for a
        // program that links perry-ext-net (`install_client_socket_arm`); when
        // ext-net is linked its own handle-method extension (`dispatch.rs`,
        // registered with the runtime) also answers these calls first.
        if let Some(arm) = TLS_CLIENT_SOCKET.get()
            && let Some(value) = arm(handle, method, args)
        {
            return value;
        }

        match method {
            _ if has_live_transport(handle) && flow::method_name(method).is_some() => {
                return flow::dispatch(handle, method, args);
            }
            "write" | "end" => {
                if let Some(chunk) = args.first() {
                    perry_runtime::validators::refuse_key_chunk(*chunk);
                }
                return undefined();
            }
            // A closed socket gives its destination nothing.
            "pipe" => return args.first().copied().unwrap_or_else(undefined),
            _ if flow::method_name(method).is_some() => return undefined(),
            "getProtocol" => return js_tls_socket_get_protocol(handle),
            "getCipher" => return js_tls_socket_get_cipher(handle),
            "getPeerCertificate" => {
                return js_tls_socket_get_peer_certificate(
                    handle,
                    args.first().copied().unwrap_or(undefined()),
                );
            }
            "getCertificate" => return js_tls_socket_get_certificate(handle),
            "getSession" => return js_tls_socket_get_session(handle),
            "isSessionReused" => return js_tls_socket_is_session_reused(handle),
            "exportKeyingMaterial" => {
                return js_tls_socket_export_keying_material(
                    handle,
                    args.first().copied().unwrap_or(0.0),
                    args.get(1).copied().unwrap_or(undefined()).to_bits() as i64,
                    args.get(2).copied().unwrap_or(undefined()).to_bits() as i64,
                );
            }
            "setMaxSendFragment" => {
                return js_tls_socket_set_max_send_fragment(
                    handle,
                    args.first().copied().unwrap_or(0.0),
                );
            }
            "getEphemeralKeyInfo" => return js_tls_socket_get_ephemeral_key_info(handle),
            "getFinished" => return js_tls_socket_get_finished(handle),
            "getPeerFinished" => return js_tls_socket_get_peer_finished(handle),
            "getSharedSigalgs" => return js_tls_socket_get_shared_sigalgs(handle),
            "getX509Certificate" => return js_tls_socket_get_x509_certificate(handle),
            "getPeerX509Certificate" => return js_tls_socket_get_peer_x509_certificate(handle),
            "setKeyCert" => {
                return js_tls_socket_set_key_cert(
                    handle,
                    args.first().copied().unwrap_or(undefined()),
                );
            }
            "ref" | "unref" => return nanbox_handle(handle),
            _ => return dispatch_event(handle, method, args),
        }
    }
    undefined()
}

/// The perry-ext-net arm of [`dispatch_tls_handle`] (see there), installed
/// with the `external-net-pump` / `external-net-tls` / `external-tls-server`
/// adapters.
static TLS_CLIENT_SOCKET: crate::common::feature_hooks::Hook<
    crate::common::feature_hooks::MethodArm,
> = crate::common::feature_hooks::Hook::empty();

pub(crate) fn install_client_socket_arm() {
    TLS_CLIENT_SOCKET.set(dispatch_ext_net_client_socket);
}

unsafe fn dispatch_ext_net_client_socket(handle: i64, method: &str, args: &[f64]) -> Option<f64> {
    if !perry_runtime::tls::is_tls_client_handle(handle) {
        return None;
    }
    match method {
        "write" if !args.is_empty() => {
            crate::common::wrapper_imports::js_net_socket_write(handle, args[0].to_bits() as i64);
            return Some(undefined());
        }
        "end" => {
            crate::common::wrapper_imports::js_net_socket_end(
                handle,
                args.first().copied().unwrap_or(undefined()).to_bits() as i64,
            );
            return Some(undefined());
        }
        "destroy" => {
            crate::common::wrapper_imports::js_net_socket_destroy(handle);
            return Some(undefined());
        }
        // Client socket events are dispatched by the ext-net payload's
        // EventEmitter prototype with the original boxed arguments. Only
        // introspection is admitted here by should_dispatch_tls_handle.
        _ => {}
    }
    None
}

pub fn dispatch_tls_property(handle: i64, property: &str) -> Option<f64> {
    unsafe {
        if is_tls_server_handle(handle) {
            match property {
                "listening" => {
                    let value = servers()
                        .lock()
                        .unwrap()
                        .get(&handle)
                        .map(|s| s.listening)
                        .unwrap_or(false);
                    return Some(f64::from_bits(JSValue::bool(value).bits()));
                }
                "allowHalfOpen" => {
                    let value = servers()
                        .lock()
                        .unwrap()
                        .get(&handle)
                        .map(|s| s.allow_half_open)
                        .unwrap_or(false);
                    return Some(f64::from_bits(JSValue::bool(value).bits()));
                }
                "pauseOnConnect" => {
                    let value = servers()
                        .lock()
                        .unwrap()
                        .get(&handle)
                        .map(|s| s.pause_on_connect)
                        .unwrap_or(false);
                    return Some(f64::from_bits(JSValue::bool(value).bits()));
                }
                _ => {}
            }
            if let Some(method) = tls_server_method_name_static(property) {
                return Some(bind_static_handle_method(handle, method));
            }
        }
        if is_tls_socket_handle(handle) {
            match property {
                "encrypted" => return Some(f64::from_bits(JSValue::bool(true).bits())),
                "authorized" => {
                    let authorized = perry_runtime::tls::tls_client_metadata(handle)
                        .map(|metadata| metadata.authorized)
                        .or_else(|| sockets().lock().unwrap().get(&handle).map(|s| s.authorized))
                        .unwrap_or(false);
                    return Some(f64::from_bits(JSValue::bool(authorized).bits()));
                }
                "authorizationError" => {
                    return Some(
                        perry_runtime::tls::tls_client_metadata(handle)
                            .and_then(|metadata| metadata.authorization_error)
                            .or_else(|| {
                                sockets()
                                    .lock()
                                    .unwrap()
                                    .get(&handle)
                                    .and_then(|socket| socket.authorization_error.clone())
                            })
                            .map(|error| nanbox_str(&error))
                            .unwrap_or_else(|| {
                                f64::from_bits(perry_runtime::JSValue::null().bits())
                            }),
                    );
                }
                "servername" => {
                    return Some(
                        perry_runtime::tls::tls_client_metadata(handle)
                            .and_then(|metadata| metadata.servername)
                            .or_else(|| {
                                sockets()
                                    .lock()
                                    .unwrap()
                                    .get(&handle)
                                    .and_then(|socket| socket.servername.clone())
                            })
                            .map(|servername| nanbox_str(&servername))
                            .unwrap_or_else(|| {
                                f64::from_bits(perry_runtime::JSValue::null().bits())
                            }),
                    );
                }
                "alpnProtocol" => {
                    if let Some(metadata) = perry_runtime::tls::tls_client_metadata(handle) {
                        return Some(
                            metadata
                                .alpn_protocol
                                .map(|protocol| nanbox_str(&protocol))
                                .unwrap_or_else(|| {
                                    if metadata.connected {
                                        f64::from_bits(JSValue::bool(false).bits())
                                    } else {
                                        f64::from_bits(JSValue::null().bits())
                                    }
                                }),
                        );
                    }
                    let socket =
                        sockets().lock().unwrap().get(&handle).map(|socket| {
                            (socket.alpn_protocol.clone(), socket.locally_constructed)
                        });
                    return Some(match socket {
                        Some((Some(protocol), _)) => nanbox_str(&protocol),
                        Some((None, false)) => f64::from_bits(JSValue::bool(false).bits()),
                        _ => f64::from_bits(JSValue::null().bits()),
                    });
                }
                "allowHalfOpen" => {
                    let value = sockets()
                        .lock()
                        .unwrap()
                        .get(&handle)
                        .map(|s| s.allow_half_open)
                        .unwrap_or(false);
                    return Some(f64::from_bits(JSValue::bool(value).bits()));
                }
                _ if let Some(value) = flow::property(handle, property) => return Some(value),
                "server" => {
                    return Some(
                        sockets()
                            .lock()
                            .unwrap()
                            .get(&handle)
                            .and_then(|socket| socket.server_handle)
                            .map(nanbox_handle)
                            .unwrap_or_else(undefined),
                    );
                }
                _ => {}
            }
            let method = if perry_runtime::tls::is_tls_client_handle(handle) {
                tls_socket_introspection_method_name_static(property)
            } else {
                sockets().lock().unwrap().get(&handle).and_then(|socket| {
                    if socket.server_side || socket.locally_constructed {
                        tls_socket_server_method_name_static(property)
                    } else {
                        tls_socket_introspection_method_name_static(property)
                    }
                })
            };
            if let Some(method) = method {
                return Some(bind_static_handle_method(handle, method));
            }
        }
        // A closed socket still tells how it ended.
        flow::property(handle, property)
    }
}

#[cfg(test)]
mod static_method_name_tests {
    use super::*;

    fn assert_static_lookup(lookup: fn(&str) -> Option<&'static [u8]>, names: &[&str]) {
        for name in names {
            let owned = (*name).to_owned();
            let found = lookup(&owned).expect("known method must resolve");
            assert_eq!(found, name.as_bytes());
            assert_ne!(
                found.as_ptr(),
                owned.as_ptr(),
                "lookup borrowed the forwarded property name for {name}"
            );
            assert_eq!(found.as_ptr(), lookup(name).unwrap().as_ptr());
        }
        assert!(lookup("notATlsMethod").is_none());
    }

    #[test]
    fn tls_method_name_lookups_return_static_literals() {
        assert_static_lookup(
            tls_server_method_name_static,
            &[
                "listen",
                "close",
                "address",
                "on",
                "addListener",
                "prependListener",
                "prependOnceListener",
                "emit",
                "once",
                "off",
                "removeListener",
                "removeAllListeners",
                "listenerCount",
                "eventNames",
                "setSecureContext",
                "getTicketKeys",
                "setTicketKeys",
                "_getServerData",
                "_setServerData",
                "getConnections",
                "ref",
                "unref",
            ],
        );
        assert_static_lookup(
            tls_socket_introspection_method_name_static,
            &[
                "getProtocol",
                "getCipher",
                "getPeerCertificate",
                "getCertificate",
                "getSession",
                "isSessionReused",
                "exportKeyingMaterial",
                "setMaxSendFragment",
                "ref",
                "unref",
            ],
        );
        assert_static_lookup(
            tls_socket_server_method_name_static,
            &[
                "getProtocol",
                "getCipher",
                "getPeerCertificate",
                "getCertificate",
                "getSession",
                "isSessionReused",
                "exportKeyingMaterial",
                "setMaxSendFragment",
                "ref",
                "unref",
                "write",
                "end",
                "destroy",
                "on",
                "addListener",
                "prependListener",
                "prependOnceListener",
                "emit",
                "once",
                "off",
                "removeListener",
                "removeAllListeners",
                "listenerCount",
                "eventNames",
            ],
        );
    }
}
