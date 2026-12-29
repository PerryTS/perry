//! NaN-boxing tag constants and shared type aliases.
//!
//! Every tag value here is part of the wire-level contract between the
//! Rust runtime, the LLVM IR emitter in `perry-codegen`, and any external
//! tooling that inspects compiled binaries. Renumbering any constant in
//! this file is an ABI break — keep them verbatim.

use std::sync::atomic::AtomicPtr;

/// Tag-marker for the singleton specials (undefined / null / true / false /
/// hole). 0x7FFC chosen so the first two mantissa bits are `11`: that keeps
/// it inside the qNaN encoding space (mantissa bit 51 set) while staying
/// distinct from the canonical qNaN 0x7FF8 the FPU produces from arithmetic
/// like `0/0` — code that wants to tell "Perry tagged" from "real NaN" can
/// gate on `top16 >= 0x7FFC` (see `JSValue::is_number` below).
///
/// #854: part of the NaN-boxing tag contract documented in CLAUDE.md.
/// Kept as a named constant even when no Rust code consults it directly —
/// codegen, doc references, and external tooling all match against the
/// numeric value.
pub(crate) const TAG_MARKER: u64 = 0x7FFC_0000_0000_0000;

/// Special singleton values
pub(crate) const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
pub(crate) const TAG_NULL: u64 = 0x7FFC_0000_0000_0002;
pub(crate) const TAG_FALSE: u64 = 0x7FFC_0000_0000_0003;
pub(crate) const TAG_TRUE: u64 = 0x7FFC_0000_0000_0004;

/// Issue #323: hole sentinel for sparse arrays. Slots in `new Array(n)` are
/// initialized to this value; reads through `js_array_get_f64` translate it
/// back to TAG_UNDEFINED so user code never observes the raw bits, while
/// `Object.keys` and the `in` operator inspect slots directly to distinguish a
/// hole from an explicit `undefined` write. Bits chosen in the same 0x7FFC
/// singleton namespace, distinct from UNDEFINED/NULL/FALSE/TRUE so a NaN-box
/// payload can never be mistaken for a hole.
pub(crate) const TAG_HOLE: u64 = 0x7FFC_0000_0000_0010;

/// TDZ (Temporal Dead Zone) sentinel. A lexical `let`/`const`/`class` binding
/// created at scope entry but not yet initialized holds this value in its box
/// cell. Reading it (via `js_box_get_bits`) throws a spec `ReferenceError`
/// ("Cannot access ... before initialization"). Chosen in the same 0x7FFC
/// singleton namespace, distinct from UNDEFINED/NULL/FALSE/TRUE/HOLE so no
/// legitimate NaN-box payload can ever be mistaken for a TDZ hole. Unlike a
/// hole, code never silently coerces it to `undefined` — the whole point is to
/// throw on any observation before the declaration is evaluated.
pub(crate) const TAG_TDZ: u64 = 0x7FFC_0000_0000_0011;

/// Pointer tag: 0x7FFD_XXXX_XXXX_XXXX (48 bits for pointer) - objects/arrays
pub(crate) const POINTER_TAG: u64 = 0x7FFD_0000_0000_0000;
pub const HANDLE_TAG: u64 = crate::codegen_abi::HANDLE_TAG;
pub(crate) const POINTER_MASK: u64 = 0x0000_FFFF_FFFF_FFFF;

/// `JSValue::is_reference` on raw bits: a `POINTER_TAG` heap word or a
/// `HANDLE_TAG` native handle id, i.e. every boxed JavaScript object
/// reference (#12540). The canonical test for a site with bits in hand.
#[inline(always)]
pub const fn is_reference_bits(bits: u64) -> bool {
    let top16 = bits >> 48;
    top16 == POINTER_TAG >> 48 || top16 == HANDLE_TAG >> 48
}

/// The `0x7FFE` band holds runtime-internal words only, never a JS value
/// (P3 B4b): a JS Number has one encoding, the plain double. The words are
/// the I32 slot words of an at-rest Array or an I32 field lane
/// (`layout_slot`, decoded by its accessor before a value leaves the
/// slot), overflow-table route markers, the bound-function inline-args
/// marker, class id and state captures, a method's home word
/// (`CLASS_PROTOTYPE_REF_FLAG`), key-attribute words and the async i32
/// control cells.
pub(crate) const INTERNAL_WORD_TAG: u64 = 0x7FFE_0000_0000_0000;

