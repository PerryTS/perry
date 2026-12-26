//! What an HTTP/2 compat response answers once its stream is over, as Node's
//! `Http2ServerResponse`.

use perry_ffi::{get_handle, throw_with_code, ErrorKind};

use super::server_stream::{is_destroyed, stream_error};
use super::stream_state::{Life, Transport};
use super::*;
use crate::server::response::{response_state_mut, ServerResponse};
use crate::server::turnloop_h2::target::Target;
use crate::server::turnloop_route::ResponseConnection::H2Session;

unsafe extern "C" {
    fn js_queue_next_tick(callback: i64);
    fn js_queue_next_tick_args(callback: i64, args: *const f64, count: i32);
}

/// `handle` as a compat response, which is a registry id: an HTTP/1 response is
/// told apart by its address alone.
fn compat(handle: i64) -> Option<&'static ServerResponse> {
    if !crate::server::response::is_legacy_response_handle(handle) {
        return None;
    }
    get_handle::<ServerResponse>(handle).filter(|response| response.http2_compat)
}

/// Whether the program itself closed the stream, whose response is then as one
/// after `'close'`.
fn closed_here(response: &ServerResponse) -> bool {
    get_handle::<Http2StreamHandle>(response.h2_stream)
        .and_then(|stream| stream.state)
        .is_some_and(|state| !matches!(state.transport(), Transport::Reset(_) | Transport::Lost))
}

/// How far the stream of `response` is. A response without one has only its
/// transport to ask.
fn life(response: &ServerResponse) -> Life {
    if let Some(stream) = get_handle::<Http2StreamHandle>(response.h2_stream) {
        return stream.state.map_or(Life::Gone, |state| state.life());
    }
    let live = match response.turnloop {
        Some((H2Session(session), _)) => !response.h2_retired && Target::Session(session).is_live(),
        _ => true,
    };
    if live {
        Life::Open
    } else {
        Life::Closed
    }
}

/// The answer of `method`, or `None` when the call is for the stream. Before
/// `'close'` a head cannot be sent any more, which throws; after it nothing
/// does.
pub(crate) fn closed_response(handle: i64, method: &str, args: &[f64]) -> Option<f64> {
    let response = compat(handle)?;
    if response.writable_ended {
        return None;
    }
    let life = life(response);
    if life == Life::Open {
        return None;
    }
    let this = handle_to_pointer_f64(handle);
    if method == "writeHead" {
        return Some(this);
    }
    if method == "flushHeaders" {
        return Some(f64::from_bits(TAG_UNDEFINED));
    }
    let writes = method == "write";
    let has_chunk = writes
        || args
            .first()
            .is_some_and(|chunk| !controls::is_nullish(*chunk) && closure_arg(Some(*chunk)) == 0);
    if life == Life::Gone || (life == Life::Closed && closed_here(response)) {
        let callback = args.iter().rev().map(|arg| closure_arg(Some(*arg)));
        if let Some(callback) = callback.into_iter().find(|callback| *callback != 0) {
            let scope = perry_ffi::TransientRootScope::enter();
            let callback = scope.root_addr(callback);
            if writes {
                let error = invalid_stream();
                unsafe { js_queue_next_tick_args(callback.get(), &error, 1) };
            } else {
                unsafe { js_queue_next_tick(callback.get()) };
            }
        }
        return Some(if writes { bool_value(false) } else { this });
    }
    let refused = has_chunk && !response.headers_sent && !is_destroyed(response.h2_stream);
    if refused {
        throw_with_code(INVALID_STREAM, "ERR_HTTP2_INVALID_STREAM", ErrorKind::Error);
    }
    None
}

const INVALID_STREAM: &str = "The stream has been destroyed";

fn invalid_stream() -> f64 {
    stream_error(INVALID_STREAM, "ERR_HTTP2_INVALID_STREAM")
}

/// `res.statusCode = code`, which Node takes at any time and checks; whether
/// `handle` is a compat response.
pub(crate) fn set_status(handle: i64, code: f64) -> bool {
    let Some(stream) = compat(handle).map(|response| response.h2_stream) else {
        return false;
    };
    // Node's `code |= 0`.
    let code = f64::from(perry_ffi::JsValue::from_bits(code.to_bits()).to_number() as i64 as i32);
    let (message, name) = match code as i32 {
        100..=199 => (
            "Informational status codes cannot be used".to_string(),
            "ERR_HTTP2_INFO_STATUS_NOT_ALLOWED",
        ),
        200..=599 => {
            // A sent head keeps the status it had.
            server_stream::sent_headers(stream);
            if let Some(response) = response_state_mut(handle) {
                response.status_code = code as u16;
            }
            return true;
        }
        _ => (
            format!("Invalid status code: {code}"),
            "ERR_HTTP2_STATUS_INVALID",
        ),
    };
    throw_with_code(&message, name, ErrorKind::RangeError)
}
