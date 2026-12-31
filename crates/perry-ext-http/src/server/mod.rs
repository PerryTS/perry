//! Native bindings for Node.js's HTTP server modules — `node:http`,
//! `node:https`, `node:http2` (issue #577).
//!
//! Closes #487 as a side effect by exposing a faithful subset of
//! Node's stdlib so that `@hono/node-server`, Express, Koa, Polka,
//! Fastify-on-node-http, h3, etc. can all run unmodified against
//! perry-compiled programs.
//!
//! # Architecture
//!
//! - `http.createServer(handler)` registers a `HttpServer` handle
//!   carrying the user's handler closure (raw `i64`).
//! - `server.listen({ port, host? }, cb?)` binds on the agent's turnloop
//!   loop (`turnloop_serve`; HTTP/2 in `turnloop_h2`) and returns. A thread
//!   acting for an agent another thread owns posts the bind to the owner.
//! - Each decoded request creates an `IncomingMessage` + `ServerResponse`
//!   handle pair and is queued for the main-thread pump, which runs the
//!   user's handler; `res.end()` encodes the response and submits the write
//!   on the same thread.
//! - Per-request event listeners (`req.on('data', cb)` / `res.on('finish', cb)`)
//!   are stored as raw `i64` pointers on the IncomingMessage /
//!   ServerResponse handles. A GC root scanner pins them across
//!   malloc-triggered sweeps (issue #35 pattern, copied from
//!   perry-ext-fastify).
//!
//! # Modules
//!
//! - `types` — shared NaN-boxing tags, runtime extern declarations,
//!   port/host extraction helpers, body-shape helpers.
//! - `server` — `HttpServer` handle + listen + handler dispatch.
//! - `request` — `IncomingMessage` handle + Readable-stream surface.
//! - `response` — `ServerResponse` handle + Writable-stream surface.
//! - `tls` — rustls config loader + ServerConfig builder.
//! - `https_server` — `https.createServer(opts, handler)`: the same
//!   connection layer with a TLS session installed per connection.
//! - `http2_server` — `http2.createServer` / `createSecureServer`, served by
//!   `turnloop_h2` with ALPN negotiation.
//! - `upgrade` — `Server.on('upgrade', ...)` dispatch; the handshake and
//!   framing of an attached `WebSocketServer({ server })` run on the
//!   connection (`turnloop_serve::conn::on_websocket`).
//!
//! # Punted gaps
//!
//! - **Cluster module** (`node:cluster`) — out of scope per #577.
//! - **HTTP/3 / QUIC** — out of scope.
//! - **Server push (HTTP/2)** — deprioritized; modern frameworks
//!   have moved away from it.
//! - **HTTP/2 WebSocket (RFC 8441)** — separate consideration; may
//!   defer.

use std::sync::Once;

use perry_ffi::{GcRootVisitor, gc_register_mutable_root_scanner_named, iter_handles_of_mut};

mod bun_server;
pub(crate) use bun_server::call_catching;
mod client_error;
mod cluster_bind;
mod dispatch_ext;
mod handle_dispatch;
pub(crate) mod http2_server;
mod http2_session_settings;
pub(crate) mod http2_settings;
mod http2_stream_props;
mod http_date;
mod https_server;
// #10428: runtime callback for http/https/http2 exports used as values.
mod http_server;
mod native_dispatch;
mod request;
pub(crate) mod request_payload;
pub(crate) mod response;
pub(crate) mod response_cork;
pub(crate) mod response_end;
mod response_fast;
pub(crate) mod response_lean;
mod response_methods;
pub(crate) mod response_payload;
pub(crate) mod server_emitter;
mod turnloop_h2;
mod turnloop_route;
mod turnloop_serve;
mod types;
mod upgrade;

pub(crate) use http_server::object::enumerable_method;
pub use http_server::*;
pub use http2_server::*;
pub use https_server::*;
pub use request::*;
pub use response::*;

// ============================================================================
// GC root scanner
// ============================================================================

static GC_REGISTERED: Once = Once::new();

/// `IncomingMessage.prototype._read`'s `readStart(this.socket)`.
unsafe extern "C" fn incoming_read(socket: f64) {
    turnloop_serve::resume_body(socket);
}

/// Register the http-server GC root scanner exactly once. User
/// closures (request handler, per-request event listeners on
/// IncomingMessage / ServerResponse, server-level event listeners)
/// are stored as raw `i64` pointers inside the various server
/// handles. Without this scanner, a malloc-triggered GC between
/// closure registration and callback dispatch would sweep them —
/// same root cause as issue #35 for net.Socket listeners.
pub(crate) fn ensure_gc_scanner_registered() {
    gc_register_mutable_root_scanner_named("perry-ext-http-server", scan_http_server_roots);
    GC_REGISTERED.call_once(|| {
        perry_ffi::agent_post::register_retire_hook(retire_transport_edges);
        unsafe extern "C" {
            fn js_register_http_incoming_read_hook(f: unsafe extern "C" fn(f64));
        }
        unsafe { js_register_http_incoming_read_hook(incoming_read) };
        // The pump below walks the server handles every tick (keepalive
        // probe + drain). Index them so that walk costs O(servers), not
        // O(every live handle): each keep-alive connection holds a
        // `req.socket` handle, which made the per-tick walk O(connections).
        perry_ffi::index_handle_type::<HttpServer>();
        perry_ffi::index_handle_type::<Http2SecureServer>();
        // Register the extension's pump and keepalive contributor with runtime;
        // stdlib intentionally does not name either HTTP symbol (#9696). It
        // serves the calling agent's servers and sessions only, so a worker's
        // loop runs it too.
        perry_ffi::register_agent_event_pump(
            crate::server::http_server::js_node_http_server_process_pending,
            crate::server::http_server::js_node_http_server_has_active,
        );
        // Wall 10 — register the handle property/method/property-set dispatch
        // extensions so erased-receiver `req.url` / `res.end(...)` etc. route to
        // our handles even when the linked perry-stdlib was built WITHOUT
        // `external-http-server-pump` (the prebuilt `full` stdlib used by
        // out-of-tree installs and `PERRY_NO_AUTO_OPTIMIZE=1`). See
        // `dispatch_ext.rs`.
        crate::server::dispatch_ext::ensure_dispatch_extensions_registered();
        // #13802: `Object.getPrototypeOf(req|res)` for the handles above.
        unsafe extern "C" {
            fn js_register_http_server_handle_kind_probe(f: extern "C" fn(i64) -> u8);
        }
        unsafe {
            js_register_http_server_handle_kind_probe(
                crate::server::handle_dispatch::http_server_handle_kind,
            );
        }
    });
}

