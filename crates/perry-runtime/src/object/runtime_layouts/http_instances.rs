//! Native instance layout of node's `ServerResponse` (object model §3.2,
//! step 6 slice 3b-ii, http half). The key sequence is node's enumeration
//! order: the emitter's three slots, `OutgoingMessage`'s 24 fields, then
//! `ServerResponse`'s own. Members node creates only later (`statusCode` and
//! `statusMessage` at `writeHead`, `_maxRequestsPerSocket` on a server
//! response) are optional: their slot holds the hole until filled, and a
//! fill appends when a later key is present, as node's `[[Set]]` does
//! (`key_view::fill_hole`). The layout names `ServerResponse.prototype`, so a
//! direct `new ServerResponse(req)` is born on it with no prototype link to
//! stamp.
use super::*;

runtime_atom!(HI_ATOM_OUTPUT_DATA, "outputData", "6f757470757444617461");
runtime_atom!(HI_ATOM_OUTPUT_SIZE, "outputSize", "6f757470757453697a65");
runtime_atom!(HI_ATOM_U_LAST, "_last", "5f6c617374");
runtime_atom!(
    HI_ATOM_CHUNKED_ENCODING,
    "chunkedEncoding",
    "6368756e6b6564456e636f64696e67"
);
runtime_atom!(
    HI_ATOM_SHOULD_KEEP_ALIVE,
    "shouldKeepAlive",
    "73686f756c644b656570416c697665"
);
runtime_atom!(
    HI_ATOM_MAX_REQUESTS_ON_CONNECTION_REACHED,
    "maxRequestsOnConnectionReached",
    "6d617852657175657374734f6e436f6e6e656374696f6e52656163686564"
);
runtime_atom!(
    HI_ATOM_U_DEFAULT_KEEP_ALIVE,
    "_defaultKeepAlive",
    "5f64656661756c744b656570416c697665"
);
runtime_atom!(
    HI_ATOM_USE_CHUNKED_ENCODING_BY_DEFAULT,
    "useChunkedEncodingByDefault",
    "7573654368756e6b6564456e636f64696e67427944656661756c74"
);
runtime_atom!(HI_ATOM_SEND_DATE, "sendDate", "73656e6444617465");
runtime_atom!(
    HI_ATOM_U_REMOVED_CONNECTION,
    "_removedConnection",
    "5f72656d6f766564436f6e6e656374696f6e"
);
runtime_atom!(
    HI_ATOM_U_REMOVED_CONT_LEN,
    "_removedContLen",
    "5f72656d6f766564436f6e744c656e"
);
runtime_atom!(HI_ATOM_U_REMOVED_TE, "_removedTE", "5f72656d6f7665645445");
runtime_atom!(
    HI_ATOM_STRICT_CONTENT_LENGTH,
    "strictContentLength",
    "737472696374436f6e74656e744c656e677468"
);
runtime_atom!(
    HI_ATOM_U_CONTENT_LENGTH,
    "_contentLength",
    "5f636f6e74656e744c656e677468"
);
runtime_atom!(HI_ATOM_U_HAS_BODY, "_hasBody", "5f686173426f6479");
runtime_atom!(HI_ATOM_U_TRAILER, "_trailer", "5f747261696c6572");
runtime_atom!(reuse HI_ATOM_FINISHED, "finished", "66696e6973686564");
runtime_atom!(
    HI_ATOM_U_HEADER_SENT,
    "_headerSent",
    "5f68656164657253656e74"
);
runtime_atom!(HI_ATOM_U_CLOSED, "_closed", "5f636c6f736564");
runtime_atom!(HI_ATOM_U_HEADER, "_header", "5f686561646572");
runtime_atom!(
    HI_ATOM_U_KEEP_ALIVE_TIMEOUT,
    "_keepAliveTimeout",
    "5f6b656570416c69766554696d656f7574"
);
runtime_atom!(
    HI_ATOM_U_ON_PENDING_DATA,
    "_onPendingData",
    "5f6f6e50656e64696e6744617461"
);
runtime_atom!(HI_ATOM_REQ, "req", "726571");
runtime_atom!(HI_ATOM_U_SENT100, "_sent100", "5f73656e74313030");
runtime_atom!(
    HI_ATOM_U_EXPECT_CONTINUE,
    "_expect_continue",
    "5f6578706563745f636f6e74696e7565"
);
runtime_atom!(
    HI_ATOM_U_MAX_REQUESTS_PER_SOCKET,
    "_maxRequestsPerSocket",
    "5f6d61785265717565737473506572536f636b6574"
);

