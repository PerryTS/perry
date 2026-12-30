//! Handle-dispatch registry split out of `class_registry.rs` to keep that file
//! under the 2,000-line CI gate.

use std::ptr;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};

/// Function pointer type for dispatching method calls on handle-based objects.
/// Handle-based objects use small integer IDs (1, 2, 3...) instead of real heap pointers.
/// This is registered by perry-stdlib to dispatch to Fastify, etc.
/// The result is no JS value when it is `HANDLE_METHOD_NOT_RUN`: a caller that
/// does not ask passes it through [`handle_method_result`].
pub type HandleMethodDispatchFn = unsafe extern "C" fn(
    handle: i64,
    method_name_ptr: *const u8,
    method_name_len: usize,
    args_ptr: *const f64,
    args_len: usize,
) -> f64;

/// Function pointer type for dispatching property access on handle-based objects.
pub type HandlePropertyDispatchFn = unsafe extern "C" fn(
    handle: i64,
    property_name_ptr: *const u8,
    property_name_len: usize,
) -> f64;

/// Function pointer type for dispatching property set on handle-based objects.
pub type HandlePropertySetDispatchFn = unsafe extern "C" fn(
    handle: i64,
    property_name_ptr: *const u8,
    property_name_len: usize,
    value: f64,
);

/// Optional extension dispatchers used by well-known external native crates.
/// They return 1 when they handled the access and write the result to `out`;
/// returning 0 lets the primary stdlib dispatcher continue unchanged.
pub type HandleMethodDispatchExtensionFn = unsafe extern "C" fn(
    handle: i64,
    method_name_ptr: *const u8,
    method_name_len: usize,
    args_ptr: *const f64,
    args_len: usize,
    out: *mut f64,
) -> i32;
pub type HandlePropertyDispatchExtensionFn = unsafe extern "C" fn(
    handle: i64,
    property_name_ptr: *const u8,
    property_name_len: usize,
    out: *mut f64,
) -> i32;
pub type HandlePropertySetDispatchExtensionFn = unsafe extern "C" fn(
    handle: i64,
    property_name_ptr: *const u8,
    property_name_len: usize,
    value: f64,
) -> i32;

/// Function pointer type for reporting own property names on handle-backed
/// values. Returns a NaN-boxed Array, or `undefined` when the handle has no
/// custom shape.
pub type HandleOwnPropertyNamesDispatchFn = unsafe extern "C" fn(handle: i64) -> f64;

/// Who asks for the prototype of a registry handle.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PrototypeRead {
    /// The program, or a property read: the prototype the program sees.
    Observed,
    /// A method call, before the native methods. A Sign, Verify, ECDH or
    /// DiffieHellman has no answer then: its methods run by name first, and
    /// resolving the prototype costs more than such a method.
    MethodCall,
}

/// Function pointer type for the prototype of a perry-stdlib handle: a
/// NaN-boxed object/null, or `undefined` when the handle has no custom
/// prototype. `for_method_call`: the read is a [`PrototypeRead::MethodCall`].
pub type HandlePrototypeDispatchFn =
    unsafe extern "C" fn(handle: i64, for_method_call: bool) -> f64;

/// #1545: probe for whether a stream-band id (see [`stream_handle_id`]) is a
/// live Web Streams handle. Registered by the stdlib; callers classify the
/// value by its tag first, so a number never reaches it.
pub type StreamHandleProbeFn = unsafe extern "C" fn(id: usize) -> bool;
/// #5437: stdlib hook that stores an expando property on a live Web Stream
/// handle (React's `renderToReadableStream` attaches `allReady` to the
/// stream). Returns 1 when the id was a live stream and the value was
/// stored, 0 otherwise.
pub type StreamExpandoSetFn =
    unsafe extern "C" fn(id: usize, key_ptr: *const u8, key_len: usize, value: f64) -> i32;

/// #1545: classify a stream-band id for `instanceof` and tags.
/// Returns 0 = not a stream, 1 = ReadableStream, 2 = WritableStream,
/// 3 = reader, 4 = writer, 5 = TransformStream. Lets `x instanceof
/// ReadableStream` / `instanceof WritableStream` resolve for stream handles
/// (`ts.readable`, `rs.pipeThrough(ts)`, …), and lets
/// `Object.prototype.toString.call(handle)` recover Web stream tags.
pub type StreamHandleKindProbeFn = unsafe extern "C" fn(id: usize) -> u8;

/// Probe for WHATWG fetch handles (`Response`/`Request`/`Headers`/`Blob`),
/// which are pointer-tagged small-integer ids, not heap objects with a class
/// chain. Returns 0 = none, 1 = Response, 2 = Request, 3 = Headers, 4 = Blob,
/// 5 = File. Lets `x instanceof Response` (etc.) resolve for fetch handles —
/// Hono guards route fallbacks with `res instanceof Response`, so without this
/// the bare handle fails the `instanceof` and the guard is skipped.
pub type FetchHandleKindProbeFn = unsafe extern "C" fn(id: usize) -> u8;

