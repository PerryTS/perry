//! WebAssembly pieces of the `globalThis` namespace installer.
//!
//! ## #6558 baseline: spec-shaped surface, graceful failure
//!
//! Perry ships no WebAssembly engine in the default build. This namespace is
//! nevertheless **spec-shaped**: every standard member exists with the right
//! type, `.name` and `.length`, so feature-detection code
//! (`typeof WebAssembly !== "undefined" && WebAssembly.validate(...)`) and
//! lazy wasm-bindgen loaders (photon-node, @jsquash/webp, undici's llhttp
//! probe) run their own catch/fallback paths instead of crashing on an
//! `undefined` read. The failure contract:
//!
//! - `compile` / `compileStreaming` / `instantiate` / `instantiateStreaming`
//!   return a Promise **rejected** with a `WebAssembly.CompileError` whose
//!   message points at issue #6558 — never a crash, never a hang, never a
//!   synchronous throw where the spec says reject.
//! - `validate(bytes)` returns `false` (spec-legal for any module, and the
//!   honest answer for "can I run this here").
//! - `new WebAssembly.Module(...)` throws `CompileError` synchronously (the
//!   spec's shape for an unsupported/invalid module); `Instance` throws
//!   `LinkError`; `Table` / `Global` throw `RuntimeError`.
//! - `new WebAssembly.Memory({ initial })` genuinely works: it backs the
//!   instance with a real zero-filled `ArrayBuffer` (`initial` 64KiB pages)
//!   and supports `grow(delta)`. Feature probes that allocate one page
//!   succeed.
//! - `CompileError` / `LinkError` / `RuntimeError` construct real error
//!   objects (`instanceof Error` is true) and `instanceof` against the
//!   namespace constructors brand-checks by error `.name` (see
//!   `webassembly_error_ctor_instanceof`, consulted from
//!   `js_instanceof_dynamic`).
//!
//! When the program installs the WebAssembly engine (the opt-in
//! `--enable-wasm-runtime` wasmi path, issue #76: perry links
//! `perry-wasm-host` and the generated installer calls
//! `js_runtime_install_wasm_host`), `validate` / `compile` / `instantiate`,
//! the `Module` constructor + metadata statics, and the synchronous
//! `Instance(module, imports)` constructor route to the real host shims in
//! `crate::webassembly` through [`WasmEngine`] instead. The namespace names the
//! engine only through that table, so a program without WebAssembly links
//! none of it. The streaming entry points still reject (no `Response`-driven
//! compile in the host MVP).
//!
//! NOTE: the statically-recognized spellings (`WebAssembly.compile(bytes)`
//! etc. written literally against the global) lower to dedicated HIR
//! intrinsics in `perry-hir` and never reach this namespace object — they
//! auto-link the wasmi host archive. This file is the surface every aliased /
//! dynamic access hits (`const WA = globalThis.WebAssembly; WA.compile(...)`,
//! which is also how minified bundles usually spell it).

use super::*;

/// One-line story every graceful-failure message carries. Keep the issue URL
/// in here — it is the actionable breadcrumb when this surfaces in an app log.
pub(crate) const WASM_UNSUPPORTED_HINT: &str = "perry does not support WebAssembly yet; \
     WASM-dependent features degrade gracefully (tracked in \
     https://github.com/PerryTS/perry/issues/6558)";

const WASM_PAGE_BYTES: u32 = 65536;
/// Largest page count whose byte size still fits the `i32` ArrayBuffer
/// allocator (`js_array_buffer_new`): 32767 pages = 2GiB - 64KiB.
const WASM_MAX_PAGES: u32 = (i32::MAX as u32) / WASM_PAGE_BYTES;

/// The engine entry points the namespace dispatches to once
/// `js_runtime_install_wasm_host` installed them (`crate::webassembly::ENGINE`).
pub(crate) struct WasmEngine {
    pub(crate) validate: extern "C" fn(f64) -> f64,
    pub(crate) compile: extern "C" fn(f64) -> f64,
    pub(crate) instantiate: extern "C" fn(f64, f64) -> f64,
    pub(crate) module_new: extern "C" fn(f64) -> f64,
    pub(crate) instance_new: extern "C" fn(f64, f64, f64) -> f64,
    pub(crate) table_new: extern "C" fn(f64, f64) -> f64,
    pub(crate) table_get: extern "C" fn(f64, f64) -> f64,
    pub(crate) table_set: fn(f64, f64, Option<f64>) -> f64,
    pub(crate) table_grow: fn(f64, f64, Option<f64>) -> f64,
    pub(crate) table_length: extern "C" fn(f64) -> f64,
    pub(crate) global_new: extern "C" fn(f64, f64, f64) -> f64,
    /// The value of a `WebAssembly.Global`, `None` for any other value.
    pub(crate) global_value: fn(f64) -> Option<f64>,
    pub(crate) memory_new: extern "C" fn(u32, u32, f64) -> f64,
    pub(crate) memory_grow: extern "C" fn(f64, u32) -> f64,
    pub(crate) module_exports: extern "C" fn(f64) -> f64,
    pub(crate) module_imports: extern "C" fn(f64) -> f64,
    pub(crate) module_custom_sections: extern "C" fn(f64, f64) -> f64,
}

/// A feature-hook slot, not an `AtomicPtr`: LLVM rewrites a pointer global
/// with one non-null store into a direct reference to the stored value, which
/// would keep the whole engine in every program that builds the namespace.
static ENGINE: crate::feature_hooks::Hook<&'static WasmEngine> =
    crate::feature_hooks::Hook::empty();

pub(crate) fn install_engine(engine: &'static WasmEngine) {
    ENGINE.set(engine);
}

#[inline]
fn engine() -> Option<&'static WasmEngine> {
    ENGINE.peek()
}

#[inline]
fn undefined() -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

fn named_key(bytes: &[u8]) -> *mut crate::string::StringHeader {
    crate::string::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32)
}

fn value_heap_ptr(value: f64) -> Option<*mut u8> {
    let raw = crate::value::addr_class::object_ref_addr(value);
    if raw == 0 {
        return None;
    }
    Some(raw as *mut u8)
}

fn value_gc_type(value: f64) -> Option<u8> {
    let ptr = value_heap_ptr(value)?;
    // Magnitude-classify (reject handle band / implausible / small-buf slab)
    // before dereferencing `ptr - GC_HEADER_SIZE` (#6279).
    let header = unsafe { crate::value::addr_class::try_read_gc_header(ptr as usize)? };
    Some(header.obj_type)
}

fn value_object_ptr(value: f64) -> Option<*mut ObjectHeader> {
    if value_gc_type(value) == Some(crate::gc::GC_TYPE_OBJECT) {
        Some(value_heap_ptr(value)? as *mut ObjectHeader)
    } else {
        None
    }
}

// ────────────────────────────────────────────────────────────────────────
// Graceful-failure error factory (#6558)
// ────────────────────────────────────────────────────────────────────────

/// Build a `WebAssembly.<name>Error`-shaped error object: an ordinary
/// `ErrorHeader` (so `instanceof Error`, `.message`, `.stack` all work)
/// whose `.name` is `CompileError` / `LinkError` / `RuntimeError`.
fn wasm_error_with_message(name: &'static [u8], message: &str) -> crate::error::CoreError {
    let message_ptr = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::error::CoreError::named_bytes(name, message_ptr)
}

/// The user-facing constructor path: coerce an arbitrary message VALUE the
/// way `new Error(v)` does (`undefined` → empty message).
fn wasm_error_from_message_value(name: &'static [u8], message: f64) -> f64 {
    let jv = crate::value::JSValue::from_bits(message.to_bits());
    let message_ptr = if jv.is_undefined() {
        crate::string::js_string_from_bytes(b"".as_ptr(), 0)
    } else {
        crate::builtins::js_string_coerce(message)
    };
    let err = crate::error::js_error_new_with_name_message_bytes(name, message_ptr);
    crate::value::js_nanbox_pointer(err as i64)
}

fn wasm_unsupported_error(name: &'static [u8], api: &str) -> crate::error::CoreError {
    wasm_error_with_message(name, &format!("{api}: {WASM_UNSUPPORTED_HINT}"))
}

/// A Promise rejected with a `WebAssembly.CompileError` carrying the #6558
/// unsupported message. This is the graceful-failure result of every async
/// entry point below.
fn wasm_unsupported_rejection(api: &str) -> f64 {
    let error = wasm_unsupported_error(b"CompileError", api).value();
    let promise = crate::promise::js_promise_rejected(error);
    crate::value::js_nanbox_pointer(promise as i64)
}

// ────────────────────────────────────────────────────────────────────────
// Live WebAssembly.Module wrapper registry
// ────────────────────────────────────────────────────────────────────────