const OPT: u8 = crate::object::key_attrs::ENTRY_OPTIONAL;

/// `ServerResponse`'s slots past the emitter's three: `OutgoingMessage`'s
/// fields in node's constructor order, then its own.
pub(crate) mod response_slot {
    pub(crate) const OUTPUT_DATA: u32 = 5;
    pub(crate) const OUTPUT_SIZE: u32 = 6;
    pub(crate) const WRITABLE: u32 = 7;
    pub(crate) const DESTROYED: u32 = 8;
    pub(crate) const LAST: u32 = 9;
    pub(crate) const CHUNKED_ENCODING: u32 = 10;
    pub(crate) const SHOULD_KEEP_ALIVE: u32 = 11;
    pub(crate) const MAX_REQUESTS_ON_CONNECTION_REACHED: u32 = 12;
    pub(crate) const DEFAULT_KEEP_ALIVE: u32 = 13;
    pub(crate) const USE_CHUNKED_ENCODING_BY_DEFAULT: u32 = 14;
    pub(crate) const SEND_DATE: u32 = 15;
    pub(crate) const REMOVED_CONNECTION: u32 = 16;
    pub(crate) const REMOVED_CONT_LEN: u32 = 17;
    pub(crate) const REMOVED_TE: u32 = 18;
    pub(crate) const STRICT_CONTENT_LENGTH: u32 = 19;
    pub(crate) const CONTENT_LENGTH: u32 = 20;
    pub(crate) const HAS_BODY: u32 = 21;
    pub(crate) const TRAILER: u32 = 22;
    pub(crate) const FINISHED: u32 = 23;
    pub(crate) const HEADER_SENT: u32 = 24;
    pub(crate) const CLOSED: u32 = 25;
    pub(crate) const HEADER: u32 = 26;
    pub(crate) const KEEP_ALIVE_TIMEOUT: u32 = 27;
    pub(crate) const ON_PENDING_DATA: u32 = 28;
    pub(crate) const REQ: u32 = 29;
    pub(crate) const SENT100: u32 = 30;
    pub(crate) const EXPECT_CONTINUE: u32 = 31;
    pub(crate) const MAX_REQUESTS_PER_SOCKET: u32 = 32;
    pub(crate) const STATUS_MESSAGE: u32 = 33;
    pub(crate) const STATUS_CODE: u32 = 34;
    pub(crate) const PAYLOAD: u32 = 35;
    pub(crate) const STATE: u32 = 36;
}

/// The payload slot's entry (`native_payload::PAYLOAD_ENTRY`), optional:
/// the birth leaves it a hole and the payload attach fills it.
const PAYLOAD_SLOT: u8 = crate::object::key_attrs::PRIVATE_FIELD_ENTRY | OPT;