/// Probe for stdlib `net.Socket` handles. Socket instances are represented as
/// pointer-tagged small integer handles, not heap objects with class ids.
pub type NetSocketHandleProbeFn = unsafe extern "C" fn(handle: i64) -> bool;
/// Classify perry-ext-http's client-side registry handles. Returns 0 = none,
/// 1 = `http.Agent`, 2 = `https.Agent`, 3 = `http.ClientRequest`, 4 = a client's
/// `http.IncomingMessage`.
pub type HttpClientHandleKindProbeFn = unsafe extern "C" fn(handle: i64) -> u8;
/// Classify stdlib TLS handles for `instanceof tls.Server` / `TLSSocket`.
/// Returns 0 = not TLS, 1 = Server, 2 = TLSSocket.
pub type TlsHandleKindProbeFn = unsafe extern "C" fn(handle: i64) -> u8;
/// Classify perry-ext-http's server-side registry handles for
/// `Object.getPrototypeOf` (#13802). The answer is a [`HttpServerHandleKind`]
/// discriminant; 0 = not a server request/response handle.
pub type HttpServerHandleKindProbeFn = unsafe extern "C" fn(handle: i64) -> u8;

/// The probe's answer for a legacy `http.Server` handle. Not
/// [`HttpServerHandleKind`]s: their property reads stay with the handle dispatch.
pub const HTTP_SERVER_KIND: u8 = 16;

/// What a perry-ext-http server handle is, by the constructor whose
/// `.prototype` node gives it. The values are the probe's ABI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum HttpServerHandleKind {
    /// `http.ServerResponse` (an HTTP/1 response, or `allowHTTP1` on an
    /// HTTP/2 server).
    ServerResponse = 1,
    /// `http.IncomingMessage` on the server side.
    IncomingMessage = 2,
    /// `http2.Http2ServerResponse`: the compat API's response.
    Http2ServerResponse = 3,
    /// `http2.Http2ServerRequest`: the compat API's request.
    Http2ServerRequest = 4,
    /// `http.OutgoingMessage` built without a request.
    OutgoingMessage = 5,
}

impl HttpServerHandleKind {
    pub fn from_probe(kind: u8) -> Option<Self> {
        Some(match kind {
            1 => Self::ServerResponse,
            2 => Self::IncomingMessage,
            3 => Self::Http2ServerResponse,
            4 => Self::Http2ServerRequest,
            5 => Self::OutgoingMessage,
            _ => return None,
        })
    }

    /// The `(module, export)` constructor whose `.prototype` this kind has.
    pub fn constructor(self) -> (&'static str, &'static str) {
        match self {
            Self::ServerResponse => ("http", "ServerResponse"),
            Self::IncomingMessage => ("http", "IncomingMessage"),
            Self::Http2ServerResponse => ("http2", "Http2ServerResponse"),
            Self::Http2ServerRequest => ("http2", "Http2ServerRequest"),
            Self::OutgoingMessage => ("http", "OutgoingMessage"),
        }
    }
}

/// Probe for live `perry-ffi` registry handles. `register_handle`-issued ids
/// and Node timer ids both occupy the pointer-tagged small-integer band and
/// both count from 1, so a bare id is ambiguous between (say) an HTTP/2 server
/// handle and a `setTimeout` id. The timer-method dispatch arm consults this
/// probe to yield to an authoritative registered handle when the id is one,
/// so `server.close()` (handle 1) is not swallowed by `clearTimeout(1)` when a
/// timer with the colliding id also happens to be alive.
pub type FfiHandleExistsProbeFn = unsafe extern "C" fn(handle: i64) -> bool;

// Dispatch tables are written once at startup (by `js_register_handle_*_dispatch`)
// and read from many threads thereafter (perry/thread workers run user code that
// hits these). Stored as AtomicPtr to make reads/writes data-race-free; the
// underlying value is still a single function pointer with Option semantics
// (null = unset).
static HANDLE_METHOD_DISPATCH_PTR: AtomicPtr<()> = AtomicPtr::new(ptr::null_mut());
static HANDLE_PROPERTY_DISPATCH_PTR: AtomicPtr<()> = AtomicPtr::new(ptr::null_mut());
static HANDLE_PROPERTY_SET_DISPATCH_PTR: AtomicPtr<()> = AtomicPtr::new(ptr::null_mut());
// Extension dispatchers (#11286): one unbounded table per surface, so no registrant is
// dropped (perry-ext-{http server, http client, net, ws, nodemailer} register lazily,
// in the program's first-use order).
static HANDLE_METHOD_EXTENSION_DISPATCH_PTRS: ExtensionTable = ExtensionTable::new();
static HANDLE_PROPERTY_EXTENSION_DISPATCH_PTRS: ExtensionTable = ExtensionTable::new();
static HANDLE_PROPERTY_SET_EXTENSION_DISPATCH_PTRS: ExtensionTable = ExtensionTable::new();
static HANDLE_OWN_PROPERTY_NAMES_DISPATCH_PTR: AtomicPtr<()> = AtomicPtr::new(ptr::null_mut());
static HANDLE_PROTOTYPE_DISPATCH_PTR: AtomicPtr<()> = AtomicPtr::new(ptr::null_mut());
static STREAM_HANDLE_PROBE_PTR: AtomicPtr<()> = AtomicPtr::new(ptr::null_mut());
static STREAM_EXPANDO_SET_PTR: AtomicPtr<()> = AtomicPtr::new(ptr::null_mut());
static STREAM_HANDLE_KIND_PROBE_PTR: AtomicPtr<()> = AtomicPtr::new(ptr::null_mut());
static FETCH_HANDLE_KIND_PROBE_PTR: AtomicPtr<()> = AtomicPtr::new(ptr::null_mut());
static NET_SOCKET_HANDLE_PROBE_PTR: AtomicPtr<()> = AtomicPtr::new(ptr::null_mut());
static HTTP_CLIENT_HANDLE_KIND_PROBE_PTR: AtomicPtr<()> = AtomicPtr::new(ptr::null_mut());
static TLS_HANDLE_KIND_PROBE_PTR: AtomicPtr<()> = AtomicPtr::new(ptr::null_mut());
static HTTP_SERVER_HANDLE_KIND_PROBE_PTR: AtomicPtr<()> = AtomicPtr::new(ptr::null_mut());
static FFI_HANDLE_EXISTS_PROBE_PTR: AtomicPtr<()> = AtomicPtr::new(ptr::null_mut());

