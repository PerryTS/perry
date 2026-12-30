#[cfg(any(feature = "crypto", feature = "http-client"))]
use super::super::handle::with_handle;
use crate::common::feature_hooks::{Hook, PropertyArm};

// One slot per optional-feature position in `js_handle_property_dispatch`, in
// hub order; see `method_dispatch.rs` for the scheme.
static PROP_TLS: Hook<PropertyArm> = Hook::empty();
static PROP_STREAMS: Hook<PropertyArm> = Hook::empty();
static PROP_NET_SOCKET_METHOD: Hook<PropertyArm> = Hook::empty();
static PROP_HTTP_AGENT: Hook<PropertyArm> = Hook::empty();
static PROP_NET_VALUE: Hook<PropertyArm> = Hook::empty();
static PROP_SQLITE: Hook<PropertyArm> = Hook::empty();
static PROP_HTTP_SERVER: Hook<PropertyArm> = Hook::empty();
static PROP_HTTP_CLIENT: Hook<PropertyArm> = Hook::empty();
static PROP_FETCH: Hook<PropertyArm> = Hook::empty();
static PROP_CRYPTO: Hook<PropertyArm> = Hook::empty();
static PROP_READLINE: Hook<PropertyArm> = Hook::empty();

pub(crate) fn install_readline(arm: PropertyArm) {
    PROP_READLINE.set(arm);
}

/// Dispatch a property access on a handle-based object.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_handle_property_dispatch(
    handle: i64,
    property_name_ptr: *const u8,
    property_name_len: usize,
) -> f64 {
    let property_name = if property_name_ptr.is_null() || property_name_len == 0 {
        ""
    } else {
        std::str::from_utf8(std::slice::from_raw_parts(
            property_name_ptr,
            property_name_len,
        ))
        .unwrap_or("")
    };
    let _ = property_name;
    let _ = handle;

    // An own property stored in the handle's bag (`handle.colors = [...]`,
    // `res.writeHead = hook`, a `defineProperty` accessor) shadows every
    // typed member below, exactly as an own property shadows a prototype
    // method in ordinary [[Get]]. Typed setters claim their own names first
    // (set dispatch), so the bag only ever holds program-assigned properties.
    if let Some(v) = perry_runtime::object::handle_expando::handle_own_property_get(
        handle,
        property_name_ptr,
        property_name_len,
    ) {
        return v;
    }

    // A Fetch id belongs to no other subsystem, so its own arm goes first.
    let fetch =
        usize::try_from(handle).is_ok_and(perry_runtime::value::addr_class::is_fetch_handle_band);
    if fetch {
        try_arm!(PROP_FETCH, handle, property_name);
    }

    try_arm!(PROP_TLS, handle, property_name);

    try_arm!(PROP_STREAMS, handle, property_name);

    // #9324: `WebSocketServer.clients` on the dynamic path is served by
    // perry-ext-ws's own handle-property extension (`dispatch.rs`); the
    // bundled `ws` arm that sat here was deleted in tokio lane L4.
    try_arm!(PROP_NET_SOCKET_METHOD, handle, property_name);

    try_arm!(PROP_HTTP_AGENT, handle, property_name);

    try_arm!(PROP_NET_VALUE, handle, property_name);

    try_arm!(PROP_SQLITE, handle, property_name);

    try_arm!(PROP_HTTP_SERVER, handle, property_name);

    try_arm!(PROP_HTTP_CLIENT, handle, property_name);

    if !fetch {
        try_arm!(PROP_FETCH, handle, property_name);
    }

    // Issue #848: StringDecoder reads — state getters `lastNeed` /
    // `lastTotal` / `lastChar`, the canonical `encoding` property,
    // and the method-as-value reads `write` /
    // `end` (the latter return a bound-method closure so
    // `typeof dec.write === "function"` and `const w = dec.write; w(buf)`
    // both work; see `dispatch_string_decoder_property`). Same disjoint-
    // property gate as the method-dispatch arm above.
    if matches!(
        property_name,
        "lastNeed"
            | "lastTotal"
            | "lastChar"
            | "encoding"
            | "constructor"
            | "write"
            | "end"
            | "text"
    ) && crate::string_decoder::is_string_decoder_handle(handle)
    {
        return crate::string_decoder::dispatch_string_decoder_property(handle, property_name);
    }

    try_arm!(PROP_CRYPTO, handle, property_name);

    try_arm!(PROP_READLINE, handle, property_name);

    // Unknown handle type - return undefined
    f64::from_bits(0x7FFC_0000_0000_0001)
}

#[cfg(all(
    feature = "tls-runtime",
    not(target_os = "ios"),
    not(target_os = "android")
))]
unsafe fn prop_tls(handle: i64, property_name: &str) -> Option<f64> {
    if let Some(value) = crate::tls::dispatch_tls_property(handle, property_name) {
        return Some(value);
    }
    None
}