// `new ServerResponse(req)`: `OutgoingMessage.call(this)` (the emitter's
// init, then its 24 fields), then `ServerResponse`'s own. `_eventsCount`
// comes with the first listener: OutgoingMessage presets `_events`. Each
// key's type is every value the runtime stores in it: the birth's, then
// the later writes (`writeHead`, `_storeHeader`, `end`, `destroy`, the
// server's `_maxRequestsPerSocket`), each through the key's typed writer
// (`slot_value`). `_events`/`_maxListeners`/`_eventsCount` are typed as
// the shared emitter code writes them.
// The payload key comes first, as the request's does: the payload is attached
// before the constructor runs, so no later fill finds a present key after it.
runtime_layout!(SERVER_RESPONSE, 0x53490007, 0, &raw const SERVER_RESPONSE_PROTO_FAMILY, [
    NP_SYMBOL_NATIVE_PAYLOAD @ response_slot::PAYLOAD => PAYLOAD_SLOT,
    NP_SYMBOL_HTTP_RESPONSE_STATE: (fresh(Array.prototype)) @ response_slot::STATE => PRIVATE_CHILD,
    NP_ATOM_U_EVENTS: (fresh(%Layout:STREAM_EVENTS_OUTGOING%)) @ emitter_slot::EVENTS,
    NP_SYMBOL_SHAPE_MODE: (prim(bool)) @ emitter_slot::SHAPE_MODE,
    NP_ATOM_U_MAX_LISTENERS: (prim(undefined | num)) @ emitter_slot::MAX_LISTENERS,
    NP_SYMBOL_K_CAPTURE: (prim(bool) | field(field(native("node:events.EventEmitter"), prototype), symbol(NP_SYMBOL_K_CAPTURE))) @ emitter_slot::CAPTURE,
    HI_ATOM_OUTPUT_DATA: (fresh(Array.prototype)) @ response_slot::OUTPUT_DATA,
    HI_ATOM_OUTPUT_SIZE: (prim(num)) @ response_slot::OUTPUT_SIZE,
    NP_ATOM_WRITABLE: (prim(bool)) @ response_slot::WRITABLE,
    NP_ATOM_DESTROYED: (prim(bool)) @ response_slot::DESTROYED,
    HI_ATOM_U_LAST: (prim(bool)) @ response_slot::LAST,
    HI_ATOM_CHUNKED_ENCODING: (prim(bool)) @ response_slot::CHUNKED_ENCODING,
    HI_ATOM_SHOULD_KEEP_ALIVE: (prim(bool)) @ response_slot::SHOULD_KEEP_ALIVE,
    HI_ATOM_MAX_REQUESTS_ON_CONNECTION_REACHED: (prim(bool)) @ response_slot::MAX_REQUESTS_ON_CONNECTION_REACHED,
    HI_ATOM_U_DEFAULT_KEEP_ALIVE: (prim(bool)) @ response_slot::DEFAULT_KEEP_ALIVE,
    HI_ATOM_USE_CHUNKED_ENCODING_BY_DEFAULT: (prim(bool)) @ response_slot::USE_CHUNKED_ENCODING_BY_DEFAULT,
    HI_ATOM_SEND_DATE: (prim(bool)) @ response_slot::SEND_DATE,
    HI_ATOM_U_REMOVED_CONNECTION: (prim(bool)) @ response_slot::REMOVED_CONNECTION,
    HI_ATOM_U_REMOVED_CONT_LEN: (prim(bool)) @ response_slot::REMOVED_CONT_LEN,
    HI_ATOM_U_REMOVED_TE: (prim(bool)) @ response_slot::REMOVED_TE,
    HI_ATOM_STRICT_CONTENT_LENGTH: (prim(bool)) @ response_slot::STRICT_CONTENT_LENGTH,
    HI_ATOM_U_CONTENT_LENGTH: (prim(null | num)) @ response_slot::CONTENT_LENGTH,
    HI_ATOM_U_HAS_BODY: (prim(bool)) @ response_slot::HAS_BODY,
    HI_ATOM_U_TRAILER: (prim(str)) @ response_slot::TRAILER,
    HI_ATOM_FINISHED: (prim(bool)) @ response_slot::FINISHED,
    HI_ATOM_U_HEADER_SENT: (prim(bool)) @ response_slot::HEADER_SENT,
    HI_ATOM_U_CLOSED: (prim(bool)) @ response_slot::CLOSED,
    HI_ATOM_U_HEADER: (prim(null | str)) @ response_slot::HEADER,
    HI_ATOM_U_KEEP_ALIVE_TIMEOUT: (prim(num)) @ response_slot::KEEP_ALIVE_TIMEOUT,
    HI_ATOM_U_ON_PENDING_DATA: (native("%HttpNop%")) @ response_slot::ON_PENDING_DATA,
    HI_ATOM_REQ: (arg(0)) @ response_slot::REQ,
    HI_ATOM_U_SENT100: (prim(bool)) @ response_slot::SENT100,
    HI_ATOM_U_EXPECT_CONTINUE: (prim(bool)) @ response_slot::EXPECT_CONTINUE,
    HI_ATOM_U_MAX_REQUESTS_PER_SOCKET: (field(arg(0), maxRequestsPerSocket) | prim(num)) @ response_slot::MAX_REQUESTS_PER_SOCKET => OPT,
    NP_ATOM_U_EVENTS_COUNT: (prim(num)) @ emitter_slot::EVENTS_COUNT => OPT,
    NP_ATOM_STATUS_MESSAGE: (prim(str)) @ response_slot::STATUS_MESSAGE => OPT,
    NP_ATOM_STATUS_CODE: (prim(num)) @ response_slot::STATUS_CODE => OPT,
], realm = ["node:http.ServerResponse", "node:http2.Http2ServerResponse.prototype"]);

