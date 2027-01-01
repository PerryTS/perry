//! Stable FFI surface for native bindings packages.
//!
//! # Why this crate exists
//!
//! Wrappers for Rust crates (mysql2, ioredis, dotenv, sharp, …) need
//! to allocate JS strings, read string contents back, hand objects
//! and arrays in and out, and call closures. Today they reach into
//! `perry-runtime` directly — `StringHeader` field offsets,
//! `js_string_from_bytes` argument types, NaN-boxing tag values.
//! That makes every `perry-runtime` refactor a breaking change for
//! every wrapper, including the third-party ones (Bloom Engine ships
//! ~230 FFI functions externally already).
//!
//! `perry-ffi` is the **API-stable** surface those wrappers are
//! supposed to depend on. It does not isolate the runtime — it's the
//! same process, same arena, same GC — but it pins a semver-versioned
//! API so refactors below the line don't ripple out.
//!
//! # Versioning
//!
//! - This crate ships its own semver, currently tracking Perry's minor
//!   (`0.5.x`). Wrappers depend on `perry-ffi = "0.5"`.
//! - A wrapper's `package.json` declares
//!   `perry.nativeLibrary.abiVersion: "0.5"`. The compiler refuses to
//!   load a wrapper whose declared `abiVersion` doesn't satisfy the
//!   bundled `perry-ffi`'s semver range (#466 Phase 2 — not yet
//!   enforced as of this crate's introduction).
//! - Any backwards-incompatible change to a function in this module
//!   bumps the perry-ffi major version, regardless of what
//!   `perry-runtime` does internally.
//!
//! # Today's surface (v0.5.x)
//!
//! Just enough to port the smallest stdlib wrappers (`dotenv`,
//! `nanoid`, `uuid`) — read a string, allocate a string.
//! The minimal set is intentional: every helper added is a forever
//! commitment, and we'd rather grow it as real wrappers demand than
//! over-design up front.
//!
//! Followups will add: array read/alloc, object read/alloc, closure
//! call helpers, NaN-box constants, async work (`spawn_blocking`,
//! the v2 `pool`, `turnloop_net`). Tracked in #466 Phase 1's "Open
//! questions" section.

#![deny(missing_docs)]
#![deny(unsafe_op_in_unsafe_fn)]

mod runtime_state_key;
pub use runtime_state_key::{runtime_call, runtime_get, runtime_get_for, runtime_set};

mod async_runtime;
pub use async_runtime::{
    JsNativeAsyncCompletion, JsPromise, PERRY_NATIVE_ASYNC_ALREADY_COMPLETED,
    PERRY_NATIVE_ASYNC_CLEANUP_ON_CANCEL, PERRY_NATIVE_ASYNC_CLEANUP_ON_REJECT,
    PERRY_NATIVE_ASYNC_CLEANUP_ON_SUCCESS, PERRY_NATIVE_ASYNC_INVALID, PERRY_NATIVE_ASYNC_OK,
    PERRY_NATIVE_ASYNC_THREAD_MAIN, PERRY_NATIVE_ASYNC_WRONG_THREAD, nanbox_string_bits,
    run_pending, spawn_blocking,
};

pub mod turnloop_net;

/// Native-payload streams (#11919): a codec family whose objects are ordinary
/// runtime Transforms/Writables, reached through the `StreamHooks` its payload
/// cell's vtable names.
pub mod native_stream;

/// turnloop P10: run a job on the loop of the agent this thread acts for.
///
/// What a binding uses INSTEAD of keeping an async runtime alive when it is a
/// second thread acting for an agent another thread owns — the single decline
/// reason behind most of the remaining tokio edges in the binding crates.
pub mod agent_post;

/// perry-ffi async ABI v2: blocking and CPU-bound work on turnloop's shared
/// bounded pool, with the result delivered on the thread that owns the JS
/// heap. See the module docs for what v1 remains and why.
pub mod pool;

mod tls_environment;
pub use tls_environment::{
    NodeTlsClientEnvironment, node_tls_client_environment, replaced_default_ca,
};

mod types;
pub use types::{
    ArrayHeader, BIGINT_LIMBS, BigIntHeader, BufferHeader, ClosureHeader, NativeAsyncCompletion,
    OBJECT_HEADER_ABI_REVISION, ObjectHeader, Promise, STRING_HEADER_ABI_REVISION, StringHeader,
};

