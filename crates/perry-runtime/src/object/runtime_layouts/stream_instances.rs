//! Native instance layouts of node's emitter and stream classes (object
//! model §3.2). A layout names its class's sealed runtime prototype, so a
//! direct `new X()` is born on it with no prototype link to stamp. The key
//! sequence is node's enumeration order; slots are prefix-stable: Duplex and
//! Transform keep Readable's slots, and every stream keeps the emitter's
//! three. Members node creates only when an option or a listener asks for
//! them are optional: their slot holds the hole until filled, and the key is
//! absent meanwhile (`key_view`). A fill appends, as node's `[[Set]]` does
//! (`key_view::fill_hole`).
use super::*;

runtime_atom!(
    SI_ATOM_U_READABLE_STATE,
    "_readableState",
    "5f7265616461626c655374617465"
);
runtime_atom!(
    SI_ATOM_U_WRITABLE_STATE,
    "_writableState",
    "5f7772697461626c655374617465"
);
runtime_atom!(
    SI_ATOM_ALLOW_HALF_OPEN,
    "allowHalfOpen",
    "616c6c6f7748616c664f70656e"
);
runtime_atom!(SI_ATOM_U_CONSTRUCT, "_construct", "5f636f6e737472756374");

runtime_prototype_family!(
    WRITABLE_PROTO_FAMILY = INTRINSIC_SERIAL_WRITABLE_PROTOTYPE,
    TRANSFORM_PROTO_FAMILY = INTRINSIC_SERIAL_TRANSFORM_PROTOTYPE,
);

const OPT: u8 = crate::object::key_attrs::ENTRY_OPTIONAL;

/// The slots every emitter and stream layout shares.
pub(crate) mod emitter_slot {
    pub(crate) const EVENTS: u32 = 0;
    pub(crate) const EVENTS_COUNT: u32 = 1;
    pub(crate) const MAX_LISTENERS: u32 = 2;
    pub(crate) const SHAPE_MODE: u32 = 3;
    pub(crate) const CAPTURE: u32 = 4;
}

/// Readable's slots, which Duplex and Transform keep.
pub(crate) mod readable_slot {
    pub(crate) const STATE: u32 = 5;
    pub(crate) const READ: u32 = 6;
    pub(crate) const DESTROY: u32 = 7;
    pub(crate) const CONSTRUCT: u32 = 8;
}

/// Writable's own slots (a Writable is not a Duplex prefix).
pub(crate) mod writable_slot {
    pub(crate) const STATE: u32 = 5;
    pub(crate) const WRITE: u32 = 6;
    pub(crate) const WRITEV: u32 = 7;
    pub(crate) const DESTROY: u32 = 8;
    pub(crate) const FINAL: u32 = 9;
    pub(crate) const CONSTRUCT: u32 = 10;
}

/// Duplex's slots past Readable's; Transform keeps them.
pub(crate) mod duplex_slot {
    pub(crate) const WRITABLE_STATE: u32 = 9;
    pub(crate) const ALLOW_HALF_OPEN: u32 = 10;
    pub(crate) const WRITE: u32 = 11;
    pub(crate) const WRITEV: u32 = 12;
    pub(crate) const FINAL: u32 = 13;
    pub(crate) const TRANSFORM: u32 = 14;
    pub(crate) const FLUSH: u32 = 15;
    pub(crate) const TRANSFORM_CALLBACK: u32 = 16;
}

// `new EventEmitter()`: node's `EventEmitter.init`.
// The public initializer receives the object before any of these own keys exist.
runtime_layout!(
    EVENT_EMITTER,
    0x53490001,
    0,
    &raw const EVENT_EMITTER_PROTO_FAMILY,
    [
        NP_ATOM_U_EVENTS: (fresh(null)) @ emitter_slot::EVENTS => OPT,
        NP_ATOM_U_EVENTS_COUNT: (prim(num)) @ emitter_slot::EVENTS_COUNT => OPT,
        NP_SYMBOL_SHAPE_MODE: (prim(bool)) @ emitter_slot::SHAPE_MODE => OPT,
        NP_ATOM_U_MAX_LISTENERS: (prim(undefined | num)) @ emitter_slot::MAX_LISTENERS => OPT,
        NP_SYMBOL_K_CAPTURE: (prim(bool) | field(field(native("node:events.EventEmitter"), prototype), symbol(NP_SYMBOL_K_CAPTURE))) @ emitter_slot::CAPTURE => OPT,
    ],
    realm = ["node:events.EventEmitter"]
);

