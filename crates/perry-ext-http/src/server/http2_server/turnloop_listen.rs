//! The listen decision for `http2.createServer` / `http2.createSecureServer`,
//! and the option surface the transport reads out of the JS handle.
//!
//! Split out of `http2_server.rs` so that file stays under the repository's
//! 2000-line-per-file lint cap.

use perry_ffi::{get_handle, get_handle_mut};

use perry_ext_net::listen_args::ListenTarget;
use perry_ffi::turnloop_net::BindOptions;

use crate::server::turnloop_h2::budget::{
    InvalidFrames, PeerBudget, ResetBudget, SessionMemory, SettingsEntries,
};

use super::{Http2SecureServer, Http2SettingsState};

/// Where an HTTP/2 server listens.
#[derive(Clone)]
pub(crate) struct H2Target {
    pub(crate) path: Option<String>,
    pub(crate) host: Option<String>,
    pub(crate) port: u16,
    pub(crate) backlog: u32,
    options: BindOptions,
}

impl H2Target {
    pub(super) fn new(target: ListenTarget) -> Self {
        H2Target {
            backlog: perry_ext_net::listen_args::backlog(target.backlog),
            options: BindOptions::from_node_flags(target.flags),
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
    let mut options = target.options;
    options.reuse_port |= crate::server::cluster_bind::is_cluster_worker();
    // `noDelay` is read here, under the same handle borrow as the TLS config,
    // because the turnloop listener applies it once at bind
    // time rather than per accepted socket, honouring `server.noDelay()`,
    // which Node defaults to true.
    let (tls, plaintext, no_delay) = {
        let Some(server) = get_handle::<Http2SecureServer>(server_handle) else {
            return H2Listen::Failed;
        };
        (
            server.tls_config.clone(),
            server.plaintext,
            server.base.no_delay,
        )
    };
    if !plaintext && tls.is_none() {
        // `js_node_http2_create_secure_server` already reported why.
        return H2Listen::NoTls;
    }
    let tls = if plaintext { None } else { tls };
    match crate::server::turnloop_h2::listen(server_handle, target, options, tls, no_delay) {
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
            crate::server::http_server::queue_listen_error_parts(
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

pub(super) fn closes(server_handle: i64) -> Option<u32> {
    get_handle::<Http2SecureServer>(server_handle).map(|server| server.base.closes)
}

/// The bind of a `listen()` that another thread posted. A `close()` since then,
/// as an abort does, revokes it: `closes` is the count when it was posted.
pub(super) fn listen_posted(server_handle: i64, target: &H2Target, closes: Option<u32>) {
    let bound = self::closes(server_handle) == closes
        && crate::server::turnloop_h2::enabled()
        && try_listen_on_turnloop(server_handle, target).is_bound();
    if let Some(server) = get_handle_mut::<Http2SecureServer>(server_handle) {
        if bound {
            crate::server::http_server::queue_deferred_listening_emit(&mut server.base);
        } else {
            crate::server::http_server::keep_listen_callbacks(&mut server.base);
        }
    }
}

/// `options.settings`, `options.allowHTTP1`, `options.origins` and the limits of one peer on
/// `createServer` / `createSecureServer`, read once at construction because the
/// options object is not kept until `listen()`.
///
/// `settings` merges over the RFC 9113 defaults the same way
/// `session.settings()` merges.
pub(super) fn server_options(opts: f64) -> (Http2SettingsState, f64, bool, PeerBudget, Vec<u8>) {
    let scope = perry_ffi::TransientRootScope::enter();
    let opts = scope.root_nanbox(opts);
    let mut settings = Http2SettingsState::default();
    let mut settings_error = scope.root_nanbox(f64::from_bits(crate::server::types::TAG_UNDEFINED));
    let mut allow_http1 = false;
    let mut budget = PeerBudget::default();
    let mut origins = Vec::new();
    if perry_ffi::JsValue::from_bits(opts.get().to_bits()).is_pointer() {
        origins = super::origin_frames::server_origins(opts.get());
    }
    let value = perry_ffi::JsValue::from_bits(opts.get().to_bits());
    if value.is_pointer() {
        let given = perry_ffi::object_field_by_name(value, "settings");
        let given = f64::from_bits(given.bits());
        super::server_stream::assert_object("options.settings", given);
        let thrown;
        (settings, thrown) = super::session::given_settings(opts.get());
        settings_error = scope.root_nanbox(thrown);
        let value = perry_ffi::JsValue::from_bits(opts.get().to_bits());
        let most = perry_ffi::object_field_by_name(value, "maxSessionInvalidFrames");
        let most = f64::from_bits(most.bits());
        if let Some(most) = super::server_stream::uint32("options.maxSessionInvalidFrames", most) {
            budget.invalid = InvalidFrames::new(most);
        }
    }
    let value = perry_ffi::JsValue::from_bits(opts.get().to_bits());
    if value.is_pointer()
        && let Some(json) = perry_ffi::json_stringify(value)
        && let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&json)
    {
        allow_http1 = parsed
            .get("allowHTTP1")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        // As in Node, one without the other has no effect.
        let limit = |name| Some(parsed.get(name)?.as_f64()?.max(1.0) as u64);
        if let Some((burst, rate)) = limit("streamResetBurst").zip(limit("streamResetRate")) {
            budget.resets = ResetBudget::new(burst, rate);
        }
        let number = |name| parsed.get(name).and_then(|value| value.as_f64());
        if let Some(most) = number("maxSettings") {
            budget.entries = SettingsEntries::new(most);
        }
        let megabytes = number("maxSessionMemory").map_or(10.0, |mb| mb.max(1.0));
        let refusals = number("maxSessionRejectedStreams").map_or(100, |n| n as u32);
        budget.memory = SessionMemory::new(megabytes, refusals);
    }
    (settings, settings_error.get(), allow_http1, budget, origins)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_posted_listen_is_revoked_by_a_close() {
        crate::test_runtime::install();
        let undefined = f64::from_bits(crate::server::types::TAG_UNDEFINED);
        // SAFETY: no options and no handler.
        let server = super::super::object::handle_of(unsafe {
            super::super::js_node_http2_create_server(undefined, undefined)
        });
        let target = H2Target {
            path: None,
            host: Some("127.0.0.1".to_string()),
            port: 0,
            backlog: 1,
            options: BindOptions::default(),
        };
        let listening = || {
            get_handle::<Http2SecureServer>(server)
                .unwrap()
                .base
                .listening
        };
        let posted = closes(server);
        crate::server::http_server::close_server(server, 0);
        listen_posted(server, &target, posted);
        assert!(!listening(), "closed after it was posted");
        listen_posted(server, &target, closes(server));
        assert!(listening(), "posted after the close");
        crate::server::http_server::close_server(server, 0);
    }

    #[test]
    fn a_host_that_node_ignores_is_the_only_address() {
        crate::test_runtime::install();
        let undefined = f64::from_bits(crate::server::types::TAG_UNDEFINED);
        let scope = perry_ffi::TransientRootScope::enter();
        for args in [
            r#"[{"port":0,"hostname":"127.0.0.1"}]"#,
            r#"[{"port":0},"127.0.0.1"]"#,
            r#"[0,null,"127.0.0.1"]"#,
        ] {
            let text = perry_ffi::alloc_string(args);
            // SAFETY: no options and no handler; the argument array is rooted.
            let server = unsafe {
                let args = perry_runtime::json::js_json_parse_or_null(text.as_raw().cast());
                let args = scope.root_addr(args.as_pointer::<u8>() as i64);
                let server = super::super::object::handle_of(
                    super::super::js_node_http2_create_server(undefined, undefined),
                );
                let args = args.get() as *const perry_ffi::ArrayHeader;
                let args: Vec<_> = (0..(*args).length)
                    .map(|at| f64::from_bits(perry_ffi::js_array_get(args, at).bits()))
                    .collect();
                super::super::listen_http2_server(server, &args);
                server
            };
            let host = |server: &Http2SecureServer| server.base.bound_host.clone();
            let bound = get_handle::<Http2SecureServer>(server).map(host);
            crate::server::http_server::close_server(server, 0);
            assert_eq!(bound.as_deref(), Some("127.0.0.1"), "{args}");
        }
    }
}