#[cfg(feature = "bundled-streams")]
unsafe fn prop_streams(handle: i64, property_name: &str) -> Option<f64> {
    // #1670: Web Streams handle property reads. A stream id reaches here
    // through the generic small-handle property dispatch (inline
    // `res.body.locked`). Route getter properties to their accessors, return
    // a bound-method closure for callable members, and undefined for anything
    // else — never a deref of the float id as a pointer. Gated on stream
    // id-range + registry membership so unrelated small-handle reads are
    // untouched.
    if (crate::streams::STREAM_HANDLE_ID_START..crate::streams::STREAM_HANDLE_ID_END)
        .contains(&(handle as usize))
        && crate::streams::js_stream_handle_is_registered(handle as usize)
    {
        return Some(crate::streams::dispatch_stream_property(
            crate::streams::stream_value(handle as usize),
            property_name,
        ));
    }
    None
}

#[cfg(feature = "external-http-client-pump")]
unsafe fn prop_http_agent(handle: i64, property_name: &str) -> Option<f64> {
    {
        if matches!(
            property_name,
            "createConnection"
                | "createSocket"
                | "addRequest"
                | "removeSocket"
                | "options"
                | "keepSocketAlive"
                | "reuseSocket"
                | "getName"
                | "destroy"
                | "maxSockets"
                | "maxFreeSockets"
                | "maxTotalSockets"
                | "totalSocketCount"
                | "scheduling"
                | "keepAliveMsecs"
                | "agentKeepAliveTimeoutBuffer"
                | "keepAlive"
                | "destroyed"
                | "defaultPort"
                | "protocol"
                | "sockets"
                | "freeSockets"
                | "requests"
                | "_sessionCache"
                | "maxCachedSessions"
                | "on"
                | "once"
                | "addListener"
                | "prependListener"
                | "prependOnceListener"
                | "emit"
                | "removeListener"
                | "off"
                | "removeAllListeners"
                | "setMaxListeners"
                | "getMaxListeners"
                | "listeners"
                | "rawListeners"
                | "listenerCount"
                | "eventNames"
        ) && unsafe { crate::common::wrapper_imports::js_ext_http_agent_is_handle(handle) } != 0
        {
            return Some(unsafe {
                crate::common::wrapper_imports::js_ext_http_agent_dispatch_property(
                    handle,
                    property_name.as_ptr(),
                    property_name.len(),
                )
            });
        }
    }
    None
}

#[cfg(feature = "database-sqlite")]
unsafe fn prop_sqlite(handle: i64, property_name: &str) -> Option<f64> {
    if let Some(v) = crate::sqlite::dispatch_bun_sqlite_database_property(handle, property_name) {
        return Some(v);
    }
    crate::sqlite::dispatch_bun_sqlite_statement_property(handle, property_name)
}