// The wrapper's meta record owns its trusted native host state. Public
// __wasm* properties remain compatibility data, never the brand.
#[path = "webassembly_wrapper_state.rs"]
pub(crate) mod owned_wrappers;
pub(crate) fn register_module_wrapper(wrapper: usize, host_handle: usize) {
    owned_wrappers::attach(wrapper, owned_wrappers::Kind::Module, host_handle);
}
pub(crate) fn register_extern_wrapper(wrapper: usize, kind: &'static [u8], host_handle: usize) {
    if let Some(kind) = owned_wrappers::Kind::from_bytes(kind) {
        owned_wrappers::attach(wrapper, kind, host_handle);
    }
}
pub(crate) fn registered_extern_handle(wrapper: usize, expected_kind: &[u8]) -> Option<usize> {
    owned_wrappers::handle(wrapper, owned_wrappers::Kind::from_bytes(expected_kind)?)
}
pub(crate) fn registered_module_handle(wrapper: usize) -> Option<usize> {
    owned_wrappers::handle(wrapper, owned_wrappers::Kind::Module)
}

// ────────────────────────────────────────────────────────────────────────
// instanceof support for the namespace error constructors
// ────────────────────────────────────────────────────────────────────────

/// Resolve a candidate `instanceof` RHS back to the wasm error constructor
/// it is (if any), identified by the constructor thunk `func_ptr` — stable
/// across GC moves, and not forgeable by a user function that merely shares
/// the name. Returns the error `.name` the constructor brands.
fn webassembly_error_ctor_expected_name(type_ref: f64) -> Option<&'static [u8]> {
    let jv = crate::value::JSValue::from_bits(type_ref.to_bits());
    if !jv.is_pointer() {
        return None;
    }
    let ptr = jv.as_pointer::<u8>() as *const crate::closure::ClosureHeader;
    if ptr.is_null()
        || !(ptr as usize).is_multiple_of(std::mem::align_of::<crate::closure::ClosureHeader>())
    {
        return None;
    }
    // `is_valid_obj_ptr` alone does not reject the small-handle band on
    // Linux/Windows/Android/iOS — use the canonical band+heap-floor pairing
    // (#6279).
    if !crate::value::addr_class::is_plausible_heap_addr(ptr as usize) {
        return None;
    }
    unsafe {
        if !crate::closure::closure_kind_probe(ptr as usize) {
            return None;
        }
        let func_ptr = (*ptr).code() as usize;
        if func_ptr == webassembly_compile_error_ctor_thunk as *const u8 as usize {
            Some(b"CompileError")
        } else if func_ptr == webassembly_link_error_ctor_thunk as *const u8 as usize {
            Some(b"LinkError")
        } else if func_ptr == webassembly_runtime_error_ctor_thunk as *const u8 as usize {
            Some(b"RuntimeError")
        } else {
            None
        }
    }
}

fn error_value_name_matches(value: f64, expected: &[u8]) -> bool {
    if value_gc_type(value) != Some(crate::gc::GC_TYPE_ERROR) {
        return false;
    }
    let Some(ptr) = value_heap_ptr(value) else {
        return false;
    };
    let err = ptr as *const crate::error::ErrorHeader;
    unsafe {
        let name = (*err).name;
        if name.is_null() {
            return false;
        }
        let len = (*name).byte_len as usize;
        if len != expected.len() {
            return false;
        }
        let data = (name as *const u8).add(std::mem::size_of::<crate::string::StringHeader>());
        std::slice::from_raw_parts(data, len) == expected
    }
}

/// `e instanceof WebAssembly.CompileError` (and LinkError / RuntimeError).
/// The wasm error constructors live on the WebAssembly NAMESPACE — not on
/// `globalThis` — and their instances are `ErrorHeader`-backed values with
/// no prototype chain reaching the namespace constructor's `.prototype`, so
/// neither the builtin-name path nor the ordinary prototype walk in
/// `js_instanceof_dynamic` can brand them. `Some(matches)` when `type_ref`
/// IS one of the three constructors; `None` for every other RHS.
pub(crate) fn webassembly_error_ctor_instanceof(value: f64, type_ref: f64) -> Option<bool> {
    let expected = webassembly_error_ctor_expected_name(type_ref)?;
    Some(error_value_name_matches(value, expected))
}

/// Resolve a candidate `instanceof` RHS to the `__wasmKind` brand tag its
/// constructed instances carry, identified by the constructor thunk
/// `func_ptr` — stable across GC moves and not forgeable by a user function
/// that merely shares the name. Returns `None` for any RHS that is not a
/// WebAssembly *value* constructor whose instances carry that tag.
fn webassembly_value_ctor_expected_kind(type_ref: f64) -> Option<&'static [u8]> {
    let jv = crate::value::JSValue::from_bits(type_ref.to_bits());
    if !jv.is_pointer() {
        return None;
    }
    let ptr = jv.as_pointer::<u8>() as *const crate::closure::ClosureHeader;
    if ptr.is_null()
        || !(ptr as usize).is_multiple_of(std::mem::align_of::<crate::closure::ClosureHeader>())
    {
        return None;
    }
    // Match the heap-address vetting `webassembly_error_ctor_expected_name`
    // uses before the deref (#6279).
    if !crate::value::addr_class::is_plausible_heap_addr(ptr as usize) {
        return None;
    }
    unsafe {
        if !crate::closure::closure_kind_probe(ptr as usize) {
            return None;
        }
        let func_ptr = (*ptr).code() as usize;
        if func_ptr == webassembly_module_ctor_thunk as *const u8 as usize {
            Some(b"module")
        } else {
            None
        }
    }
}

/// Whether `value` is a genuine WebAssembly module wrapper this runtime
/// produced. The enumerable, writable compatibility properties are ignored:
/// even copying a real host pointer from a genuine module cannot brand another
/// object. The GC-aware wrapper-address side table is the internal slot.
fn value_wasm_kind_matches(value: f64, expected: &[u8]) -> bool {
    if expected != b"module" {
        return false;
    }
    let Some(obj) = value_object_ptr(value) else {
        return false;
    };
    registered_module_handle(obj as usize).is_some()
}

pub(crate) fn is_registered_wasm_module(value: f64) -> bool {
    value_object_ptr(value)
        .is_some_and(|object| registered_module_handle(object as usize).is_some())
}

/// `mod instanceof WebAssembly.Module` for the wasm-host module wrapper.
/// That wrapper is a plain heap object whose `[[Prototype]]` does NOT reach
/// `WebAssembly.Module.prototype` — the same shape problem the namespace
/// error constructors have (see `webassembly_error_ctor_instanceof`) — so
/// the ordinary prototype walk in `js_instanceof_dynamic` cannot brand it.
/// Identify the RHS by its constructor thunk `func_ptr` and brand-check the
/// instance by its internal wrapper registration. Returns `Some(true)` on a positive
/// match; `None` otherwise, so a non-matching value still falls through to
/// the prototype walk — which is how `WebAssembly.Memory` instances (linked
/// to `Memory.prototype` by the dynamic construct path) already resolve, and
/// how a foreign object correctly answers `false`.
pub(crate) fn webassembly_value_ctor_instanceof(value: f64, type_ref: f64) -> Option<bool> {
    let expected = webassembly_value_ctor_expected_kind(type_ref)?;
    if value_wasm_kind_matches(value, expected) {
        Some(true)
    } else {
        None
    }
}

// ────────────────────────────────────────────────────────────────────────
// Constructor-call plumbing
// ────────────────────────────────────────────────────────────────────────

/// Whether the current dispatch is a `new <this constructor>` construction.
/// The dynamic construct path (`js_new_function_construct`) binds
/// `new.target` to the constructor value around the body call; a plain call
/// leaves it as whatever enclosing construction (if any) set — never OUR
/// closure. (A dynamic `class X extends WebAssembly.Memory` construction
/// passes X as new.target and is reported as a plain call here; subclassing
/// the wasm builtins is out of the #6558 baseline.)
fn invoked_as_constructor(closure: *const crate::closure::ClosureHeader) -> bool {
    if closure.is_null() {
        return false;
    }
    let bits = js_new_target_get().to_bits();
    if (bits >> 48) != 0x7FFD {
        return false;
    }
    ((bits & crate::value::POINTER_MASK) as usize) == closure as usize
}

fn throw_requires_new(what: &str) -> ! {
    super::super::object_ops::throw_object_type_error(
        format!("Constructor {what} requires 'new'").as_bytes(),
    )
}

// ────────────────────────────────────────────────────────────────────────
// Async entry points: compile / instantiate / *Streaming
// ────────────────────────────────────────────────────────────────────────

extern "C" fn webassembly_compile_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    bytes: f64,
) -> f64 {
    match engine() {
        Some(engine) => (engine.compile)(bytes),
        None => wasm_unsupported_rejection("WebAssembly.compile"),
    }
}

extern "C" fn webassembly_instantiate_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    bytes: f64,
    imports: f64,
) -> f64 {
    match engine() {
        Some(engine) => (engine.instantiate)(bytes, imports),
        None => wasm_unsupported_rejection("WebAssembly.instantiate"),
    }
}

