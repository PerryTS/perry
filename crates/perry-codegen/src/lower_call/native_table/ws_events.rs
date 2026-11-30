//! WebSocket native-dispatch rows: the upgrade-path `Client` connection
//! handles perry-ext-ws hands out. The module key is the internal
//! `"__websocket__"` (no JS import surface, like `__disposable__`).
//! Split out of `net_events.rs` to keep that file under the file-size gate, mirroring the earlier
//! `tls_events.rs` split (#3196-#3200). Assembled into
//! `NATIVE_MODULE_TABLE` by `mod.rs` immediately BEFORE the
//! `NET_EVENTS_ROWS` slice, so dispatch order matches the original
//! layout in which these rows led the table.

use super::*;

pub(super) const WS_EVENTS_ROWS: &[NativeModSig] = &[
    // Issue #577 Phase 4 — `("ws", "Client")` instance methods.
    // The wsId delivered to `Server.on('upgrade', (req, wsId, head) => …)`
    // is NaN-boxed POINTER_TAG so unbox_to_i64 (called by the dispatch
    // helper) extracts the original integer ws_id; user code writing
    // `wsId.send("…")` / `wsId.on("message", cb)` / `wsId.close()`
    // dispatches via these class-filtered entries to the dedicated
    // i64-taking Client variants.
    NativeModSig {
        module: "__websocket__",
        has_receiver: true,
        method: "send",
        class_filter: Some("Client"),
        runtime: "js_ws_send_value_client_i64",
        args: &[NA_F64, NA_F64],
        ret: NR_VOID,
    },
    NativeModSig {
        module: "__websocket__",
        has_receiver: true,
        method: "close",
        class_filter: Some("Client"),
        runtime: "js_ws_close_with_client_i64",
        args: &[NA_F64, NA_F64],
        ret: NR_VOID,
    },
    NativeModSig {
        module: "__websocket__",
        has_receiver: true,
        method: "ping",
        class_filter: Some("Client"),
        runtime: "js_ws_ping",
        args: &[NA_F64],
        ret: NR_VOID,
    },
    NativeModSig {
        module: "__websocket__",
        has_receiver: true,
        method: "pong",
        class_filter: Some("Client"),
        runtime: "js_ws_pong",
        args: &[NA_F64],
        ret: NR_VOID,
    },
    NativeModSig {
        module: "__websocket__",
        has_receiver: true,
        method: "terminate",
        class_filter: Some("Client"),
        runtime: "js_ws_terminate",
        args: &[],
        ret: NR_VOID,
    },
    NativeModSig {
        module: "__websocket__",
        has_receiver: true,
        method: "on",
        class_filter: Some("Client"),
        runtime: "js_ws_on_client_i64",
        args: &[NA_STR, NA_PTR],
        ret: NR_HANDLE_ID,
    },
    NativeModSig {
        module: "__websocket__",
        has_receiver: true,
        method: "addListener",
        class_filter: Some("Client"),
        runtime: "js_ws_on_client_i64",
        args: &[NA_STR, NA_PTR],
        ret: NR_HANDLE_ID,
    },
];
