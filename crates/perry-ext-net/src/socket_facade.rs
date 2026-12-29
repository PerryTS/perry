//! Ordinary Socket TLS compatibility facts and loop reference state.

use super::*;

fn owner(handle: i64) -> f64 {
    crate::payload_transport::boxed_addr(handle)
}

/// TLS compatibility facts are ordinary Socket JS state, never an id record.
///
/// # Safety
/// `handle` is the address of a live object; an address that is no socket does nothing. A
/// non-null byte pointer is readable for its paired length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_ext_net_set_tls_metadata(
    handle: i64,
    servername_ptr: *const u8,
    servername_len: usize,
    peer_certificate_cn_ptr: *const u8,
    peer_certificate_cn_len: usize,
) {
    unsafe {
        let scope = perry_ffi::TransientRootScope::enter();
        let owner = scope.root_nanbox(owner(handle));
        if crate::payload_transport::socket_link(owner.get()).is_err() {
            return;
        }
        let state = scope.root_nanbox(crate::payload_socket::state(owner.get()));
        let string = |ptr: *const u8, len: usize| {
            if ptr.is_null() {
                crate::payload_transport::undefined()
            } else {
                crate::payload_events::string(&String::from_utf8_lossy(std::slice::from_raw_parts(
                    ptr, len,
                )))
            }
        };
        crate::payload_transport::own_set(
            state.get(),
            "encrypted",
            f64::from_bits(JsValue::TRUE.bits()),
        );
        // The handshake decides; a reused connection keeps its verdict.
        if !crate::native_transport::tls_installed(owner.get()) {
            for (key, value) in [
                ("authorized", JsValue::FALSE),
                ("authorizationError", JsValue::NULL),
            ] {
                crate::payload_transport::own_set(state.get(), key, f64::from_bits(value.bits()));
            }
        }
        crate::payload_transport::own_set(
            state.get(),
            "servername",
            string(servername_ptr, servername_len),
        );
        crate::payload_transport::own_set(
            state.get(),
            "peerCertificateCn",
            string(peer_certificate_cn_ptr, peer_certificate_cn_len),
        );
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_ext_net_is_socket_handle(handle: i64) -> i32 {
    crate::payload_transport::socket_link(owner(handle)).is_ok() as i32
}