extern "C" fn webassembly_validate_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    bytes: f64,
) -> f64 {
    match engine() {
        Some(engine) => (engine.validate)(bytes),
        None => f64::from_bits(crate::value::JSValue::bool(false).bits()),
    }
}

/// Streaming compiles need a `Response`-driven source; the wasmi host MVP
/// has no streaming path either, so these reject with or without the engine.
extern "C" fn webassembly_compile_streaming_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _source: f64,
) -> f64 {
    wasm_unsupported_rejection("WebAssembly.compileStreaming")
}

extern "C" fn webassembly_instantiate_streaming_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _source: f64,
) -> f64 {
    wasm_unsupported_rejection("WebAssembly.instantiateStreaming")
}

/// `WebAssembly.promising` (JSPI) — kept as an existing-but-inert function.
extern "C" fn webassembly_unsupported_static_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _arg: f64,
) -> f64 {
    undefined()
}

// ────────────────────────────────────────────────────────────────────────
// Constructors
// ────────────────────────────────────────────────────────────────────────

extern "C" fn webassembly_module_ctor_thunk(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    bytes: f64,
) -> f64 {
    if !invoked_as_constructor(closure) {
        throw_requires_new("WebAssembly.Module");
    }
    match engine() {
        // Real wasmi compile; throws CompileError itself on invalid bytes.
        Some(engine) => (engine.module_new)(bytes),
        None => crate::exception::throw_core(wasm_unsupported_error(
            b"CompileError",
            "WebAssembly.Module",
        )),
    }
}

extern "C" fn webassembly_instance_ctor_thunk(
    closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    module: f64,
    imports: f64,
) -> f64 {
    if !invoked_as_constructor(closure) {
        throw_requires_new("WebAssembly.Instance");
    }
    match engine() {
        Some(engine) => (engine.instance_new)(module, imports, this.as_f64()),
        None => crate::exception::throw_core(wasm_unsupported_error(
            b"LinkError",
            "WebAssembly.Instance",
        )),
    }
}

extern "C" fn webassembly_table_ctor_thunk(
    closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    descriptor: f64,
) -> f64 {
    if !invoked_as_constructor(closure) {
        throw_requires_new("WebAssembly.Table");
    }
    match engine() {
        Some(engine) => (engine.table_new)(descriptor, this.as_f64()),
        None => crate::exception::throw_core(wasm_unsupported_error(
            b"RuntimeError",
            "WebAssembly.Table",
        )),
    }
}

extern "C" fn webassembly_global_ctor_thunk(
    closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    descriptor: f64,
    initial: f64,
) -> f64 {
    if !invoked_as_constructor(closure) {
        throw_requires_new("WebAssembly.Global");
    }
    match engine() {
        Some(engine) => (engine.global_new)(descriptor, initial, this.as_f64()),
        None => crate::exception::throw_core(wasm_unsupported_error(
            b"RuntimeError",
            "WebAssembly.Global",
        )),
    }
}

/// `WebAssembly.Global.prototype.valueOf`: the global's value, a Number or a
/// BigInt. Without an engine there are no globals, so every receiver is wrong.
extern "C" fn webassembly_global_value_of_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    engine()
        .and_then(|engine| (engine.global_value)(this.as_f64()))
        .unwrap_or_else(|| {
            crate::object::object_ops::throw_object_type_error(
                b"WebAssembly.Global.valueOf(): Receiver is not a WebAssembly.Global",
            )
        })
}

// ── Memory: minimally functional (real ArrayBuffer backing) ─────────────

enum MemoryCtorError {
    /// Descriptor missing / not an object / `initial` absent or not a
    /// non-negative number → TypeError per spec.
    Type(&'static str),
    /// `initial` (or `maximum`) out of the representable page range →
    /// RangeError per spec.
    Range(&'static str),
}

/// Validate a `MemoryDescriptor` and return the requested `initial` page
/// count. Split from the thunk so the unit tests can exercise every arm
/// without triggering the `js_throw` unwind path.
fn wasm_memory_descriptor_pages(descriptor: f64) -> Result<u32, MemoryCtorError> {
    let Some(obj) = value_object_ptr(descriptor) else {
        return Err(MemoryCtorError::Type(
            "WebAssembly.Memory(): argument must be a memory descriptor object",
        ));
    };
    let initial_raw = js_object_get_field_by_name_f64(obj, named_key(b"initial"));
    let initial = crate::value::JSValue::from_bits(initial_raw.to_bits()).to_number();
    if !initial.is_finite() || initial < 0.0 {
        return Err(MemoryCtorError::Type(
            "WebAssembly.Memory(): descriptor property 'initial' must be a non-negative number",
        ));
    }
    let pages = initial.trunc();
    if pages > WASM_MAX_PAGES as f64 {
        return Err(MemoryCtorError::Range(
            "WebAssembly.Memory(): could not allocate the requested initial pages",
        ));
    }
    let pages = pages as u32;
    let maximum_raw = js_object_get_field_by_name_f64(obj, named_key(b"maximum"));
    let maximum_jv = crate::value::JSValue::from_bits(maximum_raw.to_bits());
    if !maximum_jv.is_undefined() {
        let maximum = maximum_jv.to_number();
        if maximum.is_finite() && maximum.trunc() < pages as f64 {
            return Err(MemoryCtorError::Range(
                "WebAssembly.Memory(): 'maximum' must be at least 'initial'",
            ));
        }
    }
    Ok(pages)
}

fn wasm_memory_descriptor_maximum(descriptor: f64) -> u32 {
    let Some(obj) = value_object_ptr(descriptor) else {
        return u32::MAX;
    };
    let maximum = crate::value::JSValue::from_bits(
        js_object_get_field_by_name_f64(obj, named_key(b"maximum")).to_bits(),
    );
    if maximum.is_undefined() {
        u32::MAX
    } else {
        maximum.to_number().trunc().max(0.0).min(u32::MAX as f64) as u32
    }
}

fn wasm_memory_new_buffer(pages: u32) -> f64 {
    let buf = crate::buffer::js_array_buffer_new((pages * WASM_PAGE_BYTES) as i32);
    crate::value::js_nanbox_pointer(buf as i64)
}

extern "C" fn webassembly_memory_ctor_thunk(
    closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    descriptor: f64,
) -> f64 {
    if !invoked_as_constructor(closure) {
        throw_requires_new("WebAssembly.Memory");
    }
    let pages = match wasm_memory_descriptor_pages(descriptor) {
        Ok(pages) => pages,
        Err(MemoryCtorError::Type(msg)) => {
            super::super::object_ops::throw_object_type_error(msg.as_bytes())
        }
        Err(MemoryCtorError::Range(msg)) => {
            let message_ptr = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
            crate::exception::throw_core(crate::error::CoreError::range_error(message_ptr));
        }
    };
    // The dynamic construct path pre-allocated the receiver with
    // `Memory.prototype` linked (so `instanceof` works); fill it in place.
    let this = f64::from_bits(this.bits());
    if let Some(engine) = engine() {
        (engine.memory_new)(pages, wasm_memory_descriptor_maximum(descriptor), this)
    } else {
        let buffer = wasm_memory_new_buffer(pages);
        if let Some(this_obj) = value_object_ptr(this) {
            crate::wasm_hook_slots::set_memory_buffer(this_obj, buffer);
            undefined()
        } else {
            // Reached only from a non-construct dispatch that faked new.target;
            // still return a usable standalone instance rather than crashing.
            let obj = js_object_alloc(0, 1);
            if obj.is_null() {
                return undefined();
            }
            crate::wasm_hook_slots::set_memory_buffer(obj, buffer);
            crate::value::js_nanbox_pointer(obj as i64)
        }
    }
}

fn memory_buffer_ptr(value: f64) -> Option<*mut crate::buffer::BufferHeader> {
    let ptr = value_heap_ptr(value)?;
    if crate::buffer::is_array_buffer(ptr as usize) {
        Some(ptr as *mut crate::buffer::BufferHeader)
    } else {
        None
    }
}

/// Grow logic split from the thunk for unit-testability: returns the OLD
/// page count on success, replacing the receiver's `buffer` with a larger
/// copy (the spec detaches the old buffer; perry's baseline leaves the old
/// buffer intact — stale aliases keep reading the pre-grow bytes).
fn wasm_memory_grow_on(this: f64, delta: f64) -> Result<u32, MemoryCtorError> {
    if let (Some(engine), Some(object)) = (engine(), value_object_ptr(this))
        && registered_extern_handle(object as usize, b"memory").is_some()
    {
        if !delta.is_finite() || delta < 0.0 {
            return Err(MemoryCtorError::Type(
                "WebAssembly.Memory.grow(): argument must be a non-negative number",
            ));
        }
        let old = (engine.memory_grow)(this, delta.trunc() as u32);
        if old >= 0.0 {
            return Ok(old as u32);
        }
        return Err(MemoryCtorError::Range(
            "WebAssembly.Memory.grow(): could not grow memory",
        ));
    }
    let Some(this_obj) = value_object_ptr(this) else {
        return Err(MemoryCtorError::Type(
            "WebAssembly.Memory.prototype.grow called on an incompatible receiver",
        ));
    };
    let buffer_val = js_object_get_field_by_name_f64(this_obj, named_key(b"buffer"));
    let Some(buf) = memory_buffer_ptr(buffer_val) else {
        return Err(MemoryCtorError::Type(
            "WebAssembly.Memory.prototype.grow called on an incompatible receiver",
        ));
    };
    if !delta.is_finite() || delta < 0.0 {
        return Err(MemoryCtorError::Type(
            "WebAssembly.Memory.grow(): argument must be a non-negative number",
        ));
    }
    let delta_pages = delta.trunc();
    let old_bytes = unsafe { crate::buffer::store::raw_length(buf as usize) } as usize;
    let old_pages = (old_bytes / WASM_PAGE_BYTES as usize) as u32;
    if delta_pages > (WASM_MAX_PAGES - old_pages) as f64 {
        return Err(MemoryCtorError::Range(
            "WebAssembly.Memory.grow(): could not grow memory",
        ));
    }
    let new_pages = old_pages + delta_pages as u32;
    let new_buf = crate::buffer::js_array_buffer_new((new_pages * WASM_PAGE_BYTES) as i32);
    if new_buf.is_null() {
        return Err(MemoryCtorError::Range(
            "WebAssembly.Memory.grow(): could not grow memory",
        ));
    }
    if old_bytes > 0 {
        crate::buffer::bytes::no_gc(|scope| unsafe {
            let source =
                crate::buffer::bytes::bytes(crate::value::js_nanbox_pointer(buf as i64), scope)
                    .expect("live wasm store");
            let target = crate::buffer::bytes::bytes_mut(
                crate::value::js_nanbox_pointer(new_buf as i64),
                scope,
            )
            .expect("new wasm store");
            target[..old_bytes].copy_from_slice(source);
        });
    }
    crate::wasm_hook_slots::set_memory_buffer(
        this_obj,
        crate::value::js_nanbox_pointer(new_buf as i64),
    );
    Ok(old_pages)
}

extern "C" fn webassembly_memory_grow_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    delta: f64,
) -> f64 {
    let this = f64::from_bits(this.bits());
    match wasm_memory_grow_on(this, delta) {
        Ok(old_pages) => old_pages as f64,
        Err(MemoryCtorError::Type(msg)) => {
            super::super::object_ops::throw_object_type_error(msg.as_bytes())
        }
        Err(MemoryCtorError::Range(msg)) => {
            let message_ptr = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
            crate::exception::throw_core(crate::error::CoreError::range_error(message_ptr));
        }
    }
}

// ── Table.prototype members: the receiver is the table, the host reads it ──

fn table_member_receiver_error(api: &str) -> ! {
    super::super::object_ops::throw_object_type_error(
        format!("WebAssembly.Table.{api}(): Receiver is not a WebAssembly.Table").as_bytes(),
    )
}

/// The engine, when `this` is a table wrapper this runtime produced.
fn table_member_engine(this: crate::closure::JsThis, api: &str) -> (&'static WasmEngine, f64) {
    let this = f64::from_bits(this.bits());
    match (engine(), value_object_ptr(this)) {
        (Some(engine), Some(object))
            if registered_extern_handle(object as usize, b"table").is_some() =>
        {
            (engine, this)
        }
        _ => table_member_receiver_error(api),
    }
}

extern "C" fn webassembly_table_get_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    index: f64,
) -> f64 {
    let (engine, table) = table_member_engine(this, "get");
    (engine.table_get)(table, index)
}