const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;

/// Number of extension dispatchers held inline. Registrations beyond it go to
/// the growable overflow list instead of evicting anything (#11286).
const INLINE_EXTENSION_SLOTS: usize = 4;

/// Append-only table of extension dispatcher function pointers.
///
/// The first `INLINE_EXTENSION_SLOTS` registrants live in fixed atomic slots,
/// filled strictly in order, so the hot path for the common case is the same
/// unrolled scan of a fixed array (and an empty table is one
/// null check on slot 0). Further registrants go to `overflow`, a growable
/// list consulted only once every inline slot is taken.
///
/// Writers (a handful of one-time `Once`-guarded registrations per process)
/// serialize on `lock`. The overflow list is copy-on-append and published with
/// a `Release` store; a superseded list is intentionally leaked, because a
/// concurrent reader may still be iterating it, and the leak is bounded by the
/// number of distinct registrations. Entries are code pointers, never GC heap
/// pointers, so none of this is a GC root.
pub(crate) struct ExtensionTable {
    inline: [AtomicPtr<()>; INLINE_EXTENSION_SLOTS],
    overflow: AtomicPtr<ExtensionList>,
    lock: Mutex<()>,
}

struct ExtensionList {
    fns: Box<[*mut ()]>,
}

impl ExtensionTable {
    pub(crate) const fn new() -> Self {
        Self {
            inline: [const { AtomicPtr::new(ptr::null_mut()) }; INLINE_EXTENSION_SLOTS],
            overflow: AtomicPtr::new(ptr::null_mut()),
            lock: Mutex::new(()),
        }
    }

    /// Slots fill in order, so slot 0 is set iff anything is registered.
    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.inline[0].load(Ordering::Acquire).is_null()
    }

    /// Offer each registered dispatcher, in registration order (= dispatch
    /// priority), to `claims` until one returns `true`.
    #[inline(always)]
    fn any_claims(&self, mut claims: impl FnMut(*mut ()) -> bool) -> bool {
        for slot in &self.inline {
            let p = slot.load(Ordering::Acquire);
            if p.is_null() {
                // In-order fill: an empty inline slot means no overflow yet.
                return false;
            }
            if claims(p) {
                return true;
            }
        }
        let list = self.overflow.load(Ordering::Acquire);
        if !list.is_null() {
            // SAFETY: a published list is never freed or mutated (see above).
            for &p in unsafe { (*list).fns.iter() } {
                if claims(p) {
                    return true;
                }
            }
        }
        false
    }

    /// Every registered dispatcher, in registration order.
    #[cfg(test)]
    pub(crate) fn snapshot(&self) -> Vec<*mut ()> {
        let mut out = Vec::new();
        self.any_claims(|p| {
            out.push(p);
            false
        });
        out
    }

    /// Register `f`; idempotent for a pointer already present. Never evicts.
    pub(crate) fn register(&self, f: *mut ()) {
        if f.is_null() {
            return;
        }
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        if self.any_claims(|p| p == f) {
            return;
        }
        for slot in &self.inline {
            if slot.load(Ordering::Acquire).is_null() {
                slot.store(f, Ordering::Release);
                return;
            }
        }
        let current = self.overflow.load(Ordering::Acquire);
        let current: &[*mut ()] = if current.is_null() {
            &[]
        } else {
            // SAFETY: as in `any_claims`.
            unsafe { &(*current).fns }
        };
        let mut fns = Vec::with_capacity(current.len() + 1);
        fns.extend_from_slice(current);
        fns.push(f);
        let list = Box::into_raw(Box::new(ExtensionList {
            fns: fns.into_boxed_slice(),
        }));
        // The previous list (if any) is leaked on purpose — see the type doc.
        self.overflow.store(list, Ordering::Release);
    }
}

fn has_extension(table: &ExtensionTable) -> bool {
    !table.is_empty()
}