runtime_prototype_family!(
    INCOMING_MESSAGE_PROTO_FAMILY = INTRINSIC_SERIAL_INCOMING_MESSAGE_PROTOTYPE,
);

runtime_atom!(
    HI_ATOM_HTTP_VERSION_MAJOR,
    "httpVersionMajor",
    "6874747056657273696f6e4d616a6f72"
);
runtime_atom!(
    HI_ATOM_HTTP_VERSION_MINOR,
    "httpVersionMinor",
    "6874747056657273696f6e4d696e6f72"
);
runtime_atom!(
    HI_ATOM_HTTP_VERSION,
    "httpVersion",
    "6874747056657273696f6e"
);
runtime_atom!(HI_ATOM_COMPLETE, "complete", "636f6d706c657465");
runtime_atom!(HI_ATOM_RAW_HEADERS, "rawHeaders", "72617748656164657273");
runtime_atom!(
    HI_ATOM_RAW_TRAILERS,
    "rawTrailers",
    "726177547261696c657273"
);
runtime_atom!(
    HI_ATOM_JOIN_DUPLICATE_HEADERS,
    "joinDuplicateHeaders",
    "6a6f696e4475706c696361746548656164657273"
);
runtime_atom!(HI_ATOM_ABORTED, "aborted", "61626f72746564");
runtime_atom!(HI_ATOM_UPGRADE, "upgrade", "75706772616465");
runtime_atom!(reuse HI_ATOM_URL, "url", "75726c");
runtime_atom!(HI_ATOM_METHOD, "method", "6d6574686f64");
runtime_atom!(HI_ATOM_CLIENT, "client", "636c69656e74");
runtime_atom!(HI_ATOM_U_CONSUMING, "_consuming", "5f636f6e73756d696e67");
runtime_atom!(HI_ATOM_U_DUMPED, "_dumped", "5f64756d706564");

/// `IncomingMessage`'s slots: Readable's (the emitter's three, the state,
/// the optional hooks), then node's constructor fields in its order, then
/// its symbol-keyed fields.
pub(crate) mod incoming_slot {
    pub(crate) const SOCKET: u32 = 9;
    pub(crate) const HTTP_VERSION_MAJOR: u32 = 10;
    pub(crate) const HTTP_VERSION_MINOR: u32 = 11;
    pub(crate) const HTTP_VERSION: u32 = 12;
    pub(crate) const COMPLETE: u32 = 13;
    pub(crate) const RAW_HEADERS: u32 = 14;
    pub(crate) const RAW_TRAILERS: u32 = 15;
    pub(crate) const JOIN_DUPLICATE_HEADERS: u32 = 16;
    pub(crate) const ABORTED: u32 = 17;
    pub(crate) const UPGRADE: u32 = 18;
    pub(crate) const URL: u32 = 19;
    pub(crate) const METHOD: u32 = 20;
    pub(crate) const STATUS_CODE: u32 = 21;
    pub(crate) const STATUS_MESSAGE: u32 = 22;
    pub(crate) const CLIENT: u32 = 23;
    pub(crate) const CONSUMING: u32 = 24;
    pub(crate) const DUMPED: u32 = 25;
    pub(crate) const K_HEADERS: u32 = 26;
    pub(crate) const K_HEADERS_COUNT: u32 = 27;
    pub(crate) const K_TRAILERS: u32 = 28;
    pub(crate) const K_TRAILERS_COUNT: u32 = 29;
    pub(crate) const K_ABORT_CONTROLLER: u32 = 30;
    pub(crate) const K_ABORT_SIGNAL_SOCKET: u32 = 31;
    pub(crate) const K_ABORT_SIGNAL_LISTENER: u32 = 32;
    pub(crate) const K_ABORT_SIGNAL_DETACHED: u32 = 33;
    pub(crate) const PAYLOAD: u32 = 34;
}