/// The argument after the ones a method names, `None` when the call passed
/// none: `set` and `grow` tell that from `undefined`.
fn passed_argument(rest: f64) -> Option<f64> {
    let rest = crate::value::JSValue::from_bits(rest.to_bits());
    if !rest.is_pointer() {
        return None;
    }
    let rest = rest.as_pointer::<crate::array::ArrayHeader>();
    (crate::array::js_array_length(rest) > 0).then(|| crate::array::js_array_get_f64(rest, 0))
}

extern "C" fn webassembly_table_set_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    index: f64,
    rest: f64,
) -> f64 {
    let (engine, table) = table_member_engine(this, "set");
    (engine.table_set)(table, index, passed_argument(rest))
}

extern "C" fn webassembly_table_grow_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    delta: f64,
    rest: f64,
) -> f64 {
    let (engine, table) = table_member_engine(this, "grow");
    (engine.table_grow)(table, delta, passed_argument(rest))
}

extern "C" fn webassembly_table_length_getter_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let (engine, table) = table_member_engine(this, "length");
    (engine.table_length)(table)
}

// ── Error constructors ──────────────────────────────────────────────────

extern "C" fn webassembly_compile_error_ctor_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    message: f64,
) -> f64 {
    wasm_error_from_message_value(b"CompileError", message)
}

extern "C" fn webassembly_link_error_ctor_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    message: f64,
) -> f64 {
    wasm_error_from_message_value(b"LinkError", message)
}

extern "C" fn webassembly_runtime_error_ctor_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    message: f64,
) -> f64 {
    wasm_error_from_message_value(b"RuntimeError", message)
}

// ── Module metadata statics ─────────────────────────────────────────────

/// Without the engine no `WebAssembly.Module` instance can exist, so any
/// argument fails the spec's brand check → synchronous TypeError.
extern "C" fn webassembly_module_exports_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    module: f64,
) -> f64 {
    match engine() {
        Some(engine) => (engine.module_exports)(module),
        None => super::super::object_ops::throw_object_type_error(
            b"WebAssembly.Module.exports(): Argument 0 must be a WebAssembly.Module",
        ),
    }
}

extern "C" fn webassembly_module_imports_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    module: f64,
) -> f64 {
    match engine() {
        Some(engine) => (engine.module_imports)(module),
        None => super::super::object_ops::throw_object_type_error(
            b"WebAssembly.Module.imports(): Argument 0 must be a WebAssembly.Module",
        ),
    }
}

extern "C" fn webassembly_module_custom_sections_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    module: f64,
    name: f64,
) -> f64 {
    match engine() {
        Some(engine) => (engine.module_custom_sections)(module, name),
        None => super::super::object_ops::throw_object_type_error(
            b"WebAssembly.Module.customSections(): Argument 0 must be a WebAssembly.Module",
        ),
    }
}

// ────────────────────────────────────────────────────────────────────────
// Namespace assembly
// ────────────────────────────────────────────────────────────────────────