#[cfg(feature = "external-http-server-pump")]
unsafe fn prop_http_server(handle: i64, property_name: &str) -> Option<f64> {
    // Server-side node:http request/response handles whose static
    // `HttpServer` / `IncomingMessage` / `ServerResponse` type was lost.
    {
        if matches!(
            property_name,
            "listen"
                | "close"
                | "closeAllConnections"
                | "closeIdleConnections"
                | "address"
                | "on"
                | "addListener"
                | "setTimeout"
                | "@@__perry_wk_asyncDispose"
                | "@@kConnectionsCheckingInterval"
                | "listening"
                | "headersTimeout"
                | "keepAliveTimeout"
                | "keepAliveTimeoutBuffer"
                | "requestTimeout"
                | "timeout"
                | "maxHeadersCount"
                | "maxRequestsPerSocket"
        ) && unsafe { crate::common::wrapper_imports::js_ext_http_server_is_handle(handle) } != 0
        {
            return Some(unsafe {
                crate::common::wrapper_imports::js_ext_http_server_dispatch_property(
                    handle,
                    property_name.as_ptr(),
                    property_name.len(),
                )
            });
        }

        if matches!(
            property_name,
            "method"
                | "url"
                | "httpVersion"
                | "httpVersionMajor"
                | "httpVersionMinor"
                | "headers"
                | "rawHeaders"
                | "headersDistinct"
                | "trailers"
                | "rawTrailers"
                | "trailersDistinct"
                | "complete"
                | "aborted"
                | "destroyed"
                | "socket"
                | "connection"
                | "signal"
                | "remoteAddress"
                | "remotePort"
                | "on"
                | "addListener"
                | "setEncoding"
                | "setTimeout"
                | "pause"
                | "resume"
                | "destroy"
                | "read"
                | "constructor"
        ) && unsafe {
            crate::common::wrapper_imports::js_ext_http_incoming_message_is_handle(handle)
        } != 0
        {
            return Some(unsafe {
                crate::common::wrapper_imports::js_ext_http_incoming_message_dispatch_property(
                    handle,
                    property_name.as_ptr(),
                    property_name.len(),
                )
            });
        }

        if matches!(
            property_name,
            "statusCode"
                | "statusMessage"
                | "headersSent"
                | "writable"
                | "writableEnded"
                | "writableFinished"
                | "finished"
                | "destroyed"
                | "writableCorked"
                | "writableHighWaterMark"
                | "writableLength"
                | "writableObjectMode"
                | "writableNeedDrain"
                | "sendDate"
                | "strictContentLength"
                | "req"
                | "socket"
                | "connection"
                | "setHeader"
                | "getHeader"
                | "removeHeader"
                | "hasHeader"
                | "getHeaders"
                | "getHeaderNames"
                | "appendHeader"
                | "setHeaders"
                | "writeHead"
                | "write"
                | "addTrailers"
                | "end"
                | "flushHeaders"
                | "cork"
                | "uncork"
                | "destroy"
                | "pipe"
                | "setTimeout"
                | "writeEarlyHints"
                | "writeContinue"
                | "writeProcessing"
                | "on"
                | "addListener"
                | "constructor"
        ) && unsafe {
            crate::common::wrapper_imports::js_ext_http_server_response_is_handle(handle)
        } != 0
        {
            return Some(unsafe {
                crate::common::wrapper_imports::js_ext_http_server_response_dispatch_property(
                    handle,
                    property_name.as_ptr(),
                    property_name.len(),
                )
            });
        }

        if matches!(
            property_name,
            "request"
                | "on"
                | "addListener"
                | "close"
                | "destroy"
                | "ref"
                | "unref"
                | "setTimeout"
                | "setLocalWindowSize"
                | "ping"
                | "settings"
                | "goaway"
                | "type"
                | "encrypted"
                | "connecting"
                | "closed"
                | "destroyed"
                | "alpnProtocol"
                | "pendingSettingsAck"
                | "localSettings"
                | "remoteSettings"
                | "state"
                | "socket"
        ) && unsafe { crate::common::wrapper_imports::js_ext_http2_session_is_handle(handle) }
            != 0
        {
            return Some(unsafe {
                crate::common::wrapper_imports::js_ext_http2_session_dispatch_property(
                    handle,
                    property_name.as_ptr(),
                    property_name.len(),
                )
            });
        }

        if matches!(
            property_name,
            "on" | "addListener"
                | "setEncoding"
                | "respond"
                | "end"
                | "close"
                | "setTimeout"
                | "priority"
                | "additionalHeaders"
                | "pushStream"
                | "respondWithFD"
                | "respondWithFile"
                | "sendTrailers"
                | "id"
                | "pending"
                | "closed"
                | "destroyed"
                | "aborted"
                | "rstCode"
                | "headersSent"
                | "sentHeaders"
                | "sentTrailers"
                | "sentInfoHeaders"
                | "session"
                | "state"
                | "bufferSize"
                | "endAfterHeaders"
        ) && unsafe { crate::common::wrapper_imports::js_ext_http2_stream_is_handle(handle) }
            != 0
        {
            return Some(unsafe {
                crate::common::wrapper_imports::js_ext_http2_stream_dispatch_property(
                    handle,
                    property_name.as_ptr(),
                    property_name.len(),
                )
            });
        }
    }
    None
}

#[cfg(feature = "external-http-client-pump")]
unsafe fn prop_http_client(handle: i64, property_name: &str) -> Option<f64> {
    if let Some(value) = unsafe {
        super::super::dispatch_http::dispatch_client_request_property(handle, property_name)
    } {
        return Some(value);
    }

    if let Some(value) = unsafe {
        super::super::dispatch_http::dispatch_client_incoming_property(handle, property_name)
    } {
        return Some(value);
    }
    None
}

#[cfg(feature = "web-fetch")]
unsafe fn prop_fetch(handle: i64, property_name: &str) -> Option<f64> {
    // Web Fetch property dispatch (refs #421 — Phase 1 of the handle-NaN-boxing
    // unification). When user code accesses a property on a Request / Response /
    // Headers / Blob handle in untyped position (`(r) => r.url` where the static
    // type is `any` — typical of npm packages whose TS sources have been
    // type-stripped, like hono's compiled JS), codegen falls through to
    // `js_object_get_field_by_name` which strips POINTER_TAG and routes here.
    // Each helper does its own registry-membership check; the order matches the
    // observed property-name disjointness (`url` / `method` only on Request,
    // `status` / `ok` only on Response, etc.). First match wins.
    // Gated on `web-fetch` because fetch.rs itself is gated on that feature (#5174).
    {
        if let Some(v) = crate::fetch::dispatch_request_property(handle as usize, property_name) {
            return Some(v);
        }
        if let Some(v) = crate::fetch::dispatch_response_property(handle as usize, property_name) {
            return Some(v);
        }
        if let Some(v) = crate::fetch::dispatch_form_data_property(handle as usize, property_name) {
            return Some(v);
        }
        if let Some(v) = crate::fetch::dispatch_blob_property(handle as usize, property_name) {
            return Some(v);
        }
    }
    None
}