/// Unit-test fault: skip the server's exchange slots, so a moving collection
/// leaves a parked response word stale (the exchange test must go red).
#[inline]
fn exchange_slot_sabotage() -> bool {
    cfg!(test) && std::env::var("PERRY_TEST_CALLBACK_SABOTAGE").as_deref() == Ok("exchange_slot")
}

/// GC root scanner — walk every registered server / request /
/// response handle of this agent and mark every closure pointer they've
/// stashed. Every agent visits its own.
fn scan_http_server_roots(visitor: &mut GcRootVisitor<'_>) {
    let agent = perry_ffi::agent_post::current_agent();
    http_server::exchanges::scan(visitor);
    fn scan_listener_roots(
        listeners: &mut std::collections::HashMap<String, Vec<i64>>,
        visitor: &mut GcRootVisitor<'_>,
    ) {
        for callbacks in listeners.values_mut() {
            for cb in callbacks.iter_mut() {
                visitor.visit_i64_slot(cb);
            }
        }
    }

    fn scan_base_server_roots(server: &mut HttpServer, visitor: &mut GcRootVisitor<'_>) {
        visitor.visit_nanbox_f64_slot(&mut server.transport_listener);
        // The server's exchanges: pending and in-flight responses are
        // reachable from the server, so this walk is their only root.
        if !exchange_slot_sabotage() {
            for pending in server.pending.iter_mut() {
                visitor.visit_nanbox_f64_slot(&mut pending.request);
                visitor.visit_nanbox_f64_slot(&mut pending.response);
            }
            for parked in server.in_flight.iter_mut() {
                visitor.visit_nanbox_f64_slot(&mut parked.request);
                visitor.visit_nanbox_f64_slot(&mut parked.response);
            }
        }
        visitor.visit_nanbox_f64_slot(&mut server.response_class);
        visitor.visit_nanbox_f64_slot(&mut server.request_class);
        for error in server.pending_client_errors.iter_mut() {
            visitor.visit_nanbox_f64_slot(&mut error.socket);
        }
        for promise in server.bun_promises.iter_mut() {
            promise.scan(visitor);
        }
        for stream in server.bun_streams.iter_mut() {
            stream.scan(visitor);
        }
        visitor.visit_i64_slot(&mut server.handler);
        visitor.visit_i64_slot(&mut server.bun_error_handler);
        for listener in server.listeners.values_mut().flatten() {
            visitor.visit_i64_slot(&mut listener.callback);
            visitor.visit_i64_slot(&mut listener.raw);
        }
        // #4903 — listen callbacks queued for the deferred `'listening'`
        // emit; a GC between `listen()` and the pump tick must not sweep
        // them.
        for cb in server.deferred_listen_cbs.iter_mut() {
            visitor.visit_i64_slot(cb);
        }
        for cb in server.deferred_close_cbs.iter_mut() {
            visitor.visit_i64_slot(cb);
        }
    }

    if let Ok(mut upgrades) = http_server::TURNLOOP_UPGRADES.lock() {
        for upgrade in upgrades
            .iter_mut()
            .filter(|upgrade| upgrade.owner_agent == agent)
        {
            visitor.visit_nanbox_f64_slot(&mut upgrade.server);
            visitor.visit_nanbox_f64_slot(&mut upgrade.raw_socket_value);
        }
    }
    iter_handles_of_mut::<HttpServer, _>(|s| {
        if s.owner_agent == agent {
            scan_base_server_roots(s, visitor);
        }
    });
    iter_handles_of_mut::<Http2SecureServer, _>(|s| {
        if s.base.owner_agent == agent {
            visitor.visit_i64_slot(&mut s.handler);
            for callback in &mut s.tls_callbacks {
                visitor.visit_nanbox_f64_slot(callback);
            }
            scan_base_server_roots(&mut s.base, visitor);
        }
    });
    // A full mark reaches a retired request's edges only through a word
    // naming it (`request::ServerRequestPayloads::edges`).
    let full_mark = visitor.is_full_mark();
    perry_ffi::iter_handle_entries_of_mut::<IncomingMessage, _>(|id, im| {
        if im.owner_agent != agent
            || full_mark && !perry_ffi::handle_lifecycle::payload_edges_are_rooted(id)
        {
            return;
        }
        scan_listener_roots(&mut im.listeners, visitor);
        visitor.visit_nanbox_f64_slot(&mut im.signal_controller);
        visitor.visit_nanbox_f64_slot(&mut im.signal);
        visitor.visit_nanbox_f64_slot(&mut im.error);
        visitor.visit_nanbox_f64_slot(&mut im.socket_value);
    });
    // Transport and OutgoingMessage handles only. Standalone ServerResponse
    // objects are never registered here; GC traces their object-owned JS state.
    iter_handles_of_mut::<ServerResponse, _>(|sr| {
        if sr.owner_agent != agent {
            return;
        }
        visitor.visit_nanbox_f64_slot(&mut sr.socket_value);
        visitor.visit_nanbox_f64_slot(&mut sr.header_values);
        scan_listener_roots(&mut sr.listeners, visitor);
        // #8163: `res.once(event, cb)` stores into a SECOND table that
        // `take_event_listeners` merges into every emit. It was never scanned,
        // so a `once('close')` closure that a moving minor relocated (or, with
        // no other referent, freed) reached the emit as a
        // pre-move address — Next's `pipeToNodeResponse` registers exactly
        // that, and the production App Route fixture faulted on it under
        // forced evacuation.
        scan_listener_roots(&mut sr.once_listeners, visitor);
        visitor.visit_nanbox_f64_slot(&mut sr.standalone_socket);
        for cb in sr
            .pending_write_callbacks
            .iter_mut()
            .chain(sr.held_end.iter_mut().flatten().map(|(_, cb)| cb))
        {
            visitor.visit_i64_slot(cb);
        }
        // The ids are not reissued while the response has them, which only a
        // full mark decides.
        if let Some((turnloop_route::ResponseConnection::H2Session(session), _)) =
            sr.turnloop.filter(|_| full_mark)
        {
            for handle in [session, sr.h2_stream]
                .into_iter()
                .filter(|handle| *handle != 0)
            {
                visitor.visit_nanbox_f64_slot(&mut request::handle_to_pointer_f64(handle));
            }
        }
    });
    http2_server::parked::scan(visitor);

    // Closures parked in the HTTP/2 pending-event queue between a JS-side
    // `session.close/settings/ping(cb)` and the main-thread drain.
    http2_server::scan_h2_pending_event_roots(visitor);
}