pub use perry_native_registration::{
    NativeLeaseKind, NativeQuarantine, NativeRegistrationError, NativeRegistrationIdentity,
    NativeRegistrationKind, NativeRegistrationLease, NativeRegistrationRegistry,
    NativeRegistryDomain,
};

mod handle;
/// GC-proven reclamation of shared-band handle ids (#11453).
pub mod handle_lifecycle;
#[expect(
    deprecated,
    reason = "public contract: extensions built against older releases still call it"
)]
pub use handle::gc_register_root_scanner;
pub use handle::{
    GcMutableRootScanner, GcRootVisitor, Handle, HandleIdBuildHasher, HandleIdHasher,
    INVALID_HANDLE, acquire_handle_registration, clear_native_handle_props_in_ranges,
    drain_quarantined_handles, drop_handle, free_handle_id, free_handle_id_until,
    gc_register_mutable_root_scanner, gc_register_mutable_root_scanner_named, get_handle,
    get_handle_mut, handle_exists, handle_registration, handle_registry_domain, index_handle_type,
    iter_handle_entries_of_mut, iter_handle_ids_of, iter_handles_of, iter_handles_of_mut,
    native_handle_props, park_reclaimable_ffi, register_handle, release_reclaimed_payload,
    reserve_handle_id, reserve_handle_id_in_domain, set_native_handle_props, shared_handle_id_pool,
    take_handle, with_handle, with_handle_mut,
};
#[doc(hidden)]
pub use handle::{StandaloneRootScanner, gc_register_standalone_mutable_root_scanner};

mod jsvalue;
pub use jsvalue::{
    JsValue, SHORT_STRING_MAX_LEN, alloc_null_proto_object, alloc_object, alloc_set,
    build_object_shape, js_array_alloc, js_array_get, js_array_length, js_array_push,
    js_array_remove_value, js_array_set, js_object_alloc_with_shape, js_object_get_field,
    js_object_live_slot_count, js_object_set_field, object_field_by_name, object_record_field,
    object_record_set, optional_number, set_add, set_delete, string_arg_ptr,
};

mod closure;
mod transient_roots;
pub use closure::{
    FN_ARROW, FN_BUILTIN, FN_NON_CONSTRUCTOR, FN_STRICT, JsBody, JsBody0, JsBody1, JsBody2,
    JsBody3, JsBody4, JsBody5, JsBody6, JsBody7, JsBody8, JsBody9, JsBody10, JsBody11, JsBody12,
    JsBody13, JsBody14, JsBody15, JsBody16, JsClosure, JsFunctionInfo, JsThis, RawClosureHeader,
    alloc_closure, call_destroy_callback, call_value, catch_throw, closure_capture_f64,
    set_closure_capture_f64,
};
pub use transient_roots::{TransientRootScope, TransientRootedAddr, TransientRootedNanbox};

mod bigint;
pub use bigint::{alloc_bigint_from_str, bigint_value, read_bigint_limbs};

mod buffer;
#[doc(hidden)]
pub mod bun_body;
pub mod bytes;
pub mod file;
pub mod native_payload;
pub use buffer::{alloc_buffer, read_buffer_bytes};

mod json;
pub use json::json_stringify;

mod stream_text;
pub use stream_text::{decode_bytes, take_decodable};

mod error;
pub use error::{
    ErrorKind, emit_warning, error_value_with_code, system_error_value, throw_program_value,
    throw_with_code, value_byte_slice, warn_stub,
};

mod event_pump;
mod http_refusal;
pub use event_pump::{notify_main_thread, register_agent_event_pump, register_aux_event_pump};
pub use http_refusal::refused_response;

mod raw_net;
pub use raw_net::{
    RawNetNotify, RawNetVtable, raw_net, raw_net_notify, register_raw_net, register_raw_net_notify,
};