/// String pointer tag: 0x7FFF_XXXX_XXXX_XXXX (48 bits for string pointer)
pub(crate) const STRING_TAG: u64 = 0x7FFF_0000_0000_0000;

/// Small String Optimization (SSO). A string of length 0..=5 bytes
/// encodes inline in the 48-bit NaN-box payload instead of
/// allocating a `StringHeader`. Layout:
///
/// ```text
/// bits  63........48  47.....40  39...32 31..24 23..16 15..8  7..0
///       0x7FF9 tag    length     byte0   byte1  byte2  byte3  byte4
/// ```
///
/// Length in bits 40..=47 (0..=5 — 6 valid values, 3 bits would
/// suffice but we use a full byte for alignment). Data in bits
/// 0..=39 (5 bytes, little-endian by byte index — `byte0` is the
/// first character).
///
/// Why 5 bytes not 6: 6 bytes × 8 bits = 48 bits would fill the
/// entire payload leaving no room for length, forcing us to use 3
/// different tag values for length buckets or a null-terminator
/// convention (which breaks strings containing U+0000). Staying at
/// 5 bytes with one tag keeps decode simple: tag check + 40-bit
/// extract. Covers "id", "name", "age", "true", "false", "null",
/// single-byte ASCII, etc. — a large fraction of real-world JSON
/// keys and short values.
///
/// Strings with length > 5 fall through to the standard heap
/// `StringHeader` path; callers read-side use `is_string()` (which
/// accepts BOTH tags) + `string_bytes()` (which decodes either
/// form to a (ptr, len) slice view).
pub(crate) const SHORT_STRING_TAG: u64 = 0x7FF9_0000_0000_0000;
/// A growing string (`string::growing`): payload bit 47, then the address of
/// its cell shifted right by [`GROWING_STRING_ADDR_SHIFT`]. An inline string's
/// length byte is at most 5, so bit 47 tells the two apart. The shift is what
/// makes room for that bit: a Linux AArch64 address uses all 48.
pub(crate) const GROWING_STRING_TAG: u64 = SHORT_STRING_TAG | (1 << 47);
pub(crate) const GROWING_STRING_ADDR_SHIFT: u32 = 3;
pub(crate) const SHORT_STRING_LEN_SHIFT: u64 = 40;
// Length byte at bits 40..=47 (byte index 5 from LSB). Not
// 0x00FF_0000_0000_0000 — that would be byte 6, overlapping the
// tag.
pub(crate) const SHORT_STRING_LEN_MASK: u64 = 0x0000_FF00_0000_0000;
// Data bytes at bits 0..=39 (5 bytes, byte indices 0..=4 from LSB).
pub const SHORT_STRING_MAX_LEN: usize = 5;

/// BigInt pointer tag: 0x7FFA_XXXX_XXXX_XXXX (48 bits for bigint pointer)
pub(crate) const BIGINT_TAG: u64 = 0x7FFA_0000_0000_0000;

/// JS Handle tag: 0x7FFB_XXXX_XXXX_XXXX (48 bits for handle ID)
/// This is used by perry-jsruntime to reference V8 objects
pub(crate) const JS_HANDLE_TAG: u64 = 0x7FFB_0000_0000_0000;
pub(crate) const TAG_MASK: u64 = 0xFFFF_0000_0000_0000;

/// The read-only table x86-64 generated code reads its most frequent 64-bit
/// NaN-box operands from instead of encoding each as a `movabs` immediate
/// (`perry-codegen/src/inprocess/nanbox_operands.rs`). Its contents are
/// `perry_abi::NANBOX_OPERANDS`; codegen references it `hidden` from images
/// this archive is linked into, and never sees the values, so a wrong entry
/// here is a wrong operand in every compiled function that uses it (the test
/// below pins the named entries to this file's constants).
#[unsafe(no_mangle)]
pub static PERRY_NANBOX_OPERANDS: [u64; crate::codegen_abi::NANBOX_OPERANDS.len()] =
    crate::codegen_abi::NANBOX_OPERANDS;

