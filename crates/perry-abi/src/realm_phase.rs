//! The two phases of the realm global's population, as one declaration.
//!
//! The realm global is born on a static layout: every builtin key and its
//! attributes are declared before anything is bound. The population binds
//! the declared slots in two phases. Phase A, the core, is what a program
//! pays at its first touch of the realm; phase B, the rest, runs before
//! anything can observe one of its slots: the global object as a value, a
//! name of [`REALM_REST_GLOBALS`], an unknown name, any store.
//!
//! Both sides read this file and nothing else decides a phase:
//! * the runtime binds a declared name in phase B iff [`realm_rest_global`]
//!   (`perry-runtime`, `object/global_this/populate.rs`);
//! * the compiler reads a named global through the core entry
//!   (`js_get_global_core`) iff [`realm_core_global`], and through the full
//!   entry (`js_get_global_this`) otherwise (`perry-codegen`,
//!   `expr/property_get/globalget.rs`).
//!
//! The three lists partition the global's declared keys (a runtime test,
//! `two_phase_tests::phase_lists_partition_the_declared_keys`). The phase of
//! a name is no part of its `#[realm]` declaration: the facts built from it
//! do not know when a slot is bound. Runtime population rows derive their
//! phase flags from these lists at compile time.

/// One list of names, three ways: the slice (tests and const classification),
/// the names joined by spaces (a loop over them in the runtime: one string,
/// no table of relocated pointers in the binary) and the membership test (a
/// `match` on the name).
macro_rules! realm_names {
    ($(#[$doc:meta])* $list:ident, $joined:ident, $(#[$member_attr:meta])* $member:ident: $($name:literal)*) => {
        $(#[$doc])*
        pub const $list: &[&str] = &[$($name),*];
        /// The same names in the same order, each followed by one space.
        pub const $joined: &str = concat!($($name, " "),*);
        /// Is `name` one of them?
        $(#[$member_attr])*
        pub fn $member(name: &str) -> bool {
            matches!(name, $($name)|*)
        }
    };
}

realm_names! {
    /// Declared data names phase B binds. Reading one, by any path, runs
    /// phase B first. The namespaces not yet born at observation (`Atomics`,
    /// `Intl`, `WebAssembly`, `Temporal`), the Performance interfaces, and
    /// node's `Buffer`, whose constructor is the agent's `node:buffer` value
    /// rather than a realm-allocated constructor. Every builtin family is
    /// bound in phase A and born at its first observation (LAZY2 step 2).
    REALM_REST_GLOBALS, REALM_REST_NAMES,
    // Only a phase of a two-phase realm asks (the runtime's `.perry_tail`).
    #[cfg_attr(target_os = "linux", unsafe(link_section = ".perry_tail.realm_rest_global"))]
    #[inline(never)]
    realm_rest_global:
        "Atomics" "Intl" "WebAssembly" "Temporal" "PerformanceEntry" "PerformanceMark"
        "PerformanceMeasure" "PerformanceObserver" "PerformanceObserverEntryList"
        "PerformanceResourceTiming" "Buffer"
}

realm_names! {
    /// Declared names phase A binds that are never read through the core
    /// entry: the global object itself (a value that shows every slot) and
    /// the accessors (their getters run with the global as `this`).
    REALM_VALUE_GLOBALS, REALM_VALUE_NAMES, realm_value_global:
        "globalThis" "global" "localStorage" "sessionStorage" "crypto" "navigator" "performance"
}

realm_names! {
    /// Declared data names phase A binds: the only names a compiled static
    /// read may reach through the core entry (`js_get_global_core`). Every
    /// other name (phase B's, the global itself, an accessor, a name the
    /// layout does not declare) is read through the full entry.
    REALM_CORE_GLOBALS, REALM_CORE_NAMES, realm_core_global:
        "Array" "Object" "String" "Number" "Boolean" "Function" "RegExp" "Error" "TypeError"
        "RangeError" "SyntaxError" "ReferenceError" "EvalError" "URIError" "AggregateError"
        "Symbol" "Promise" "Map" "Set" "WeakMap" "WeakSet" "WeakRef" "Proxy" "BigInt"
        "Date" "Uint8Array" "Int8Array" "Uint16Array" "Int16Array" "Uint32Array" "Int32Array"
        "Float16Array" "Float32Array" "Float64Array" "Uint8ClampedArray" "BigInt64Array"
        "BigUint64Array" "ArrayBuffer" "SharedArrayBuffer" "DataView" "TextEncoder" "TextDecoder" "TextEncoderStream"
        "TextDecoderStream" "CompressionStream" "DecompressionStream" "ReadableStream"
        "ReadableStreamDefaultController" "ReadableStreamDefaultReader"
        "ReadableByteStreamController" "ReadableStreamBYOBReader" "ReadableStreamBYOBRequest"
        "WritableStream" "WritableStreamDefaultController" "WritableStreamDefaultWriter"
        "TransformStream" "TransformStreamDefaultController" "Navigator" "URL" "URLSearchParams"
        "URLPattern" "AbortController" "AbortSignal" "EventTarget" "Crypto" "CryptoKey" "SubtleCrypto"
        "Event" "CustomEvent" "MessageEvent" "CloseEvent" "ErrorEvent" "DOMException"
        "FormData" "Blob" "File" "Headers"
        "Request" "Response" "MessageChannel" "MessagePort" "BroadcastChannel" "Storage"
        "WebSocket" "FinalizationRegistry" "DisposableStack" "AsyncDisposableStack" "SuppressedError" "Iterator" "eval"
        "fetch" "structuredClone" "atob" "btoa" "setTimeout" "clearTimeout" "setInterval"
        "clearInterval" "setImmediate" "clearImmediate" "queueMicrotask" "gc" "parseInt"
        "parseFloat" "isNaN" "isFinite" "encodeURI" "decodeURI" "encodeURIComponent"
        "decodeURIComponent" "escape" "unescape" "console" "process" "Math" "JSON" "Reflect"
        "Performance" "NaN" "Infinity" "undefined"
}

/// The realm global's declared keys in declaration order: key `i` is the
/// global object's own key at position `i` of its static layout, and so its
/// inline slot `i` (`perry-runtime` `object/runtime_layouts/global_atoms.rs`,
/// `GLOBAL_OBJECT`, whose key list a runtime test checks against this one).
/// The one declaration of a global's
/// position: the runtime reads it for a slot ([`realm_global_position`]), and
/// the compiler colours a declared data global the program reads at it (DYNP2
/// step 5 rule 1: the read loads that slot of the global binding object an
/// agent pointer slot names).
pub const REALM_GLOBAL_KEYS: [&str; 139] = [
    "globalThis",
    "global",
    "Array",
    "Object",
    "String",
    "Number",
    "Boolean",
    "Function",
    "RegExp",
    "Date",
    "Error",
    "TypeError",
    "RangeError",
    "SyntaxError",
    "ReferenceError",
    "EvalError",
    "URIError",
    "AggregateError",
    "Symbol",
    "Promise",
    "Map",
    "Set",
    "WeakMap",
    "WeakSet",
    "WeakRef",
    "Proxy",
    "BigInt",
    "Uint8Array",
    "Int8Array",
    "Uint16Array",
    "Int16Array",
    "Uint32Array",
    "Int32Array",
    "Float16Array",
    "Float32Array",
    "Float64Array",
    "Uint8ClampedArray",
    "BigInt64Array",
    "BigUint64Array",
    "ArrayBuffer",
    "SharedArrayBuffer",
    "DataView",
    "TextEncoder",
    "TextDecoder",
    "TextEncoderStream",
    "TextDecoderStream",
    "CompressionStream",
    "DecompressionStream",
    "ReadableStream",
    "ReadableStreamDefaultController",
    "ReadableStreamDefaultReader",
    "ReadableByteStreamController",
    "ReadableStreamBYOBReader",
    "ReadableStreamBYOBRequest",
    "WritableStream",
    "WritableStreamDefaultController",
    "WritableStreamDefaultWriter",
    "TransformStream",
    "TransformStreamDefaultController",
    "Navigator",
    "URL",
    "URLSearchParams",
    "URLPattern",
    "AbortController",
    "AbortSignal",
    "EventTarget",
    "Crypto",
    "CryptoKey",
    "SubtleCrypto",
    "Event",
    "CustomEvent",
    "MessageEvent",
    "CloseEvent",
    "ErrorEvent",
    "DOMException",
    "FormData",
    "Blob",
    "File",
    "Headers",
    "Request",
    "Response",
    "MessageChannel",
    "MessagePort",
    "BroadcastChannel",
    "Storage",
    "localStorage",
    "sessionStorage",
    "WebSocket",
    "FinalizationRegistry",
    "DisposableStack",
    "AsyncDisposableStack",
    "SuppressedError",
    "Iterator",
    "Buffer",
    "eval",
    "fetch",
    "structuredClone",
    "atob",
    "btoa",
    "setTimeout",
    "clearTimeout",
    "setInterval",
    "clearInterval",
    "setImmediate",
    "clearImmediate",
    "queueMicrotask",
    "gc",
    "parseInt",
    "parseFloat",
    "isNaN",
    "isFinite",
    "encodeURI",
    "decodeURI",
    "encodeURIComponent",
    "decodeURIComponent",
    "escape",
    "unescape",
    "console",
    "process",
    "Math",
    "JSON",
    "Reflect",
    "Atomics",
    "Intl",
    "WebAssembly",
    "Temporal",
    "performance",
    "Performance",
    "PerformanceEntry",
    "PerformanceMark",
    "PerformanceMeasure",
    "PerformanceObserver",
    "PerformanceObserverEntryList",
    "PerformanceResourceTiming",
    "crypto",
    "navigator",
    "NaN",
    "Infinity",
    "undefined",
];

/// The position (inline slot) of the realm global's declared key `name`.
pub const fn realm_global_position(name: &str) -> Option<u32> {
    let name = name.as_bytes();
    let mut i = 0;
    while i < REALM_GLOBAL_KEYS.len() {
        let key = REALM_GLOBAL_KEYS[i].as_bytes();
        if key.len() == name.len() {
            let mut j = 0;
            while j < key.len() && key[j] == name[j] {
                j += 1;
            }
            if j == key.len() {
                return Some(i as u32);
            }
        }
        i += 1;
    }
    None
}

/// A declared DATA global with its declared position: a name of
/// [`REALM_CORE_GLOBALS`] or [`REALM_REST_GLOBALS`], never the global object
/// itself and never an accessor ([`REALM_VALUE_GLOBALS`]). The only names a
/// compiled global read loads from the global binding object's slot.
pub fn realm_data_global(name: &str) -> Option<u32> {
    if realm_value_global(name) || !(realm_core_global(name) || realm_rest_global(name)) {
        return None;
    }
    realm_global_position(name)
}

/// A declared ACCESSOR global with its declared position: a name of
/// [`REALM_VALUE_GLOBALS`] other than the global object itself (`globalThis`,
/// `global`). Phase A binds its slot to the accessor pair, so a compiled
/// static read calls the pair's getter on the core realm
/// (`js_global_accessor_get`) without completing the realm.
pub fn realm_accessor_global(name: &str) -> Option<u32> {
    if !realm_value_global(name) || matches!(name, "globalThis" | "global") {
        return None;
    }
    realm_global_position(name)
}

/// The word a phase-B slot holds from the global's birth until phase B binds
/// it, in a program compiled in check mode (`PERRY_VERIFY_FACTS=1`): a word of
/// the runtime-internal `0x7FFE` space with a payload of its own. It is no JS
/// value, not `undefined`, and not the hole or the absent marker, so a reader
/// that sees it can only have skipped phase B: check mode reports that read
/// and exits with 86. Outside check mode the slot is born `undefined`.
pub const REALM_UNBOUND_POISON: u64 = 0x7FFE_0000_B0B0_0B0B;

#[cfg(test)]
#[path = "realm_phase_tests.rs"]
mod tests;