// `runtime-link` gates this `extern crate` so external npm-packaged
// wrappers (which lack perry-runtime in their Cargo graph) compile
// without it. In-tree extension crates that need the runtime
// symbols at test time enable the feature in their
// `[dev-dependencies]` (`perry-ffi = { ..., features =
// ["runtime-link"] }`), which pulls perry-runtime in here and makes
// `js_string_from_bytes` etc. resolvable. For non-test builds,
// Perry's compiler driver (`crates/perry/src/commands/compile/
// library_search.rs`) appends `libperry_runtime.a` to the linker
// invocation, so the runtime symbols are also present without the
// Cargo dep edge.
#[cfg(feature = "runtime-link")]
extern crate perry_runtime as _perry_runtime_link;

unsafe extern "C" {
    fn js_string_from_bytes(data: *const u8, len: u32) -> *mut StringHeader;
}

/// Opaque handle to a JS string allocated in the Perry arena.
///
/// Internally this is a `*mut StringHeader` — the field layout is an
/// implementation detail that may change between minor versions of
/// `perry-runtime`. Treat it as opaque: pass it around, return it
/// from your FFI function, hand it to other `perry-ffi` helpers,
/// don't peek inside.
///
/// Constructed via [`alloc_string`]; consumed by [`read_string`].
#[repr(transparent)]
#[derive(Copy, Clone)]
pub struct JsString(*mut StringHeader);

impl JsString {
    /// Wrap a raw pointer obtained from `perry-runtime` (e.g., as a
    /// function argument). Use sparingly — prefer
    /// [`read_string`] / [`alloc_string`] when possible.
    ///
    /// # Safety
    ///
    /// `ptr` must either be null or point to a valid `StringHeader`
    /// allocated by Perry's runtime. Borrowing rules: the pointee is
    /// valid for the lifetime of the calling FFI invocation.
    pub unsafe fn from_raw(ptr: *mut StringHeader) -> Self {
        Self(ptr)
    }

    /// Unwrap to the raw pointer, for callers that need to forward
    /// the value back through `perry-runtime`'s public ABI directly.
    /// Most wrappers should not need this.
    pub fn as_raw(self) -> *mut StringHeader {
        self.0
    }

    /// True if the handle is null. Null is what the runtime returns
    /// in error paths (allocation failure, invalid input). FFI
    /// callers usually want to check this and return undefined or
    /// propagate.
    pub fn is_null(self) -> bool {
        self.0.is_null()
    }
}

/// Allocate a new JS string in Perry's arena from a Rust `&str`.
///
/// The returned [`JsString`] is owned by the runtime — Perry's GC
/// will reclaim it when no live references remain. Wrappers
/// typically return this directly to TypeScript callers via their
/// `extern "C"` boundary.
///
/// ```ignore
/// // Inside an FFI function:
/// #[unsafe(no_mangle)]
/// pub extern "C" fn js_my_module_greet() -> *mut perry_ffi::StringHeader {
///     perry_ffi::alloc_string("hello").as_raw()
/// }
/// ```
pub fn alloc_string(s: &str) -> JsString {
    // SAFETY: `js_string_from_bytes` accepts any `*const u8` + length pair,
    // copies the bytes into a freshly allocated arena slot, and returns the
    // header pointer. The input slice is borrowed only for the duration of
    // the call.
    let ptr = unsafe { js_string_from_bytes(s.as_ptr(), s.len() as u32) };
    JsString(ptr)
}

/// Read a `JsString` as a borrowed `&str`.
///
/// Returns `None` on a null handle or invalid UTF-8. Because Perry's GC can
/// move strings, the borrow is valid only until the next allocation through
/// the Perry runtime. Copy the contents before calling any runtime function
/// that may allocate.
///
/// ```ignore
/// #[unsafe(no_mangle)]
/// pub extern "C" fn js_my_module_echo(input: *const perry_ffi::StringHeader)
///     -> *mut perry_ffi::StringHeader {
///     // SAFETY: input is either null or a valid runtime-allocated header.
///     let handle = unsafe { perry_ffi::JsString::from_raw(input as *mut _) };
///     match perry_ffi::read_string(handle) {
///         Some(s) => perry_ffi::alloc_string(&format!("got: {}", s)).as_raw(),
///         None => std::ptr::null_mut(),
///     }
/// }
/// ```
pub fn read_string(handle: JsString) -> Option<&'static str> {
    let bytes = read_bytes(handle)?;
    std::str::from_utf8(bytes).ok()
}

