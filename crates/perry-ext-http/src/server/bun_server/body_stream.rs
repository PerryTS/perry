//! A `Bun.serve` response whose body is a `ReadableStream`: its chunks go out
//! as they arrive, one read at a time, and no read starts while the connection
//! still holds more than its high-water mark.

use std::ffi::c_void;

use perry_ffi::bun_body::{CHUNK, DONE, PENDING};
use perry_ffi::{GcRootVisitor, TransientRootScope, TransientRootedAddr, TransientRootedNanbox};

use super::{Promise, abort_request};
use crate::server::http_server::{
    object_handle, synthesize_default_response_if_needed, with_base_server, with_base_server_mut,
};
use crate::server::response::{
    FirstChunk, ResponseShape, response_socket, response_state, response_state_mut,
};
use crate::server::turnloop_route::{self as route, RootedConnection};

type Sink = unsafe extern "C" fn(*mut c_void, *const u8, usize);

#[cfg(not(test))]
unsafe extern "C" {
    fn js_bun_http_response_reader(response: f64) -> f64;
    fn js_bun_http_body_read(reader: f64) -> *mut Promise;
    fn js_bun_http_body_take(read: *mut Promise, sink: Sink, ctx: *mut c_void) -> i32;
    fn js_bun_http_body_cancel(reader: f64);
}

#[cfg(test)]
use tests::{
    js_bun_http_body_cancel, js_bun_http_body_read, js_bun_http_body_take,
    js_bun_http_response_reader,
};

/// A body still being sent, parked on its server (`HttpServer::bun_streams`),
/// whose scanner visits the four words.
pub(crate) struct BodyStream {
    pub(crate) response: f64,
    pub(crate) reader: f64,
    /// The `AbortController` of the request's `signal`.
    pub(crate) controller: f64,
    /// The read in progress, or 0 while the connection has to drain first.
    pub(crate) read: i64,
}

/// A [`BodyStream`] while its connection is being fed.
#[derive(Clone, Copy)]
struct Rooted {
    response: TransientRootedNanbox,
    reader: TransientRootedNanbox,
    controller: TransientRootedNanbox,
}

impl Rooted {
    /// The connection is gone: the client left, or the server closed it.
    fn give_up(&self) {
        abort_request(&self.controller);
        self.cancel();
    }

    fn cancel(&self) {
        unsafe { js_bun_http_body_cancel(self.reader.get()) };
    }
}

/// Cancel the stream body, if any, of a handler's answer nobody will get.
pub(super) fn discard(answer: f64) {
    let scope = TransientRootScope::enter();
    let reader = scope.root_nanbox(unsafe { js_bun_http_response_reader(answer) });
    unsafe { js_bun_http_body_cancel(reader.get()) };
}

impl BodyStream {
    pub(crate) fn scan(&mut self, visitor: &mut GcRootVisitor<'_>) {
        visitor.visit_nanbox_f64_slot(&mut self.response);
        visitor.visit_nanbox_f64_slot(&mut self.reader);
        visitor.visit_nanbox_f64_slot(&mut self.controller);
        visitor.visit_i64_slot(&mut self.read);
    }
}

/// Send the head of `response`, whose status and headers are set, and what the
/// stream body of the Fetch `Response` `value` has so far.
pub(super) fn start(
    server: i64,
    response: &TransientRootedAddr,
    controller: &TransientRootedNanbox,
    value: f64,
) {
    let scope = TransientRootScope::enter();
    let reader = scope.root_nanbox(unsafe { js_bun_http_response_reader(value) });
    let body = Rooted {
        response: scope.root_nanbox(crate::server::request::handle_to_pointer_f64(
            response.get(),
        )),
        reader,
        controller: *controller,
    };
    let Some((conn, seq)) = connection(&body.response) else {
        body.give_up();
        return;
    };
    let Some(state) = response_state_mut(object_handle(body.response.get())) else {
        return;
    };
    let shape = ResponseShape {
        status: state.status_code,
        status_message: state.status_message.clone(),
        headers: state.snapshot_headers(),
        trailers: Vec::new(),
        body: Vec::new(),
        auto_content_length: false,
        removed: state.removed,
        should_keep_alive: None,
        first: FirstChunk::Other,
    };
    state.headers_sent = true;
    state.turnloop_streaming = true;
    if !route::begin_stream(&conn, seq, shape, false) {
        // The head holds a field the encoder refuses.
        body.cancel();
        route::destroy(&conn);
        return;
    }
    if route::omits_body(&conn, seq) {
        body.cancel();
        finish(&body.response);
        return;
    }
    if let Some(read) = advance(&body, 0) {
        park(server, &body, read);
    }
}

