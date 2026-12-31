//! `socket.setTimeout()` and the one timer of a socket.

use perry_ffi::TransientRootScope;
use perry_ffi::native_payload::OwnerLink;
use perry_ffi::turnloop_net as tl;

use super::payload_socket::{link, once};
use super::payload_transport as p;

unsafe extern "C" {
    fn js_net_validate_socket_timeout(value: f64);
}

pub(crate) fn set_timeout(owner: f64, ms: f64, callback: f64) -> f64 {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let callback = scope.root_nanbox(callback);
    let socket = link(owner.get());
    let _account = p::AccountSocket(socket);
    // SAFETY: The validator consumes scalar arguments on this agent; no payload borrow is held when
    // it throws.
    unsafe {
        js_net_validate_socket_timeout(ms);
    }
    once(owner.get(), "timeout", callback.get());
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    unsafe {
        if let Ok(payload) = p::socket_ptr(socket) {
            let payload = &mut *payload;
            payload.ext.timeout_ms = ms.max(0.0) as u64;
            if payload.ext.shared_deadline {
                super::native_transport::note_inactivity_timeout(payload, socket);
            } else {
                let idle = (ms > 0.0).then_some(ms as u64);
                arm_deadline(payload, socket, idle);
            }
        }
    }
    owner.get()
}

pub(crate) fn refresh_timeout(socket: OwnerLink) {
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    unsafe {
        let Ok(payload) = p::socket_ptr(socket) else {
            return;
        };
        refresh_timeout_proven(&mut *payload, socket);
    }
}

/// Call only inside a callback-free projected window.
pub(crate) fn refresh_timeout_proven(payload: &mut p::SocketPayload, socket: OwnerLink) {
    let timeout = payload.ext.timeout_ms;
    if timeout == 0 {
        return;
    }
    if payload.ext.shared_deadline {
        payload.ext.active_at = Some(std::time::Instant::now());
    } else {
        arm_deadline(payload, socket, Some(timeout));
    }
}

/// Wakes the socket after `idle` milliseconds, or before that if a client's
/// time for the TLS handshake ends first: the two share the one timer.
pub(crate) fn arm_deadline(payload: &mut p::SocketPayload, socket: OwnerLink, idle: Option<u64>) {
    let handshake = payload.ext.tls.as_ref().and_then(|layer| {
        let left = layer
            .handshake_deadline?
            .saturating_duration_since(std::time::Instant::now());
        // A millisecond more, so that it never wakes before the end.
        Some(left.as_millis() as u64 + 1)
    });
    payload.ext.timer_at = None;
    let _ = match idle.into_iter().chain(handshake).min() {
        Some(ms) => tl::link_deadline_arm(&mut payload.core, socket, ms),
        None => tl::link_deadline_cancel(&mut payload.core, socket),
    };
}