/// Remove existing logical objects' Socket edges before a worker heap is unmapped.
/// The loop is already retired: this hook touches no JS, payload or driver.
extern "C" fn retire_transport_edges(agent: u64) {
    if agent == perry_ffi::agent_post::current_agent() {
        http_server::exchanges::clear();
    }
    http2_server::retire_events(agent);
    let undefined = f64::from_bits(perry_ffi::JsValue::UNDEFINED.bits());
    let clear_server = |server: &mut HttpServer| {
        if server.owner_agent == agent {
            server.transport_listener = undefined;
            server.pending.clear();
            server.in_flight.clear();
            server.response_class = undefined;
            server.request_class = undefined;
            server.with_client_errors(|errors| errors.clear());
            server.bun_promises.clear();
            server.bun_streams.clear();
        }
    };
    iter_handles_of_mut::<HttpServer, _>(clear_server);
    iter_handles_of_mut::<Http2SecureServer, _>(|server| {
        clear_server(&mut server.base);
    });
    iter_handles_of_mut::<IncomingMessage, _>(|request| {
        if request.owner_agent == agent {
            request.socket_value = undefined;
        }
    });
    iter_handles_of_mut::<ServerResponse, _>(|response| {
        if response.owner_agent == agent {
            response.turnloop = None;
            response.socket_value = undefined;
            response.header_values = undefined;
        }
    });
    iter_handles_of_mut::<Http2SessionHandle, _>(|session| {
        if session.owner_agent == agent {
            session.socket_value = undefined;
            session.socket_incarnation = None;
        }
    });
    if let Ok(mut upgrades) = crate::server::http_server::TURNLOOP_UPGRADES.lock() {
        upgrades.retain(|upgrade| upgrade.owner_agent != agent);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use perry_ffi::{drop_handle, get_handle, register_handle};
    use std::collections::HashMap;
    use std::sync::{Mutex, MutexGuard};

    static GC_TEST_LOCK: Mutex<()> = Mutex::new(());

    struct GcTestGuard {
        roots: perry_runtime::gc::RuntimeHandleScope,
        previous_force_evacuation: i32,
        _lock: MutexGuard<'static, ()>,
    }

    impl GcTestGuard {
        fn new() -> Self {
            Self::new_with_slots(0)
        }

        fn new_with_slots(_slot_count: u32) -> Self {
            let lock = GC_TEST_LOCK
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            // Rewriting is observable only when the collector moves the root.
            // Keep that test policy thread-local so unrelated test threads do
            // not observe a process-wide environment mutation.
            let previous_force_evacuation =
                perry_runtime::gc::js_gc_force_evacuation_test_override(1);
            perry_runtime::gc::js_gc_write_barriers_emitted(1);
            let roots = perry_runtime::gc::RuntimeHandleScope::new();
            Self {
                roots,
                previous_force_evacuation,
                _lock: lock,
            }
        }
    }

    impl Drop for GcTestGuard {
        fn drop(&mut self) {
            perry_runtime::gc::js_gc_write_barriers_emitted(0);
            perry_runtime::gc::js_gc_force_evacuation_test_override(self.previous_force_evacuation);
        }
    }

    fn young_gc_root() -> i64 {
        perry_runtime::arena::arena_alloc_gc(32, 8, perry_runtime::gc::GC_TYPE_STRING) as i64
    }

    fn young_gc_value() -> f64 {
        f64::from_bits(
            crate::server::types::POINTER_TAG
                | (young_gc_root() as u64 & crate::server::types::PTR_MASK),
        )
    }

    fn assert_rewritten(before: i64, after: i64) {
        assert_ne!(after, before);
        assert!(perry_runtime::arena::pointer_in_nursery(after as usize));
    }

    fn assert_nanbox_rewritten(before: f64, after: f64) {
        assert_ne!(after.to_bits(), before.to_bits());
        let ptr = after.to_bits() & crate::server::types::PTR_MASK;
        assert!(perry_runtime::arena::pointer_in_nursery(ptr as usize));
    }

    fn listener_map(event: &str, cb: i64) -> HashMap<String, Vec<i64>> {
        HashMap::from([(event.to_string(), vec![cb])])
    }

    fn http_server(handler: i64, event: &str, listener: i64) -> HttpServer {
        let mut s = HttpServer::with_handler(handler);
        s.add_listener(event, listener, false, false);
        s
    }

    /// #11433 — a server belongs to the agent that created it, and no other
    /// agent's pump may treat it as its own. Every agent runs this extension's
    /// pump, so this is what keeps a Worker from dispatching the primary
    /// agent's requests on the Worker's thread.
    #[test]
    fn a_server_belongs_to_the_agent_that_created_it() {
        let here = HttpServer::with_handler(0);
        assert!(here.owned_here());
        let worker_owner = std::thread::spawn(|| {
            perry_runtime::agent::enter_worker_agent();
            let s = HttpServer::with_handler(0);
            assert!(s.owned_here(), "the creating Worker owns its server");
            s.owner_agent
        })
        .join()
        .unwrap();
        let mut foreign = HttpServer::with_handler(0);
        foreign.owner_agent = worker_owner;
        assert!(
            !foreign.owned_here(),
            "the primary agent must not drain a Worker's server"
        );
    }

    /// Issue #2210 — `HttpServer::with_handler` seeds Node's
    /// documented timeout defaults so a fresh server reads back the
    /// same numbers Node returns when no options are passed.
    #[test]
    fn http_server_seeds_node_timeout_defaults() {
        let s = HttpServer::with_handler(0);
        assert_eq!(s.headers_timeout, 60_000.0);
        assert_eq!(s.keep_alive_timeout, 5_000.0);
        assert_eq!(s.keep_alive_timeout_buffer, 1_000.0);
        assert_eq!(s.request_timeout, 300_000.0);
        assert_eq!(s.idle_timeout, 0.0);
        assert_eq!(
            s.max_headers_count.to_bits(),
            crate::server::types::TAG_NULL
        );
        assert_eq!(s.max_requests_per_socket, 0.0);
        assert!(s.no_delay);
        assert!(!s.keep_alive);
        assert_eq!(s.keep_alive_initial_delay, 0.0);
    }

    /// Issue #2210 — the FFI getter/setter pair round-trips a value
    /// through the per-handle storage. Sanity-pins the macro-expanded
    /// `js_node_http_server_*` exports against future refactors.
    #[test]
    fn http_server_timeout_setter_round_trips() {
        let handle = register_handle(HttpServer::with_handler(0));
        // Sanity: defaults visible through the FFI getter.
        assert_eq!(
            crate::server::http_server::js_node_http_server_headers_timeout(handle),
            60_000.0
        );
        assert_eq!(
            crate::server::http_server::js_node_http_server_keep_alive_timeout_buffer(handle),
            1_000.0
        );
        // Set then read back.
        crate::server::http_server::js_node_http_server_set_headers_timeout(handle, 0.0);
        crate::server::http_server::js_node_http_server_set_keep_alive_timeout_buffer(
            handle, 250.0,
        );
        crate::server::http_server::js_node_http_server_set_idle_timeout(handle, 45_000.0);
        crate::server::http_server::js_node_http_server_set_max_requests_per_socket(handle, 100.0);
        assert_eq!(
            crate::server::http_server::js_node_http_server_headers_timeout(handle),
            0.0
        );
        assert_eq!(
            crate::server::http_server::js_node_http_server_keep_alive_timeout_buffer(handle),
            250.0
        );
        assert_eq!(
            crate::server::http_server::js_node_http_server_idle_timeout(handle),
            45_000.0
        );
        assert_eq!(
            crate::server::http_server::js_node_http_server_max_requests_per_socket(handle),
            100.0,
        );
        // `setTimeout(ms, cb)` updates the idle timeout and registers
        // the cb as a `'timeout'` listener — returns the handle for chaining.
        let chained = crate::server::http_server::js_node_http_server_set_timeout_method(
            handle, 9_999.0, 0xCAFE,
        );
        assert_eq!(chained, handle);
        assert_eq!(
            crate::server::http_server::js_node_http_server_idle_timeout(handle),
            9_999.0
        );
        let listener_count = get_handle::<HttpServer>(handle)
            .and_then(|s| s.listeners.get("timeout").map(|v| v.len()))
            .unwrap_or(0);
        assert_eq!(listener_count, 1);
        drop_handle(handle);
    }

    #[test]
    fn server_once_listeners_are_drained_after_one_emit() {
        let mut server = HttpServer::with_handler(0);
        server.add_listener("request", 11, false, false);
        server.add_listener("request", 22, true, true);
        assert_eq!(
            crate::server::http_server::take_server_event_listeners(&mut server, "request"),
            vec![22, 11]
        );
        assert_eq!(
            crate::server::http_server::take_server_event_listeners(&mut server, "request"),
            vec![11]
        );
    }

    #[test]
    fn each_registration_of_a_callback_knows_whether_it_is_one_shot() {
        let mut server = HttpServer::with_handler(0);
        let take = |server: &mut HttpServer| {
            crate::server::http_server::take_server_event_listeners(server, "x")
        };
        server.add_listener("x", 1, true, false);
        server.add_listener("x", 2, false, false);
        server.add_listener("x", 1, false, false);
        assert_eq!(take(&mut server), [1, 2, 1]);
        assert_eq!(take(&mut server), [2, 1]);
        server.add_listener("x", 1, true, false);
        assert!(server.remove_listener("x", 1).is_some());
        take(&mut server);
        assert_eq!(server.callbacks("x"), [2, 1], "`off` left the one-shot one");
    }

    #[test]
    fn http_server_options_store_keep_alive_timeout_buffer() {
        crate::test_runtime::initialize();
        let _guard = GcTestGuard::new_with_slots(1);
        let options_json = perry_ffi::alloc_string(
            r#"{"headersTimeout":111,"keepAliveTimeout":222,"keepAliveTimeoutBuffer":321,"requestTimeout":444}"#,
        );
        let options_ptr = options_json.as_raw() as *const perry_runtime::StringHeader;
        let options = unsafe { perry_runtime::json::js_json_parse(options_ptr) };
        let options = _guard.roots.root_nanbox_f64(f64::from_bits(options.bits()));

        let mut server = HttpServer::with_handler(0);
        crate::server::http_server::apply_server_options(&mut server, options.get_nanbox_f64());

        assert_eq!(server.headers_timeout, 111.0);
        assert_eq!(server.keep_alive_timeout, 222.0);
        assert_eq!(server.keep_alive_timeout_buffer, 321.0);
        assert_eq!(server.request_timeout, 444.0);
    }

    #[test]
    fn https_callbacks_survive_collection_on_the_receiver() {
        use perry_ffi::{JsThis, RawClosureHeader, closure_capture_f64, set_closure_capture_f64};
        use perry_runtime::node_stream::{
            js_node_stream_method_listener_count, js_node_stream_method_listeners,
            js_node_stream_method_on,
        };
        extern "C" fn listener(closure: *const RawClosureHeader, _: JsThis) -> f64 {
            unsafe { closure_capture_f64(closure, 0) }
        }
        fn event_name(name: &str) -> f64 {
            let key = perry_ffi::alloc_string(name);
            f64::from_bits(perry_ffi::JsValue::from_string_ptr(key.as_raw()).bits())
        }
        perry_ffi::initialize_runtime_fixture();
        unsafe { native_dispatch::js_ext_http_nm_install() };
        let guard = GcTestGuard::new();
        let undefined = f64::from_bits(perry_ffi::JsValue::UNDEFINED.bits());
        let owner = guard
            .roots
            .root_nanbox_f64(js_node_https_create_server(undefined, undefined));
        let server = || owner.get_nanbox_f64();
        assert!(http_server::object::state(http_server::object_handle(server())).is_some());
        assert!(perry_ext_net::native_transport::server_link(server()).is_ok());
        let keys = ["request", "connection", "listening", "ALPNCallback"];
        let before = keys.map(|name| {
            let scope = perry_ffi::TransientRootScope::enter();
            let callback = scope
                .root_addr(
                    perry_ffi::alloc_closure(perry_ffi::js_function_info!(listener, 0), 1) as i64,
                );
            let value = young_gc_value();
            unsafe { set_closure_capture_f64(callback.get() as *mut _, 0, value) };
            if name == "ALPNCallback" {
                unsafe {
                    perry_ffi::runtime_set(
                        server(),
                        b"ALPNCallback",
                        http_server::object::value(callback.get()),
                    )
                };
            } else {
                // This fixture has no compiled module prologue. Exercise the
                // EventEmitter builtins directly on the public server.
                let event = scope.root_nanbox(event_name(name));
                let handle = || http_server::object_handle(server());
                let count = js_node_stream_method_listener_count(handle(), event.get());
                js_node_stream_method_on(
                    handle(),
                    event.get(),
                    http_server::object::value(callback.get()),
                );
                assert_eq!(
                    js_node_stream_method_listener_count(handle(), event.get()),
                    count + 1.0,
                    "{name}"
                );
            }
            value
        });
        let _ = perry_runtime::gc::gc_collect_minor();
        for (name, original) in keys.into_iter().zip(before) {
            let callback = if name == "ALPNCallback" {
                unsafe { perry_ffi::runtime_get(server(), b"ALPNCallback") }
            } else {
                let event = event_name(name);
                let array =
                    js_node_stream_method_listeners(http_server::object_handle(server()), event)
                        as *const perry_ffi::ArrayHeader;
                let count = unsafe { perry_ffi::js_array_length(array) };
                assert!(count > 0, "{name}");
                f64::from_bits(unsafe { perry_ffi::js_array_get(array, count - 1) }.bits())
            };
            let current =
                unsafe { closure_capture_f64(http_server::object_handle(callback) as *const _, 0) };
            assert_nanbox_rewritten(original, current);
        }
    }

    #[test]
    fn gc_mutable_scanner_rewrites_server_wrapper_and_request_response_roots() {
        let _guard = GcTestGuard::new();
        perry_ffi::gc_register_mutable_root_scanner_named("perry-ext-http", scan_http_server_roots);

        let http_handler = young_gc_root();
        let http_listener = young_gc_root();
        let http_once_listener = young_gc_root();
        let http_listen_callback = young_gc_root();
        let http_close_callback = young_gc_root();
        let mut http = http_server(http_handler, "request", http_listener);
        http.add_listener("connection", http_once_listener, true, false);
        let http_raw_listener = young_gc_root();
        http.listeners.get_mut("connection").unwrap()[0].raw = http_raw_listener;
        http_server::register_listen_callback(&mut http, http_listen_callback);
        http_server::deferred_events::register_close_callback(&mut http, http_close_callback);
        let http_handle = register_handle(http);

        let h2_handler = young_gc_root();
        let h2_base_handler = young_gc_root();
        let h2_listener = young_gc_root();
        let h2_tls_callbacks = [young_gc_value(), young_gc_value()];
        let h2_handle = register_handle(Http2SecureServer {
            handler: h2_handler,
            tls_config: None,
            tls_callbacks: h2_tls_callbacks,
            plaintext: false,
            base: http_server(h2_base_handler, "close", h2_listener),
            settings: crate::server::http2_session_settings::Http2SettingsState::default(),
            allow_http1: false,
            budget: Default::default(),
        });

        let incoming_listener = young_gc_root();
        let mut incoming = IncomingMessage::new(
            "GET".to_string(),
            "/".to_string(),
            HashMap::new(),
            Vec::new(),
            Vec::new(),
            "127.0.0.1".to_string(),
            1234,
        );
        incoming.listeners = listener_map("data", incoming_listener);
        let incoming_signal_controller = young_gc_value();
        let incoming_signal = young_gc_value();
        incoming.signal_controller = incoming_signal_controller;
        incoming.signal = incoming_signal;
        let incoming_error = young_gc_value();
        incoming.error = incoming_error;
        let incoming_handle = register_handle(incoming);

        let response_listener = young_gc_root();
        let response_once_listener = young_gc_root();
        let response_write_cb = young_gc_root();
        let mut response = ServerResponse::new();
        response.listeners = listener_map("finish", response_listener);
        // #8163: the `once` table is a distinct holder — it must be rewritten
        // too, or `res.once('close', cb)` hands a pre-move closure to the emit.
        response.once_listeners = listener_map("close", response_once_listener);
        response.pending_write_callbacks = vec![response_write_cb];
        let response_end_cb = young_gc_root();
        response.held_end = Some(vec![(response::EndOf::Response, response_end_cb)]);
        let response_handle = register_handle(response);

        let stream_handle = super::http2_server::register_turnloop_stream_handle(0, 0, 0);
        super::http2_server::server_stream::attach_exchange(stream_handle, 0, 0, false);
        let stream_error = young_gc_value();
        super::http2_server::server_stream::set_error(stream_handle, Some(stream_error));

        let _ = perry_runtime::gc::gc_collect_minor();

        {
            let stored = super::http2_server::server_stream::errored(stream_handle);
            assert_nanbox_rewritten(stream_error, stored);

            let http = get_handle::<HttpServer>(http_handle).expect("http server");
            assert_rewritten(http_handler, http.handler);
            assert_rewritten(http_listener, http.callbacks("request")[0]);
            assert_rewritten(http_once_listener, http.callbacks("connection")[0]);
            assert_rewritten(http_raw_listener, http.listeners["connection"][0].raw);
            assert_rewritten(http_listen_callback, http.deferred_listen_cbs[0]);
            assert_rewritten(http_close_callback, http.deferred_close_cbs[0]);

            let h2 = get_handle::<Http2SecureServer>(h2_handle).expect("http2 server");
            assert_rewritten(h2_handler, h2.handler);
            assert_rewritten(h2_base_handler, h2.base.handler);
            assert_rewritten(h2_listener, h2.base.callbacks("close")[0]);
            for (before, after) in h2_tls_callbacks.into_iter().zip(h2.tls_callbacks) {
                assert_nanbox_rewritten(before, after);
            }

            let incoming = get_handle::<IncomingMessage>(incoming_handle).expect("incoming");
            assert_rewritten(incoming_listener, incoming.listeners["data"][0]);
            assert_nanbox_rewritten(incoming_signal_controller, incoming.signal_controller);
            assert_nanbox_rewritten(incoming_signal, incoming.signal);
            assert_nanbox_rewritten(incoming_error, incoming.error);

            let response = get_handle::<ServerResponse>(response_handle).expect("response");
            assert_rewritten(response_listener, response.listeners["finish"][0]);
            assert_rewritten(response_once_listener, response.once_listeners["close"][0]);
            assert_rewritten(response_write_cb, response.pending_write_callbacks[0]);
            assert_rewritten(
                response_end_cb,
                response.held_end.as_ref().expect("held end")[0].1,
            );
        }

        drop_handle(http_handle);
        drop_handle(h2_handle);
        drop_handle(incoming_handle);
        drop_handle(response_handle);
        drop_handle(stream_handle);
    }

    /// CodeRabbit (flagged on #5663) — `requestTimeout` was stored as a
    /// raw `f64` and later cast straight to `u64` to build the in-flight
    /// deadline.
    /// A non-finite or oversized value produced a garbage deadline:
    /// `Infinity as u64` saturates to `u64::MAX` (never times out),
    /// oversized finite values likewise. Sanitizing at the setter keeps
    /// the stored value in Node's `validateInteger(0, MAX_SAFE_INTEGER)`
    /// domain so the downstream cast is always sound — matching the
    /// behavior probed against Node v22 (`createServer({ requestTimeout })`
    /// rejects non-finite/negative/oversized with `ERR_OUT_OF_RANGE`;
    /// lacking a throw path here we coerce to the nearest in-range value).
    #[test]
    fn request_timeout_is_sanitized_to_a_u64_safe_ms_count() {
        use crate::server::http_server::sanitize_request_timeout;

        // Non-finite falls back to Node's 300s default rather than
        // saturating the cast.
        assert_eq!(sanitize_request_timeout(f64::INFINITY), 300_000.0);
        assert_eq!(sanitize_request_timeout(f64::NEG_INFINITY), 300_000.0);
        assert_eq!(sanitize_request_timeout(f64::NAN), 300_000.0);
        // Negative clamps to 0 (Node's "disabled" sentinel).
        assert_eq!(sanitize_request_timeout(-1.0), 0.0);
        // Oversized clamps to MAX_SAFE_INTEGER (Node's `kMaxRequestTimeout`).
        assert_eq!(sanitize_request_timeout(1e300), 9_007_199_254_740_991.0);
        assert_eq!(
            sanitize_request_timeout(9_007_199_254_740_992.0),
            9_007_199_254_740_991.0
        );
        // Valid inputs pass through untouched (fractional truncated to ms).
        assert_eq!(sanitize_request_timeout(0.0), 0.0);
        assert_eq!(sanitize_request_timeout(5_000.0), 5_000.0);
        assert_eq!(sanitize_request_timeout(300_000.0), 300_000.0);
        assert_eq!(sanitize_request_timeout(1.9), 1.0);

        // The whole point: every sanitized value is a finite, non-negative
        // ms count whose `as u64` cast yields a real `Duration` — never the
        // `u64::MAX` overflow the raw `Infinity` would have produced.
        for raw in [f64::INFINITY, f64::NAN, -1.0, 1e300, 5_000.0] {
            let ms = sanitize_request_timeout(raw);
            assert!(ms.is_finite() && (0.0..=9_007_199_254_740_991.0).contains(&ms));
            assert!(
                ms as u64 != u64::MAX,
                "raw {raw} must not saturate the cast"
            );
        }
    }

    /// Both setter paths — the `server.requestTimeout = x` property
    /// (FFI) and the `createServer({ requestTimeout })` option — store a
    /// sanitized value. Pre-fix, both stored the raw `f64` verbatim.
    #[test]
    fn request_timeout_setter_paths_store_sanitized_values() {
        crate::test_runtime::initialize();
        // Property-setter path: `Infinity` previously stored verbatim.
        let handle = register_handle(HttpServer::with_handler(0));
        let ret = crate::server::http_server::js_node_http_server_set_request_timeout(
            handle,
            f64::INFINITY,
        );
        // The setter returns the assigned value (JS `a = b` evaluates to `b`)…
        assert!(ret.is_infinite());
        // …but the *stored* field is sanitized to the safe default.
        assert_eq!(
            crate::server::http_server::js_node_http_server_request_timeout(handle),
            300_000.0
        );
        crate::server::http_server::js_node_http_server_set_request_timeout(handle, 7_500.0);
        assert_eq!(
            crate::server::http_server::js_node_http_server_request_timeout(handle),
            7_500.0
        );
        drop_handle(handle);

        // Option path through `apply_server_options`.
        let _guard = GcTestGuard::new_with_slots(1);
        let options_json =
            perry_ffi::alloc_string(r#"{"requestTimeout":1e300,"headersTimeout":222}"#);
        let options_ptr = options_json.as_raw() as *const perry_runtime::StringHeader;
        let options = unsafe { perry_runtime::json::js_json_parse(options_ptr) };
        let options = _guard.roots.root_nanbox_f64(f64::from_bits(options.bits()));

        let mut server = HttpServer::with_handler(0);
        crate::server::http_server::apply_server_options(&mut server, options.get_nanbox_f64());
        // Oversized `requestTimeout` clamped; unrelated knob untouched.
        assert_eq!(server.request_timeout, 9_007_199_254_740_991.0);
        assert_eq!(server.headers_timeout, 222.0);
    }

    #[test]
    fn public_server_owns_decoded_exchange_across_collection() {
        crate::test_runtime::initialize();
        unsafe { native_dispatch::js_ext_http_nm_install() };
        let guard = GcTestGuard::new();
        let undefined = f64::from_bits(perry_ffi::JsValue::UNDEFINED.bits());
        let owner =
            guard
                .roots
                .root_nanbox_f64(http_server::js_node_http_create_server_with_options(
                    undefined, undefined,
                ));
        let handle = || http_server::object_handle(owner.get_nanbox_f64());
        assert!(http_server::object::state(handle()).is_some());
        assert!(perry_ext_net::native_transport::server_link(owner.get_nanbox_f64()).is_ok());
        assert!(get_handle::<HttpServer>(handle()).is_none());
        let req = young_gc_value();
        let res = young_gc_value();
        http_server::queue_server_pending(http_server::HttpPendingRequest {
            exchange_slot: None,
            server_handle: handle(),
            request: req,
            response: res,
            route: None,
            h2_stream_handle: 0,
            h2_stream_headers: Vec::new(),
            hostless: false,
            expect: crate::server::http_server::Expect::Nothing,
        });
        let _ = perry_runtime::gc::gc_collect_minor();
        let exchange = http_server::take_server_pending(handle()).expect("decoded exchange");
        assert_eq!(exchange.server_handle, handle());
        assert_nanbox_rewritten(req, exchange.request);
        assert_nanbox_rewritten(res, exchange.response);
        http_server::exchanges::finish(owner.get_nanbox_f64());
    }

    /// A root that names this agent's nursery is rewritten only in this agent's
    /// record: another agent's belongs to the thread that runs it.
    #[test]
    fn gc_mutable_scanner_leaves_another_agents_records_alone() {
        let _guard = GcTestGuard::new();
        perry_ffi::gc_register_mutable_root_scanner_named("perry-ext-http", scan_http_server_roots);
        let here = perry_ffi::agent_post::current_agent();
        let records = [here, here + 1_000_000].map(|owner| {
            let root = young_gc_root();
            let mut http = HttpServer::with_handler(root);
            http.owner_agent = owner;
            let mut base = HttpServer::with_handler(root);
            base.owner_agent = owner;
            let http2 = Http2SecureServer {
                handler: root,
                tls_config: None,
                tls_callbacks: [f64::from_bits(types::TAG_UNDEFINED); 2],
                plaintext: true,
                base,
                settings: http2_session_settings::Http2SettingsState::default(),
                allow_http1: false,
                budget: Default::default(),
            };
            let mut incoming = IncomingMessage::new(
                "GET".to_string(),
                "/".to_string(),
                HashMap::new(),
                Vec::new(),
                Vec::new(),
                "127.0.0.1".to_string(),
                1234,
            );
            incoming.owner_agent = owner;
            incoming.listeners = listener_map("data", root);
            let mut response = ServerResponse::new();
            response.owner_agent = owner;
            response.listeners = listener_map("finish", root);
            let mut session = http2_server::test_client_session(0);
            session.owner_agent = owner;
            session.close_callbacks.push(root);
            let stream = http2_server::register_turnloop_stream_handle(0, 0, 0);
            let record = perry_ffi::get_handle_mut::<http2_server::Http2StreamHandle>(stream);
            let record = record.expect("stream");
            record.owner_agent = owner;
            record.listeners = listener_map("data", root);
            http2_server::H2_PENDING_EVENTS.lock().unwrap().push((
                owner,
                http2_server::Http2PendingEvent::SessionPingCallback {
                    session_handle: 0,
                    callback: root,
                    payload: Vec::new(),
                    duration: 0.0,
                },
            ));
            let handles = [
                register_handle(http),
                register_handle(http2),
                register_handle(incoming),
                register_handle(response),
                register_handle(session),
                stream,
            ];
            (owner, root, handles)
        });

        let _ = perry_runtime::gc::gc_collect_minor();

        for (owner, root, handles) in records {
            let [http, http2, incoming, response, session, stream] = handles;
            let mut queue = http2_server::H2_PENDING_EVENTS.lock().unwrap();
            let queued = queue.extract_if(.., |(agent, event)| {
                *agent == owner
                    && matches!(
                        event,
                        http2_server::Http2PendingEvent::SessionPingCallback {
                            session_handle: 0,
                            ..
                        }
                    )
            });
            let queued: Vec<i64> = queued
                .filter_map(|(_, event)| match event {
                    http2_server::Http2PendingEvent::SessionPingCallback { callback, .. } => {
                        Some(callback)
                    }
                    _ => None,
                })
                .collect();
            drop(queue);
            let session_record = get_handle::<Http2SessionHandle>(session).unwrap();
            let stream_record = get_handle::<http2_server::Http2StreamHandle>(stream).unwrap();
            for now in [
                get_handle::<HttpServer>(http).unwrap().handler,
                get_handle::<Http2SecureServer>(http2).unwrap().handler,
                get_handle::<IncomingMessage>(incoming).unwrap().listeners["data"][0],
                get_handle::<ServerResponse>(response).unwrap().listeners["finish"][0],
                session_record.close_callbacks[0],
                stream_record.listeners["data"][0],
                queued[0],
            ] {
                assert_eq!(now != root, owner == here);
            }
            for handle in handles {
                drop_handle(handle);
            }
        }
    }

    /// NXPB2-P2: a pending or parked exchange's response word lives on its
    /// server, and the server walk is its only root: a moving minor rewrites
    /// it. Under PERRY_TEST_CALLBACK_SABOTAGE=exchange_slot the walk skips the
    /// slots and this test must fail.
    #[test]
    fn gc_mutable_scanner_rewrites_the_servers_exchange_responses() {
        let _guard = GcTestGuard::new();
        perry_ffi::gc_register_mutable_root_scanner_named("perry-ext-http", scan_http_server_roots);
        let pending_response = young_gc_value();
        let parked_response = young_gc_value();
        let mut http = HttpServer::with_handler(0);
        http.pending.push_back(http_server::HttpPendingRequest {
            exchange_slot: None,
            server_handle: 0,
            request: f64::from_bits(crate::server::types::TAG_UNDEFINED),
            response: pending_response,
            route: None,
            h2_stream_handle: 0,
            h2_stream_headers: Vec::new(),
            hostless: false,
            expect: crate::server::http_server::Expect::Nothing,
        });
        http.in_flight
            .push(http_server::InFlightRequest::parked_for_test(
                parked_response,
            ));
        let handle = register_handle(http);

        let _ = perry_runtime::gc::gc_collect_minor();

        {
            let http = get_handle::<HttpServer>(handle).expect("http server");
            assert_nanbox_rewritten(pending_response, http.pending[0].response);
            assert_nanbox_rewritten(parked_response, http.in_flight[0].response);
        }
        drop_handle(handle);
    }

    #[test]
    fn gc_mutable_scanner_rewrites_a_streamed_body() {
        let _guard = GcTestGuard::new();
        perry_ffi::gc_register_mutable_root_scanner_named("perry-ext-http", scan_http_server_roots);
        let [response, reader, controller, read] = std::array::from_fn(|_| young_gc_value());
        let address = |value: f64| (value.to_bits() & crate::server::types::PTR_MASK) as i64;
        let mut http = HttpServer::with_handler(0);
        http.bun_streams.push_back(bun_server::BodyStream {
            response,
            reader,
            controller,
            read: address(read),
        });
        let handle = register_handle(http);

        let _ = perry_runtime::gc::gc_collect_minor();

        {
            let http = get_handle::<HttpServer>(handle).expect("http server");
            let stream = &http.bun_streams[0];
            assert_nanbox_rewritten(response, stream.response);
            assert_nanbox_rewritten(reader, stream.reader);
            assert_nanbox_rewritten(controller, stream.controller);
            assert_ne!(stream.read, address(read), "the read's address moved");
        }
        drop_handle(handle);
    }

    #[test]
    fn gc_mutable_scanner_rewrites_the_response_class_and_queued_client_errors() {
        let _guard = GcTestGuard::new();
        perry_ffi::gc_register_mutable_root_scanner_named("perry-ext-http", scan_http_server_roots);
        let class = young_gc_value();
        let socket = young_gc_value();
        let mut http = HttpServer::with_handler(0);
        http.response_class = class;
        http.pending_client_errors
            .push_back(client_error::ClientError {
                exchange_slot: None,
                socket,
                code: "HPE_INVALID_METHOD".into(),
                kind: client_error::ClientErrorKind::Timeout,
                read_ended: false,
                head_sent: false,
            });
        let handle = register_handle(http);

        let _ = perry_runtime::gc::gc_collect_minor();

        {
            let http = get_handle::<HttpServer>(handle).expect("http server");
            assert_nanbox_rewritten(class, http.response_class);
            assert_nanbox_rewritten(socket, http.pending_client_errors[0].socket);
        }
        drop_handle(handle);
    }
}