#[cfg(feature = "crypto")]
unsafe fn prop_crypto(handle: i64, property_name: &str) -> Option<f64> {
    if matches!(property_name, "update" | "write" | "end" | "sign")
        && with_handle::<crate::crypto::SignHandle, bool, _>(handle, |_| true).unwrap_or(false)
    {
        return Some(crate::crypto::dispatch_sign_property(handle, property_name));
    }

    if matches!(property_name, "update" | "write" | "end" | "verify")
        && with_handle::<crate::crypto::VerifyHandle, bool, _>(handle, |_| true).unwrap_or(false)
    {
        return Some(crate::crypto::dispatch_verify_property(
            handle,
            property_name,
        ));
    }

    if matches!(
        property_name,
        "generateKeys"
            | "getPublicKey"
            | "getPrivateKey"
            | "setPrivateKey"
            | "setPublicKey"
            | "computeSecret"
    ) && with_handle::<crate::crypto::EcdhHandle, bool, _>(handle, |_| true).unwrap_or(false)
    {
        return Some(crate::crypto::dispatch_ecdh_property(handle, property_name));
    }

    if crate::crypto::diffie_hellman_method(handle, property_name) == Some(true)
        || property_name == "verifyError"
            && with_handle::<crate::crypto::DiffieHellmanHandle, bool, _>(handle, |_| true)
                .unwrap_or(false)
    {
        return Some(crate::crypto::dispatch_diffie_hellman_property(
            handle,
            property_name,
        ));
    }

    // #1367/#2563: X509Certificate data properties plus bound conversion
    // methods.
    if matches!(
        property_name,
        "subject"
            | "issuer"
            | "validFrom"
            | "validFromDate"
            | "validTo"
            | "validToDate"
            | "serialNumber"
            | "signatureAlgorithm"
            | "signatureAlgorithmOid"
            | "fingerprint"
            | "fingerprint256"
            | "fingerprint512"
            | "subjectAltName"
            | "keyUsage"
            | "infoAccess"
            | "ca"
            | "raw"
            | "publicKey"
            | "issuerCertificate"
            | "toString"
            | "toJSON"
            | "toLegacyObject"
            | "checkHost"
            | "checkEmail"
            | "checkIP"
            | "verify"
            | "checkPrivateKey"
            | "checkIssued"
    ) && with_handle::<crate::crypto::X509Handle, bool, _>(handle, |_| true).unwrap_or(false)
    {
        return Some(crate::crypto::dispatch_x509_property(handle, property_name));
    }

    None
}

// Per-feature slot fills, called from the owning feature's install.
#[cfg(all(
    feature = "tls-runtime",
    not(target_os = "ios"),
    not(target_os = "android")
))]
pub(super) fn install_tls() {
    PROP_TLS.set(prop_tls);
}
#[cfg(feature = "bundled-streams")]
pub(super) fn install_streams() {
    PROP_STREAMS.set(prop_streams);
}

#[cfg(feature = "external-http-client-pump")]
pub(super) fn install_external_http_client() {
    PROP_HTTP_AGENT.set(prop_http_agent);
    PROP_HTTP_CLIENT.set(prop_http_client);
}
#[cfg(feature = "database-sqlite")]
pub(super) fn install_sqlite() {
    PROP_SQLITE.set(prop_sqlite);
}
#[cfg(feature = "external-http-server-pump")]
pub(super) fn install_external_http_server() {
    PROP_HTTP_SERVER.set(prop_http_server);
}
#[cfg(all(
    feature = "external-net-pump",
    not(target_os = "ios"),
    not(target_os = "android")
))]
pub(super) fn install_external_net() {
    PROP_NET_SOCKET_METHOD.set(super::super::net_socket_bridge::bind_net_socket_property);
    PROP_NET_VALUE.set(prop_net_value);
}
#[cfg(all(
    feature = "external-net-pump",
    not(target_os = "ios"),
    not(target_os = "android")
))]
unsafe fn prop_net_value(handle: i64, property_name: &str) -> Option<f64> {
    crate::common::net_method_values::dispatch_property(handle, property_name)
}
#[cfg(feature = "web-fetch")]
pub(super) fn install_fetch() {
    PROP_FETCH.set(prop_fetch);
}
#[cfg(feature = "crypto")]
pub(super) fn install_crypto() {
    PROP_CRYPTO.set(prop_crypto);
}