// ----- JS handle function-pointer types (used by handle.rs FFI setters) -----

pub(crate) type JsHandleArrayGetFn = extern "C" fn(f64, i32) -> f64;
pub(crate) type JsHandleArrayLengthFn = extern "C" fn(f64) -> i32;
pub(crate) type JsHandleObjectGetPropertyFn = extern "C" fn(f64, *const i8, usize) -> f64;
pub(crate) type JsHandleToStringFn = extern "C" fn(f64) -> *mut crate::string::StringHeader;
pub(crate) type JsHandleCallMethodFn =
    unsafe extern "C" fn(f64, *const i8, usize, *const f64, usize) -> f64;
pub(crate) type JsNativeModuleJsLoaderFn =
    unsafe extern "C" fn(*const u8, usize, *const u8, usize) -> f64;
pub(crate) type JsNewFromHandleV8Fn = unsafe extern "C" fn(f64, *const f64, usize) -> f64;
/// Returns the JS spec `typeof` string discriminator for a V8 handle:
/// 1 = "function" (V8 callable), 0 = "object" (everything else — including arrays).
/// Negative values reserved for future use ("symbol" = 2 if V8 ever exposes it that way).
pub(crate) type JsHandleTypeofFn = unsafe extern "C" fn(f64) -> i32;
/// node:crypto module-method dispatcher (registered by perry-stdlib). Takes
/// `(method_name_ptr, method_name_len, args_ptr, args_len)` and returns the
/// NaN-boxed result. Lets a captured-then-called crypto method reach the
/// stdlib crypto impls, which this crate can't call directly. (#1577)
///
/// The impls throw, yet the pointer is `extern "C"`: under `panic = "abort"` a
/// call through a `C-unwind` pointer gets a pad that aborts on the throw.
pub(crate) type JsNativeCryptoDispatchFn =
    unsafe extern "C" fn(*const u8, usize, *const f64, usize) -> f64;
/// WebCrypto `crypto.subtle` namespace-method dispatcher (registered by
/// perry-stdlib). Kept separate from node:crypto because method names such as
/// `generateKey` overlap with top-level crypto APIs.
pub(crate) type JsNativeWebCryptoDispatchFn =
    unsafe extern "C" fn(*const u8, usize, *const f64, usize) -> f64;
/// node:zlib module-method dispatcher (registered by perry-stdlib). Same
/// shape and rationale as the crypto dispatcher above — lets a captured /
/// promisified zlib method (`const f = zlib.gzip; await f(buf)`) reach the
/// stdlib zlib FFIs since this crate cannot call them directly.
pub(crate) type JsNativeZlibDispatchFn =
    unsafe extern "C" fn(*const u8, usize, *const f64, usize) -> f64;
/// node:querystring module-method dispatcher (registered by perry-stdlib).
/// Same dependency-boundary pattern as crypto/zlib: captured callable exports
/// can reach the stdlib implementation without perry-runtime depending on it.
pub(crate) type JsNativeQuerystringDispatchFn =
    unsafe extern "C" fn(*const u8, usize, *const f64, usize) -> f64;
/// Bun TCP module dispatcher registered by perry-ext-net. It keeps the
/// runtime-to-extension dependency indirect for captured callable exports.
pub(crate) type JsNativeBunTcpDispatchFn =
    unsafe extern "C" fn(*const u8, usize, *const f64, usize) -> f64;
/// node:net export dispatcher registered by perry-ext-net (the only provider of
/// sockets and `isIP`) when a `net` namespace is materialized. Serves the
/// value-read forms (`require('net').connect(...)`, `const { isIP } = net`,
/// `new (net.Socket)()`) that never reach the static codegen table. (#10429)
pub(crate) type JsNativeNetDispatchFn =
    unsafe extern "C" fn(*const u8, usize, *const f64, usize) -> f64;