/// Move every body of `server` on. Returns how many moved.
pub(super) fn pump(server: i64) -> i32 {
    let mut moved = 0;
    // A `cancel` that calls `stop(true)` pumps the bodies not taken yet.
    let bodies = with_base_server(server, |s| s.bun_streams.len()).unwrap_or(0);
    for _ in 0..bodies {
        let Some(Some(entry)) = with_base_server_mut(server, |s| s.bun_streams.pop_front()) else {
            break;
        };
        let scope = TransientRootScope::enter();
        let body = Rooted {
            response: scope.root_nanbox(entry.response),
            reader: scope.root_nanbox(entry.reader),
            controller: scope.root_nanbox(entry.controller),
        };
        let before = scope.root_addr(entry.read);
        let after = advance(&body, before.get());
        moved += i32::from(after != Some(before.get()));
        if let Some(after) = after {
            park(server, &body, after);
        }
    }
    moved
}

fn park(server: i64, body: &Rooted, read: i64) {
    let entry = BodyStream {
        response: body.response.get(),
        reader: body.reader.get(),
        controller: body.controller.get(),
        read,
    };
    if with_base_server_mut(server, |s| s.bun_streams.push_back(entry)).is_none() {
        body.give_up();
    }
}

/// The live connection `response` still answers on.
fn connection(response: &TransientRootedNanbox) -> Option<(RootedConnection, u64)> {
    let state = response_state(object_handle(response.get()))?;
    if state.writable_ended {
        return None;
    }
    let (conn, seq) = state.turnloop?;
    let conn = conn.root(response_socket(object_handle(response.get())));
    route::is_live(&conn, seq).then_some((conn, seq))
}

/// Read and send until the stream or the connection has to be waited for.
/// Returns the read to resume from, or `None` once the body is finished.
fn advance(body: &Rooted, mut read: i64) -> Option<i64> {
    loop {
        let turn = TransientRootScope::enter();
        let mut current = turn.root_addr(read);
        let Some((conn, seq)) = connection(&body.response) else {
            body.give_up();
            return None;
        };
        if current.get() == 0 {
            if !route::writable_below_watermark(&conn, seq) {
                return Some(0);
            }
            current = turn.root_addr(unsafe { js_bun_http_body_read(body.reader.get()) } as i64);
        }
        let mut bytes = Vec::new();
        let taken = unsafe {
            js_bun_http_body_take(
                current.get() as *mut Promise,
                collect,
                (&raw mut bytes).cast::<c_void>(),
            )
        };
        match taken {
            PENDING => return Some(current.get()),
            // An empty chunk would read as the end of a chunked body.
            CHUNK if bytes.is_empty() => {}
            CHUNK => {
                if route::send_body(&conn, seq, &bytes).is_none() {
                    // The connection is closing and gave this response up.
                    body.give_up();
                    return None;
                }
            }
            DONE => {
                finish(&body.response);
                return None;
            }
            _ => {
                // Only a cut connection tells the client that the body it got
                // is not whole.
                body.cancel();
                route::destroy(&conn);
                return None;
            }
        }
        read = 0;
    }
}

unsafe extern "C" fn collect(ctx: *mut c_void, bytes: *const u8, len: usize) {
    unsafe {
        (*ctx.cast::<Vec<u8>>()).extend_from_slice(std::slice::from_raw_parts(bytes, len));
    }
}

/// Close the body and release the exchange.
fn finish(response: &TransientRootedNanbox) {
    synthesize_default_response_if_needed(object_handle(response.get()));
    crate::server::response_payload::mark_closed(object_handle(response.get()));
}