// The legacy `new Stream()`: `EE.call(this, opts)` on `Stream.prototype`.
runtime_layout!(
    LEGACY_STREAM,
    0x53490002,
    0,
    &raw const STREAM_PROTO_FAMILY,
    [
        NP_ATOM_U_EVENTS: (fresh(null)) @ emitter_slot::EVENTS,
        NP_ATOM_U_EVENTS_COUNT: (prim(num)) @ emitter_slot::EVENTS_COUNT,
        NP_SYMBOL_SHAPE_MODE: (prim(bool)) @ emitter_slot::SHAPE_MODE,
        NP_ATOM_U_MAX_LISTENERS: (prim(undefined | num)) @ emitter_slot::MAX_LISTENERS,
        NP_SYMBOL_K_CAPTURE: (prim(bool) | field(field(native("node:events.EventEmitter"), prototype), symbol(NP_SYMBOL_K_CAPTURE))) @ emitter_slot::CAPTURE,
    ],
    realm = ["node:stream.Stream"]
);

// `new Readable(opts)`: `_eventsCount` comes with the first listener.
runtime_layout!(READABLE, untyped, 0x53490003, 0, &raw const READABLE_PROTO_FAMILY, [
    NP_ATOM_U_EVENTS @ emitter_slot::EVENTS,
    SI_ATOM_U_READABLE_STATE @ readable_slot::STATE,
    NP_ATOM_U_READ @ readable_slot::READ => OPT,
    NP_ATOM_U_DESTROY @ readable_slot::DESTROY => OPT,
    SI_ATOM_U_CONSTRUCT @ readable_slot::CONSTRUCT => OPT,
    NP_SYMBOL_SHAPE_MODE: (prim(bool)) @ emitter_slot::SHAPE_MODE,
    NP_ATOM_U_MAX_LISTENERS: (prim(undefined | num)) @ emitter_slot::MAX_LISTENERS,
    NP_SYMBOL_K_CAPTURE: (prim(bool) | field(field(native("node:events.EventEmitter"), prototype), symbol(NP_SYMBOL_K_CAPTURE))) @ emitter_slot::CAPTURE,
    NP_ATOM_U_EVENTS_COUNT @ emitter_slot::EVENTS_COUNT => OPT,
], realm = ["node:stream.Readable"]);

// `new Writable(opts)`.
runtime_layout!(WRITABLE, untyped, 0x53490004, 0, &raw const WRITABLE_PROTO_FAMILY, [
    NP_ATOM_U_EVENTS @ emitter_slot::EVENTS,
    SI_ATOM_U_WRITABLE_STATE @ writable_slot::STATE,
    NP_ATOM_U_WRITE @ writable_slot::WRITE => OPT,
    NP_ATOM_U_WRITEV @ writable_slot::WRITEV => OPT,
    NP_ATOM_U_DESTROY @ writable_slot::DESTROY => OPT,
    NP_ATOM_U_FINAL @ writable_slot::FINAL => OPT,
    SI_ATOM_U_CONSTRUCT @ writable_slot::CONSTRUCT => OPT,
    NP_SYMBOL_SHAPE_MODE: (prim(bool)) @ emitter_slot::SHAPE_MODE,
    NP_ATOM_U_MAX_LISTENERS: (prim(undefined | num)) @ emitter_slot::MAX_LISTENERS,
    NP_SYMBOL_K_CAPTURE: (prim(bool) | field(field(native("node:events.EventEmitter"), prototype), symbol(NP_SYMBOL_K_CAPTURE))) @ emitter_slot::CAPTURE,
    NP_ATOM_U_EVENTS_COUNT @ emitter_slot::EVENTS_COUNT => OPT,
], realm = ["node:stream.Writable"]);