/// node:sqlite module-method/constructor dispatcher. Same dependency-boundary
/// pattern as crypto/zlib, with an extra construct flag so dynamic `new
/// DatabaseSync(...)` can reach the real stdlib constructor.
pub(crate) type JsNativeSqliteDispatchFn =
    unsafe extern "C" fn(*const u8, usize, *const f64, usize, i32) -> f64;
pub(crate) type JsNativeDomainDispatchFn =
    unsafe extern "C" fn(*const u8, usize, *const f64, usize) -> f64;
/// node:tls module-method dispatcher (registered by perry-stdlib). Same
/// dependency-boundary pattern as crypto/zlib/querystring: captured callable
/// exports and object-valued properties can reach the rustls-backed stdlib
/// implementation without perry-runtime depending on perry-stdlib.
pub(crate) type JsNativeTlsDispatchFn =
    unsafe extern "C" fn(*const u8, usize, *const f64, usize) -> f64;
/// node:http / node:https / node:http2 export dispatcher, owned by
/// perry-ext-http and registered by its namespace install (and by
/// perry-stdlib's startup under `external-http-server-pump`). Lets a captured /
/// aliased `createServer` (`const cs = createServer; cs(handler)`, or
/// `@hono/node-server`'s `const createServer = options.createServer ||
/// createServerHTTP`) reach the perry-ext-http impls. Unlike crypto/zlib
/// it also takes the module name so one callback can route http vs https vs
/// http2. Stays null when the http ext crate isn't linked. (#2533, #10428)
pub(crate) type JsNativeHttpDispatchFn =
    unsafe extern "C" fn(*const u8, usize, *const u8, usize, *const f64, usize) -> f64;
/// A dynamic-`new` dispatcher for a bound native constructor export value
/// (`async_hooks.AsyncLocalStorage` / `AsyncResource`). Takes
/// (class_name_ptr, class_name_len, args_ptr, args_len) and returns the
/// NaN-boxed instance.
pub(crate) type JsNativeEventsConstructFn =
    unsafe extern "C" fn(*const u8, usize, *const f64, usize) -> f64;

// ----- JS handle dispatch atomics (shared between handle.rs and consumers) -----

pub(crate) static JS_HANDLE_ARRAY_GET: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());
pub(crate) static JS_HANDLE_ARRAY_LENGTH: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());
pub(crate) static JS_HANDLE_OBJECT_GET_PROPERTY: AtomicPtr<()> =
    AtomicPtr::new(std::ptr::null_mut());
pub(crate) static JS_HANDLE_TO_STRING: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());
pub static JS_HANDLE_CALL_METHOD: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());
pub static JS_NATIVE_MODULE_JS_LOADER: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());
pub static JS_NEW_FROM_HANDLE_V8: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());
pub static JS_HANDLE_TYPEOF: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());
pub static JS_NATIVE_CRYPTO_DISPATCH: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());
pub static JS_NATIVE_WEBCRYPTO_DISPATCH: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());
pub static JS_NATIVE_ZLIB_DISPATCH: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());
pub static JS_NATIVE_QUERYSTRING_DISPATCH: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());
pub static JS_NATIVE_BUN_TCP_DISPATCH: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());
pub static JS_NATIVE_NET_DISPATCH: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());
pub static JS_NATIVE_SQLITE_DISPATCH: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());
pub static JS_NATIVE_DOMAIN_DISPATCH: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());
pub static JS_NATIVE_TLS_DISPATCH: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());
pub static JS_NATIVE_HTTP_DISPATCH: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());
// Module-level `events.*` helpers (`listenerCount`, `once`, `on`,
// `getEventListeners`, `get`/`setMaxListeners`, `addAbortListener`).
pub static JS_NATIVE_EVENTS_DISPATCH: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());
// Dynamic `new <bound async_hooks ctor>()` (e.g. `new maybeGlobalAsyncLocalStorage()`
// where the value came from `globalThis.AsyncLocalStorage = AsyncLocalStorage`).
// Registered by perry-stdlib at startup so a bound `async_hooks.AsyncLocalStorage` /
// `AsyncResource` export value constructed dynamically reaches the real handle
// constructor instead of falling through to the class_id=0 empty object. Takes
// (method_name_ptr, method_name_len, args_ptr, args_len), returns the NaN-boxed
// instance. Next.js standalone server startup blocker.
pub static JS_NATIVE_ASYNC_HOOKS_CONSTRUCT: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());
// Subclass-init hook for `class X extends <bound async_hooks.AsyncLocalStorage
// export>` reached through anything OTHER than the canonical bare
// `import { AsyncLocalStorage } from "node:async_hooks"` binding (a local
// alias, a namespace member, or a CJS destructured `require()`). Codegen
// already routes the canonical shape statically, straight to perry-stdlib's
// `js_async_local_storage_subclass_init` (declared as an extern symbol by
// codegen, which has no crate-dependency constraint); every other shape only
// resolves at runtime, inside `js_fetch_or_value_super` in THIS crate, which
// cannot depend on perry-stdlib (where the helper — and the `Handle` registry
// it needs — live). Registered by perry-stdlib at startup; stays null when
// stdlib isn't linked. Takes/returns the subclass instance (this_value) as a
// NaN-boxed f64, matching `js_async_local_storage_subclass_init`'s own
// signature. (#10625)
pub(crate) type JsNativeAsyncLocalStorageSubclassInitFn = unsafe extern "C" fn(f64) -> f64;
pub static JS_NATIVE_ASYNC_LOCAL_STORAGE_SUBCLASS_INIT: AtomicPtr<()> =
    AtomicPtr::new(std::ptr::null_mut());