fn register_extension(table: &ExtensionTable, f: *mut ()) {
    table.register(f);
}

unsafe extern "C" fn composite_handle_method_dispatch(
    handle: i64,
    method_name_ptr: *const u8,
    method_name_len: usize,
    args_ptr: *const f64,
    args_len: usize,
) -> f64 {
    let mut out = f64::from_bits(TAG_UNDEFINED);
    if HANDLE_METHOD_EXTENSION_DISPATCH_PTRS.any_claims(|p| {
        let f = std::mem::transmute::<*mut (), HandleMethodDispatchExtensionFn>(p);
        out = f64::from_bits(TAG_UNDEFINED);
        f(
            handle,
            method_name_ptr,
            method_name_len,
            args_ptr,
            args_len,
            &mut out,
        ) != 0
    }) {
        return out;
    }

    let p = HANDLE_METHOD_DISPATCH_PTR.load(Ordering::Acquire);
    if p.is_null() {
        f64::from_bits(perry_abi::HANDLE_METHOD_NOT_RUN)
    } else {
        let f = std::mem::transmute::<*mut (), HandleMethodDispatchFn>(p);
        f(handle, method_name_ptr, method_name_len, args_ptr, args_len)
    }
}

unsafe extern "C" fn composite_handle_property_dispatch(
    handle: i64,
    property_name_ptr: *const u8,
    property_name_len: usize,
) -> f64 {
    // The id of a Request, Response, Headers or Blob lies in a range that only
    // the Fetch registry hands out, so no extension owns it. The standard
    // library's dispatcher asks for an own property itself.
    if usize::try_from(handle).is_ok_and(crate::value::addr_class::is_fetch_handle_band) {
        let p = HANDLE_PROPERTY_DISPATCH_PTR.load(Ordering::Acquire);
        if !p.is_null() {
            let f = std::mem::transmute::<*mut (), HandlePropertyDispatchFn>(p);
            return f(handle, property_name_ptr, property_name_len);
        }
    }
    // Own properties shadow the prototype members every dispatcher below
    // answers (ordinary [[Get]] order).
    if let Some(v) =
        super::handle_expando::handle_own_property_get(handle, property_name_ptr, property_name_len)
    {
        return v;
    }
    let mut out = f64::from_bits(TAG_UNDEFINED);
    if HANDLE_PROPERTY_EXTENSION_DISPATCH_PTRS.any_claims(|p| {
        let f = std::mem::transmute::<*mut (), HandlePropertyDispatchExtensionFn>(p);
        out = f64::from_bits(TAG_UNDEFINED);
        f(handle, property_name_ptr, property_name_len, &mut out) != 0
    }) {
        return out;
    }

    let p = HANDLE_PROPERTY_DISPATCH_PTR.load(Ordering::Acquire);
    if p.is_null() {
        f64::from_bits(TAG_UNDEFINED)
    } else {
        let f = std::mem::transmute::<*mut (), HandlePropertyDispatchFn>(p);
        f(handle, property_name_ptr, property_name_len)
    }
}

unsafe extern "C" fn composite_handle_property_set_dispatch(
    handle: i64,
    property_name_ptr: *const u8,
    property_name_len: usize,
    value: f64,
) {
    if HANDLE_PROPERTY_SET_EXTENSION_DISPATCH_PTRS.any_claims(|p| {
        let f = std::mem::transmute::<*mut (), HandlePropertySetDispatchExtensionFn>(p);
        f(handle, property_name_ptr, property_name_len, value) != 0
    }) {
        return;
    }

    let p = HANDLE_PROPERTY_SET_DISPATCH_PTR.load(Ordering::Acquire);
    if !p.is_null() {
        let f = std::mem::transmute::<*mut (), HandlePropertySetDispatchFn>(p);
        f(handle, property_name_ptr, property_name_len, value);
    }
}

/// Did the dispatcher that gave `result` run no method?
#[inline]
pub(crate) fn is_handle_method_not_run(result: f64) -> bool {
    result.to_bits() == perry_abi::HANDLE_METHOD_NOT_RUN
}

/// A dispatcher's `result` as a JS value: `undefined` when it ran no method.
#[inline]
pub(crate) fn handle_method_result(result: f64) -> f64 {
    if is_handle_method_not_run(result) {
        f64::from_bits(TAG_UNDEFINED)
    } else {
        result
    }
}

#[inline]
pub fn handle_method_dispatch() -> Option<HandleMethodDispatchFn> {
    if has_extension(&HANDLE_METHOD_EXTENSION_DISPATCH_PTRS) {
        return Some(composite_handle_method_dispatch);
    }
    let p = HANDLE_METHOD_DISPATCH_PTR.load(Ordering::Acquire);
    if p.is_null() {
        None
    } else {
        Some(unsafe { std::mem::transmute::<*mut (), HandleMethodDispatchFn>(p) })
    }
}

#[inline]
pub fn handle_property_dispatch() -> Option<HandlePropertyDispatchFn> {
    if has_extension(&HANDLE_PROPERTY_EXTENSION_DISPATCH_PTRS) {
        return Some(composite_handle_property_dispatch);
    }
    let p = HANDLE_PROPERTY_DISPATCH_PTR.load(Ordering::Acquire);
    if p.is_null() {
        None
    } else {
        Some(unsafe { std::mem::transmute::<*mut (), HandlePropertyDispatchFn>(p) })
    }
}