// `new IncomingMessage(socket)`: `Readable.call(this, opts)` (READABLE's
// keys, but `_eventsCount`, which the first listener creates after every
// constructor field), then the constructor's fields. The payload key comes
// first: a server request's payload is attached before the constructor
// runs (the stream's state record joins the attached cell), and a key that
// is present ahead of the constructor's holes leaves each of their fills in
// place. It is a private entry, so no enumeration sees its position.
runtime_layout!(INCOMING_MESSAGE, 0x53490009, 0, &raw const INCOMING_MESSAGE_PROTO_FAMILY, [
    NP_SYMBOL_NATIVE_PAYLOAD @ incoming_slot::PAYLOAD => PAYLOAD_SLOT,
    // Readable's (the shared stream/emitter code writes them).
    NP_ATOM_U_EVENTS: (fresh(%Layout:STREAM_EVENTS_READABLE%) | fresh(null)) @ emitter_slot::EVENTS,
    SI_ATOM_U_READABLE_STATE: (fresh(%ReadableStatePrototype%)) @ readable_slot::STATE,
    // IncomingMessage selects none of these three hook slots. Each stays
    // `never` for layout-selected writes. Readable.call(req, opts) can
    // install an own hook through an ordinary property write on its receiver.
    NP_ATOM_U_READ: (never) @ readable_slot::READ => OPT,
    NP_ATOM_U_DESTROY: (never) @ readable_slot::DESTROY => OPT,
    SI_ATOM_U_CONSTRUCT: (never) @ readable_slot::CONSTRUCT => OPT,
    NP_SYMBOL_SHAPE_MODE: (prim(bool)) @ emitter_slot::SHAPE_MODE,
    NP_ATOM_U_MAX_LISTENERS: (prim(undefined | num)) @ emitter_slot::MAX_LISTENERS,
    NP_SYMBOL_K_CAPTURE: (prim(bool) | field(field(native("node:events.EventEmitter"), prototype), symbol(NP_SYMBOL_K_CAPTURE))) @ emitter_slot::CAPTURE,
    // The constructor's and the parser's.
    NP_ATOM_SOCKET: (arg(0)) @ incoming_slot::SOCKET,
    HI_ATOM_HTTP_VERSION_MAJOR: (prim(num | null)) @ incoming_slot::HTTP_VERSION_MAJOR,
    HI_ATOM_HTTP_VERSION_MINOR: (prim(num | null)) @ incoming_slot::HTTP_VERSION_MINOR,
    HI_ATOM_HTTP_VERSION: (prim(str | null)) @ incoming_slot::HTTP_VERSION,
    HI_ATOM_COMPLETE: (prim(bool)) @ incoming_slot::COMPLETE,
    HI_ATOM_RAW_HEADERS: (fresh(Array.prototype, elems = [prim(str)])) @ incoming_slot::RAW_HEADERS,
    HI_ATOM_RAW_TRAILERS: (fresh(Array.prototype, elems = [prim(str)])) @ incoming_slot::RAW_TRAILERS,
    HI_ATOM_JOIN_DUPLICATE_HEADERS: (prim(bool)) @ incoming_slot::JOIN_DUPLICATE_HEADERS,
    HI_ATOM_ABORTED: (prim(bool)) @ incoming_slot::ABORTED,
    HI_ATOM_UPGRADE: (prim(null | bool)) @ incoming_slot::UPGRADE,
    HI_ATOM_URL: (prim(str)) @ incoming_slot::URL,
    HI_ATOM_METHOD: (prim(str | null)) @ incoming_slot::METHOD,
    NP_ATOM_STATUS_CODE: (prim(num | null)) @ incoming_slot::STATUS_CODE,
    NP_ATOM_STATUS_MESSAGE: (prim(str | null)) @ incoming_slot::STATUS_MESSAGE,
    HI_ATOM_CLIENT: (arg(0)) @ incoming_slot::CLIENT,
    HI_ATOM_U_CONSUMING: (prim(bool)) @ incoming_slot::CONSUMING,
    HI_ATOM_U_DUMPED: (prim(bool)) @ incoming_slot::DUMPED,
    // The header views (`headers`, `trailers` getters): an empty ordinary
    // object, then filled by the getter's `this._addHeaderLine(..)` calls.
    NP_SYMBOL_K_HEADERS: (prim(null) | fresh(Object.prototype)) @ incoming_slot::K_HEADERS,
    NP_SYMBOL_K_HEADERS_COUNT: (prim(num)) @ incoming_slot::K_HEADERS_COUNT,
    NP_SYMBOL_K_TRAILERS: (prim(null) | fresh(Object.prototype)) @ incoming_slot::K_TRAILERS,
    NP_SYMBOL_K_TRAILERS_COUNT: (prim(num)) @ incoming_slot::K_TRAILERS_COUNT,
    NP_SYMBOL_K_ABORT_CONTROLLER: (prim(null) | fresh(AbortController.prototype)) @ incoming_slot::K_ABORT_CONTROLLER,
    NP_SYMBOL_K_ABORT_SIGNAL_SOCKET: (prim(null)) @ incoming_slot::K_ABORT_SIGNAL_SOCKET,
    NP_SYMBOL_K_ABORT_SIGNAL_LISTENER: (prim(null)) @ incoming_slot::K_ABORT_SIGNAL_LISTENER,
    NP_SYMBOL_K_ABORT_SIGNAL_DETACHED: (prim(bool)) @ incoming_slot::K_ABORT_SIGNAL_DETACHED,
    // The first listener's (EventEmitter).
    NP_ATOM_U_EVENTS_COUNT: (prim(num)) @ emitter_slot::EVENTS_COUNT => OPT,
], realm = [
    "node:http.IncomingMessage",
    "node:http.IncomingMessage.prototype",
    "node:http2.Http2ServerRequest.prototype"
]);

