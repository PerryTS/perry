//! A `Bun.serve` response whose body is a `ReadableStream`: its chunks go out
//! as they arrive, one read at a time, and no read starts while the connection
//! still holds more than its high-water mark.

use std::ffi::c_void;

use perry_ffi::{GcRootVisitor, TransientRootScope, TransientRootedAddr, TransientRootedNanbox};

use super::Promise;
use crate::server::response::{response_socket, response_state, response_state_mut, ResponseShape};
use crate::server::server::{
    object_handle, synthesize_default_response_if_needed, with_base_server_mut,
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

/// What [`js_bun_http_body_take`] answers; any other value is a failure.
const PENDING: i32 = 0;
const CHUNK: i32 = 1;
const DONE: i32 = 2;

/// A body still being sent, parked on its server (`HttpServer::bun_streams`),
/// whose scanner visits the three words.
pub(crate) struct BodyStream {
    pub(crate) response: f64,
    pub(crate) reader: f64,
    /// The read in progress, or 0 while the connection has to drain first.
    pub(crate) read: i64,
}

impl BodyStream {
    pub(crate) fn scan(&mut self, visitor: &mut GcRootVisitor<'_>) {
        visitor.visit_nanbox_f64_slot(&mut self.response);
        visitor.visit_nanbox_f64_slot(&mut self.reader);
        visitor.visit_i64_slot(&mut self.read);
    }
}

/// Send the head of `response`, whose status and headers are set, and what the
/// stream body of the Fetch `Response` `value` has so far.
pub(super) fn start(server: i64, response: &TransientRootedAddr, value: f64) {
    let scope = TransientRootScope::enter();
    let reader = scope.root_nanbox(unsafe { js_bun_http_response_reader(value) });
    let response = scope.root_nanbox(crate::server::request::handle_to_pointer_f64(
        response.get(),
    ));
    let handle = || object_handle(response.get());
    let Some((conn, seq)) = connection(&response) else {
        unsafe { js_bun_http_body_cancel(reader.get()) };
        return;
    };
    let Some(state) = response_state_mut(handle()) else {
        return;
    };
    let shape = ResponseShape {
        status: state.status_code,
        status_message: state.status_message.clone(),
        headers: state.snapshot_headers(),
        trailers: Vec::new(),
        body: Vec::new(),
        auto_content_length: false,
    };
    state.headers_sent = true;
    state.turnloop_streaming = true;
    if !route::begin_stream(&conn, seq, shape, false) {
        // The head holds a field the encoder refuses.
        unsafe { js_bun_http_body_cancel(reader.get()) };
        route::destroy(&conn);
        return;
    }
    if route::omits_body(&conn, seq) {
        unsafe { js_bun_http_body_cancel(reader.get()) };
        finish(&response);
        return;
    }
    if let Some(read) = advance(&response, &reader, 0) {
        park(server, &response, &reader, read);
    }
}

/// Move every body of `server` on. Returns how many have not finished.
pub(super) fn pump(server: i64) -> i32 {
    let streams =
        with_base_server_mut(server, |s| std::mem::take(&mut s.bun_streams)).unwrap_or_default();
    if streams.is_empty() {
        return 0;
    }
    let scope = TransientRootScope::enter();
    let streams: Vec<_> = streams
        .into_iter()
        .map(|s| {
            (
                scope.root_nanbox(s.response),
                scope.root_nanbox(s.reader),
                scope.root_addr(s.read),
            )
        })
        .collect();
    let mut moved = 0;
    for (response, reader, read) in streams {
        let before = read.get();
        let after = advance(&response, &reader, before);
        moved += i32::from(after != Some(read.get()));
        if let Some(after) = after {
            park(server, &response, &reader, after);
        }
    }
    moved
}

fn park(server: i64, response: &TransientRootedNanbox, reader: &TransientRootedNanbox, read: i64) {
    let entry = BodyStream {
        response: response.get(),
        reader: reader.get(),
        read,
    };
    if with_base_server_mut(server, |s| s.bun_streams.push(entry)).is_none() {
        unsafe { js_bun_http_body_cancel(reader.get()) };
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
    route::is_live(&conn).then_some((conn, seq))
}

/// Read and send until the stream or the connection has to be waited for.
/// Returns the read to resume from, or `None` once the body is finished.
fn advance(
    response: &TransientRootedNanbox,
    reader: &TransientRootedNanbox,
    mut read: i64,
) -> Option<i64> {
    loop {
        let turn = TransientRootScope::enter();
        let mut current = turn.root_addr(read);
        let Some((conn, seq)) = connection(response) else {
            // The client left, or the server closed the connection.
            unsafe { js_bun_http_body_cancel(reader.get()) };
            return None;
        };
        if current.get() == 0 {
            if !route::writable_below_watermark(&conn, seq) {
                return Some(0);
            }
            current = turn.root_addr(unsafe { js_bun_http_body_read(reader.get()) } as i64);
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
                    unsafe { js_bun_http_body_cancel(reader.get()) };
                    return None;
                }
            }
            DONE => {
                finish(response);
                return None;
            }
            _ => {
                // Only a cut connection tells the client that the body it got
                // is not whole.
                unsafe { js_bun_http_body_cancel(reader.get()) };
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
    use super::*;
    use crate::server::request::handle_to_pointer_f64;
    use crate::server::response::ServerResponse;
    use crate::server::server::{with_base_server, HttpServer};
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
        server.bun_streams.push(BodyStream {
            response: handle_to_pointer_f64(response),
            reader: undefined,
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
}