/// #4973: the PRIMARY (stdlib) handle method dispatcher only, skipping the
/// extension dispatchers. The inherits-alias forwarding uses this because it
/// KNOWS its handle is an http(s) server handle — going through the
/// composite would let an id-colliding extension registry (an ext-net
/// socket with the same small id) claim shared method names like
/// `address`/`on` first and answer for the wrong object.
#[inline]
pub(crate) fn handle_method_dispatch_primary() -> Option<HandleMethodDispatchFn> {
    let p = HANDLE_METHOD_DISPATCH_PTR.load(Ordering::Acquire);
    if p.is_null() {
        None
    } else {
        Some(unsafe { std::mem::transmute::<*mut (), HandleMethodDispatchFn>(p) })
    }
}

/// Install `f` as the primary property dispatcher; the previous one back.
#[cfg(test)]
pub(crate) fn swap_handle_property_dispatch_for_test(f: *mut ()) -> *mut () {
    HANDLE_PROPERTY_DISPATCH_PTR.swap(f, Ordering::AcqRel)
}

/// Install `f` as the primary property-set dispatcher; the previous one back.
#[cfg(test)]
pub(crate) fn swap_handle_property_set_dispatch_for_test(f: *mut ()) -> *mut () {
    HANDLE_PROPERTY_SET_DISPATCH_PTR.swap(f, Ordering::AcqRel)
}

/// Primary-only sibling of `handle_property_dispatch` — see
/// `handle_method_dispatch_primary`.
#[inline]
pub(crate) fn handle_property_dispatch_primary() -> Option<HandlePropertyDispatchFn> {
    let p = HANDLE_PROPERTY_DISPATCH_PTR.load(Ordering::Acquire);
    if p.is_null() {
        None
    } else {
        Some(unsafe { std::mem::transmute::<*mut (), HandlePropertyDispatchFn>(p) })
    }
}

#[inline]
pub fn handle_property_set_dispatch() -> Option<HandlePropertySetDispatchFn> {
    if has_extension(&HANDLE_PROPERTY_SET_EXTENSION_DISPATCH_PTRS) {
        return Some(composite_handle_property_set_dispatch);
    }
    let p = HANDLE_PROPERTY_SET_DISPATCH_PTR.load(Ordering::Acquire);
    if p.is_null() {
        None
    } else {
        Some(unsafe { std::mem::transmute::<*mut (), HandlePropertySetDispatchFn>(p) })
    }
}

#[inline]
pub fn handle_own_property_names_dispatch() -> Option<HandleOwnPropertyNamesDispatchFn> {
    let p = HANDLE_OWN_PROPERTY_NAMES_DISPATCH_PTR.load(Ordering::Acquire);
    if p.is_null() {
        None
    } else {
        Some(unsafe { std::mem::transmute::<*mut (), HandleOwnPropertyNamesDispatchFn>(p) })
    }
}

#[inline]
pub fn handle_prototype_dispatch() -> Option<HandlePrototypeDispatchFn> {
    let p = HANDLE_PROTOTYPE_DISPATCH_PTR.load(Ordering::Acquire);
    if p.is_null() {
        None
    } else {
        Some(unsafe { std::mem::transmute::<*mut (), HandlePrototypeDispatchFn>(p) })
    }
}

/// Is a name no method of a native handle? `probe(handle, name)` answers for
/// the kinds whose complete method list it knows, and `0` for any other.
pub type HandleMethodMissingFn = unsafe extern "C" fn(i64, *const u8, usize) -> i32;
static HANDLE_METHOD_MISSING_PTR: AtomicPtr<()> = AtomicPtr::new(ptr::null_mut());

/// Register the stdlib's [`HandleMethodMissingFn`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_register_handle_method_missing_probe(f: HandleMethodMissingFn) {
    HANDLE_METHOD_MISSING_PTR.store(f as *mut (), Ordering::Release);
}

/// Does the registered probe say `handle` has no method `name`, and does the
/// name read as undefined? The probe knows the stdlib's members only; the read
/// asks the extension crates too, as `handle.name` does. An own property was
/// set by the call itself (a `forEach` callback that assigns `form.forEach`):
/// one from before the call would have been called. `false` when it cannot tell.
pub(crate) unsafe fn handle_lacks_method(handle: i64, name: &str) -> bool {
    let p = HANDLE_METHOD_MISSING_PTR.load(Ordering::Acquire);
    if p.is_null() {
        return false;
    }
    let probe = std::mem::transmute::<*mut (), HandleMethodMissingFn>(p);
    probe(handle, name.as_ptr(), name.len()) != 0
        && super::handle_expando::handle_own_property_get(handle, name.as_ptr(), name.len())
            .is_none()
        && handle_property_dispatch()
            .is_none_or(|read| read(handle, name.as_ptr(), name.len()).to_bits() == TAG_UNDEFINED)
}

