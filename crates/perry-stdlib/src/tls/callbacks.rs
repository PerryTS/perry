//! The functions a `tls.Server` asks about a client before its handshake.

use perry_ext_net::Question;

use super::turnloop_server::{Answer, answer};
use super::*;

/// Asks a callback of the server. What it answers goes to
/// [`turnloop_server::answer`], now or, from `SNICallback`, later. As in Node,
/// refusing the client is destroying its socket.
pub(super) unsafe fn ask(server_id: i64, socket_id: i64, question: Question) {
    let (sni_callback, alpn_callback) = servers()
        .lock()
        .unwrap()
        .get(&server_id)
        .map(|server| (server.sni_callback, server.alpn_callback))
        .unwrap_or_default();
    let callback = match &question {
        Question::Name(_) => sni_callback,
        Question::Protocol(..) => alpn_callback,
    };
    if callback == 0 {
        return answer(
            socket_id,
            match question {
                Question::Name(_) => Answer::Context(None),
                Question::Protocol(..) => Answer::Protocol(None),
            },
        );
    }
    let scope = perry_ffi::TransientRootScope::enter();
    let callback = scope.root_nanbox(callback_value(callback));
    let socket = nanbox_handle(socket_id);
    let asked = match question {
        Question::Name(name) => {
            let answer = answer_function(socket_id);
            perry_ext_net::ask_name(callback.get(), socket, &name, answer)
        }
        Question::Protocol(name, offered) => {
            perry_ext_net::ask_protocol(callback.get(), socket, name.as_deref(), &offered)
                .map(|chosen| answer(socket_id, Answer::Protocol(chosen)))
        }
    };
    if let Err(thrown) = asked {
        flow::destroy(socket_id, thrown);
    }
}

/// A callback of a server record, which keeps the address of the closure, as a
/// value that the collector follows.
pub(super) fn callback_value(callback: i64) -> f64 {
    js_nanbox_pointer(callback)
}

/// The function a client's answer goes to. It holds the socket, so no later
/// client gets the same id while the program can still answer.
pub(super) fn answer_function(socket_id: i64) -> f64 {
    let answer = perry_runtime::closure::js_closure_alloc(
        perry_runtime::fn_info!(answered, 2; with_declared(2)),
        2,
    );
    perry_runtime::closure::js_closure_set_capture_f64(answer, 0, nanbox_handle(socket_id));
    perry_runtime::closure::js_closure_set_capture_f64(answer, 1, undefined());
    js_nanbox_pointer(answer as i64)
}

/// `callback(error, context)`. The first answer counts, if the client still
/// waits, and a second one is an error of the program.
extern "C" fn answered(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    error: f64,
    context: f64,
) -> f64 {
    // SAFETY: the closure has the two captures `answer_function` gave it, and
    // both arguments are live.
    unsafe {
        let socket = perry_runtime::closure::js_closure_get_capture_f64(closure, 0);
        let socket_id = perry_runtime::value::js_nanbox_get_handle(socket);
        let again = perry_runtime::closure::js_closure_get_capture_f64(closure, 1);
        if perry_runtime::value::js_is_truthy(again) != 0 {
            flow::destroy(socket_id, perry_ext_net::answered_twice());
            return undefined();
        }
        let yes = f64::from_bits(JSValue::bool(true).bits());
        perry_runtime::closure::js_closure_set_capture_f64(closure.cast_mut(), 1, yes);
        let Some(server) = turnloop_server::waits(socket_id) else {
            return undefined();
        };
        if perry_runtime::value::js_is_truthy(error) != 0 {
            flow::destroy(socket_id, error);
            return undefined();
        }
        let read = server.read_answer(context);
        // A getter of the context can have ended the connection.
        if turnloop_server::waits(socket_id).is_none() {
            return undefined();
        }
        match read {
            Ok(chosen) => answer(socket_id, Answer::Context(chosen)),
            Err((_, message)) => {
                flow::destroy(socket_id, build_error_object(&message));
            }
        }
        undefined()
    }
}