// `new Duplex(opts)`: Readable's slots, then the writable side's.
runtime_layout!(DUPLEX, untyped, 0x53490005, 0, &raw const DUPLEX_PROTO_FAMILY, [
    NP_ATOM_U_EVENTS @ emitter_slot::EVENTS,
    SI_ATOM_U_READABLE_STATE @ readable_slot::STATE,
    SI_ATOM_U_WRITABLE_STATE @ duplex_slot::WRITABLE_STATE,
    SI_ATOM_ALLOW_HALF_OPEN @ duplex_slot::ALLOW_HALF_OPEN,
    NP_ATOM_U_READ @ readable_slot::READ => OPT,
    NP_ATOM_U_WRITE @ duplex_slot::WRITE => OPT,
    NP_ATOM_U_WRITEV @ duplex_slot::WRITEV => OPT,
    NP_ATOM_U_DESTROY @ readable_slot::DESTROY => OPT,
    NP_ATOM_U_FINAL @ duplex_slot::FINAL => OPT,
    SI_ATOM_U_CONSTRUCT @ readable_slot::CONSTRUCT => OPT,
    NP_SYMBOL_SHAPE_MODE: (prim(bool)) @ emitter_slot::SHAPE_MODE,
    NP_ATOM_U_MAX_LISTENERS: (prim(undefined | num)) @ emitter_slot::MAX_LISTENERS,
    NP_SYMBOL_K_CAPTURE: (prim(bool) | field(field(native("node:events.EventEmitter"), prototype), symbol(NP_SYMBOL_K_CAPTURE))) @ emitter_slot::CAPTURE,
    NP_ATOM_U_EVENTS_COUNT @ emitter_slot::EVENTS_COUNT => OPT,
], realm = ["node:stream.Duplex"]);

// `new Transform(opts)`: Duplex's slots, then the transform hooks, which
// node sets before its `prefinish` listener creates `_eventsCount`.
runtime_layout!(TRANSFORM, untyped, 0x53490006, 0, &raw const TRANSFORM_PROTO_FAMILY, [
    NP_ATOM_U_EVENTS @ emitter_slot::EVENTS,
    SI_ATOM_U_READABLE_STATE @ readable_slot::STATE,
    SI_ATOM_U_WRITABLE_STATE @ duplex_slot::WRITABLE_STATE,
    SI_ATOM_ALLOW_HALF_OPEN @ duplex_slot::ALLOW_HALF_OPEN,
    NP_ATOM_U_READ @ readable_slot::READ => OPT,
    NP_ATOM_U_WRITE @ duplex_slot::WRITE => OPT,
    NP_ATOM_U_WRITEV @ duplex_slot::WRITEV => OPT,
    NP_ATOM_U_DESTROY @ readable_slot::DESTROY => OPT,
    NP_ATOM_U_FINAL @ duplex_slot::FINAL => OPT,
    SI_ATOM_U_CONSTRUCT @ readable_slot::CONSTRUCT => OPT,
    NP_SYMBOL_SHAPE_MODE: (prim(bool)) @ emitter_slot::SHAPE_MODE,
    NP_ATOM_U_MAX_LISTENERS: (prim(undefined | num)) @ emitter_slot::MAX_LISTENERS,
    NP_SYMBOL_K_CAPTURE: (prim(bool) | field(field(native("node:events.EventEmitter"), prototype), symbol(NP_SYMBOL_K_CAPTURE))) @ emitter_slot::CAPTURE,
    // The layout initializes this key. Subsequent _write and _read calls
    // use ordinary symbol operations on their supplied receiver.
    NP_SYMBOL_TRANSFORM_CALLBACK: (prim(null)) @ duplex_slot::TRANSFORM_CALLBACK,
    NP_ATOM_U_TRANSFORM @ duplex_slot::TRANSFORM => OPT,
    NP_ATOM_U_FLUSH @ duplex_slot::FLUSH => OPT,
    NP_ATOM_U_EVENTS_COUNT @ emitter_slot::EVENTS_COUNT => OPT,
], realm = ["node:stream.Transform"]);