/// Register a function to handle method calls on handle-based objects.
///
/// # Safety
/// `f` must stay callable, on every thread, for the life of the process.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_register_handle_method_dispatch(f: HandleMethodDispatchFn) {
    HANDLE_METHOD_DISPATCH_PTR.store(f as *mut (), Ordering::Release);
}

/// Register an extension method dispatcher. External native crates use this
/// when their handles must coexist with the default stdlib dispatcher.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_register_handle_method_dispatch_extension(
    f: HandleMethodDispatchExtensionFn,
) {
    register_extension(&HANDLE_METHOD_EXTENSION_DISPATCH_PTRS, f as *mut ());
}

/// #1545: probe getter — see `StreamHandleProbeFn`.
#[inline]
pub fn stream_handle_probe() -> Option<StreamHandleProbeFn> {
    let p = STREAM_HANDLE_PROBE_PTR.load(Ordering::Acquire);
    if p.is_null() {
        None
    } else {
        Some(unsafe { std::mem::transmute::<*mut (), StreamHandleProbeFn>(p) })
    }
}

/// The JS value a dispatcher's `i64` receiver stands for. A receiver is
/// either a native registry id (Web Streams ids included), which lives in the
/// small handle band and boxes under `HANDLE_TAG`, or the address of a
/// GC-headed cell (a native payload such as a `net.Socket`), which boxes
/// under `POINTER_TAG`. The bands are disjoint, so the address decides.
pub fn handle_receiver_value(handle: i64) -> f64 {
    if handle == 0 || crate::value::addr_class::is_small_handle(handle as usize) {
        crate::value::js_nanbox_handle(handle)
    } else {
        crate::value::js_nanbox_pointer(handle)
    }
}

/// The Web Streams registry id a JS value carries, if it carries one: a
/// `POINTER_TAG` payload inside the stream sub-band of the handle band. This
/// classifies by TAG — a number is never a stream, whatever its value — and
/// does not prove the id is live; callers ask the registered probe for that.
#[inline]
pub fn stream_handle_id(value: f64) -> Option<usize> {
    let bits = value.to_bits();
    if bits & crate::value::TAG_MASK != crate::value::HANDLE_TAG {
        return None;
    }
    let id = (bits & crate::value::POINTER_MASK) as usize;
    crate::value::addr_class::is_stream_id_band(id).then_some(id)
}

/// #1545: register the Web Streams handle probe (called by the stdlib at init).
///
/// # Safety
/// `f` must stay callable, on every thread, for the life of the process.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_register_stream_handle_probe(f: StreamHandleProbeFn) {
    STREAM_HANDLE_PROBE_PTR.store(f as *mut (), Ordering::Release);
}

/// #5437: expando-set getter — see `StreamExpandoSetFn`.
#[inline]
pub fn stream_expando_set() -> Option<StreamExpandoSetFn> {
    let p = STREAM_EXPANDO_SET_PTR.load(Ordering::Acquire);
    if p.is_null() {
        None
    } else {
        Some(unsafe { std::mem::transmute::<*mut (), StreamExpandoSetFn>(p) })
    }
}

/// #5437: register the Web Streams expando-set hook (called by the stdlib at init).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_register_stream_expando_set(f: StreamExpandoSetFn) {
    STREAM_EXPANDO_SET_PTR.store(f as *mut (), Ordering::Release);
}

/// #1545: kind-probe getter — see `StreamHandleKindProbeFn`.
#[inline]
pub fn stream_handle_kind_probe() -> Option<StreamHandleKindProbeFn> {
    let p = STREAM_HANDLE_KIND_PROBE_PTR.load(Ordering::Acquire);
    if p.is_null() {
        None
    } else {
        Some(unsafe { std::mem::transmute::<*mut (), StreamHandleKindProbeFn>(p) })
    }
}

/// #1545: register the Web Streams kind probe (called by the stdlib at init).
///
/// # Safety
/// `f` must stay callable, on every thread, for the life of the process.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_register_stream_handle_kind_probe(f: StreamHandleKindProbeFn) {
    STREAM_HANDLE_KIND_PROBE_PTR.store(f as *mut (), Ordering::Release);
}

/// Fetch-handle kind-probe getter — see `FetchHandleKindProbeFn`.
#[inline]
pub fn fetch_handle_kind_probe() -> Option<FetchHandleKindProbeFn> {
    let p = FETCH_HANDLE_KIND_PROBE_PTR.load(Ordering::Acquire);
    if p.is_null() {
        None
    } else {
        Some(unsafe { std::mem::transmute::<*mut (), FetchHandleKindProbeFn>(p) })
    }
}

/// Register the fetch-handle kind probe (called by the stdlib at init).
///
/// # Safety
/// `f` must stay callable, on every thread, for the life of the process.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_register_fetch_handle_kind_probe(f: FetchHandleKindProbeFn) {
    FETCH_HANDLE_KIND_PROBE_PTR.store(f as *mut (), Ordering::Release);
}

#[inline]
pub fn net_socket_handle_probe() -> Option<NetSocketHandleProbeFn> {
    let p = NET_SOCKET_HANDLE_PROBE_PTR.load(Ordering::Acquire);
    if p.is_null() {
        None
    } else {
        Some(unsafe { std::mem::transmute::<*mut (), NetSocketHandleProbeFn>(p) })
    }
}

