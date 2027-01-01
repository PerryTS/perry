//! `setTimeout` of a session and of its server, which every byte in and out
//! starts again. The session's socket has a timeout of its own.

use super::*;
use crate::server::http_server::{take_server_event_listeners, with_base_server_mut};
use crate::server::turnloop_h2::set_idle_timeout;

unsafe extern "C" {
    fn js_net_validate_socket_timeout(value: f64);
}

/// `session.setTimeout(ms[, callback])`.
pub(super) fn set(handle: i64, args: &[f64]) {
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let arg = |index: usize| args.get(index).copied().unwrap_or(undefined);
    let scope = perry_ffi::TransientRootScope::enter();
    let (ms, callback) = (arg(0), scope.root_nanbox(arg(1)));
    // SAFETY: the validator reads a scalar, and nothing here is borrowed when
    // it throws.
    unsafe { js_net_validate_socket_timeout(ms) };
    let ms = numeric_value(ms).unwrap_or(0.0) as u64;
    if callback.get().to_bits() != TAG_UNDEFINED {
        let callback = server_stream::function_arg("callback", Some(callback.get()));
        if ms == 0 {
            emitter::remove(handle, "timeout", callback);
        } else {
            emitter::add(handle, "timeout", callback, true, false);
        }
    }
    set_idle_timeout(handle, ms);
}

/// The timeout ended. A session that has it from its server asks the server's
/// listeners first, once, and is destroyed when there is none.
pub(crate) fn ended(handle: i64) {
    let Some(session) = get_handle_mut::<Http2SessionHandle>(handle).filter(|it| !it.destroyed)
    else {
        return;
    };
    let this = handle_to_pointer_f64(handle);
    if std::mem::take(&mut session.server_timeout) && !session.closed {
        let server = session.server_handle;
        let take = |server: &mut HttpServer| take_server_event_listeners(server, "timeout");
        let listeners = with_base_server_mut(server, take).unwrap_or_default();
        if listeners.is_empty() {
            session::destroy(handle, None, 0, 0);
        } else if let Some(error) =
            emit_catching(handle_to_pointer_f64(server), &listeners, || [this])
        {
            // The rest of the emit goes with the listener that threw.
            return perry_ext_net::native_transport::uncaught(error);
        }
    }
    emit(this, &emitter::listeners_of(handle, "timeout"), || []);
}