// node:http.Server stores its HTTP options, calls net.Server, then installs
// the request and transport listeners and its remaining fields.
runtime_atom!(
    HS_ATOM_MAX_HEADER_SIZE,
    "maxHeaderSize",
    "6d617848656164657253697a65"
);
runtime_atom!(
    HS_ATOM_INSECURE_HTTP_PARSER,
    "insecureHTTPParser",
    "696e73656375726548545450506172736572"
);
runtime_atom!(
    HS_ATOM_HTTP_VALIDATION,
    "httpValidation",
    "6874747056616c69646174696f6e"
);
runtime_atom!(
    HS_ATOM_REQUEST_TIMEOUT,
    "requestTimeout",
    "7265717565737454696d656f7574"
);
runtime_atom!(
    HS_ATOM_HEADERS_TIMEOUT,
    "headersTimeout",
    "6865616465727354696d656f7574"
);
runtime_atom!(
    HS_ATOM_KEEP_ALIVE_TIMEOUT,
    "keepAliveTimeout",
    "6b656570416c69766554696d656f7574"
);
runtime_atom!(
    HS_ATOM_KEEP_ALIVE_TIMEOUT_BUFFER,
    "keepAliveTimeoutBuffer",
    "6b656570416c69766554696d656f7574427566666572"
);
runtime_atom!(
    HS_ATOM_CONNECTIONS_CHECKING_INTERVAL,
    "connectionsCheckingInterval",
    "636f6e6e656374696f6e73436865636b696e67496e74657276616c"
);
runtime_atom!(
    HS_ATOM_REQUIRE_HOST_HEADER,
    "requireHostHeader",
    "72657175697265486f7374486561646572"
);
runtime_atom!(
    HS_ATOM_REJECT_NON_STANDARD_BODY_WRITES,
    "rejectNonStandardBodyWrites",
    "72656a6563744e6f6e5374616e64617264426f6479577269746573"
);
runtime_atom!(
    HS_ATOM_SHOULD_UPGRADE_CALLBACK,
    "shouldUpgradeCallback",
    "73686f756c645570677261646543616c6c6261636b"
);
runtime_atom!(
    HS_ATOM_U_CONNECTIONS,
    "_connections",
    "5f636f6e6e656374696f6e73"
);
runtime_atom!(HS_ATOM_U_HANDLE, "_handle", "5f68616e646c65");
runtime_atom!(
    HS_ATOM_U_USING_WORKERS,
    "_usingWorkers",
    "5f7573696e67576f726b657273"
);
runtime_atom!(HS_ATOM_U_WORKERS, "_workers", "5f776f726b657273");
runtime_atom!(HS_ATOM_U_UNREF, "_unref", "5f756e726566");
runtime_atom!(
    HS_ATOM_U_LISTENING_ID,
    "_listeningId",
    "5f6c697374656e696e674964"
);
runtime_atom!(
    HS_ATOM_PAUSE_ON_CONNECT,
    "pauseOnConnect",
    "70617573654f6e436f6e6e656374"
);
runtime_atom!(HS_ATOM_NO_DELAY, "noDelay", "6e6f44656c6179");
runtime_atom!(reuse HS_ATOM_HIGH_WATER_MARK, "highWaterMark", "6869676857617465724d61726b");
runtime_atom!(
    HS_ATOM_HTTP_ALLOW_HALF_OPEN,
    "httpAllowHalfOpen",
    "68747470416c6c6f7748616c664f70656e"
);
runtime_atom!(HS_ATOM_TIMEOUT, "timeout", "74696d656f7574");
runtime_atom!(
    HS_ATOM_MAX_HEADERS_COUNT,
    "maxHeadersCount",
    "6d617848656164657273436f756e74"
);
runtime_atom!(
    HS_ATOM_MAX_REQUESTS_PER_SOCKET,
    "maxRequestsPerSocket",
    "6d61785265717565737473506572536f636b6574"
);

