//! The listen decision for `http2.createServer` / `http2.createSecureServer`,
//! and the option surface the transport reads out of the JS handle.
//!
//! Split out of `http2_server.rs` so that file stays under the repository's
//! 2000-line-per-file lint cap.

use perry_ffi::{get_handle, get_handle_mut};

use perry_ext_net::listen_args::ListenTarget;

use super::{Http2SecureServer, Http2SettingsState};

/// Node's `maxSessionMemory`, in MB. The receive window is not reopened past
/// this much buffered, undispatched body — see `turnloop_h2::stream`'s
/// flow-control policy.
const DEFAULT_MAX_SESSION_MEMORY_MB: usize = 10;

/// Where an HTTP/2 server listens.
#[derive(Clone)]
pub(super) struct H2Target {
    path: Option<String>,
    host: Option<String>,
    port: u16,
    backlog: u32,
    reuse_port: bool,
}

impl H2Target {
    pub(super) fn new(target: ListenTarget) -> Self {
        H2Target {
            backlog: perry_ext_net::listen_args::backlog(target.backlog),
            reuse_port: target.flags & 2 != 0,
            path: target.path,
            host: target.host,
            port: target.port,
        }
    }

    /// What a failed listen reports as its `address`.
    pub(super) fn address(&self) -> &str {
        let given = self.path.as_deref().or(self.host.as_deref());
        given.unwrap_or("::")
    }

    /// And as its `port`: Node's -1 for a path.
    pub(super) fn error_port(&self) -> i32 {
        self.path.as_ref().map_or(i32::from(self.port), |_| -1)
    }
}

/// What [`try_listen_on_turnloop`] did.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum H2Listen {
    /// Bound and accepting; the server is listening.
    Bound,
    /// The bind failed; the error is queued as the server's `'error'`. Node
    /// never emits `'listening'` or runs the `listen(cb)` callback for this.
    Failed,
    /// This thread has no loop: the caller posts the listen to the owner.
    NoLoop,
    /// A `createSecureServer` with no usable TLS material: nothing to install.
    NoTls,
}

impl H2Listen {
    pub(super) fn is_bound(&self) -> bool {
        matches!(self, H2Listen::Bound)
    }
}

/// Bind and accept HTTP/2 on the agent's turnloop loop, when this thread has
/// one.
///
/// A cluster worker binds with turnloop's `ReusePort::Share`
/// (`SO_REUSEPORT`). `http2.createServer` has no
/// SCHED_RR descriptor path (only `http.createServer` does).
pub(super) fn try_listen_on_turnloop(server_handle: i64, target: &H2Target) -> H2Listen {
    if !crate::server::turnloop_h2::enabled() {
        return H2Listen::NoLoop;
    }
    let reuse_port = target.reuse_port || crate::server::cluster_bind::is_cluster_worker();
    // `noDelay` is read here, under the same handle borrow as the TLS config
    // and the settings, because the turnloop listener applies it once at bind
    // time rather than per accepted socket, honouring `server.noDelay()`,
    // which Node defaults to true.
    let (tls, plaintext, settings, allow_http1, no_delay) = {
        let Some(server) = get_handle::<Http2SecureServer>(server_handle) else {
            return H2Listen::Failed;
        };
        (
            server.tls_config.clone(),
            server.plaintext,
            server.settings.clone(),
            server.allow_http1,
            server.base.no_delay,
        )
    };
    if !plaintext && tls.is_none() {
        // `js_node_http2_create_secure_server` already reported why.
        return H2Listen::NoTls;
    }
    let tls = if plaintext { None } else { tls };
    match crate::server::turnloop_h2::listen(
        server_handle,
        target.path.as_deref(),
        target.host.as_deref(),
        target.port,
        target.backlog,
        tls,
        allow_http1,
        settings,
        DEFAULT_MAX_SESSION_MEMORY_MB * 1024 * 1024,
        reuse_port,
        no_delay,
    ) {
        Ok((bound_port, bound_host)) => {
            if target.path.is_none() {
                crate::server::cluster_bind::notify_listening(target.address(), bound_port);
            }
            let Some(server) = get_handle_mut::<Http2SecureServer>(server_handle) else {
                return H2Listen::Failed;
            };
            server.base.bound_port = bound_port;
            server.base.bound_host = bound_host;
            server.base.on_path = target.path.is_some();
            server.base.set_listening(true);
            H2Listen::Bound
        }
        Err(err) if err.no_loop => H2Listen::NoLoop,
        Err(err) => {
            // Node emits `'error'` on the server, asynchronously, and never
            // `'listening'` — the same queue `http.Server.listen` uses.
            crate::server::server::queue_listen_error_parts(
                server_handle,
                target.address(),
                target.error_port(),
                &err.code,
                err.errno,
                &err.syscall,
            );
            H2Listen::Failed
        }
    }
}

/// `options.settings` and `options.allowHTTP1` on `createServer` /
/// `createSecureServer`, read once at construction because the options object
/// is not kept until `listen()`.
///
/// `settings` merges over the RFC 9113 defaults the same way
/// `session.settings()` merges.
pub(super) fn server_options(opts: f64) -> (Http2SettingsState, bool) {
    let mut settings = Http2SettingsState::default();
    // Node's own server default for MAX_CONCURRENT_STREAMS is 100; the
    // unlimited `u32::MAX` in `Http2SettingsState::default` is the *protocol*
    // default, which is not what a server advertises.
    settings.max_concurrent_streams = 100;
    let mut allow_http1 = false;
    let value = perry_ffi::JsValue::from_bits(opts.to_bits());
    if value.is_pointer() {
        if let Some(json) = perry_ffi::json_stringify(value) {
            if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&json) {
                if let Some(inner) = parsed.get("settings") {
                    settings.apply_json(inner);
                }
                allow_http1 = parsed
                    .get("allowHTTP1")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
            }
        }
    }
    (settings, allow_http1)
}