/// Read a `JsString` as a borrowed `&[u8]` — does not require
/// valid UTF-8. Used by binary-data wrappers (zlib, crypto buffer
/// ops, …) that store arbitrary bytes inside a `StringHeader` but
/// can't go through [`read_string`]'s UTF-8 validation.
///
/// Returns `None` on a null handle. Because Perry's GC can move strings, the
/// borrow is valid only until the next allocation through the Perry runtime.
/// Copy the contents before calling any runtime function that may allocate.
pub fn read_bytes(handle: JsString) -> Option<&'static [u8]> {
    if handle.is_null() {
        return None;
    }
    // SAFETY: `from_raw`'s contract requires `handle.0` to point
    // to a valid `StringHeader`. We bound the slice length by the
    // stored `byte_len` so we never read past the allocation.
    unsafe {
        let header = &*handle.0;
        let len = header.byte_len as usize;
        let data_ptr = (handle.0 as *const u8).add(std::mem::size_of::<StringHeader>());
        Some(std::slice::from_raw_parts(data_ptr, len))
    }
}

pub use perry_abi::wtf8::to_utf8;

/// The text of a `JsString` as it leaves the program: UTF-8, with U+FFFD for
/// half a surrogate pair. The borrow has the limits of [`read_bytes`].
pub fn read_utf8(handle: JsString) -> Option<std::borrow::Cow<'static, [u8]>> {
    let bytes = read_bytes(handle)?;
    // SAFETY: `read_bytes` found a live header.
    let (flags, units) = unsafe { ((*handle.0).flags, (*handle.0).utf16_len) };
    Some(perry_abi::wtf8::payload_to_utf8(flags, units, bytes))
}

/// Copy a runtime string payload into GC-independent Rust storage.
///
/// A null pointer is treated as an empty string. Half a surrogate pair is one
/// U+FFFD. Other invalid UTF-8 is replaced
/// with the Unicode replacement character, matching
/// [`String::from_utf8_lossy`]. Unlike [`read_string`], the returned value
/// remains valid if a later Perry runtime allocation moves the source object.
///
/// # Safety
///
/// `ptr` must be null or point to a valid Perry [`StringHeader`] followed by
/// at least `byte_len` initialized payload bytes. The source must not move or
/// be freed while this function is copying it.
#[inline]
pub unsafe fn copy_string_from_raw<T>(ptr: *const T) -> String {
    if ptr.is_null() {
        return String::new();
    }

    let ptr = ptr.cast::<u8>();
    // SAFETY: upheld by the caller; the payload immediately follows the header.
    let header = unsafe { &*(ptr.cast::<StringHeader>()) };
    let data = unsafe { ptr.add(std::mem::size_of::<StringHeader>()) };
    let bytes = unsafe { std::slice::from_raw_parts(data, header.byte_len as usize) };
    let bytes = perry_abi::wtf8::payload_to_utf8(header.flags, header.utf16_len, bytes);
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(test)]
mod copy_string_tests {
    use super::*;

    fn runtime_string(bytes: &[u8]) -> Vec<u32> {
        let header_len = std::mem::size_of::<StringHeader>();
        let word_count = (header_len + bytes.len()).div_ceil(std::mem::size_of::<u32>());
        let mut storage = vec![0_u32; word_count];

        let header = StringHeader {
            utf16_len: String::from_utf8_lossy(bytes).encode_utf16().count() as u32,
            byte_len: bytes.len() as u32,
            capacity: bytes.len() as u32,
            refcount: 1,
            flags: 0,
        };

        // SAFETY: `Vec<u32>` supplies sufficient alignment and `word_count`
        // reserves enough initialized storage for the header and payload.
        unsafe {
            storage.as_mut_ptr().cast::<StringHeader>().write(header);
            std::ptr::copy_nonoverlapping(
                bytes.as_ptr(),
                storage.as_mut_ptr().cast::<u8>().add(header_len),
                bytes.len(),
            );
        }

        storage
    }

    #[test]
    fn copies_non_ascii_payload_into_owned_storage() {
        let mut storage = runtime_string("Grüße 👋".as_bytes());
        // SAFETY: `runtime_string` created a valid header and payload.
        let copied = unsafe { copy_string_from_raw(storage.as_ptr()) };

        storage.fill(0);
        assert_eq!(copied, "Grüße 👋");
    }