/// `super(...args)` into a native module constructor whose state the
/// instance CARRIES (a native payload such as a node:zlib codec): the
/// constructor's in-place form initializes the receiver the derived `new`
/// allocated, which keeps the subclass prototype and its overrides. The
/// constructors live in perry-stdlib and the extension crates, which this
/// crate cannot call, so perry-stdlib installs its one router at startup.
/// (module ptr, len, export ptr, len, receiver, args ptr, len) -> the
/// receiver, or undefined when the export has no in-place constructor.
pub(crate) type JsNativeSubclassInitFn =
    unsafe extern "C" fn(*const u8, usize, *const u8, usize, f64, *const f64, usize) -> f64;
pub static JS_NATIVE_SUBCLASS_INIT: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());

#[cfg(test)]
mod nanbox_operand_tests {
    use super::*;

    #[test]
    fn the_operand_table_holds_this_files_tags() {
        let table = &PERRY_NANBOX_OPERANDS;
        let pointer_floor = POINTER_TAG + crate::codegen_abi::RECEIVER_HANDLE_FLOOR as u64;
        for (name, value) in [
            ("POINTER_TAG", POINTER_TAG),
            ("TAG_HOLE", TAG_HOLE),
            ("TAG_MASK", TAG_MASK),
            ("TAG_UNDEFINED", TAG_UNDEFINED),
            ("-TAG_UNDEFINED", TAG_UNDEFINED.wrapping_neg()),
            ("-POINTER_TAG", POINTER_TAG.wrapping_neg()),
            ("STRING_TAG", STRING_TAG),
            ("SHORT_STRING_TAG", SHORT_STRING_TAG),
            (
                "-(POINTER_TAG + handle floor)",
                pointer_floor.wrapping_neg(),
            ),
            ("TAG_TRUE", TAG_TRUE),
            ("INTERNAL_WORD_TAG", INTERNAL_WORD_TAG),
            ("BIGINT_TAG", BIGINT_TAG),
            ("TAG_TDZ", TAG_TDZ),
            ("TAG_FALSE", TAG_FALSE),
            ("TAG_NULL", TAG_NULL),
            ("TAG_MARKER", TAG_MARKER),
            ("canonical NaN", f64::NAN.to_bits()),
        ] {
            assert!(
                table.contains(&value),
                "PERRY_NANBOX_OPERANDS lost {name} ({value:#018x})"
            );
        }
        // The rest are `perry_abi`'s documented spans and site-word masks;
        // the table must hold exactly the list codegen maps operands to.
        assert_eq!(table, &crate::codegen_abi::NANBOX_OPERANDS);
    }
}