/// # Safety
/// `f` must stay callable, on every thread, for the life of the process.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_register_net_socket_handle_probe(f: NetSocketHandleProbeFn) {
    NET_SOCKET_HANDLE_PROBE_PTR.store(f as *mut (), Ordering::Release);
}

#[inline]
pub fn http_client_handle_kind_probe() -> Option<HttpClientHandleKindProbeFn> {
    let p = HTTP_CLIENT_HANDLE_KIND_PROBE_PTR.load(Ordering::Acquire);
    if p.is_null() {
        None
    } else {
        Some(unsafe { std::mem::transmute::<*mut (), HttpClientHandleKindProbeFn>(p) })
    }
}

#[inline]
pub fn tls_handle_kind_probe() -> Option<TlsHandleKindProbeFn> {
    let p = TLS_HANDLE_KIND_PROBE_PTR.load(Ordering::Acquire);
    if p.is_null() {
        None
    } else {
        Some(unsafe { std::mem::transmute::<*mut (), TlsHandleKindProbeFn>(p) })
    }
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_register_http_client_handle_kind_probe(
    f: HttpClientHandleKindProbeFn,
) {
    HTTP_CLIENT_HANDLE_KIND_PROBE_PTR.store(f as *mut (), Ordering::Release);
}

#[inline]
pub fn http_server_handle_kind_probe() -> Option<HttpServerHandleKindProbeFn> {
    let p = HTTP_SERVER_HANDLE_KIND_PROBE_PTR.load(Ordering::Acquire);
    if p.is_null() {
        None
    } else {
        Some(unsafe { std::mem::transmute::<*mut (), HttpServerHandleKindProbeFn>(p) })
    }
}

/// The constructor a perry-ext-http server handle of probe kind `kind` has:
/// the same function user code reads as `http2.Http2ServerResponse` (etc.),
/// so `res.constructor === Http2ServerResponse` (#13802). `undefined` for an
/// unknown kind.
#[unsafe(no_mangle)]
pub extern "C" fn js_http_server_handle_constructor(kind: u8) -> f64 {
    match HttpServerHandleKind::from_probe(kind) {
        Some(kind) => {
            let (module, export) = kind.constructor();
            crate::object::bound_native_callable_export_value(module, export)
        }
        None => f64::from_bits(TAG_UNDEFINED),
    }
}

/// Register perry-ext-http's server handle classifier (#13802). The extension
/// registers it directly, so it works whether or not the linked stdlib was
/// built with the external http-server pump.
///
/// # Safety
/// `f` must stay callable, on every thread, for the life of the process.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_register_http_server_handle_kind_probe(f: HttpServerHandleKindProbeFn) {
    // The handles' property read compares inherited members with the stream
    // and emitter intrinsics (`http_handle_prototype::field`).
    super::http_handle_prototype::install_stream_method_probe();
    HTTP_SERVER_HANDLE_KIND_PROBE_PTR.store(f as *mut (), Ordering::Release);
}

/// Query the registered bundled/external net.Socket probe without creating a
/// link-time dependency on either implementation.
#[unsafe(no_mangle)]
pub extern "C" fn js_is_registered_net_socket_handle(handle: i64) -> i32 {
    net_socket_handle_probe()
        .map(|probe| unsafe { probe(handle) } as i32)
        .unwrap_or(0)
}

/// # Safety
/// `f` must stay callable, on every thread, for the life of the process.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_register_tls_handle_kind_probe(f: TlsHandleKindProbeFn) {
    TLS_HANDLE_KIND_PROBE_PTR.store(f as *mut (), Ordering::Release);
}

#[inline]
pub fn ffi_handle_exists_probe() -> Option<FfiHandleExistsProbeFn> {
    let p = FFI_HANDLE_EXISTS_PROBE_PTR.load(Ordering::Acquire);
    if p.is_null() {
        None
    } else {
        Some(unsafe { std::mem::transmute::<*mut (), FfiHandleExistsProbeFn>(p) })
    }
}