// `new PassThrough(opts)`: Transform's slots on `PassThrough.prototype`.
runtime_layout!(PASSTHROUGH, untyped, 0x53490008, 0, &raw const PASSTHROUGH_PROTO_FAMILY, [
    NP_ATOM_U_EVENTS @ emitter_slot::EVENTS,
    SI_ATOM_U_READABLE_STATE @ readable_slot::STATE,
    SI_ATOM_U_WRITABLE_STATE @ duplex_slot::WRITABLE_STATE,
    SI_ATOM_ALLOW_HALF_OPEN @ duplex_slot::ALLOW_HALF_OPEN,
    NP_ATOM_U_READ @ readable_slot::READ => OPT,
    NP_ATOM_U_WRITE @ duplex_slot::WRITE => OPT,
    NP_ATOM_U_WRITEV @ duplex_slot::WRITEV => OPT,
    NP_ATOM_U_DESTROY @ readable_slot::DESTROY => OPT,
    NP_ATOM_U_FINAL @ duplex_slot::FINAL => OPT,
    SI_ATOM_U_CONSTRUCT @ readable_slot::CONSTRUCT => OPT,
    NP_SYMBOL_SHAPE_MODE: (prim(bool)) @ emitter_slot::SHAPE_MODE,
    NP_ATOM_U_MAX_LISTENERS: (prim(undefined | num)) @ emitter_slot::MAX_LISTENERS,
    NP_SYMBOL_K_CAPTURE: (prim(bool) | field(field(native("node:events.EventEmitter"), prototype), symbol(NP_SYMBOL_K_CAPTURE))) @ emitter_slot::CAPTURE,
    // The layout initializes this key. Subsequent _write and _read calls
    // use ordinary symbol operations on their supplied receiver.
    NP_SYMBOL_TRANSFORM_CALLBACK: (prim(null)) @ duplex_slot::TRANSFORM_CALLBACK,
    NP_ATOM_U_TRANSFORM @ duplex_slot::TRANSFORM => OPT,
    NP_ATOM_U_FLUSH @ duplex_slot::FLUSH => OPT,
    NP_ATOM_U_EVENTS_COUNT @ emitter_slot::EVENTS_COUNT => OPT,
], realm = ["node:stream.PassThrough"]);

// A stream's `_events`: node's constructors preset it (`this._events ??= {
// close: undefined, ... }`) before `EventEmitter.init`, an ordinary object of
// `Object.prototype` with the commonly listened events as own keys holding
// `undefined`. The layout-selected birth writes that value to each preset.
// Registration and removal resolve the receiver's current _events map and
// the supplied event key. Those ordinary property writes can store a
// listener, a listener array or undefined.
runtime_atom!(SE_ATOM_CLOSE, "close", "636c6f7365");
runtime_atom!(reuse SE_ATOM_ERROR, "error", "6572726f72");
runtime_atom!(SE_ATOM_DATA, "data", "64617461");
runtime_atom!(SE_ATOM_PREFINISH, "prefinish", "70726566696e697368");
runtime_atom!(SE_ATOM_FINISH, "finish", "66696e697368");
runtime_atom!(SE_ATOM_DRAIN, "drain", "647261696e");

// Readable's (and IncomingMessage's) preset.
runtime_layout!(
    STREAM_EVENTS_READABLE,
    0x53450001,
    0,
    crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
    [
        SE_ATOM_CLOSE: (prim(undefined)),
        SE_ATOM_ERROR: (prim(undefined)),
        SE_ATOM_DATA: (prim(undefined)),
        NP_ATOM_END: (prim(undefined)),
        NP_ATOM_READABLE: (prim(undefined))
    ],
    // Every program that births a stream's state (READABLE_STATE,
    // WRITABLE_STATE) reaches one of these owners.
    realm = [
        "node:stream.Readable",
        "node:stream.Writable",
        "node:stream.Duplex",
        "node:stream.Transform",
        "node:stream.PassThrough"
    ]
);

// Writable's preset.
runtime_layout!(
    STREAM_EVENTS_WRITABLE,
    0x53450002,
    0,
    crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
    [
        SE_ATOM_CLOSE: (prim(undefined)),
        SE_ATOM_ERROR: (prim(undefined)),
        SE_ATOM_PREFINISH: (prim(undefined)),
        SE_ATOM_FINISH: (prim(undefined)),
        SE_ATOM_DRAIN: (prim(undefined))
    ],
    // Every program that births a stream's state (READABLE_STATE,
    // WRITABLE_STATE) reaches one of these owners.
    realm = [
        "node:stream.Readable",
        "node:stream.Writable",
        "node:stream.Duplex",
        "node:stream.Transform",
        "node:stream.PassThrough"
    ]
);