// Inlined into the population (its one-pass copy and its phase copy), as it was
// when the population was its only caller.
#[inline(always)]
pub(super) fn create_webassembly_namespace() -> f64 {
    let ns_obj = crate::realm_decl! { birth js_object_alloc(0, 0); realm { WebAssembly, kind = namespace, members = { Module; Instance; Memory; Table; Global; CompileError; LinkError; RuntimeError; Exception; Tag; JSTag, attrs = configurable; compile, attrs = writable | enumerable | configurable; validate, attrs = writable | enumerable | configurable; instantiate, attrs = writable | enumerable | configurable; compileStreaming, attrs = writable | enumerable | configurable; instantiateStreaming, attrs = writable | enumerable | configurable; promising, attrs = writable | enumerable | configurable; [Symbol.toStringTag] = "WebAssembly"; }, births = [ArrayBuffer, Promise, Uint8Array]; } };
    if ns_obj.is_null() {
        return undefined();
    }

    let module_ctor = install_webassembly_constructor(
        ns_obj,
        "Module",
        crate::fn_info!(#[realm(WebAssembly.Module, kind = constructor, members = { exports, attrs = writable | enumerable | configurable; imports, attrs = writable | enumerable | configurable; customSections, attrs = writable | enumerable | configurable; })] export crate::object::global_this::global_this_webassembly::webassembly_module_ctor_thunk, 1; with_declared(1)),
    );
    if !module_ctor.is_null() {
        install_webassembly_static_fn(
            module_ctor as *mut ObjectHeader,
            "exports",
            crate::fn_info!(#[realm(WebAssembly.Module.exports, constructible = true)] export crate::object::global_this::global_this_webassembly::webassembly_module_exports_thunk, 1; with_declared(1)),
            1,
            true,
        );
        install_webassembly_static_fn(
            module_ctor as *mut ObjectHeader,
            "imports",
            crate::fn_info!(#[realm(WebAssembly.Module.imports, constructible = true)] export crate::object::global_this::global_this_webassembly::webassembly_module_imports_thunk, 1; with_declared(1)),
            1,
            true,
        );
        install_webassembly_static_fn(
            module_ctor as *mut ObjectHeader,
            "customSections",
            crate::fn_info!(#[realm(WebAssembly.Module.customSections, constructible = true)] export crate::object::global_this::global_this_webassembly::webassembly_module_custom_sections_thunk, 2; with_declared(2)),
            2,
            true,
        );
    }

    let instance_ctor = install_webassembly_constructor(
        ns_obj,
        "Instance",
        crate::fn_info!(#[realm(WebAssembly.Instance, kind = constructor, spec = {length = 1}, emit = metadata(realm_wasm_constructor_public))] export crate::object::global_this::global_this_webassembly::webassembly_instance_ctor_thunk, 2; with_declared(2)),
    );
    // The optional imports object is a real second call argument (declared 2),
    // while the standard constructor metadata remains
    // `WebAssembly.Instance.length === 1`.
    install_webassembly_proto_data(instance_ctor, "exports", undefined());

    let memory_ctor = install_webassembly_constructor(
        ns_obj,
        "Memory",
        crate::fn_info!(#[realm(WebAssembly.Memory, kind = constructor)] export crate::object::global_this::global_this_webassembly::webassembly_memory_ctor_thunk, 1; with_declared(1)),
    );
    install_webassembly_proto_data(memory_ctor, "buffer", undefined());
    install_webassembly_proto_fn(
        memory_ctor,
        "grow",
        crate::fn_info!(#[realm(WebAssembly.Memory.prototype.grow)] export crate::object::global_this::global_this_webassembly::webassembly_memory_grow_thunk, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
        1,
    );

    let table_ctor = install_webassembly_constructor(
        ns_obj,
        "Table",
        crate::fn_info!(#[realm(WebAssembly.Table, kind = constructor)] export crate::object::global_this::global_this_webassembly::webassembly_table_ctor_thunk, 1; with_declared(1)),
    );
    install_webassembly_proto_fn(
        table_ctor,
        "get",
        crate::fn_info!(#[realm(WebAssembly.Table.prototype.get)] export crate::object::global_this::global_this_webassembly::webassembly_table_get_thunk, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
        1,
    );
    install_webassembly_proto_fn(
        table_ctor,
        "grow",
        crate::fn_info!(#[realm(WebAssembly.Table.prototype.grow)] export crate::object::global_this::global_this_webassembly::webassembly_table_grow_thunk, 2; with_rest(1), with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
        1,
    );
    install_webassembly_proto_getter(
        table_ctor,
        "length",
        crate::fn_info!(#[realm("WebAssembly.Table.prototype.length.<get>", effects = { returns(prim(num)) })] export crate::object::global_this::global_this_webassembly::webassembly_table_length_getter_thunk, 0; with_name("get length"), with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
    );
    install_webassembly_proto_fn(
        table_ctor,
        "set",
        crate::fn_info!(#[realm(WebAssembly.Table.prototype.set)] export crate::object::global_this::global_this_webassembly::webassembly_table_set_thunk, 2; with_rest(1), with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
        1,
    );

    let global_ctor = install_webassembly_constructor(
        ns_obj,
        "Global",
        crate::fn_info!(#[realm(WebAssembly.Global, kind = constructor, spec = {length = 1}, emit = metadata(realm_wasm_constructor_public))] export crate::object::global_this::global_this_webassembly::webassembly_global_ctor_thunk, 2; with_declared(2)),
    );
    install_webassembly_proto_data(global_ctor, "value", undefined());
    install_webassembly_proto_fn(
        global_ctor,
        "valueOf",
        crate::fn_info!(#[realm(WebAssembly.Global.prototype.valueOf)] export crate::object::global_this::global_this_webassembly::webassembly_global_value_of_thunk, 0; with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
        0,
    );

    for (name, info) in [
        (
            "CompileError",
            crate::fn_info!(#[realm(WebAssembly.CompileError, kind = constructor)] export crate::object::global_this::global_this_webassembly::webassembly_compile_error_ctor_thunk, 1; with_declared(1)),
        ),
        (
            "LinkError",
            crate::fn_info!(#[realm(WebAssembly.LinkError, kind = constructor)] export crate::object::global_this::global_this_webassembly::webassembly_link_error_ctor_thunk, 1; with_declared(1)),
        ),
        (
            "RuntimeError",
            crate::fn_info!(#[realm(WebAssembly.RuntimeError, kind = constructor)] export crate::object::global_this::global_this_webassembly::webassembly_runtime_error_ctor_thunk, 1; with_declared(1)),
        ),
        (
            "Exception",
            crate::fn_info!(global_this_builtin_noop_thunk, 1; with_declared(1)),
        ),
        (
            "Tag",
            crate::fn_info!(global_this_builtin_noop_thunk, 1; with_declared(1)),
        ),
    ] {
        let ctor = install_webassembly_constructor(ns_obj, name, info);
        if matches!(name, "CompileError" | "LinkError" | "RuntimeError") {
            install_webassembly_error_proto_data(ctor, name);
        }
    }

    install_webassembly_object_property(
        ns_obj,
        "JSTag",
        super::super::PropertyAttrs::new(false, false, true),
    );

    install_webassembly_static_fn(
        ns_obj,
        "compile",
        crate::fn_info!(#[realm(WebAssembly.compile, constructible = true)] export crate::object::global_this::global_this_webassembly::webassembly_compile_thunk, 1; with_declared(1)),
        1,
        true,
    );
    install_webassembly_static_fn(
        ns_obj,
        "validate",
        crate::fn_info!(#[realm(WebAssembly.validate, constructible = true)] export crate::object::global_this::global_this_webassembly::webassembly_validate_thunk, 1; with_declared(1)),
        1,
        true,
    );
    install_webassembly_static_fn(
        ns_obj,
        "instantiate",
        crate::fn_info!(#[realm(WebAssembly.instantiate, constructible = true, spec = {length = 1}, emit = metadata(realm_webassembly_instantiate_metadata))] export crate::object::global_this::global_this_webassembly::webassembly_instantiate_thunk, 2; with_declared(2)),
        realm_webassembly_instantiate_metadata!(length),
        true,
    );
    install_webassembly_static_fn(
        ns_obj,
        "compileStreaming",
        crate::fn_info!(#[realm(WebAssembly.compileStreaming, constructible = true)] export crate::object::global_this::global_this_webassembly::webassembly_compile_streaming_thunk, 1; with_declared(1)),
        1,
        true,
    );
    install_webassembly_static_fn(
        ns_obj,
        "instantiateStreaming",
        crate::fn_info!(#[realm(WebAssembly.instantiateStreaming, constructible = true)] export crate::object::global_this::global_this_webassembly::webassembly_instantiate_streaming_thunk, 1; with_declared(1)),
        1,
        true,
    );
    install_webassembly_static_fn(
        ns_obj,
        "promising",
        crate::fn_info!(#[realm(WebAssembly.promising, constructible = true)] export crate::object::global_this::global_this_webassembly::webassembly_unsupported_static_thunk, 1; with_declared(1)),
        1,
        true,
    );

    super::generator::set_intrinsic_to_string_tag(ns_obj, "WebAssembly");
    crate::value::js_nanbox_pointer(ns_obj as i64)
}

#[rustfmt::skip] fn install_webassembly_constructor(
    ns_obj: *mut ObjectHeader,
    name: &str,
    info: *const crate::closure::JsFunctionInfo,
) -> *mut crate::closure::ClosureHeader {
    if ns_obj.is_null() {
        return std::ptr::null_mut();
    }
    let closure = crate::closure::js_closure_alloc(info, 0);
    if closure.is_null() {
        return std::ptr::null_mut();
    }
    super::super::native_module::set_bound_native_closure_name(closure, name);
    super::super::native_module::set_builtin_closure_length(closure as usize, realm_wasm_constructor_public!(length));
    super::super::set_builtin_property_attrs(
        closure as usize,
        "name".to_string(),
        super::super::PropertyAttrs::new(false, false, true),
    );
    super::super::set_builtin_property_attrs(
        closure as usize,
        "length".to_string(),
        super::super::PropertyAttrs::new(false, false, true),
    );

    let proto_obj = crate::realm_decl! { birth js_object_alloc(0, 0); realm { WebAssembly.CompileError.prototype, members = { constructor; name = "CompileError", attrs = writable | configurable; message = "", attrs = writable | configurable; }; WebAssembly.Exception.prototype, members = { constructor; [Symbol.toStringTag] = "WebAssembly.Exception"; }; WebAssembly.Global.prototype, members = { constructor; value = undefined, attrs = configurable; valueOf; [Symbol.toStringTag] = "WebAssembly.Global"; }; WebAssembly.Instance.prototype, members = { constructor; exports = undefined, attrs = configurable; [Symbol.toStringTag] = "WebAssembly.Instance"; }; WebAssembly.LinkError.prototype, members = { constructor; name = "LinkError", attrs = writable | configurable; message = "", attrs = writable | configurable; }; WebAssembly.Memory.prototype, members = { constructor; buffer = undefined, attrs = configurable; grow; [Symbol.toStringTag] = "WebAssembly.Memory"; }; WebAssembly.Module.prototype, members = { constructor; [Symbol.toStringTag] = "WebAssembly.Module"; }; WebAssembly.RuntimeError.prototype, members = { constructor; name = "RuntimeError", attrs = writable | configurable; message = "", attrs = writable | configurable; }; WebAssembly.Table.prototype, members = { constructor; get; grow; length = accessor(get = "WebAssembly.Table.prototype.length.<get>"); set; [Symbol.toStringTag] = "WebAssembly.Table"; }; WebAssembly.Tag.prototype, members = { constructor; [Symbol.toStringTag] = "WebAssembly.Tag"; }; } };
    if !proto_obj.is_null() {
        let proto_key = crate::string::js_string_from_bytes(b"prototype".as_ptr(), 9);
        let proto_value = crate::value::js_nanbox_pointer(proto_obj as i64);
        super::super::define_builtin_data_property(
            closure as *mut ObjectHeader,
            proto_key,
            proto_value,
            "prototype".to_string(),
            super::super::PropertyAttrs::new(false, false, false),
        );

        let ctor_key = crate::string::js_string_from_bytes(b"constructor".as_ptr(), 11);
        let ctor_value = crate::value::js_nanbox_pointer(closure as i64);
        super::super::define_builtin_data_property(
            proto_obj,
            ctor_key,
            ctor_value,
            "constructor".to_string(),
            super::super::PropertyAttrs::new(true, false, true),
        );
        // The error prototypes have none.
        if !name.ends_with("Error") {
            super::generator::set_intrinsic_to_string_tag(
                proto_obj,
                &format!("WebAssembly.{name}"),
            );
        }
    }

    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    let value = crate::value::js_nanbox_pointer(closure as i64);
    super::super::define_builtin_data_property(
        ns_obj,
        key,
        value,
        name.to_string(),
        super::super::PropertyAttrs::new(true, false, true),
    );
    closure
}

fn install_webassembly_static_fn(
    obj: *mut ObjectHeader,
    name: &str,
    info: *const crate::closure::JsFunctionInfo,
    arity: u32,
    enumerable: bool,
) {
    if obj.is_null() {
        return;
    }
    let closure = crate::closure::js_closure_alloc(info, 0);
    if closure.is_null() {
        return;
    }
    super::super::native_module::set_bound_native_closure_name(closure, name);
    super::super::native_module::set_builtin_closure_length(closure as usize, arity);
    super::super::set_builtin_property_attrs(
        closure as usize,
        "name".to_string(),
        super::super::PropertyAttrs::new(false, false, true),
    );
    super::super::set_builtin_property_attrs(
        closure as usize,
        "length".to_string(),
        super::super::PropertyAttrs::new(false, false, true),
    );
    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    let value = crate::value::js_nanbox_pointer(closure as i64);
    // Node (v26) descriptor for the namespace FUNCTION members and the
    // `Module.*` metadata statics: { writable: true, enumerable: true,
    // configurable: true } — while the CONSTRUCTOR members are installed
    // non-enumerable (see `install_webassembly_constructor`). Verified
    // against the webassembly-namespace.ts node-suite fixture.
    super::super::define_builtin_data_property(
        obj,
        key,
        value,
        name.to_string(),
        super::super::PropertyAttrs::new(true, enumerable, true),
    );
}

fn webassembly_constructor_proto(ctor: *mut crate::closure::ClosureHeader) -> *mut ObjectHeader {
    if ctor.is_null() {
        return std::ptr::null_mut();
    }
    let value = crate::closure::closure_get_dynamic_prop(ctor as usize, "prototype");
    let jsv = crate::value::JSValue::from_bits(value.to_bits());
    if jsv.is_pointer() {
        jsv.as_pointer::<ObjectHeader>() as *mut ObjectHeader
    } else {
        std::ptr::null_mut()
    }
}

/// The `prototype` of `WebAssembly.<ctor_name>`: the [[Prototype]] a host
/// wrapper of that kind is born with when no `new` receiver supplies one
/// (exports of an instance, `WebAssembly.instantiate` results). `undefined`
/// when the namespace or constructor is gone.
pub(crate) fn wrapper_prototype(ctor_name: &[u8]) -> f64 {
    // A program can reach a wrapper before any read of a global has built the
    // realm: compiled `WebAssembly.instantiate(...)` calls the engine directly.
    crate::object::js_get_global_this();
    let scope = crate::gc::RuntimeHandleScope::new();
    let read = |holder: &crate::gc::RuntimeHandle<'_>, key: &[u8]| -> f64 {
        let key = scope.root_string_ptr(named_key(key));
        let holder = crate::value::JSValue::from_bits(holder.get_nanbox_f64().to_bits());
        if !holder.is_pointer() {
            return undefined();
        }
        let holder = holder.as_pointer::<ObjectHeader>() as *mut ObjectHeader;
        key.with_const_ptr(|key: *const crate::string::StringHeader| {
            js_object_get_field_by_name_f64(holder, key)
        })
    };
    // %WebAssembly% (the realm's original namespace), never the writable
    // global binding: node's `WebAssembly.X.prototype` here is the birth one.
    let namespace = scope.root_nanbox_f64(crate::array::realm_namespace_value("WebAssembly"));
    let ctor = scope.root_nanbox_f64(read(&namespace, ctor_name));
    let ctor = crate::value::JSValue::from_bits(ctor.get_nanbox_f64().to_bits());
    if !ctor.is_pointer() {
        return undefined();
    }
    crate::closure::closure_get_dynamic_prop(ctor.as_pointer::<u8>() as usize, "prototype")
}

fn install_webassembly_proto_fn(
    ctor: *mut crate::closure::ClosureHeader,
    name: &str,
    info: *const crate::closure::JsFunctionInfo,
    arity: u32,
) {
    let proto = webassembly_constructor_proto(ctor);
    if proto.is_null() {
        return;
    }
    install_proto_method(proto, name, info, arity);
}

fn install_webassembly_proto_data(
    ctor: *mut crate::closure::ClosureHeader,
    name: &str,
    value: f64,
) {
    let proto = webassembly_constructor_proto(ctor);
    if proto.is_null() {
        return;
    }
    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    super::super::define_builtin_data_property(
        proto,
        key,
        value,
        name.to_string(),
        super::super::PropertyAttrs::new(false, false, true),
    );
}

/// A WebIDL attribute getter on a constructor's prototype: an accessor with a
/// getter and no setter (assignment to it is rejected, as in node).
fn install_webassembly_proto_getter(
    ctor: *mut crate::closure::ClosureHeader,
    name: &str,
    info: *const crate::closure::JsFunctionInfo,
) {
    let proto = webassembly_constructor_proto(ctor);
    if proto.is_null() {
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let proto_h = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(proto as i64));
    let getter = crate::closure::js_closure_alloc(info, 0);
    if getter.is_null() {
        return;
    }
    let getter_h = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(getter as i64));
    let getter_ptr = |h: &crate::gc::RuntimeHandle<'_>| {
        crate::value::js_nanbox_get_pointer(h.get_nanbox_f64())
            as *mut crate::closure::ClosureHeader
    };
    super::super::native_module::set_bound_native_closure_name(
        getter_ptr(&getter_h),
        &format!("get {name}"),
    );
    super::super::native_module::set_builtin_closure_length(getter_ptr(&getter_h) as usize, 0);
    super::super::native_module::set_builtin_closure_non_constructable(
        getter_ptr(&getter_h) as usize
    );
    let proto_ptr = |h: &crate::gc::RuntimeHandle<'_>| {
        crate::value::js_nanbox_get_pointer(h.get_nanbox_f64()) as *mut ObjectHeader
    };
    unsafe {
        super::super::install_builtin_getter(
            proto_ptr(&proto_h),
            name,
            getter_h.get_nanbox_f64().to_bits(),
        );
    }
}

fn install_webassembly_error_proto_data(ctor: *mut crate::closure::ClosureHeader, name: &str) {
    let proto = webassembly_constructor_proto(ctor);
    if proto.is_null() {
        return;
    }
    let name_key = crate::string::js_string_from_bytes(b"name".as_ptr(), 4);
    let name_string = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    super::super::define_builtin_data_property(
        proto,
        name_key,
        crate::value::js_nanbox_string(name_string as i64),
        "name".to_string(),
        super::super::PropertyAttrs::new(true, false, true),
    );

    let message_key = crate::string::js_string_from_bytes(b"message".as_ptr(), 7);
    let message_string = crate::string::js_string_from_bytes(b"".as_ptr(), 0);
    super::super::define_builtin_data_property(
        proto,
        message_key,
        crate::value::js_nanbox_string(message_string as i64),
        "message".to_string(),
        super::super::PropertyAttrs::new(true, false, true),
    );
}

fn install_webassembly_object_property(
    ns_obj: *mut ObjectHeader,
    name: &str,
    attrs: super::super::PropertyAttrs,
) {
    if ns_obj.is_null() {
        return;
    }
    let obj = crate::realm_decl! { birth js_object_alloc(0, 0); realm { WebAssembly.JSTag, kind = namespace, members = { }; } };
    if obj.is_null() {
        return;
    }
    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    let value = crate::value::js_nanbox_pointer(obj as i64);
    super::super::define_builtin_data_property(ns_obj, key, value, name.to_string(), attrs);
}

// ────────────────────────────────────────────────────────────────────────
// Unit tests (#6558). Only the non-throwing arms are exercised here — the
// `js_throw` paths longjmp and are covered by the e2e/parity fixtures
// (`tests/parity/node-suite/globals/webassembly-*.ts`,
// `tests/parity/language/webassembly/webassembly-graceful-fail-default.ts`).
// ────────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn string_value(text: &str) -> f64 {
        let ptr = crate::string::js_string_from_bytes(text.as_ptr(), text.len() as u32);
        crate::value::js_nanbox_string(ptr as i64)
    }

    fn ns_field(ns: f64, name: &[u8]) -> f64 {
        let obj = value_heap_ptr(ns).expect("namespace pointer") as *mut ObjectHeader;
        js_object_get_field_by_name_f64(obj, named_key(name))
    }

    fn closure_ptr(value: f64) -> *const crate::closure::ClosureHeader {
        let jv = crate::value::JSValue::from_bits(value.to_bits());
        assert!(jv.is_pointer(), "expected closure pointer value");
        jv.as_pointer::<u8>() as *const crate::closure::ClosureHeader
    }

    fn error_name_bytes(value: f64) -> Vec<u8> {
        let ptr = value_heap_ptr(value).expect("error pointer");
        let err = ptr as *const crate::error::ErrorHeader;
        unsafe {
            let name = (*err).name;
            assert!(!name.is_null());
            let len = (*name).byte_len as usize;
            let data = (name as *const u8).add(std::mem::size_of::<crate::string::StringHeader>());
            std::slice::from_raw_parts(data, len).to_vec()
        }
    }

    fn error_message_string(value: f64) -> String {
        let ptr = value_heap_ptr(value).expect("error pointer");
        let err = ptr as *const crate::error::ErrorHeader;
        unsafe {
            let message = (*err).message;
            if message.is_null() {
                return String::new();
            }
            let len = (*message).byte_len as usize;
            let data =
                (message as *const u8).add(std::mem::size_of::<crate::string::StringHeader>());
            String::from_utf8_lossy(std::slice::from_raw_parts(data, len)).into_owned()
        }
    }

    fn assert_rejected_with_compile_error(promise_value: f64, api_fragment: &str) {
        let ptr = value_heap_ptr(promise_value).expect("promise pointer");
        let promise = ptr as *const crate::promise::Promise;
        let (state, reason) = unsafe { ((*promise).state, (*promise).reason) };
        assert!(
            matches!(state, crate::promise::PromiseState::Rejected),
            "{api_fragment}: expected a rejected promise"
        );
        assert_eq!(
            error_name_bytes(reason),
            b"CompileError".to_vec(),
            "{api_fragment}: rejection reason must be a WebAssembly.CompileError"
        );
        let message = error_message_string(reason);
        assert!(
            message.contains(api_fragment),
            "rejection message must name the API: {message}"
        );
        assert!(
            message.contains("6558"),
            "rejection message must reference issue #6558: {message}"
        );
        assert!(
            value_gc_type(reason) == Some(crate::gc::GC_TYPE_ERROR),
            "rejection reason must be a real error object"
        );
    }

    #[test]
    fn namespace_members_exist_with_expected_shapes() {
        // The constructor `prototype` slots installed by
        // `install_webassembly_constructor` live in the PROCESS-global
        // `CLOSURE_PROPS` side table, and the gc test guards' state reset
        // (`test_clear_closure_side_tables`) clears that table from whatever
        // parallel test thread runs it — wiping the entries between this
        // test's install and its `webassembly_constructor_proto` read-back
        // ("Module.prototype must exist", #6965). Serialize with those
        // guards per the `global_side_table_test_lock` contract.
        let _global = crate::gc::global_side_table_test_lock();
        let ns = create_webassembly_namespace();
        assert!(value_heap_ptr(ns).is_some(), "namespace must be an object");

        for name in [
            &b"compile"[..],
            b"validate",
            b"instantiate",
            b"compileStreaming",
            b"instantiateStreaming",
            b"promising",
            b"Module",
            b"Instance",
            b"Memory",
            b"Table",
            b"Global",
            b"CompileError",
            b"LinkError",
            b"RuntimeError",
            b"Exception",
            b"Tag",
        ] {
            let member = ns_field(ns, name);
            let jv = crate::value::JSValue::from_bits(member.to_bits());
            assert!(
                jv.is_pointer(),
                "WebAssembly.{} must exist as a function",
                String::from_utf8_lossy(name)
            );
            let closure = closure_ptr(member);
            unsafe {
                assert!(
                    crate::closure::closure_kind_probe(closure as usize),
                    "WebAssembly.{} must be a closure",
                    String::from_utf8_lossy(name)
                );
            }
        }

        // Constructors expose a prototype with a constructor backref.
        let module_ctor = closure_ptr(ns_field(ns, b"Module"));
        let proto = webassembly_constructor_proto(module_ctor as *mut _);
        assert!(!proto.is_null(), "Module.prototype must exist");

        // Memory.prototype carries a callable grow.
        let memory_ctor = closure_ptr(ns_field(ns, b"Memory"));
        let memory_proto = webassembly_constructor_proto(memory_ctor as *mut _);
        assert!(!memory_proto.is_null());
        let grow = js_object_get_field_by_name_f64(memory_proto, named_key(b"grow"));
        let grow_jv = crate::value::JSValue::from_bits(grow.to_bits());
        assert!(grow_jv.is_pointer(), "Memory.prototype.grow must exist");
        let instantiate = closure_ptr(ns_field(ns, b"instantiate"));
        assert_eq!(
            crate::closure::closure_arity(instantiate),
            Some(2),
            "instantiate's info must carry its two-argument declared arity"
        );
    }

    #[test]
    fn async_members_reject_with_compile_error() {
        let closure = std::ptr::null();
        assert_rejected_with_compile_error(
            webassembly_compile_thunk(closure, crate::closure::JsThis::UNDEFINED, undefined()),
            "WebAssembly.compile",
        );
        assert_rejected_with_compile_error(
            webassembly_instantiate_thunk(
                closure,
                crate::closure::JsThis::UNDEFINED,
                undefined(),
                undefined(),
            ),
            "WebAssembly.instantiate",
        );
        assert_rejected_with_compile_error(
            webassembly_compile_streaming_thunk(
                closure,
                crate::closure::JsThis::UNDEFINED,
                undefined(),
            ),
            "WebAssembly.compileStreaming",
        );
        assert_rejected_with_compile_error(
            webassembly_instantiate_streaming_thunk(
                closure,
                crate::closure::JsThis::UNDEFINED,
                undefined(),
            ),
            "WebAssembly.instantiateStreaming",
        );
    }

    #[test]
    fn validate_reports_false() {
        let result = webassembly_validate_thunk(
            std::ptr::null(),
            crate::closure::JsThis::UNDEFINED,
            undefined(),
        );
        assert_eq!(
            result.to_bits(),
            crate::value::JSValue::bool(false).bits(),
            "validate must answer false without an engine"
        );
    }

    #[test]
    fn error_constructors_build_branded_error_objects() {
        let message = string_value("boom");
        let compile_err = webassembly_compile_error_ctor_thunk(
            std::ptr::null(),
            crate::closure::JsThis::UNDEFINED,
            message,
        );
        assert_eq!(error_name_bytes(compile_err), b"CompileError".to_vec());
        assert_eq!(error_message_string(compile_err), "boom");
        assert_eq!(value_gc_type(compile_err), Some(crate::gc::GC_TYPE_ERROR));

        // Message coercion mirrors `new Error(v)`.
        let numbered = webassembly_link_error_ctor_thunk(
            std::ptr::null(),
            crate::closure::JsThis::UNDEFINED,
            42.0,
        );
        assert_eq!(error_name_bytes(numbered), b"LinkError".to_vec());
        assert_eq!(error_message_string(numbered), "42");

        let bare = webassembly_runtime_error_ctor_thunk(
            std::ptr::null(),
            crate::closure::JsThis::UNDEFINED,
            undefined(),
        );
        assert_eq!(error_name_bytes(bare), b"RuntimeError".to_vec());
        assert_eq!(error_message_string(bare), "");
    }

    #[test]
    fn error_ctor_instanceof_brands_by_ctor_identity_and_error_name() {
        let ns = create_webassembly_namespace();
        let compile_ctor = ns_field(ns, b"CompileError");
        let link_ctor = ns_field(ns, b"LinkError");
        let runtime_ctor = ns_field(ns, b"RuntimeError");

        let compile_err = webassembly_compile_error_ctor_thunk(
            std::ptr::null(),
            crate::closure::JsThis::UNDEFINED,
            string_value("x"),
        );
        let link_err = webassembly_link_error_ctor_thunk(
            std::ptr::null(),
            crate::closure::JsThis::UNDEFINED,
            string_value("x"),
        );

        assert_eq!(
            webassembly_error_ctor_instanceof(compile_err, compile_ctor),
            Some(true)
        );
        assert_eq!(
            webassembly_error_ctor_instanceof(link_err, link_ctor),
            Some(true)
        );
        // Cross-brand must not match.
        assert_eq!(
            webassembly_error_ctor_instanceof(compile_err, link_ctor),
            Some(false)
        );
        assert_eq!(
            webassembly_error_ctor_instanceof(link_err, runtime_ctor),
            Some(false)
        );
        // Non-error LHS values never match.
        assert_eq!(
            webassembly_error_ctor_instanceof(undefined(), compile_ctor),
            Some(false)
        );
        assert_eq!(
            webassembly_error_ctor_instanceof(1.5, compile_ctor),
            Some(false)
        );
        // A non-wasm-error RHS is not ours to answer.
        assert_eq!(
            webassembly_error_ctor_instanceof(compile_err, ns_field(ns, b"validate")),
            None
        );
        assert_eq!(webassembly_error_ctor_instanceof(compile_err, 2.0), None);
        // An ordinary Error whose name merely coincides IS accepted by the
        // name brand (documented looseness of the baseline): verify the
        // negative case that matters — a plain Error does NOT match.
        let plain = crate::error::js_error_new_with_message(named_key(b"plain"));
        let plain_value = crate::value::js_nanbox_pointer(plain as i64);
        assert_eq!(
            webassembly_error_ctor_instanceof(plain_value, compile_ctor),
            Some(false)
        );
    }

    /// Build a module-wrapper-shaped object exactly as `make_module_object`
    /// does: no own properties. Only the internal wrapper-address
    /// registration establishes the brand.
    fn module_wrapper(module_ptr: usize, register: bool) -> f64 {
        let obj = js_object_alloc(0, 0);
        if register {
            register_module_wrapper(obj as usize, module_ptr);
        }
        crate::value::js_nanbox_pointer(obj as i64)
    }

    #[test]
    fn value_ctor_instanceof_brands_only_registered_wrapper_identity() {
        let ns = create_webassembly_namespace();
        let module_ctor = ns_field(ns, b"Module");
        let memory_ctor = ns_field(ns, b"Memory");

        // A genuine wrapper: its object identity is registered with the host
        // handle (mirrors `make_module_object`).
        let genuine = module_wrapper(0x5EED_0000, true);
        assert_eq!(
            webassembly_value_ctor_instanceof(genuine, module_ctor),
            Some(true)
        );
        // Cross-brand: not a Memory. A miss returns `None` (not `Some(false)`)
        // so the caller's prototype walk still runs.
        assert_eq!(
            webassembly_value_ctor_instanceof(genuine, memory_ctor),
            None
        );

        // Forgery #1: a plain object literal that only copies the `__wasmKind`
        // string tag. Node answers `false`; this must NOT short-circuit true.
        let forged_tag_only = js_object_alloc(0, 1);
        js_object_set_field_by_name(
            forged_tag_only,
            named_key(b"__wasmKind"),
            string_value("module"),
        );
        assert_eq!(
            webassembly_value_ctor_instanceof(
                crate::value::js_nanbox_pointer(forged_tag_only as i64),
                module_ctor
            ),
            None,
            "a plain object with only __wasmKind must not be instanceof Module"
        );

        // Forgery #2: both fields copied INCLUDING a genuine registered host
        // pointer. Host-pointer membership alone would accept this object;
        // wrapper identity must reject it.
        let forged_unregistered = module_wrapper(0x5EED_0000, false);
        assert_eq!(
            webassembly_value_ctor_instanceof(forged_unregistered, module_ctor),
            None,
            "copying a genuine __wasmModulePtr must not brand another wrapper"
        );

        let genuine_ptr = value_object_ptr(genuine).expect("genuine module wrapper") as usize;
        let forged_ptr = value_object_ptr(forged_unregistered).expect("forged wrapper") as usize;
        assert_eq!(registered_module_handle(genuine_ptr), Some(0x5EED_0000));
        assert_eq!(registered_module_handle(forged_ptr), None);

        // A foreign object is not branded.
        let plain = js_object_alloc(0, 0);
        assert_eq!(
            webassembly_value_ctor_instanceof(
                crate::value::js_nanbox_pointer(plain as i64),
                module_ctor
            ),
            None
        );
        // A non-constructor RHS is not ours to answer.
        assert_eq!(
            webassembly_value_ctor_instanceof(genuine, ns_field(ns, b"validate")),
            None
        );
        assert_eq!(webassembly_value_ctor_instanceof(genuine, 2.0), None);
    }

    // Exercises the ArrayBuffer-backed memory fallback (#10138): the unit
    // tests never install the engine.
    #[test]
    fn memory_descriptor_validation_and_buffer_backing() {
        // Valid: 1 page → 65536-byte zero-filled ArrayBuffer.
        let descriptor = js_object_alloc(0, 1);
        js_object_set_field_by_name(descriptor, named_key(b"initial"), 1.0);
        let pages =
            wasm_memory_descriptor_pages(crate::value::js_nanbox_pointer(descriptor as i64))
                .unwrap_or_else(|_| panic!("descriptor {{initial: 1}} must validate"));
        assert_eq!(pages, 1);
        let buffer = wasm_memory_new_buffer(pages);
        let buf = memory_buffer_ptr(buffer).expect("buffer must be a registered ArrayBuffer");
        unsafe {
            assert_eq!(
                crate::buffer::store::raw_length(buf as usize),
                WASM_PAGE_BYTES
            );
        }

        // Zero pages are legal.
        let zero_desc = js_object_alloc(0, 1);
        js_object_set_field_by_name(zero_desc, named_key(b"initial"), 0.0);
        assert!(matches!(
            wasm_memory_descriptor_pages(crate::value::js_nanbox_pointer(zero_desc as i64)),
            Ok(0)
        ));

        // Missing initial → TypeError arm.
        let empty_desc = js_object_alloc(0, 0);
        assert!(matches!(
            wasm_memory_descriptor_pages(crate::value::js_nanbox_pointer(empty_desc as i64)),
            Err(MemoryCtorError::Type(_))
        ));

        // Non-object descriptor → TypeError arm.
        assert!(matches!(
            wasm_memory_descriptor_pages(undefined()),
            Err(MemoryCtorError::Type(_))
        ));

        // Oversized initial → RangeError arm.
        let big_desc = js_object_alloc(0, 1);
        js_object_set_field_by_name(big_desc, named_key(b"initial"), 1e9);
        assert!(matches!(
            wasm_memory_descriptor_pages(crate::value::js_nanbox_pointer(big_desc as i64)),
            Err(MemoryCtorError::Range(_))
        ));

        // maximum < initial → RangeError arm.
        let shrunk_desc = js_object_alloc(0, 2);
        js_object_set_field_by_name(shrunk_desc, named_key(b"initial"), 2.0);
        js_object_set_field_by_name(shrunk_desc, named_key(b"maximum"), 1.0);
        assert!(matches!(
            wasm_memory_descriptor_pages(crate::value::js_nanbox_pointer(shrunk_desc as i64)),
            Err(MemoryCtorError::Range(_))
        ));
    }

    #[test]
    fn memory_grow_replaces_buffer_and_returns_old_page_count() {
        // Direct implementation calls need the installer emitted for a Wasm program.
        crate::gc::ensure_gc_initialized();
        crate::feature_hooks::js_runtime_install_wasm_host();
        let instance = js_object_alloc(0, 1);
        js_object_set_field_by_name(instance, named_key(b"buffer"), wasm_memory_new_buffer(1));
        let instance_value = crate::value::js_nanbox_pointer(instance as i64);

        // Write a marker byte and confirm grow copies it over.
        let before = js_object_get_field_by_name_f64(instance, named_key(b"buffer"));
        let before_buf = memory_buffer_ptr(before).unwrap();
        {
            crate::buffer::js_buffer_set(before_buf, 0, 0xAB);
        }

        let old_pages = match wasm_memory_grow_on(instance_value, 2.0) {
            Ok(pages) => pages,
            Err(_) => panic!("grow(2) on a 1-page memory must succeed"),
        };
        assert_eq!(old_pages, 1);

        let after = js_object_get_field_by_name_f64(instance, named_key(b"buffer"));
        let after_buf = memory_buffer_ptr(after).unwrap();
        unsafe {
            assert_eq!(
                crate::buffer::store::raw_length(after_buf as usize),
                3 * WASM_PAGE_BYTES
            );
            assert_eq!(crate::buffer::js_buffer_get(after_buf, 0), 0xAB);
        }

        // Negative delta → TypeError arm; absurd delta → RangeError arm.
        assert!(matches!(
            wasm_memory_grow_on(instance_value, -1.0),
            Err(MemoryCtorError::Type(_))
        ));
        assert!(matches!(
            wasm_memory_grow_on(instance_value, 1e9),
            Err(MemoryCtorError::Range(_))
        ));
        // Non-memory receiver → TypeError arm.
        assert!(matches!(
            wasm_memory_grow_on(undefined(), 1.0),
            Err(MemoryCtorError::Type(_))
        ));
    }
}