runtime_atom!(reuse HS_ATOM_KEEP_ALIVE, "keepAlive", "6b656570416c697665");
runtime_atom!(reuse HS_ATOM_KEEP_ALIVE_INITIAL_DELAY, "keepAliveInitialDelay", "6b656570416c697665496e697469616c44656c6179");

runtime_prototype_family!(HTTP_SERVER_PROTO_FAMILY = INTRINSIC_SERIAL_HTTP_SERVER_PROTOTYPE,);
const PRIVATE_CHILD: u8 = crate::object::key_attrs::PRIVATE_FIELD_ENTRY | OPT;

// Key order is the constructor's store order, the private children included:
// a key filled past an earlier hole takes the server off its layout.
runtime_layout!(HTTP_SERVER, 0x5349000A, 0, &raw const HTTP_SERVER_PROTO_FAMILY, [
    // server/constructor.rs `with_options`: `options.IncomingMessage ||
    // IncomingMessage` (node's `storeHTTPOptions`).
    NP_SYMBOL_HTTP_INCOMING_MESSAGE: (or(field(arg(0), IncomingMessage), native("node:http.IncomingMessage"))) => OPT,
    NP_SYMBOL_HTTP_SERVER_RESPONSE: (or(field(arg(0), ServerResponse), native("node:http.ServerResponse"))) => OPT,
    HS_ATOM_MAX_HEADER_SIZE: (prim(num | undefined)) => OPT,
    NP_SYMBOL_HTTP_OPTIMIZE_EMPTY_REQUESTS: (prim(bool)) => OPT,
    HS_ATOM_INSECURE_HTTP_PARSER: (prim(bool | undefined)) => OPT,
    HS_ATOM_HTTP_VALIDATION: (prim(str | undefined)) => OPT,
    HS_ATOM_REQUEST_TIMEOUT: (prim(num)) => OPT,
    HS_ATOM_HEADERS_TIMEOUT: (prim(num)) => OPT,
    HS_ATOM_KEEP_ALIVE_TIMEOUT: (prim(num)) => OPT,
    HS_ATOM_KEEP_ALIVE_TIMEOUT_BUFFER: (prim(num)) => OPT,
    HS_ATOM_CONNECTIONS_CHECKING_INTERVAL: (prim(num)) => OPT,
    HS_ATOM_REQUIRE_HOST_HEADER: (prim(bool)) => OPT,
    HI_ATOM_JOIN_DUPLICATE_HEADERS: (prim(bool | undefined)) => OPT,
    HS_ATOM_REJECT_NON_STANDARD_BODY_WRITES: (prim(bool)) => OPT,
    HS_ATOM_SHOULD_UPGRADE_CALLBACK: (field(arg(0), shouldUpgradeCallback) | native("%HttpServerShouldUpgrade%")) => OPT,
    NP_ATOM_U_EVENTS: (fresh(null)) => OPT,
    NP_ATOM_U_EVENTS_COUNT: (prim(num)) => OPT,
    NP_SYMBOL_SHAPE_MODE: (prim(bool)) => OPT,
    NP_ATOM_U_MAX_LISTENERS: (prim(undefined | num)) => OPT,
    NP_SYMBOL_K_CAPTURE: (prim(bool) | field(field(native("node:events.EventEmitter"), prototype), symbol(NP_SYMBOL_K_CAPTURE))) => OPT,
    HS_ATOM_U_CONNECTIONS: (prim(num)) => OPT,
    NP_SYMBOL_NET_ASYNC_ID: (prim(num)) => OPT,
    HS_ATOM_U_HANDLE: (prim(null)) => OPT,
    HS_ATOM_U_USING_WORKERS: (prim(bool)) => OPT,
    HS_ATOM_U_WORKERS: (fresh(Array.prototype)) => OPT,
    HS_ATOM_U_UNREF: (prim(bool)) => OPT,
    HS_ATOM_U_LISTENING_ID: (prim(num)) => OPT,
    SI_ATOM_ALLOW_HALF_OPEN: (prim(bool)) => OPT,
    HS_ATOM_PAUSE_ON_CONNECT: (prim(bool)) => OPT,
    HS_ATOM_NO_DELAY: (prim(bool)) => OPT,
    HS_ATOM_KEEP_ALIVE: (prim(bool)) => OPT,
    HS_ATOM_KEEP_ALIVE_INITIAL_DELAY: (prim(num)) => OPT,
    HS_ATOM_HIGH_WATER_MARK: (prim(num)) => OPT,
    NP_SYMBOL_HTTP_SERVER_STATE: (fresh(Object.prototype)) => PRIVATE_CHILD,
    NP_SYMBOL_HTTP_TRANSPORT: (fresh(Object.prototype)) => PRIVATE_CHILD,
    NP_SYMBOL_NATIVE_PAYLOAD => PAYLOAD_SLOT,
    HS_ATOM_HTTP_ALLOW_HALF_OPEN: (prim(bool)) => OPT,
    HS_ATOM_TIMEOUT: (prim(num)) => OPT,
    HS_ATOM_MAX_HEADERS_COUNT: (prim(null)) => OPT,
    HS_ATOM_MAX_REQUESTS_PER_SOCKET: (prim(num)) => OPT,
    NP_SYMBOL_HTTP_UNIQUE_HEADERS: (fresh(Set.prototype) | prim(null)) => OPT,
], realm = ["node:http.Server", "node:http.createServer", "node:https.Server", "node:https.createServer"]);