// Duplex's preset (Transform, PassThrough, net.Socket): Writable's keys, then
// Readable's own.
runtime_layout!(
    STREAM_EVENTS_DUPLEX,
    0x53450003,
    0,
    crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
    [
        SE_ATOM_CLOSE: (prim(undefined)),
        SE_ATOM_ERROR: (prim(undefined)),
        SE_ATOM_PREFINISH: (prim(undefined)),
        SE_ATOM_FINISH: (prim(undefined)),
        SE_ATOM_DRAIN: (prim(undefined)),
        SE_ATOM_DATA: (prim(undefined)),
        NP_ATOM_END: (prim(undefined)),
        NP_ATOM_READABLE: (prim(undefined))
    ],
    // Every program that births a stream's state (READABLE_STATE,
    // WRITABLE_STATE) reaches one of these owners.
    realm = [
        "node:stream.Readable",
        "node:stream.Writable",
        "node:stream.Duplex",
        "node:stream.Transform",
        "node:stream.PassThrough"
    ]
);

// node's `OutgoingMessage` preset (ServerResponse, ClientRequest): its
// constructor's `this._events ??= { close, error, finish, prefinish, drain }`,
// in that order, an ordinary object of `Object.prototype`.
runtime_layout!(
    STREAM_EVENTS_OUTGOING,
    0x53450004,
    0,
    crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
    [
        SE_ATOM_CLOSE: (prim(undefined)),
        SE_ATOM_ERROR: (prim(undefined)),
        SE_ATOM_FINISH: (prim(undefined)),
        SE_ATOM_PREFINISH: (prim(undefined)),
        SE_ATOM_DRAIN: (prim(undefined))
    ],
    realm = [
        "node:http.ServerResponse",
        "node:http2.Http2ServerResponse.prototype",
        "node:http.OutgoingMessage",
        "node:http.ClientRequest"
    ]
);

// node's `_onceWrap` wrapper, `function wrapper(...args)` with its original
// set as `wrapper.listener`: the function's own keys after its intrinsic
// `length` (0) and `name` ("wrapper"). The wrapper's bag is born on it, so a
// `once` defines `listener` by one slot store.
runtime_atom!(reuse SE_ATOM_LENGTH, "length", "6c656e677468");
runtime_atom!(reuse SE_ATOM_NAME, "name", "6e616d65");
runtime_atom!(SE_ATOM_LISTENER, "listener", "6c697374656e6572");
runtime_atom!(SE_ATOM_WRAPPER, "wrapper", "77726170706572");
/// A function's `length` and `name`: read-only, not enumerable, configurable.
const SE_READ_ONLY: u8 =
    crate::object::key_attrs::ENTRY_NON_ENUMERABLE | crate::object::key_attrs::ENTRY_NON_WRITABLE;
runtime_layout!(
    STREAM_ONCE_WRAPPER,
    0x53450005,
    0,
    crate::object::layout_desc::LAYOUT_PROTO_NULL,
    [
        SE_ATOM_LENGTH: (prim(num)) => SE_READ_ONLY,
        SE_ATOM_NAME: (prim(str)) => SE_READ_ONLY,
        SE_ATOM_LISTENER: (arg(1)),
    ],
    // Every caller of `_onceWrap`: EventEmitter.prototype.once and
    // prependOnceListener, and the emitters whose natives add a once.
    realm = [
        "node:events.EventEmitter",
        "node:events.EventEmitter.prototype.once",
        "node:events.EventEmitter.prototype.prependOnceListener",
        "node:stream.Readable",
        "node:stream.Writable",
        "node:stream.Duplex",
        "node:stream.Transform",
        "node:stream.PassThrough",
        "node:http.IncomingMessage",
        "node:http2.Http2ServerRequest.prototype",
        "node:http.ServerResponse",
        "node:http2.Http2ServerResponse.prototype",
        "node:http.OutgoingMessage",
        "node:http.ClientRequest"
    ]
);

#[cfg(test)]
#[path = "stream_instances_tests.rs"]
mod tests;