    #[test]
    fn replaces_invalid_utf8_and_accepts_null() {
        let storage = runtime_string(&[b'f', 0x80]);
        // SAFETY: `runtime_string` created a valid header and payload.
        assert_eq!(unsafe { copy_string_from_raw(storage.as_ptr()) }, "f�");
        assert_eq!(unsafe { copy_string_from_raw::<u8>(std::ptr::null()) }, "");
    }
}

/// Allocate a runtime string from raw bytes — bypasses the UTF-8
/// validation [`alloc_string`] does implicitly. Use for compressed
/// payloads, crypto digests, and other binary-as-string outputs
/// that perry-stdlib's existing wrappers carry as `*mut StringHeader`.
pub fn alloc_bytes(bytes: &[u8]) -> JsString {
    let ptr = unsafe { js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32) };
    JsString(ptr)
}

// `StringHeader` is re-exported at the top of this module. External
// wrappers declare their FFI return types as `*mut StringHeader`
// from this crate, not from `perry-runtime` directly — that way a
// layout change in the runtime doesn't immediately become a breaking
// change for wrapper authors. The type itself is the same; this is
// just a stable-named import path.

#[cfg(all(test, feature = "runtime-link"))]
mod tests {
    use super::*;

    #[test]
    fn round_trip_string() {
        let handle = alloc_string("hello, perry-ffi");
        assert!(!handle.is_null());
        let read = read_string(handle).expect("readable");
        assert_eq!(read, "hello, perry-ffi");
    }

    #[test]
    fn empty_string_round_trips() {
        let handle = alloc_string("");
        assert!(!handle.is_null());
        let read = read_string(handle).expect("empty is still readable");
        assert_eq!(read, "");
    }

    #[test]
    fn null_handle_reads_none() {
        // SAFETY: explicitly constructing a null handle is the
        // documented escape; we only read it to verify the None path.
        let null_handle = unsafe { JsString::from_raw(std::ptr::null_mut()) };
        assert!(null_handle.is_null());
        assert_eq!(read_string(null_handle), None);
    }
}

/// Class ids shared by runtime and binding crates.
pub use perry_abi::{
    HANDLE_METHOD_NOT_RUN, RECEIVER_HANDLE_FLOOR, UI_STATE_ID_BAND_END, UI_STATE_ID_BAND_START,
    UI_WINDOW_ID_BAND_END, UI_WINDOW_ID_BAND_START, native_class_ids,
};

mod native_handle_record;
pub use native_handle_record::{
    DeferredCells, NativePayloadCell, NativePropertyBag, PayloadRemoval,
};

/// Runtime-owned static record declarations and allocation.
pub mod runtime_layouts;

/// Initialize standalone native-binding fixtures that link the runtime directly.
#[cfg(feature = "runtime-link")]
#[doc(hidden)]
pub fn initialize_runtime_fixture() {
    _perry_runtime_link::gc::initialize_runtime_fixture();
}

// Providers share the owning function-info mechanism without linking runtime.
#[doc(hidden)]
pub use perry_abi as __fn_info_abi;
pub use perry_abi::STREAM_HIGH_WATER_MARK;
pub use perry_abi::TLS_VERSIONS_NONE;
pub use perry_abi::source_path::without_verbatim_prefix;
/// Declare a provider body's immutable, externally named function-info record.
/// The symbol derives from its fully qualified body path and ABI builders.
#[macro_export]
macro_rules! fn_info {
    (#[realm($path:literal, spec = { length = $length:literal }, emit = metadata)] reference export $($body:ident)::+, $n:tt; $($m:ident($($a:tt)*)),*; bind $binding:ident, $metadata:ident) => {
        macro_rules! $metadata { (length) => { $length }; }
        let $binding = $crate::fn_info!(reference export $($body)::+, $n; $($m($($a)*)),*);
    };
    ($(#[realm($($facts:tt)*)])? reference $($rest:tt)*) => {
        $crate::__fn_info_abi::fn_info! { for $crate::RawClosureHeader; reference $($rest)* }
    };
    ($(#[realm($($facts:tt)*)])? export $($rest:tt)*) => {
        $crate::__fn_info_abi::fn_info! { for $crate::RawClosureHeader; export $($rest)* }
    };
}
