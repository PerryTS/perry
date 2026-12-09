//! `globalThis.fetch` callable thunk.
//!
//! Split out of `global_this.rs` so the singleton installer stays under the
//! repository's 2,000-line lint gate.

use std::cell::Cell;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicPtr, Ordering};

#[derive(Clone, Copy)]
struct PendingFetchOptions {
    signal: f64,
    redirect: i32,
}

crate::perry_thread_local! {
    /// Options from the in-progress `fetch(url, init)` call, stashed so the
    /// stdlib `js_fetch_with_options` (whose 4-arg ABI predates them) can pick
    /// them up at entry without an ABI change.
    ///
    /// **This is a GC root, and must stay one (#7231).** The `AbortSignal` is
    /// a NaN-boxed heap object, and between the stash and
    /// `js_fetch_with_options`'s consume the argument lowering for the fetch
    /// call itself still runs and allocates. The window is short, but the
    /// cell is the only reference across it.
    static PENDING_FETCH_OPTIONS: Cell<PendingFetchOptions> = const { Cell::new(PendingFetchOptions {
        signal: f64::from_bits(crate::value::TAG_UNDEFINED),
        redirect: 0,
    }) };
}

/// Root + rewrite the stashed in-flight `fetch` `AbortSignal`.
pub(crate) fn scan_pending_fetch_signal_root_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    PENDING_FETCH_OPTIONS.with(|cell| {
        let mut options = cell.get();
        if visitor.visit_nanbox_f64_slot(&mut options.signal) {
            cell.set(options);
        }
    });
}

/// Stash the `signal` for the fetch call about to be dispatched. Set on the main
/// thread immediately before the fetch call and consumed at the start of
/// `js_fetch_with_options` — JS is single-threaded between those two points, so
/// there is no interleaving with another fetch. The runtime
/// `global_this_fetch_thunk` calls this for the dynamic/aliased fetch path; the
/// codegen `fetch(url, {static init})` fast path can emit it too.
#[unsafe(no_mangle)]
pub extern "C" fn js_fetch_set_pending_signal(signal: f64) {
    PENDING_FETCH_OPTIONS.with(|cell| {
        let mut options = cell.get();
        options.signal = signal;
        cell.set(options);
    });
}

/// Consume and clear the pending fetch signal, returning `undefined` when none
/// was set for this call (so a signal never leaks into a later signal-less
/// fetch on the same thread).
#[unsafe(no_mangle)]
pub extern "C" fn js_fetch_take_pending_signal() -> f64 {
    PENDING_FETCH_OPTIONS.with(|cell| {
        let mut options = cell.get();
        let signal = options.signal;
        options.signal = f64::from_bits(crate::value::TAG_UNDEFINED);
        cell.set(options);
        signal
    })
}

/// Validate and stash `RequestInit.redirect` for the immediately-following
/// `js_fetch_with_options` call. The string is read synchronously and only its
/// mode is retained, so the bridge itself needs no GC root.
#[unsafe(no_mangle)]
pub extern "C" fn js_fetch_set_pending_redirect(redirect: f64) {
    let mode = if redirect.to_bits() == crate::value::TAG_UNDEFINED {
        0
    } else {
        let value = crate::value::JSValue::from_bits(redirect.to_bits());
        if !value.is_string() {
            -1
        } else {
            let redirect =
                crate::value::js_nanbox_get_pointer(redirect) as *const crate::StringHeader;
            let len = unsafe { (*redirect).byte_len as usize };
            let bytes = unsafe { std::slice::from_raw_parts(redirect.add(1) as *const u8, len) };
            match bytes {
                b"follow" => 1,
                b"error" => 2,
                b"manual" => 3,
                _ => -1,
            }
        }
    };
    PENDING_FETCH_OPTIONS.with(|cell| {
        let mut options = cell.get();
        options.redirect = mode;
        cell.set(options);
    });
}

/// Consume and clear the pending redirect mode. An absent option returns 0 so
/// `fetch(Request)` can inherit the Request object's own redirect setting.
#[unsafe(no_mangle)]
pub extern "C" fn js_fetch_take_pending_redirect() -> i32 {
    PENDING_FETCH_OPTIONS.with(|cell| {
        let mut options = cell.get();
        let mode = options.redirect;
        options.redirect = 0;
        cell.set(options);
        mode
    })
}

/// Convert a fetch `RequestInfo` to the raw pointer ABI used by
/// `js_fetch_with_options`. A `URL` contributes its `href`; strings and native
/// `Request` handles keep their existing pointer/handle representation.
#[unsafe(no_mangle)]
pub extern "C" fn js_fetch_input_ptr(input: f64) -> i64 {
    let input_ptr = crate::value::js_nanbox_get_pointer(input);
    if crate::value::addr_class::is_small_handle(input_ptr as usize) {
        return input_ptr;
    }

    let href = crate::url_hooks::url_href_if_url(input);
    if href.to_bits() != crate::value::TAG_UNDEFINED {
        crate::value::js_nanbox_get_pointer(href)
    } else {
        input_ptr
    }
}

