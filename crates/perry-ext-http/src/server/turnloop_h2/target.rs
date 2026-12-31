//! Protocol operations name a logical session or a phase-C client transport.
//! A server session's ordinary Socket edge is its connection ownership.

use perry_ext_net::native_transport::{self as net, RootedSocket};
use perry_ffi::turnloop_net as tl;

#[derive(Clone, Copy, Debug)]
pub(crate) enum Target {
    Client(i64),
    Session(i64),
}
impl From<i64> for Target {
    fn from(id: i64) -> Self {
        Self::Client(id)
    }
}
impl Target {
    pub(super) fn socket(self) -> Option<RootedSocket> {
        let Self::Session(session) = self else {
            return None;
        };
        let session =
            perry_ffi::get_handle::<crate::server::http2_server::Http2SessionHandle>(session)?;
        if session.owner_agent != perry_ffi::agent_post::current_agent() {
            return None;
        }
        let socket = RootedSocket::new(session.socket_value);
        session
            .socket_incarnation
            .as_ref()
            .filter(|handle| net::matches(socket.value(), handle))?;
        Some(socket)
    }
    pub(crate) fn is_live(self) -> bool {
        match self {
            Self::Client(id) => super::conn::peek(id, |codec| !codec.destroyed).unwrap_or(false),
            Self::Session(_) => self.socket().is_some(),
        }
    }
    /// What the socket has not taken yet.
    pub(super) fn queued_bytes(self) -> usize {
        match self {
            Self::Client(id) => tl::queued_bytes(id),
            Self::Session(_) => self
                .socket()
                .map_or(0, |socket| net::queued_bytes(socket.value())),
        }
    }
    pub(super) fn cancel_timer(self) {
        match self {
            Self::Client(id) => {
                let _ = tl::timer_cancel(id);
            }
            Self::Session(_) => {
                if let Some(socket) = self.socket() {
                    net::deadline_cancel(socket.value());
                }
            }
        }
    }
    pub(super) fn destroy(self) {
        match self {
            Self::Client(id) => {
                // No transport is left to report the close (a connect still
                // resolving): the session's `'close'` is owed now. The id is
                // not freed, because the lookup may still answer under it.
                if tl::close(id).is_err() && super::conn::owns(id) {
                    let session_handle = super::conn::release(id, false);
                    crate::server::http2_server::push_h2_event(
                        crate::server::http2_server::Http2PendingEvent::ClientClose {
                            session_handle,
                        },
                    );
                }
            }
            Self::Session(_) => {
                if let Some(socket) = self.socket() {
                    net::destroy(socket.value());
                }
            }
        }
    }
    /// Destroy the socket with the error of its session, which a program that
    /// does not listen for it hears from the session alone. A session that ends
    /// its socket closes after it, and one whose socket failed (`broken`)
    /// before it.
    pub(super) fn fail(self, broken: bool) {
        let Some(socket) = self.socket() else {
            return self.destroy();
        };
        let Self::Session(session) = self else { return };
        if !broken {
            super::native_server::close_after_socket(session, &socket);
        }
        if crate::server::http2_server::error_of_session(session).is_none() {
            return net::destroy(socket.value());
        }
        let quiet = perry_ffi::alloc_closure(
            perry_ffi::js_function_info!(heard, 0; with_flags(perry_ffi::FN_BUILTIN)),
            0,
        );
        let quiet = f64::from_bits(perry_ffi::JsValue::from_object_ptr(quiet as *mut u8).bits());
        net::once(socket.value(), "error", quiet);
        // Read again: `once` can collect.
        match crate::server::http2_server::error_of_session(session) {
            Some(error) => net::destroy_with(socket.value(), error),
            None => net::destroy(socket.value()),
        }
    }
    pub(super) fn shutdown(self) {
        if let Some(socket) = self.socket()
            && net::shutdown(socket.value(), 0).is_err()
        {
            self.fail(false);
        }
    }
}

unsafe extern "C" fn heard(_: *const perry_ffi::RawClosureHeader, _: perry_ffi::JsThis) -> f64 {
    f64::from_bits(perry_ffi::JsValue::UNDEFINED.bits())
}
