//! TLSSocket negotiated-state and certificate inspection methods.

use super::*;
use perry_runtime::tls::certificate::{Trusted, certificate_chain_object, certificate_object};

#[unsafe(no_mangle)]
pub extern "C" fn js_tls_socket_get_protocol(handle: i64) -> f64 {
    if let Some(metadata) = perry_runtime::tls::tls_client_metadata(handle) {
        return metadata
            .protocol
            .map(|protocol| nanbox_str(&protocol))
            .unwrap_or_else(|| f64::from_bits(JSValue::null().bits()));
    }
    let find = |socket: &TlsSocketState| socket.protocol.clone();
    let protocol = sockets().lock().unwrap().get(&handle).map(find);
    match protocol {
        Some(Some(protocol)) => nanbox_str(&protocol),
        Some(None) => f64::from_bits(JSValue::null().bits()),
        None => undefined(),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_tls_socket_get_cipher(handle: i64) -> f64 {
    unsafe {
        if !is_tls_socket_handle(handle) {
            return undefined();
        }
        let negotiated = match perry_runtime::tls::tls_client_metadata(handle) {
            Some(client) => client.cipher.zip(client.protocol),
            None => {
                let sockets = sockets().lock().unwrap();
                let socket = sockets.get(&handle);
                socket.and_then(|it| it.cipher.clone().zip(it.protocol.clone()))
            }
        };
        let Some(((name, standard), version)) = negotiated else {
            return undefined();
        };
        json_value_from_str(&format!(
            "{{\"name\":\"{name}\",\"standardName\":\"{standard}\",\"version\":\"{version}\"}}"
        ))
    }
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_tls_socket_get_peer_certificate(
    handle: i64,
    detailed: f64,
) -> f64 {
    if !is_tls_socket_handle(handle) {
        return undefined();
    }
    if perry_runtime::tls::is_tls_client_handle(handle) {
        return perry_runtime::tls::js_tls_client_certificate(handle, 0, detailed);
    }
    let detailed = perry_runtime::value::js_is_truthy(detailed) != 0;
    let peer = sockets().lock().unwrap().get(&handle).map(|socket| {
        let certificate = socket.peer_certificate.clone();
        (certificate, socket.peer_issuers.clone(), socket.authorized)
    });
    let (certificate, issuers, authorized) = peer.unwrap_or_default();
    if !detailed {
        return certificate_object(&certificate);
    }
    let trusted = Trusted {
        certificates: &issuers.trusted,
        default_roots: issuers.trusts_default_roots,
        authorized,
    };
    certificate_chain_object(&certificate, &issuers.sent, trusted)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_tls_socket_get_certificate(handle: i64) -> f64 {
    if !is_tls_socket_handle(handle) {
        return undefined();
    }
    let certificate = perry_runtime::tls::tls_client_metadata(handle)
        .map(|metadata| metadata.own_certificate)
        .or_else(|| {
            sockets()
                .lock()
                .unwrap()
                .get(&handle)
                .map(|socket| socket.own_certificate.clone())
        })
        .unwrap_or_default();
    certificate_object(&certificate)
}

/// Only a client has one: Perry's servers give out none.
#[unsafe(no_mangle)]
pub extern "C" fn js_tls_socket_get_session(handle: i64) -> f64 {
    if perry_runtime::tls::is_tls_client_handle(handle) {
        return perry_runtime::tls::keying::js_tls_client_session(handle);
    }
    undefined()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_tls_socket_is_session_reused(handle: i64) -> f64 {
    let reused = perry_runtime::tls::tls_client_metadata(handle)
        .is_some_and(|metadata| metadata.session_reused);
    f64::from_bits(JSValue::bool(reused).bits())
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_tls_socket_export_keying_material(
    handle: i64,
    length: f64,
    label_bits: i64,
    context_bits: i64,
) -> f64 {
    let label = f64::from_bits(label_bits as u64);
    let context = f64::from_bits(context_bits as u64);
    if perry_runtime::tls::is_tls_client_handle(handle) {
        return perry_runtime::tls::keying::js_tls_client_export_keying_material(
            handle, length, label, context,
        );
    }
    if !is_tls_socket_handle(handle) {
        return undefined();
    }
    let request = perry_runtime::tls::keying::Request::read(length, label, context);
    let material = turnloop_server::export_keying_material(
        handle,
        request.length,
        &request.label,
        request.context.as_deref(),
    );
    match material {
        Ok(material) => buffer_from_bytes(&material),
        Err(error) => throw_error(error.message(), error.code()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_tls_socket_get_ephemeral_key_info(handle: i64) -> f64 {
    unsafe {
        if sockets()
            .lock()
            .unwrap()
            .get(&handle)
            .is_some_and(|socket| socket.server_side)
        {
            return f64::from_bits(JSValue::null().bits());
        }
        if !is_tls_socket_handle(handle) {
            return undefined();
        }
        json_value_from_str("{\"type\":\"ECDH\",\"name\":\"X25519\",\"size\":253}")
    }
}

/// rustls gives neither side's Finished message.
#[unsafe(no_mangle)]
pub extern "C" fn js_tls_socket_get_finished(_handle: i64) -> f64 {
    undefined()
}

/// See [`js_tls_socket_get_finished`].
#[unsafe(no_mangle)]
pub extern "C" fn js_tls_socket_get_peer_finished(_handle: i64) -> f64 {
    undefined()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_tls_socket_get_shared_sigalgs(handle: i64) -> f64 {
    unsafe {
        if !is_tls_socket_handle(handle) {
            return undefined();
        }
        if perry_runtime::tls::is_tls_client_handle(handle) {
            // OpenSSL has the list on the server's side of the handshake.
            let empty = perry_runtime::array::js_array_alloc(0);
            return f64::from_bits(JSValue::object_ptr(empty.cast()).bits());
        }
        shared_signature_algorithms()
    }
}

pub(super) unsafe fn shared_signature_algorithms() -> f64 {
    perry_runtime::tls::tls_shared_signature_algorithms()
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_tls_socket_set_key_cert(handle: i64, value: f64) -> f64 {
    if !is_tls_socket_handle(handle) {
        return undefined();
    }
    let options = ServerOptions::read_context(value);
    let server_side = sockets()
        .lock()
        .unwrap()
        .get(&handle)
        .map(|socket| socket.server_side);
    let Some(server_side) = server_side else {
        // A client of an https or http2 server, or a client socket.
        let socket = perry_runtime::object::handle_receiver_value(handle);
        perry_ext_net::native_transport::set_key_cert(socket, options)
            .unwrap_or_else(|error| throw_option_error(error));
        return undefined();
    };
    let certificate = options
        .key_cert(server_side)
        .unwrap_or_else(|error| throw_option_error(error));
    let Some(certificate) = certificate else {
        return undefined();
    };
    turnloop_server::set_key_cert(handle, options)
        .unwrap_or_else(|error| throw_option_error(error));
    if let Some(socket) = sockets().lock().unwrap().get_mut(&handle) {
        socket.own_certificate = certificate;
    }
    undefined()
}

unsafe fn tls_socket_get_x509_certificate(handle: i64, peer: bool) -> f64 {
    #[cfg(feature = "crypto")]
    {
        let metadata = perry_runtime::tls::tls_client_metadata(handle);
        let der = if peer {
            metadata.map(|value| value.peer_certificate)
        } else {
            metadata.map(|value| value.own_certificate)
        }
        .or_else(|| {
            sockets().lock().unwrap().get(&handle).map(|socket| {
                if peer {
                    socket.peer_certificate.clone()
                } else {
                    socket.own_certificate.clone()
                }
            })
        })
        .unwrap_or_default();
        if der.is_empty() {
            return undefined();
        }
        let buffer = buffer_from_bytes(&der);
        crate::crypto::js_crypto_x509_new(buffer)
    }
    #[cfg(not(feature = "crypto"))]
    {
        let _ = (handle, peer);
        undefined()
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_tls_socket_get_x509_certificate(handle: i64) -> f64 {
    unsafe { tls_socket_get_x509_certificate(handle, false) }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_tls_socket_get_peer_x509_certificate(handle: i64) -> f64 {
    unsafe { tls_socket_get_x509_certificate(handle, true) }
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_tls_socket_set_max_send_fragment(handle: i64, size: f64) -> f64 {
    let js = JSValue::from_bits(size.to_bits());
    if !js.is_number() {
        throw_type_error(
            "The \"size\" argument must be of type number",
            "ERR_INVALID_ARG_TYPE",
        );
    }
    if !(512.0..=16_384.0).contains(&size) || size.fract() != 0.0 {
        return f64::from_bits(JSValue::bool(false).bits());
    }
    if let Some(socket) = sockets().lock().unwrap().get_mut(&handle) {
        socket.max_send_fragment = size as usize;
    }
    f64::from_bits(JSValue::bool(is_tls_socket_handle(handle)).bits())
}