#[cfg(not(feature = "external-fetch-symbols"))]
const FETCH_REASON: &str =
    "fetch symbol from perry-stdlib not linked into this binary (runtime-only build)";

type FetchWithOptionsFn = unsafe extern "C" fn(
    *const crate::StringHeader,
    *const crate::StringHeader,
    *const crate::StringHeader,
    *const crate::StringHeader,
) -> *mut crate::promise::Promise;

type FetchBlobNewFn = unsafe extern "C" fn(f64, f64) -> f64;
type FetchFileNewFn = unsafe extern "C" fn(f64, f64, f64, f64) -> f64;
type FetchHeadersNewFn = extern "C" fn() -> f64;
type FetchHeadersInitFromValueFn = unsafe extern "C" fn(f64, f64) -> f64;
type FetchRequestNewFn = unsafe extern "C" fn(f64, f64) -> f64;
type FetchResponseNewFn =
    unsafe extern "C" fn(*const crate::StringHeader, f64, *const crate::StringHeader, f64) -> f64;
type FetchResponseStaticJsonFn =
    unsafe extern "C" fn(f64, f64, *const crate::StringHeader, f64) -> f64;
type FetchResponseStaticRedirectFn = unsafe extern "C" fn(*const crate::StringHeader, f64) -> f64;
type FetchResponseStaticErrorFn = extern "C" fn() -> f64;

static GLOBAL_FETCH_WITH_OPTIONS: AtomicPtr<()> = AtomicPtr::new(null_mut());
static GLOBAL_FETCH_BLOB_NEW: AtomicPtr<()> = AtomicPtr::new(null_mut());
static GLOBAL_FETCH_FILE_NEW: AtomicPtr<()> = AtomicPtr::new(null_mut());
static GLOBAL_FETCH_HEADERS_NEW: AtomicPtr<()> = AtomicPtr::new(null_mut());
static GLOBAL_FETCH_HEADERS_INIT_FROM_VALUE: AtomicPtr<()> = AtomicPtr::new(null_mut());
static GLOBAL_FETCH_REQUEST_NEW: AtomicPtr<()> = AtomicPtr::new(null_mut());
static GLOBAL_FETCH_RESPONSE_NEW: AtomicPtr<()> = AtomicPtr::new(null_mut());
static GLOBAL_FETCH_RESPONSE_STATIC_JSON: AtomicPtr<()> = AtomicPtr::new(null_mut());
static GLOBAL_FETCH_RESPONSE_STATIC_REDIRECT: AtomicPtr<()> = AtomicPtr::new(null_mut());
static GLOBAL_FETCH_RESPONSE_STATIC_ERROR: AtomicPtr<()> = AtomicPtr::new(null_mut());
static GLOBAL_FETCH_BODY_INIT_PTR: AtomicPtr<()> = AtomicPtr::new(null_mut());
/// #4965: perry-stdlib's `Headers` → `[name, value]` entries-JSON producer,
/// used by `res.setHeaders(headers)`. Registered separately from the fetch
/// constructors because the http-server crate (not the fetch crate) is the
/// consumer; routing through the always-linked runtime keeps http-server free
/// of a direct perry-stdlib symbol dependency (which would link-break a
/// stdlib-less build — the #5112 regression class).
static GLOBAL_HEADERS_ENTRIES_JSON: AtomicPtr<()> = AtomicPtr::new(null_mut());
/// perry-stdlib's `Headers` → flat `{name: value}` object-JSON producer, used by
/// the `fetch(url, { headers })` request path. A `Headers` instance is a
/// fetch-band registry *handle*, not a heap pointer, so feeding it straight to
/// `js_json_stringify` faults on the `gc_obj_type` back-read (the `claude -p`
/// SIGSEGV). Routing handle-band `headers` values here reads the registry
/// instead of dereferencing the id. Registered separately from the constructors
/// so a stdlib-less runtime build stays link-clean (the #5112 regression class).
static GLOBAL_HEADERS_OBJECT_JSON: AtomicPtr<()> = AtomicPtr::new(null_mut());

type HeadersEntriesJsonFn = extern "C" fn(f64) -> *mut crate::StringHeader;

/// Register the stdlib body-init coercion (`js_response_body_init_ptr`), which
/// drains a `ReadableStream` body to a `*const StringHeader` (and falls back to
/// the ordinary string coercion for non-stream values). Used by the
/// `Request`/`Response` thunks so a streamed request body (`@hono/node-server`
/// wraps the incoming body as a `ReadableStream`) resolves to its bytes instead
/// of a stringified stream handle id.
#[unsafe(no_mangle)]
pub extern "C" fn js_register_global_fetch_body_init_ptr(f: extern "C" fn(f64) -> i64) {
    GLOBAL_FETCH_BODY_INIT_PTR.store(f as *mut (), Ordering::Release);
}