#[cfg(test)]
mod tests {
    use super::super::{
        PendingPromise, PromiseStage, cancel_pending_for_server, controller_ptr,
        js_abort_controller_new, js_abort_controller_signal, js_promise_new, js_promise_resolve,
    };
    use super::*;
    use crate::server::http_server::HttpServer;
    use crate::server::request::handle_to_pointer_f64;
    use crate::server::response::ServerResponse;
    use std::cell::Cell;

    thread_local! {
        static CANCELLED: Cell<u32> = const { Cell::new(0) };
    }

    // The Fetch bridge lives in perry-stdlib, which these tests do not link.
    pub(super) unsafe fn js_bun_http_response_reader(response: f64) -> f64 {
        response
    }
    pub(super) unsafe fn js_bun_http_body_read(_: f64) -> *mut Promise {
        std::ptr::null_mut()
    }
    pub(super) unsafe fn js_bun_http_body_take(_: *mut Promise, _: Sink, _: *mut c_void) -> i32 {
        PENDING
    }
    pub(super) unsafe fn js_bun_http_body_cancel(_: f64) {
        CANCELLED.with(|count| count.set(count.get() + 1));
    }

    /// The client left: the program's `cancel` runs once, and the server holds
    /// neither the reader nor the exchange any longer.
    #[test]
    fn a_body_without_a_connection_is_cancelled_once_and_released() {
        crate::test_runtime::initialize();
        let undefined = f64::from_bits(crate::server::types::TAG_UNDEFINED);
        let response = perry_ffi::register_handle(ServerResponse::new());
        let mut server = HttpServer::with_handler(0);
        server.bun_streams.push_back(BodyStream {
            response: handle_to_pointer_f64(response),
            reader: undefined,
            controller: undefined,
            read: 0,
        });
        let server = perry_ffi::register_handle(server);

        assert_eq!(pump(server), 1);
        assert_eq!(CANCELLED.with(Cell::get), 1);
        assert_eq!(with_base_server(server, |s| s.bun_streams.len()), Some(0));
        assert_eq!(pump(server), 0);
        assert_eq!(CANCELLED.with(Cell::get), 1);

        assert!(perry_ffi::drop_handle(server));
        assert!(perry_ffi::drop_handle(response));
    }

    /// `stop(true)` before the handler answers: the entry goes at once, the
    /// signal aborts, and the late `Response` is cancelled when it comes.
    #[test]
    fn an_answer_to_a_gone_exchange_is_cancelled_when_it_comes() {
        crate::test_runtime::initialize();
        let undefined = f64::from_bits(crate::server::types::TAG_UNDEFINED);
        let object = |ptr| f64::from_bits(perry_ffi::JsValue::from_object_ptr(ptr).bits());
        let scope = TransientRootScope::enter();
        let controller = scope.root_nanbox(object(unsafe { js_abort_controller_new() }));
        let promise = scope.root_addr(unsafe { js_promise_new() } as i64);
        let mut server = HttpServer::with_handler(0);
        server.bun_promises.push(PendingPromise {
            request: undefined,
            response: undefined,
            fetch_request: undefined,
            controller: controller.get(),
            promise: promise.get(),
            stage: PromiseStage::Fetch,
        });
        let server = perry_ffi::register_handle(server);

        cancel_pending_for_server(server);
        assert_eq!(with_base_server(server, |s| s.bun_promises.len()), Some(0));
        let aborted = unsafe {
            let signal = js_abort_controller_signal(controller_ptr(&controller));
            perry_runtime::event_target_hook_slots::js_abort_signal_is_aborted(signal.cast())
        };
        assert_eq!(aborted, 1);
        assert_eq!(CANCELLED.with(Cell::get), 0);

        unsafe {
            js_promise_resolve(promise.get() as *mut Promise, undefined);
            crate::server::types::js_promise_run_microtasks_await_loop();
        }
        assert_eq!(CANCELLED.with(Cell::get), 1);
        assert!(perry_ffi::drop_handle(server));
    }
}