/// Returns `true` only when a probe is registered AND it confirms `id` is a
/// live `perry-ffi` registry handle. Absent a probe (no native wrapper linked)
/// this is `false`, preserving the prior behavior.
#[inline]
pub fn ffi_handle_exists(id: i64) -> bool {
    match ffi_handle_exists_probe() {
        Some(probe) => unsafe { probe(id) },
        None => false,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_register_ffi_handle_exists_probe(f: FfiHandleExistsProbeFn) {
    FFI_HANDLE_EXISTS_PROBE_PTR.store(f as *mut (), Ordering::Release);
}

/// Query the registered `perry-ffi` handle probe from extension crates that
/// need to recognize handle-backed EventEmitter implementations without a
/// direct dependency on the owning wrapper.
#[unsafe(no_mangle)]
pub extern "C" fn js_is_registered_ffi_handle(handle: i64) -> i32 {
    ffi_handle_exists(handle) as i32
}

/// Register a function to handle property access on handle-based objects.
///
/// # Safety
/// `f` must stay callable, on every thread, for the life of the process.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_register_handle_property_dispatch(f: HandlePropertyDispatchFn) {
    HANDLE_PROPERTY_DISPATCH_PTR.store(f as *mut (), Ordering::Release);
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_register_handle_property_dispatch_extension(
    f: HandlePropertyDispatchExtensionFn,
) {
    register_extension(&HANDLE_PROPERTY_EXTENSION_DISPATCH_PTRS, f as *mut ());
}

/// Register a function to handle property set on handle-based objects.
///
/// # Safety
/// `f` must stay callable, on every thread, for the life of the process.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_register_handle_property_set_dispatch(f: HandlePropertySetDispatchFn) {
    HANDLE_PROPERTY_SET_DISPATCH_PTR.store(f as *mut (), Ordering::Release);
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_register_handle_property_set_dispatch_extension(
    f: HandlePropertySetDispatchExtensionFn,
) {
    register_extension(&HANDLE_PROPERTY_SET_EXTENSION_DISPATCH_PTRS, f as *mut ());
}

/// Register a function to report own property names on handle-backed objects.
///
/// # Safety
/// `f` must stay callable, on every thread, for the life of the process.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_register_handle_own_property_names_dispatch(
    f: HandleOwnPropertyNamesDispatchFn,
) {
    HANDLE_OWN_PROPERTY_NAMES_DISPATCH_PTR.store(f as *mut (), Ordering::Release);
}

/// Register a function to resolve prototypes for handle-backed objects.
///
/// # Safety
/// `f` must stay callable, on every thread, for the life of the process.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_register_handle_prototype_dispatch(f: HandlePrototypeDispatchFn) {
    HANDLE_PROTOTYPE_DISPATCH_PTR.store(f as *mut (), Ordering::Release);
}

/// R-STDLIB-BIRTH: a native export minted by the runtime (`module`,
/// `property`, the export's value), handed to the stdlib so the objects that
/// belong to it are born with it (`StringDecoder.prototype`) rather than at
/// stdlib init. The value may move during the call; the caller re-reads it.
pub type NativeExportBirthFn = unsafe extern "C" fn(*const u8, usize, *const u8, usize, f64);
static NATIVE_EXPORT_BIRTH_PTR: AtomicPtr<()> = AtomicPtr::new(ptr::null_mut());

/// Register the stdlib's native export birth ([`NativeExportBirthFn`]).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_register_native_export_birth_dispatch(f: NativeExportBirthFn) {
    NATIVE_EXPORT_BIRTH_PTR.store(f as *mut (), Ordering::Release);
}

/// Hand a freshly minted native export to the stdlib's birth, if one is
/// registered (a binary without the stdlib has none).
pub(crate) fn native_export_born(module: &str, property: &str, value: f64) {
    let p = NATIVE_EXPORT_BIRTH_PTR.load(Ordering::Acquire);
    if p.is_null() {
        return;
    }
    // SAFETY: only `js_register_native_export_birth_dispatch` stores here.
    unsafe {
        let birth = std::mem::transmute::<*mut (), NativeExportBirthFn>(p);
        birth(
            module.as_ptr(),
            module.len(),
            property.as_ptr(),
            property.len(),
            value,
        );
    }
}

#[cfg(test)]
#[path = "class_handles_extension_tests.rs"]
mod extension_tests;

/// Native payload owners supply their existing record's bag slot. Operation
/// zero reads it; operation one replaces it. An unknown owner returns false.
pub type NativePropertyBagDispatchFn = unsafe extern "C" fn(i64, u32, u64, *mut u64) -> bool;
static NATIVE_PROPERTY_BAG_DISPATCH_PTR: AtomicPtr<()> = AtomicPtr::new(ptr::null_mut());
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_register_native_property_bag_dispatch(f: NativePropertyBagDispatchFn) {
    NATIVE_PROPERTY_BAG_DISPATCH_PTR.store(f as *mut (), Ordering::Release);
}
/// Set before the first bag word is written into any native record. Until a
/// program gives a native handle an own property, every handle read misses
/// without asking the owner records (one map probe per owner family).
static NATIVE_PROPERTY_BAG_PUBLISHED: AtomicBool = AtomicBool::new(false);

/// Has any native record ever been given a property bag? `false` proves every
/// handle's bag is empty.
#[inline]
pub(crate) fn native_property_bag_published() -> bool {
    NATIVE_PROPERTY_BAG_PUBLISHED.load(Ordering::Acquire)
}

pub(crate) unsafe fn native_property_bag_access(
    handle: i64,
    operation: u32,
    bits: u64,
) -> Option<u64> {
    if operation == 1 && bits != 0 {
        NATIVE_PROPERTY_BAG_PUBLISHED.store(true, Ordering::Release);
    }
    let dispatch = NATIVE_PROPERTY_BAG_DISPATCH_PTR.load(Ordering::Acquire);
    if dispatch.is_null() {
        return None;
    }
    let dispatch: NativePropertyBagDispatchFn = std::mem::transmute(dispatch);
    let mut out = 0;
    dispatch(handle, operation, bits, &mut out).then_some(out)
}