/// Coerce a fetch body-init value to a `*const StringHeader`, draining a
/// `ReadableStream` body via the registered stdlib helper when present. Falls
/// back to the plain unified string coercion (unchanged behavior for string
/// bodies) when no helper is registered.
pub(crate) fn call_global_body_init_ptr(value: f64) -> *const crate::StringHeader {
    let f = GLOBAL_FETCH_BODY_INIT_PTR.load(Ordering::Acquire);
    if !f.is_null() {
        let func: extern "C" fn(f64) -> i64 = unsafe { std::mem::transmute(f) };
        return func(value) as *const crate::StringHeader;
    }
    crate::value::js_get_string_pointer_unified(value) as *const crate::StringHeader
}

/// The object-URL natives perry-stdlib owns (the Blob registry lives there):
/// `URL.createObjectURL`, `URL.revokeObjectURL` and `node:buffer.resolveObjectURL`, reached from the
/// realm's function values (the `URL` static and the namespace member), which
/// the runtime cannot link to the stdlib directly.
type ObjectUrlCreateFn = unsafe extern "C" fn(f64) -> *mut crate::StringHeader;
type ObjectUrlResolveFn = unsafe extern "C" fn(f64) -> f64;
type ObjectUrlRevokeFn = unsafe extern "C" fn(f64);
static OBJECT_URL_CREATE: AtomicPtr<()> = AtomicPtr::new(null_mut());
static OBJECT_URL_REVOKE: AtomicPtr<()> = AtomicPtr::new(null_mut());
static OBJECT_URL_RESOLVE: AtomicPtr<()> = AtomicPtr::new(null_mut());

#[unsafe(no_mangle)]
pub extern "C" fn js_register_object_url_fns(
    create: ObjectUrlCreateFn,
    resolve: ObjectUrlResolveFn,
    revoke: ObjectUrlRevokeFn,
) {
    OBJECT_URL_CREATE.store(create as *mut (), Ordering::Release);
    OBJECT_URL_RESOLVE.store(resolve as *mut (), Ordering::Release);
    OBJECT_URL_REVOKE.store(revoke as *mut (), Ordering::Release);
}

/// `URL.revokeObjectURL(url)` through the registered stdlib native.
pub(crate) fn call_url_revoke_object_url(url: f64) -> f64 {
    let f = OBJECT_URL_REVOKE.load(Ordering::Acquire);
    if f.is_null() {
        crate::stub_diag::perry_stub_warn("js_url_revoke_object_url", FETCH_REASON, None);
    } else {
        // NOT-A-JS-BODY: a native Rust helper registered by another crate.
        let func: ObjectUrlRevokeFn = unsafe { std::mem::transmute(f) };
        unsafe { func(url) };
    }
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// `URL.createObjectURL(blob)` through the registered stdlib native: the URL
/// string (a non-Blob throws its TypeError there).
pub(crate) fn call_url_create_object_url(blob: f64) -> f64 {
    let f = OBJECT_URL_CREATE.load(Ordering::Acquire);
    if f.is_null() {
        crate::stub_diag::perry_stub_warn("js_url_create_object_url", FETCH_REASON, None);
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    // NOT-A-JS-BODY: a native Rust helper registered by another crate.
    let func: ObjectUrlCreateFn = unsafe { std::mem::transmute(f) };
    let s = unsafe { func(blob) };
    f64::from_bits(crate::value::JSValue::string_ptr(s).bits())
}

crate::realm_decl! { "node:buffer.resolveObjectURL", effects = { coerce(arg(0), ToPrimitive); stores(fresh); returns(prim(undefined) | fresh(Blob.prototype)) } }
/// `resolveObjectURL(url)` through the registered stdlib native: a new Blob
/// or `undefined`.
/// The stdlib body (`js_buffer_resolve_object_url`) runs ToString on `url`
/// and returns `undefined` or a Blob it allocates, holding only bytes.
pub(crate) fn call_buffer_resolve_object_url(url: f64) -> f64 {
    let f = OBJECT_URL_RESOLVE.load(Ordering::Acquire);
    if f.is_null() {
        crate::stub_diag::perry_stub_warn("js_buffer_resolve_object_url", FETCH_REASON, None);
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    // NOT-A-JS-BODY: a native Rust helper registered by another crate.
    let func: ObjectUrlResolveFn = unsafe { std::mem::transmute(f) };
    unsafe { func(url) }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_register_global_fetch_with_options(f: FetchWithOptionsFn) {
    GLOBAL_FETCH_WITH_OPTIONS.store(f as *mut (), Ordering::Release);
}

/// The stdlib hook an `AbortSignal` abort must reach, for a build that does NOT
/// carry `external-fetch-symbols`.
///
/// `url::abort::notify_fetch_abort` used to declare `js_fetch_notify_signal_
/// aborted` as an `extern` under `#[cfg(feature = "external-fetch-symbols")]`
/// and do *nothing at all* otherwise — so in a default build, where the global
/// `fetch` is reached through `GLOBAL_FETCH_WITH_OPTIONS` rather than the
/// linked symbol, `controller.abort()` and an `AbortSignal.timeout` deadline
/// never reached the in-flight request and the fetch ran to completion. This is
/// the registered twin of that symbol, and it is what makes the two dispatch
/// modes agree.
pub type FetchNotifyAbortFn = extern "C" fn(i64);
static GLOBAL_FETCH_NOTIFY_ABORT: AtomicPtr<()> = AtomicPtr::new(null_mut());

#[unsafe(no_mangle)]
pub extern "C" fn js_register_global_fetch_notify_abort(f: FetchNotifyAbortFn) {
    GLOBAL_FETCH_NOTIFY_ABORT.store(f as *mut (), Ordering::Release);
}

/// Call the registered hook, if any. Used only on the non-`external-fetch-
/// symbols` path; the other one calls the linked symbol directly.
pub(crate) fn notify_fetch_abort_registered(signal_ptr: i64) {
    let f = GLOBAL_FETCH_NOTIFY_ABORT.load(Ordering::Acquire);
    if f.is_null() {
        return;
    }
    // SAFETY: the slot only ever holds a `FetchNotifyAbortFn` stored above.
    let func: FetchNotifyAbortFn = unsafe { std::mem::transmute(f) };
    func(signal_ptr);
}

#[unsafe(no_mangle)]
pub extern "C" fn js_register_global_fetch_constructors(
    blob_new: FetchBlobNewFn,
    file_new: FetchFileNewFn,
    headers_new: FetchHeadersNewFn,
    headers_init_from_value: FetchHeadersInitFromValueFn,
    request_new: FetchRequestNewFn,
    response_new: FetchResponseNewFn,
    response_static_json: FetchResponseStaticJsonFn,
    response_static_redirect: FetchResponseStaticRedirectFn,
    response_static_error: FetchResponseStaticErrorFn,
) {
    GLOBAL_FETCH_BLOB_NEW.store(blob_new as *mut (), Ordering::Release);
    GLOBAL_FETCH_FILE_NEW.store(file_new as *mut (), Ordering::Release);
    GLOBAL_FETCH_HEADERS_NEW.store(headers_new as *mut (), Ordering::Release);
    GLOBAL_FETCH_HEADERS_INIT_FROM_VALUE
        .store(headers_init_from_value as *mut (), Ordering::Release);
    GLOBAL_FETCH_REQUEST_NEW.store(request_new as *mut (), Ordering::Release);
    GLOBAL_FETCH_RESPONSE_NEW.store(response_new as *mut (), Ordering::Release);
    GLOBAL_FETCH_RESPONSE_STATIC_JSON.store(response_static_json as *mut (), Ordering::Release);
    GLOBAL_FETCH_RESPONSE_STATIC_REDIRECT
        .store(response_static_redirect as *mut (), Ordering::Release);
    GLOBAL_FETCH_RESPONSE_STATIC_ERROR.store(response_static_error as *mut (), Ordering::Release);
}

/// Codegen entry point for the `fetch(url, { headers })` request path: stringify
/// the already-evaluated `headers` value into the flat `{name:value}` JSON that
/// `js_fetch_with_options` parses, treating a `Headers` handle safely (no
/// dereference of a fetch-band id). Mirrors the runtime thunk's
/// `headers_init_json_ptr`; returned as an i64 `*const StringHeader` so the
/// codegen call site can pass it straight into `js_fetch_with_options`.
#[unsafe(no_mangle)]
pub extern "C" fn js_fetch_headers_to_json(headers: f64) -> i64 {
    headers_init_json_ptr(headers) as i64
}

#[cfg(feature = "external-fetch-symbols")]
unsafe fn call_fetch_with_options(
    url_ptr: *const crate::StringHeader,
    method_ptr: *const crate::StringHeader,
    body_ptr: *const crate::StringHeader,
    headers_json_ptr: *const crate::StringHeader,
) -> *mut crate::promise::Promise {
    unsafe extern "C" {
        fn js_fetch_with_options(
            url_ptr: *const crate::StringHeader,
            method_ptr: *const crate::StringHeader,
            body_ptr: *const crate::StringHeader,
            headers_json_ptr: *const crate::StringHeader,
        ) -> *mut crate::promise::Promise;
    }

    unsafe { js_fetch_with_options(url_ptr, method_ptr, body_ptr, headers_json_ptr) }
}

#[cfg(not(feature = "external-fetch-symbols"))]
unsafe fn call_fetch_with_options(
    url_ptr: *const crate::StringHeader,
    method_ptr: *const crate::StringHeader,
    body_ptr: *const crate::StringHeader,
    headers_json_ptr: *const crate::StringHeader,
) -> *mut crate::promise::Promise {
    let f = GLOBAL_FETCH_WITH_OPTIONS.load(Ordering::Acquire);
    if !f.is_null() {
        let func: FetchWithOptionsFn = std::mem::transmute(f);
        return unsafe { func(url_ptr, method_ptr, body_ptr, headers_json_ptr) };
    }
    crate::stub_diag::perry_stub_warn("js_fetch_with_options", FETCH_REASON, None);
    null_mut()
}

#[cfg(not(feature = "external-fetch-symbols"))]
fn warn_unregistered_fetch_symbol(name: &'static str) -> f64 {
    crate::stub_diag::perry_stub_warn(name, FETCH_REASON, None);
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

// When `external-fetch-symbols` is set, perry-stdlib's `web-fetch`
// implementations are statically linked into this binary — the same invariant
// `call_fetch_with_options` above relies on (and the same one perry's codegen
// fast path uses when it emits a direct `js_headers_new` call). In that build
// the fetch constructor wrappers below call those symbols directly instead of
// routing through the `GLOBAL_FETCH_*` registry. This keeps the registry-backed
// construction path (reflective `new Headers()` / `new Request()` via the class
// registry) consistent with the direct codegen path, and avoids a startup
// hazard where the registry pointer is observed null in the auto-optimized,
// bundled-runtime build even though `js_stdlib_init_dispatch` already stored it.
// The `not(external-fetch-symbols)` variants keep today's registry-load +
// no-op-stub-warn behavior for runtime-only builds (where these externs are not
// linked and a runtime stub provides the symbol instead).
#[cfg(feature = "external-fetch-symbols")]
unsafe extern "C" {
    fn js_blob_new(parts: f64, type_value: f64) -> f64;
    fn js_file_new(parts: f64, name: f64, type_value: f64, last_modified: f64) -> f64;
    fn js_headers_new() -> f64;
    fn js_headers_init_from_value(handle: f64, init: f64) -> f64;
    fn js_request_new_from_input(input: f64, init: f64) -> f64;
    fn js_response_new(
        body_ptr: *const crate::StringHeader,
        status: f64,
        status_text_ptr: *const crate::StringHeader,
        headers_handle: f64,
    ) -> f64;
    fn js_response_static_json(
        value: f64,
        init_status: f64,
        init_status_text_ptr: *const crate::StringHeader,
        headers_handle: f64,
    ) -> f64;
    fn js_response_static_redirect(url_ptr: *const crate::StringHeader, status: f64) -> f64;
    fn js_response_static_error() -> f64;
}

#[cfg(feature = "external-fetch-symbols")]
pub(super) fn call_global_blob_new(parts: f64, type_value: f64) -> f64 {
    unsafe { js_blob_new(parts, type_value) }
}

#[cfg(not(feature = "external-fetch-symbols"))]
pub(super) fn call_global_blob_new(parts: f64, type_value: f64) -> f64 {
    let f = GLOBAL_FETCH_BLOB_NEW.load(Ordering::Acquire);
    if !f.is_null() {
        // NOT-A-JS-BODY: a native Rust helper registered by another crate.
        let func: FetchBlobNewFn = unsafe { std::mem::transmute(f) };
        return unsafe { func(parts, type_value) };
    }
    warn_unregistered_fetch_symbol("js_blob_new")
}

#[cfg(feature = "external-fetch-symbols")]
pub(super) fn call_global_file_new(
    parts: f64,
    name: f64,
    type_value: f64,
    last_modified: f64,
) -> f64 {
    unsafe { js_file_new(parts, name, type_value, last_modified) }
}

#[cfg(not(feature = "external-fetch-symbols"))]
pub(super) fn call_global_file_new(
    parts: f64,
    name: f64,
    type_value: f64,
    last_modified: f64,
) -> f64 {
    let f = GLOBAL_FETCH_FILE_NEW.load(Ordering::Acquire);
    if !f.is_null() {
        // NOT-A-JS-BODY: a native Rust helper registered by another crate.
        let func: FetchFileNewFn = unsafe { std::mem::transmute(f) };
        return unsafe { func(parts, name, type_value, last_modified) };
    }
    warn_unregistered_fetch_symbol("js_file_new")
}

#[cfg(feature = "external-fetch-symbols")]
pub(super) fn call_global_headers_new() -> f64 {
    unsafe { js_headers_new() }
}

#[cfg(not(feature = "external-fetch-symbols"))]
pub(super) fn call_global_headers_new() -> f64 {
    let f = GLOBAL_FETCH_HEADERS_NEW.load(Ordering::Acquire);
    if !f.is_null() {
        // NOT-A-JS-BODY: a native Rust helper registered by another crate.
        let func: FetchHeadersNewFn = unsafe { std::mem::transmute(f) };
        return func();
    }
    warn_unregistered_fetch_symbol("js_headers_new")
}

#[cfg(feature = "external-fetch-symbols")]
pub(super) fn call_global_headers_init_from_value(handle: f64, init: f64) -> f64 {
    unsafe { js_headers_init_from_value(handle, init) }
}

#[cfg(not(feature = "external-fetch-symbols"))]
pub(super) fn call_global_headers_init_from_value(handle: f64, init: f64) -> f64 {
    let f = GLOBAL_FETCH_HEADERS_INIT_FROM_VALUE.load(Ordering::Acquire);
    if !f.is_null() {
        // NOT-A-JS-BODY: a native Rust helper registered by another crate.
        let func: FetchHeadersInitFromValueFn = unsafe { std::mem::transmute(f) };
        return unsafe { func(handle, init) };
    }
    warn_unregistered_fetch_symbol("js_headers_init_from_value")
}

/// perry-stdlib's installer of the `Headers.prototype` members: the realm's
/// lazy Headers family calls it when the prototype is born. A program that
/// links no provider gets the declared family (constructor and tag) only.
pub type HeadersPrototypeInstallFn = extern "C" fn(*mut ObjectHeaderAlias);
type ObjectHeaderAlias = crate::object::ObjectHeader;
static GLOBAL_HEADERS_PROTOTYPE_INSTALL: AtomicPtr<()> = AtomicPtr::new(null_mut());

#[unsafe(no_mangle)]
pub extern "C" fn js_register_global_headers_prototype(f: HeadersPrototypeInstallFn) {
    GLOBAL_HEADERS_PROTOTYPE_INSTALL.store(f as *mut (), Ordering::Release);
}

/// Is a provider's `Headers.prototype` installer registered? (The declared
/// members are the provider's own: perry-stdlib's `headers_prototype_holds_the_declared_keys`
/// checks them.)
#[cfg(test)]
pub(crate) fn headers_prototype_provider_linked() -> bool {
    !GLOBAL_HEADERS_PROTOTYPE_INSTALL
        .load(Ordering::Acquire)
        .is_null()
}

/// Install the provider's `Headers.prototype` members on `proto`.
pub(crate) fn install_headers_prototype_members(proto: *mut crate::object::ObjectHeader) {
    let f = GLOBAL_HEADERS_PROTOTYPE_INSTALL.load(Ordering::Acquire);
    if f.is_null() {
        return;
    }
    // SAFETY: the slot only ever holds a `HeadersPrototypeInstallFn`.
    let install: HeadersPrototypeInstallFn = unsafe { std::mem::transmute(f) };
    install(proto);
}

/// This realm's `Headers.prototype`, born on first use: the [[Prototype]]
/// perry-stdlib gives every Headers object it allocates.
#[unsafe(no_mangle)]
pub extern "C" fn js_fetch_headers_prototype() -> *mut crate::object::ObjectHeader {
    crate::array::intrinsic_prototype_addr(crate::object::BuiltinConstructorIdentity::Headers)
        as *mut crate::object::ObjectHeader
}

/// Is `value` a Headers object (direct or a subclass instance)? Its payload
/// cell names the family: the class id is the low word of the cell's type.
pub(crate) fn is_headers_object(value: f64) -> bool {
    crate::native_payload::payload_cell_of_value(value)
        .is_some_and(|cell| (unsafe { (*cell).type_id } as u32) == crate::native_class_ids::HEADERS)
}

/// Register perry-stdlib's `Headers` → entries-JSON producer (#4965). The
/// producer takes a NaN-boxed `Headers` handle and returns a fresh
/// `StringHeader` holding a JSON array of `[name, value]` pairs (value is a
/// string, or an array of strings for multi-valued headers like `Set-Cookie`),
/// or null for an unknown handle.
#[unsafe(no_mangle)]
pub extern "C" fn js_register_global_headers_entries_json(f: HeadersEntriesJsonFn) {
    GLOBAL_HEADERS_ENTRIES_JSON.store(f as *mut (), Ordering::Release);
}

fn call_global_headers_entries_json(value: f64) -> *mut crate::StringHeader {
    let f = GLOBAL_HEADERS_ENTRIES_JSON.load(Ordering::Acquire);
    if f.is_null() {
        return null_mut();
    }
    let func: HeadersEntriesJsonFn = unsafe { std::mem::transmute(f) };
    func(value)
}

/// Register perry-stdlib's `Headers` → flat `{name: value}` object-JSON producer
/// (used by the `fetch(url, { headers: Headers })` request path).
#[unsafe(no_mangle)]
pub extern "C" fn js_register_global_headers_object_json(f: HeadersEntriesJsonFn) {
    GLOBAL_HEADERS_OBJECT_JSON.store(f as *mut (), Ordering::Release);
}

fn call_global_headers_object_json(value: f64) -> *mut crate::StringHeader {
    let f = GLOBAL_HEADERS_OBJECT_JSON.load(Ordering::Acquire);
    if f.is_null() {
        return null_mut();
    }
    let func: HeadersEntriesJsonFn = unsafe { std::mem::transmute(f) };
    func(value)
}

/// JSON-stringify a fetch `init.headers` value into the flat `{name: value}`
/// object that `js_fetch_with_options` parses, WITHOUT ever dereferencing a
/// `Headers` registry handle.
///
/// A `Headers` instance is a fetch-band POINTER_TAG handle (its first id is
/// `0x40000`), not a heap object. The generic `js_json_stringify` walker reaches
/// `gc_obj_type` and back-reads `id - 8` as a `GcHeader`, faulting on unmapped
/// memory — the consistent `claude -p` SIGSEGV during request setup. Classify by
/// address band first: a handle-band `Headers` value is delegated to the
/// registered stdlib producer (which reads its own registry); everything else (a
/// plain `{ … }` object, a `Map`, …) is a real heap value and stringifies
/// safely. Same family as #5559/#5560 (handle-band ids mis-dereferenced as heap
/// pointers).
fn headers_init_json_ptr(headers: f64) -> *const crate::StringHeader {
    // Normalize null/undefined to an empty object so BOTH entry points — the
    // codegen `js_fetch_headers_to_json` and the runtime `fetch_headers_json_ptr`
    // — serialize `headers: null` as `{}` rather than the literal `"null"` that
    // `js_fetch_with_options` cannot parse.
    if matches!(
        headers.to_bits(),
        crate::value::TAG_UNDEFINED | crate::value::TAG_NULL
    ) {
        return crate::string::js_string_from_bytes(b"{}".as_ptr(), 2);
    }
    if is_headers_object(headers) {
        let p = call_global_headers_object_json(headers);
        if !p.is_null() {
            return p;
        }
        return crate::string::js_string_from_bytes(b"{}".as_ptr(), 2);
    }
    let json = unsafe { crate::json::js_json_stringify(headers, 0) };
    if json.is_null() {
        crate::string::js_string_from_bytes(b"{}".as_ptr(), 2)
    } else {
        json
    }
}

/// Original Map entries for `res.setHeaders`, or normalized Headers entries.
/// Headers are registry handles whose producer owns strings, so their bridge
/// uses JSON; Map values pass through untouched, retaining type and identity.
/// Invalid arguments return undefined, without dereferencing handle addresses.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_setheaders_entries(value: f64) -> f64 {
    if let Some(map) = crate::map::map_ptr_from_receiver_bits(value.to_bits()) {
        return crate::value::js_nanbox_pointer(crate::map::js_map_entries(map) as i64);
    }
    if is_headers_object(value) {
        let json = call_global_headers_entries_json(value);
        if !json.is_null() {
            return f64::from_bits(unsafe { crate::json::js_json_parse(json) }.bits());
        }
    }
    f64::from_bits(crate::value::JSValue::undefined().bits())
}

#[cfg(feature = "external-fetch-symbols")]
pub(super) fn call_global_request_new(input: f64, init: f64) -> f64 {
    unsafe { js_request_new_from_input(input, init) }
}

#[cfg(not(feature = "external-fetch-symbols"))]
pub(super) fn call_global_request_new(input: f64, init: f64) -> f64 {
    let f = GLOBAL_FETCH_REQUEST_NEW.load(Ordering::Acquire);
    if !f.is_null() {
        // NOT-A-JS-BODY: perry-ext-fetch registers its Rust `Request` constructor.
        let func: FetchRequestNewFn = unsafe { std::mem::transmute(f) };
        return unsafe { func(input, init) };
    }
    warn_unregistered_fetch_symbol("js_request_new_from_input")
}

#[cfg(feature = "external-fetch-symbols")]
pub(super) fn call_global_response_new(
    body_ptr: *const crate::StringHeader,
    status: f64,
    status_text_ptr: *const crate::StringHeader,
    headers_handle: f64,
) -> f64 {
    unsafe { js_response_new(body_ptr, status, status_text_ptr, headers_handle) }
}

#[cfg(not(feature = "external-fetch-symbols"))]
pub(super) fn call_global_response_new(
    body_ptr: *const crate::StringHeader,
    status: f64,
    status_text_ptr: *const crate::StringHeader,
    headers_handle: f64,
) -> f64 {
    let f = GLOBAL_FETCH_RESPONSE_NEW.load(Ordering::Acquire);
    if !f.is_null() {
        let func: FetchResponseNewFn = unsafe { std::mem::transmute(f) };
        return unsafe { func(body_ptr, status, status_text_ptr, headers_handle) };
    }
    warn_unregistered_fetch_symbol("js_response_new")
}

#[cfg(feature = "external-fetch-symbols")]
pub(super) fn call_global_response_static_json(
    value: f64,
    init_status: f64,
    init_status_text_ptr: *const crate::StringHeader,
    headers_handle: f64,
) -> f64 {
    unsafe { js_response_static_json(value, init_status, init_status_text_ptr, headers_handle) }
}

#[cfg(not(feature = "external-fetch-symbols"))]
pub(super) fn call_global_response_static_json(
    value: f64,
    init_status: f64,
    init_status_text_ptr: *const crate::StringHeader,
    headers_handle: f64,
) -> f64 {
    let f = GLOBAL_FETCH_RESPONSE_STATIC_JSON.load(Ordering::Acquire);
    if !f.is_null() {
        let func: FetchResponseStaticJsonFn = unsafe { std::mem::transmute(f) };
        return unsafe { func(value, init_status, init_status_text_ptr, headers_handle) };
    }
    warn_unregistered_fetch_symbol("js_response_static_json")
}

#[cfg(feature = "external-fetch-symbols")]
pub(super) fn call_global_response_static_redirect(
    url_ptr: *const crate::StringHeader,
    status: f64,
) -> f64 {
    unsafe { js_response_static_redirect(url_ptr, status) }
}

#[cfg(not(feature = "external-fetch-symbols"))]
pub(super) fn call_global_response_static_redirect(
    url_ptr: *const crate::StringHeader,
    status: f64,
) -> f64 {
    let f = GLOBAL_FETCH_RESPONSE_STATIC_REDIRECT.load(Ordering::Acquire);
    if !f.is_null() {
        let func: FetchResponseStaticRedirectFn = unsafe { std::mem::transmute(f) };
        return unsafe { func(url_ptr, status) };
    }
    warn_unregistered_fetch_symbol("js_response_static_redirect")
}

#[cfg(feature = "external-fetch-symbols")]
pub(super) fn call_global_response_static_error() -> f64 {
    unsafe { js_response_static_error() }
}

#[cfg(not(feature = "external-fetch-symbols"))]
pub(super) fn call_global_response_static_error() -> f64 {
    let f = GLOBAL_FETCH_RESPONSE_STATIC_ERROR.load(Ordering::Acquire);
    if !f.is_null() {
        // NOT-A-JS-BODY: a native Rust helper registered by another crate.
        let func: FetchResponseStaticErrorFn = unsafe { std::mem::transmute(f) };
        return func();
    }
    warn_unregistered_fetch_symbol("js_response_static_error")
}

pub(super) extern "C" fn global_this_fetch_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    input: f64,
    rest: f64,
) -> f64 {
    let init = super::global_this::global_this_rest_array_values(rest)
        .into_iter()
        .next()
        .unwrap_or_else(|| f64::from_bits(crate::value::TAG_UNDEFINED));
    // Request performs dictionary conversion once for every call shape and
    // applies init over a Request input, including replacing its headers.
    // Keep heap arguments rooted across getters, BodyInit conversion and GC.
    let scope = crate::gc::RuntimeHandleScope::new();
    let input = scope.root_nanbox_f64(input);
    let init = scope.root_nanbox_f64(init);
    let outcome = crate::exception::catch_js_throw(|| {
        let request = call_global_request_new(input.get_nanbox_f64(), init.get_nanbox_f64());
        let request = scope.root_nanbox_f64(request);
        let key = crate::string::js_string_from_bytes(b"signal".as_ptr(), 6);
        let signal = unsafe {
            super::js_object_get_property_key(
                request.get_nanbox_f64(),
                crate::value::js_nanbox_string(key as i64),
            )
        };
        js_fetch_set_pending_signal(signal);
        js_fetch_set_pending_redirect(f64::from_bits(crate::value::TAG_UNDEFINED));
        unsafe {
            call_fetch_with_options(
                js_fetch_input_ptr(request.get_nanbox_f64()) as *const crate::StringHeader,
                null_mut(),
                null_mut(),
                null_mut(),
            )
        }
    });
    let promise = match outcome {
        Ok(promise) => promise,
        Err(error) => {
            let error = scope.root_nanbox_f64(error);
            let promise = crate::promise::js_promise_new_cross_thread();
            crate::promise::js_promise_reject(promise, error.get_nanbox_f64());
            promise
        }
    };
    if promise.is_null() {
        f64::from_bits(crate::value::TAG_NULL)
    } else {
        crate::value::js_nanbox_pointer(promise as i64)
    }
}

#[cfg(test)]
mod redirect_mode_tests {
    use super::{js_fetch_set_pending_redirect, js_fetch_take_pending_redirect};

    #[test]
    fn pending_redirect_mode_is_parsed_and_consumed_once() {
        for (text, expected) in [("follow", 1), ("error", 2), ("manual", 3), ("invalid", -1)] {
            let ptr = crate::string::js_string_from_bytes(text.as_ptr(), text.len() as u32);
            js_fetch_set_pending_redirect(crate::value::js_nanbox_string(ptr as i64));
            assert_eq!(js_fetch_take_pending_redirect(), expected, "mode {text}");
            assert_eq!(
                js_fetch_take_pending_redirect(),
                0,
                "mode must be cleared after consumption"
            );
        }

        js_fetch_set_pending_redirect(f64::from_bits(crate::value::TAG_UNDEFINED));
        assert_eq!(js_fetch_take_pending_redirect(), 0);
        js_fetch_set_pending_redirect(f64::from_bits(crate::value::TAG_NULL));
        assert_eq!(js_fetch_take_pending_redirect(), -1);
    }
}
