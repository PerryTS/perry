//! Error object implementation for Perry
//!
//! Provides the built-in Error class and its subclasses.

pub use crate::exception::CoreError;
use crate::string::{StringHeader, js_string_from_bytes};

/// `ErrorHeader`'s own leading discriminator. It is not an `ObjectHeader` tag (#8113), only
/// `ErrorHeader`'s first field, and NOTHING may read it off an
/// untyped pointer. Use [`ptr_is_native_error`] to ask the question.
pub const OBJECT_TYPE_ERROR: u32 = 2;

/// The authoritative "is this a native `ErrorHeader`?" test.
///
/// # Why this exists (#8113)
///
/// `ObjectHeader` used to open with an `object_type: u32` prefix-punned against
/// `ErrorHeader`'s, so seven sites answered this question with a raw
/// `*(ptr as *const u32) == OBJECT_TYPE_ERROR` on an untyped pointer. Deleting
/// that word makes offset 0 `class_id`, and `OBJECT_TYPE_ERROR` is **2** — an
/// ordinary user class id. The raw read would therefore reclassify the second
/// class a program declares as an `ErrorHeader` and read `message` / `name` /
/// `stack` / `errors` out of its field slots: a silent type confusion of
/// exactly the #8100 shape.
///
/// Every `ErrorHeader` is arena-allocated with `GC_TYPE_ERROR` (`alloc_error`,
/// the only allocation site), and no other cell uses that kind, so the GC
/// header discriminates exactly. This is the same move #8086 made for
/// `object_is_regular`.
#[inline]
pub(crate) unsafe fn ptr_is_native_error(addr: usize) -> bool {
    crate::value::addr_class::try_read_gc_header(addr).is_some_and(|header| {
        header.obj_type == crate::gc::GC_TYPE_ERROR
            && header.gc_flags & crate::gc::GC_FLAG_FORWARDED == 0
    })
}

/// Error subclass discriminator (stored in `error_kind`).
/// Used by `instanceof TypeError` etc. to check kind without name string compare.
pub const ERROR_KIND_ERROR: u32 = 0;
pub const ERROR_KIND_TYPE_ERROR: u32 = 1;
pub const ERROR_KIND_RANGE_ERROR: u32 = 2;
pub const ERROR_KIND_REFERENCE_ERROR: u32 = 3;
pub const ERROR_KIND_SYNTAX_ERROR: u32 = 4;
pub const ERROR_KIND_AGGREGATE_ERROR: u32 = 5;
pub const ERROR_KIND_EVAL_ERROR: u32 = 6;
pub const ERROR_KIND_URI_ERROR: u32 = 7;
pub(crate) const ERROR_KIND_DOM_EXCEPTION: u32 = 8;

pub(crate) unsafe fn mark_dom_exception(error: *mut ErrorHeader) {
    (*error).error_kind = ERROR_KIND_DOM_EXCEPTION;
    (*error).flags &= !ERROR_FLAG_HAS_MESSAGE;
}

pub(crate) const ERROR_FLAG_HAS_MESSAGE: u32 = 1 << 0;
pub(crate) const ERROR_FLAG_HAS_CAUSE: u32 = 1 << 1;
const ERROR_FLAG_HAS_ERRORS: u32 = 1 << 2;
// The lazy `stack` own property was deleted.
const ERROR_FLAG_STACK_DELETED: u32 = 1 << 4;
/// One of Node's internal (`ERR_*`) errors, whose stack, `toString` and
/// inspect headline name the code: `TypeError [ERR_X]: message`.
const ERROR_FLAG_NODE_INTERNAL: u32 = 1 << 3;
/// Made by `new repl.Recoverable(err)`: `instanceof repl.Recoverable` reads it.
const ERROR_FLAG_REPL_RECOVERABLE: u32 = 1 << 5;

/// Special class IDs for `instanceof` checks (must match perry-codegen/src/expr.rs)
pub const CLASS_ID_ERROR: u32 = 0xFFFF0001;
pub const CLASS_ID_TYPE_ERROR: u32 = 0xFFFF0010;
pub const CLASS_ID_RANGE_ERROR: u32 = 0xFFFF0011;
pub const CLASS_ID_REFERENCE_ERROR: u32 = 0xFFFF0012;
pub const CLASS_ID_SYNTAX_ERROR: u32 = 0xFFFF0013;
pub const CLASS_ID_AGGREGATE_ERROR: u32 = 0xFFFF0014;
pub const CLASS_ID_EVAL_ERROR: u32 = 0xFFFF0015;
pub const CLASS_ID_URI_ERROR: u32 = 0xFFFF0016;

pub(crate) fn error_kind_constructor_name(kind: u32) -> &'static str {
    match kind {
        ERROR_KIND_TYPE_ERROR => "TypeError",
        ERROR_KIND_RANGE_ERROR => "RangeError",
        ERROR_KIND_REFERENCE_ERROR => "ReferenceError",
        ERROR_KIND_SYNTAX_ERROR => "SyntaxError",
        ERROR_KIND_AGGREGATE_ERROR => "AggregateError",
        ERROR_KIND_EVAL_ERROR => "EvalError",
        ERROR_KIND_URI_ERROR => "URIError",
        ERROR_KIND_DOM_EXCEPTION => "DOMException",
        _ => "Error",
    }
}

/// Error object header
#[repr(C)]
pub struct ErrorHeader {
    /// Type tag to distinguish from regular objects (must be first field!)
    pub object_type: u32,
    /// Error kind discriminator (TypeError, RangeError, etc.)
    pub error_kind: u32,
    /// Own-property presence bits for spec-visible slots.
    pub flags: u32,
    /// Error message as a string pointer
    pub message: *mut StringHeader,
    /// Error name (e.g., "Error", "TypeError")
    pub name: *mut StringHeader,
    /// Stack trace (simplified: just a string)
    pub stack: *mut StringHeader,
    /// Cause (raw f64 NaN-boxed value, undefined if not set)
    pub cause: f64,
    /// Errors array for AggregateError (raw ArrayHeader pointer or null)
    pub errors: *mut crate::array::ArrayHeader,
    /// Per-object metadata record, or null. The same `ObjectMeta` cell an
    /// `ObjectHeader` hangs off its own `meta` field.
    ///
    /// #6759 phase 1 (header unification). An `ErrorHeader` is not an
    /// `ObjectHeader`, so before this field user-assigned properties lived in
    /// an address-keyed side table. Giving the cell a metadata edge lets those
    /// properties live on the object itself. Node's built-in diagnostic fields
    /// remain in one owner-keyed record managed by the Error GC hook.
    ///
    /// Appended LAST on purpose: every preceding field keeps its offset, so
    /// codegen and the `errors`-at-+48 assumption in this file's tests are
    /// undisturbed.
    ///
    /// Traced and rewritten by the `GcRewriteDescriptorKind::Error` arm in
    /// `gc/layout_slot_visit.rs`. That arm is reached by
    /// `trace_heap_rewrite_slots`, so it is the MARK path as well as the
    /// evacuation-rewrite path — unlike `GcLayoutSlotKind::ObjectFields`,
    /// which delegates to the layout visitor and needed its meta edge added
    /// there separately (#6812: a meta edge enumerated only on the rewrite
    /// path is invisible to marking).
    pub meta: *mut crate::object::ObjectMeta,
    /// #9486: the native return addresses captured when this error was
    /// constructed, ASCII-encoded by `stack_frames::encode_pcs`, optionally
    /// followed by `\n` and the #5247 recorded call-site line. Null when the
    /// platform has no frame-pointer chain to walk, or once `stack` has been
    /// materialised.
    ///
    /// A `StringHeader` rather than a bespoke cell so it needs no new
    /// `GC_TYPE_*`, no new rewrite-descriptor arm and no finalizer: it is
    /// traced by the one added `visit(...)` line in the
    /// `GcRewriteDescriptorKind::Error` arm of `gc/layout_slot_visit.rs`,
    /// exactly like `stack` beside it.
    ///
    /// Appended LAST, for the reason `meta` documents above: every preceding
    /// field keeps its offset.
    pub frames: *mut StringHeader,
}

thread_local! {
    /// #5247: the source location (`file`, 1-based `line`) of the call
    /// currently being dispatched, set by codegen-emitted
    /// `js_set_call_location` immediately before a dynamic method/call
    /// dispatch that can throw "X is not a function" / "is not a
    /// constructor". Frame capture records it so the thrown TypeError's
    /// `.stack` shows `at <file>:<line>` instead of `at <anonymous>`.
    ///
    /// Only populated when the program was compiled with `--debug-symbols`
    /// (the flag that gates the codegen emission) for a target whose `Error`
    /// capture records no native frames (Windows, Android, 32-bit). Where
    /// frames are walked, nothing is stored per call: the line comes from
    /// the innermost frame's return address through the DWARF line table
    /// (CALLLOC1, `error_debug_lines.rs`).
    /// Raw `(file_ptr, file_len, line)` of the pending call site. The
    /// pointer is a codegen string-pool rodata global (process lifetime;
    /// `js_set_call_location` is a generated-code-only callee), so storing
    /// it raw and rendering lazily keeps the per-dispatch recording
    /// allocation-free (#6386 — this runs before EVERY dynamic dispatch in
    /// a `--debug-symbols` build).
    static CURRENT_CALL_LOCATION: std::cell::Cell<Option<(usize, usize, u32)>> =
        const { std::cell::Cell::new(None) };
    static RUNTIME_SOURCE_LOCATION: std::cell::RefCell<Option<(String, u32, u32)>> =
        const { std::cell::RefCell::new(None) };
}

pub(crate) fn replace_runtime_source_location(
    location: Option<(String, u32, u32)>,
) -> Option<(String, u32, u32)> {
    RUNTIME_SOURCE_LOCATION.with(|slot| std::mem::replace(&mut *slot.borrow_mut(), location))
}

/// #5247: record the source location of the call about to be dispatched.
/// Codegen emits this call right before a dynamic dispatch under
/// `--debug-symbols`. `file_ptr`/`file_len` are the (UTF-8) source path;
/// `line` is the 1-based line number. A `line` of 0 clears the location.
///
/// # Safety
/// `file_ptr` must point to `file_len` valid bytes, or be null with
/// `file_len == 0`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_set_call_location(file_ptr: *const u8, file_len: usize, line: u32) {
    if line == 0 || file_ptr.is_null() || file_len == 0 {
        CURRENT_CALL_LOCATION.with(|c| c.set(None));
        return;
    }
    CURRENT_CALL_LOCATION.with(|c| c.set(Some((file_ptr as usize, file_len, line))));
}

// Generated-code-only callee: anchor against the auto-optimize LTO dead-strip
// (see project_auto_optimize_keepalive_3320).
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_SET_CALL_LOCATION: unsafe extern "C" fn(*const u8, usize, u32) =
    js_set_call_location;

/// #5247: render the current call-location frame, or `<anonymous>` when no
/// location was recorded (default builds, or a synthesized/offset-less site).
fn current_stack_frame() -> String {
    recorded_stack_frame().unwrap_or_else(|| "    at <anonymous>".to_string())
}

/// The #5247 call-site frame line, or `None` when no location was recorded.
///
/// The `Option` is what lets #9486 capture this WITHOUT paying for a string in
/// a default build: `current_stack_frame`'s unconditional `"<anonymous>"`
/// allocation happened on every `new Error`, and the recorded case only exists
/// under `--debug-symbols`.
fn recorded_stack_frame() -> Option<String> {
    if let Some((file, line, column)) = RUNTIME_SOURCE_LOCATION.with(|slot| slot.borrow().clone()) {
        return Some(format!("    at {file}:{line}:{column}"));
    }
    CURRENT_CALL_LOCATION.with(|c| {
        c.get().map(|(file_ptr, file_len, line)| {
            let bytes = unsafe { std::slice::from_raw_parts(file_ptr as *const u8, file_len) };
            format!("    at {}:{}", String::from_utf8_lossy(bytes), line)
        })
    })
}

unsafe fn alloc_error(
    kind: u32,
    name: &[u8],
    message: *mut StringHeader,
    has_message: bool,
) -> *mut ErrorHeader {
    match crate::object_value_doors::object_door!(ALLOC_ERROR, alloc_error_object) {
        Some(alloc) => alloc(kind, name, message, has_message),
        #[cfg(target_family = "wasm")]
        None => crate::object_value_doors::exit_with_error(name, message),
        #[cfg(not(target_family = "wasm"))]
        None => unreachable!(),
    }
}

/// The body of [`alloc_error`].
pub(crate) unsafe fn alloc_error_object(
    kind: u32,
    name_bytes: &[u8],
    message: *mut StringHeader,
    has_message: bool,
) -> *mut ErrorHeader {
    // #321 frontier issue #69 (sibling to #2230's `dyn_index_get` guard):
    // codegen lowers `new Error(value)` by handing the value straight to
    // `js_error_new_with_message` even when `value` is not a string pointer
    // (e.g. effect's Cause.ts ends up calling `new Error(...)` with a tag
    // value like `1` along some pretty-printer paths). `alloc_error` then
    // dereferences the pointer at `(*message).byte_len` (offset 4) — for a
    // `message` of 1 that reads address `0x5` and SIGSEGVs.
    //
    // Defensive runtime guard: if `message` does not look like a real
    // heap-allocated string pointer (NaN-boxing tag values, small ints, and
    // garbage from non-pointer dataflow all fail this gate), coerce it to
    // an empty string before any reads. The same `is_valid_obj_ptr`
    // predicate guards `dyn_index_get/set` (#2230), `js_object_keys`, the
    // by-name field setters, and several typed-feedback probes — this
    // brings the error-allocation path under the same umbrella.
    let message_is_valid =
        !message.is_null() && crate::object::is_valid_obj_ptr(message as *const u8);
    // Node diagnostics are registered immediately before construction because
    // no ErrorHeader exists yet. Take that transient message-keyed record
    // before the first allocation below can move the message; once the Error
    // exists, the record becomes its own properties.
    let diagnostics = if message_is_valid {
        crate::node_submodules::take_pending_error_diagnostics(message)
    } else {
        None
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let message_ptr = if message_is_valid {
        message
    } else {
        js_string_from_bytes(b"".as_ptr(), 0)
    };
    let message_handle = scope.root_string_ptr(message_ptr);

    let error_name = js_string_from_bytes(name_bytes.as_ptr(), name_bytes.len() as u32);
    let error_name_handle = scope.root_string_ptr(error_name);

    // #9486: `.stack` is NOT built here. The frames are captured — a
    // frame-pointer chain walk, no allocation, no symbolication — and the
    // string is formatted on first read (`js_error_get_stack`), the same
    // capture-then-format-on-read split #9432 gave Error subclasses. Building
    // it eagerly meant every `new Error` paid for a UTF-8 decode of its own
    // message and two `String` allocations to produce a line almost no
    // program ever looks at; paying for a SYMBOLICATED one would have been far
    // worse.
    let payload = capture_frames_payload();
    let frames_handle = if payload.is_empty() {
        None
    } else {
        Some(scope.root_string_ptr(js_string_from_bytes(payload.as_ptr(), payload.len() as u32)))
    };

    let raw = crate::arena::arena_alloc_gc(
        std::mem::size_of::<ErrorHeader>(),
        std::mem::align_of::<ErrorHeader>(),
        crate::gc::GC_TYPE_ERROR,
    );
    let ptr = raw as *mut ErrorHeader;
    // #10956: zero the cell before writing its fields. Arena slots are
    // recycled without zeroing, and the padding after `flags` sits at
    // `CLOSURE_TYPE_TAG_OFFSET`: an Error born where a dead same-size closure
    // lived kept its "CLOS" there, which bare-magic probes read as a function.
    std::ptr::write_bytes(ptr, 0, 1);

    const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;

    (*ptr).object_type = OBJECT_TYPE_ERROR;
    (*ptr).error_kind = kind;
    (*ptr).flags = if has_message {
        ERROR_FLAG_HAS_MESSAGE
    } else {
        0
    };
    (*ptr).message = message_handle.get_raw_const_ptr::<StringHeader>() as *mut StringHeader;
    (*ptr).name = error_name_handle.get_raw_const_ptr::<StringHeader>() as *mut StringHeader;
    // Null until `js_error_get_stack` materialises it (#9486).
    (*ptr).stack = std::ptr::null_mut();
    (*ptr).cause = f64::from_bits(TAG_UNDEFINED);
    (*ptr).errors = std::ptr::null_mut();
    // No metadata record until something needs one; the GC treats a null meta
    // edge as absent.
    *crate::object::cell_meta::error_cell_meta_slot(ptr) = std::ptr::null_mut();
    (*ptr).frames = match &frames_handle {
        Some(handle) => handle.get_raw_const_ptr::<StringHeader>() as *mut StringHeader,
        None => std::ptr::null_mut(),
    };

    let error = scope.root_raw_mut_ptr(ptr);
    let ((), ptr) =
        error.across_mut(|| crate::node_submodules::install_error_diagnostics(&error, diagnostics));
    ptr
}

/// Mark `error` as one of Node's internal errors.
pub(crate) unsafe fn error_mark_node_internal(error: *mut ErrorHeader) {
    (*error).flags |= ERROR_FLAG_NODE_INTERNAL;
}

pub(crate) unsafe fn error_is_node_internal(error: *const ErrorHeader) -> bool {
    (*error).flags & ERROR_FLAG_NODE_INTERNAL != 0
}

/// Mark `error` as a `repl.Recoverable`.
pub(crate) unsafe fn error_mark_repl_recoverable(error: *mut ErrorHeader) {
    (*error).flags |= ERROR_FLAG_REPL_RECOVERABLE;
}

pub(crate) unsafe fn error_is_repl_recoverable(error: *const ErrorHeader) -> bool {
    (*error).flags & ERROR_FLAG_REPL_RECOVERABLE != 0
}

pub(crate) unsafe fn error_set_cause(error: *mut ErrorHeader, cause: f64) {
    crate::gc::runtime_store_gc_jsvalue_slot(
        error as usize,
        &(*error).cause as *const f64 as usize,
        cause.to_bits(),
    );
    (*error).flags |= ERROR_FLAG_HAS_CAUSE;
}

/// Set the `stack` text, as when a cloned Error arrives from another thread.
pub(crate) unsafe fn error_set_stack(error: *mut ErrorHeader, stack: *mut StringHeader) {
    crate::gc::runtime_store_gc_ptr_slot(
        error as usize,
        &(*error).stack as *const _ as usize,
        stack as usize,
    );
}

/// The kind a structured clone gives an Error by its `name`. A name that is
/// not one of the built-in Error constructors gives a plain Error, as in V8.
pub(crate) fn error_kind_for_name(name: &[u8]) -> u32 {
    match name {
        b"TypeError" => ERROR_KIND_TYPE_ERROR,
        b"RangeError" => ERROR_KIND_RANGE_ERROR,
        b"ReferenceError" => ERROR_KIND_REFERENCE_ERROR,
        b"SyntaxError" => ERROR_KIND_SYNTAX_ERROR,
        b"EvalError" => ERROR_KIND_EVAL_ERROR,
        b"URIError" => ERROR_KIND_URI_ERROR,
        _ => ERROR_KIND_ERROR,
    }
}

pub(crate) unsafe fn error_set_errors(
    error: *mut ErrorHeader,
    errors: *mut crate::array::ArrayHeader,
) {
    crate::gc::runtime_store_gc_ptr_slot(
        error as usize,
        &(*error).errors as *const _ as usize,
        errors as usize,
    );
    (*error).flags |= ERROR_FLAG_HAS_ERRORS;
}

/// Create a new Error with no message
#[unsafe(no_mangle)]
pub extern "C" fn js_error_new() -> *mut ErrorHeader {
    unsafe { alloc_error(ERROR_KIND_ERROR, b"Error", std::ptr::null_mut(), false) }
}

/// Create a new Error with a message
#[unsafe(no_mangle)]
pub extern "C" fn js_error_new_with_message(message: *mut StringHeader) -> *mut ErrorHeader {
    unsafe { alloc_error(ERROR_KIND_ERROR, b"Error", message, true) }
}

/// Create a new Error-like object with a custom `.name` and stack prefix.
/// `pub` for perry-stdlib's fetch transport, whose `cause` carries the `.name`
/// Node sets (`ConnectionRefused`, `AbortError`, …).
pub fn js_error_new_with_name_message(
    name: &'static [u8],
    message: *mut StringHeader,
) -> *mut ErrorHeader {
    unsafe { alloc_error(ERROR_KIND_ERROR, name, message, true) }
}

/// Create a new Error-like object with a dynamically supplied `.name`.
pub(crate) fn js_error_new_with_name_message_bytes(
    name: &[u8],
    message: *mut StringHeader,
) -> *mut ErrorHeader {
    unsafe { alloc_error(ERROR_KIND_ERROR, name, message, true) }
}

/// Create a new TypeError with a message
#[unsafe(no_mangle)]
pub extern "C" fn js_typeerror_new(message: *mut StringHeader) -> *mut ErrorHeader {
    unsafe { alloc_error(ERROR_KIND_TYPE_ERROR, b"TypeError", message, true) }
}

/// Create a new TypeError with a message and a cause (raw f64 NaN-boxed).
#[unsafe(no_mangle)]
pub extern "C" fn js_typeerror_new_with_cause(
    message: *mut StringHeader,
    cause: f64,
) -> *mut ErrorHeader {
    unsafe {
        let scope = crate::gc::RuntimeHandleScope::new();
        let cause_handle = scope.root_nanbox_f64(cause);
        let ptr = alloc_error(ERROR_KIND_TYPE_ERROR, b"TypeError", message, true);
        error_set_cause(ptr, cause_handle.get_nanbox_f64());
        ptr
    }
}

/// Create a new RangeError with a message
#[unsafe(no_mangle)]
pub extern "C" fn js_rangeerror_new(message: *mut StringHeader) -> *mut ErrorHeader {
    unsafe { alloc_error(ERROR_KIND_RANGE_ERROR, b"RangeError", message, true) }
}

/// #5067 — throw a catchable `RangeError: Array buffer allocation failed`
/// (V8/Node's allocation-failure message) instead of aborting the process
/// when a user-controlled-size backing buffer cannot be allocated. Shared
/// by the Set/Map/RegExp backing-store allocators.
#[cold]
pub(crate) fn throw_allocation_failed() -> ! {
    let msg = b"Array buffer allocation failed";
    let s = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::exception::throw_core(CoreError::range_error(s))
}

/// Create a new ReferenceError with a message
#[unsafe(no_mangle)]
pub extern "C" fn js_referenceerror_new(message: *mut StringHeader) -> *mut ErrorHeader {
    unsafe { alloc_error(ERROR_KIND_REFERENCE_ERROR, b"ReferenceError", message, true) }
}

thread_local! {
    /// Interned `&'static str` for each distinct Node `ERR_*` code passed
    /// across the FFI boundary, so it can be stored in the diagnostic record
    /// read by the `.code` getter. Bounded: each distinct code string leaks at
    /// most once per thread.
    static INTERNED_ERROR_CODES: std::cell::RefCell<std::collections::HashMap<String, &'static str>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

fn intern_error_code(code: &str) -> &'static str {
    INTERNED_ERROR_CODES.with(|m| {
        if let Some(v) = m.borrow().get(code) {
            return *v;
        }
        let leaked: &'static str = Box::leak(code.to_string().into_boxed_str());
        m.borrow_mut().insert(code.to_string(), leaked);
        leaked
    })
}

/// Generic "build a JS Error subclass carrying a Node `.code`" FFI entry
/// point for out-of-crate callers that have no direct access to
/// `perry-runtime`'s Rust API. Building + registering in this single extern
/// symbol guarantees the diagnostic registration and the later `.code` read
/// resolve through the same runtime copy, avoiding the staticlib thread-local
/// divergence that split registration/read paths hit.
///
/// `kind`: 0 = Error, 1 = TypeError, 2 = RangeError. The message and code
/// are UTF-8 byte slices. Returns a NaN-boxed Error value.
///
/// # Safety
/// `msg_ptr` must point to `msg_len` valid bytes; `code_ptr` must point to
/// `code_len` valid bytes or be null with `code_len == 0`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_error_value_with_code(
    msg_ptr: *const u8,
    msg_len: usize,
    code_ptr: *const u8,
    code_len: usize,
    kind: i32,
) -> f64 {
    let msg = js_string_from_bytes(msg_ptr, msg_len as u32);
    if !code_ptr.is_null() && code_len > 0 {
        let code_bytes = std::slice::from_raw_parts(code_ptr, code_len);
        if let Ok(code_str) = std::str::from_utf8(code_bytes) {
            let interned = intern_error_code(code_str);
            crate::node_submodules::register_error_code_pub(msg, interned);
        }
    }
    let err = match kind {
        1 => js_typeerror_new(msg),
        2 => js_rangeerror_new(msg),
        _ => js_error_new_with_message(msg),
    };
    crate::value::js_nanbox_pointer(err as i64)
}

/// The typed constructors of [`CoreError`]: each is an error constructor
/// above, wrapped. These (and the io error builders in `crate::io_error`)
/// are the only places a `CoreError` is made.
impl CoreError {
    /// An error of `kind` (an `ERROR_KIND_*`) with no options: no `cause`.
    /// A core error owns no value the program handed in (see
    /// [`CoreError::with_own_string_array`]).
    pub fn kind(kind: u32, message: *mut StringHeader) -> Self {
        Self::of(js_error_new_kind_with_options(
            kind,
            message,
            f64::from_bits(crate::value::TAG_UNDEFINED),
        ))
    }
    #[inline]
    fn of(err: *mut ErrorHeader) -> Self {
        CoreError::mint(crate::value::js_nanbox_pointer(err as i64))
    }

    /// `Error(message)`.
    #[inline]
    pub fn error(message: *mut StringHeader) -> Self {
        Self::of(js_error_new_with_message(message))
    }

    /// `TypeError(message)`.
    #[inline]
    pub fn type_error(message: *mut StringHeader) -> Self {
        Self::of(js_typeerror_new(message))
    }

    /// `RangeError(message)`.
    #[inline]
    pub fn range_error(message: *mut StringHeader) -> Self {
        Self::of(js_rangeerror_new(message))
    }

    /// `ReferenceError(message)`.
    #[inline]
    pub fn reference_error(message: *mut StringHeader) -> Self {
        Self::of(js_referenceerror_new(message))
    }

    /// `SyntaxError(message)`.
    #[inline]
    pub fn syntax_error(message: *mut StringHeader) -> Self {
        Self::of(js_syntaxerror_new(message))
    }

    /// `URIError(message)`.
    #[inline]
    pub fn uri_error(message: *mut StringHeader) -> Self {
        Self::of(js_urierror_new(message))
    }

    /// An `Error` with a custom `.name` (as [`js_error_new_with_name_message`]).
    #[inline]
    pub fn named(name: &'static [u8], message: *mut StringHeader) -> Self {
        Self::of(js_error_new_with_name_message(name, message))
    }

    /// [`CoreError::named`] for a name that is not a `'static` literal.
    #[inline]
    pub(crate) fn named_bytes(name: &[u8], message: *mut StringHeader) -> Self {
        Self::of(js_error_new_with_name_message_bytes(name, message))
    }

    /// The `ErrorHeader`'s address, for the runtime-written own properties
    /// (`crate::node_submodules::set_error_user_prop`) set before the throw.
    #[inline]
    pub(crate) fn header_addr(&self) -> usize {
        crate::value::js_nanbox_get_pointer(self.value()) as usize
    }

    /// Give the error an enumerable own data property `key` holding a fresh
    /// Array of the strings `items`, before it is thrown (Node's
    /// `requireStack`). The one runtime writer of a non-primitive own value
    /// of a core error: every other own property the runtime writes on one
    /// (`code`, `errno`, `syscall`, `path`, ...) holds a primitive. The
    /// compiler's realm table lists each call's literal `key`
    /// (perry-realm-gen `realm_core_error.rs`, read from this source;
    /// a non-literal key, or an `ExoticKind::Error` write outside this
    /// function, fails the table build), and the facts solver gives the
    /// shared core-error token that own property (`CORE_ERROR_OWN`).
    pub(crate) fn with_own_string_array(self, key: &'static str, items: &[&str]) -> Self {
        let scope = crate::gc::RuntimeHandleScope::new();
        let error = self.root(&scope);
        let array =
            scope.root_raw_mut_ptr(crate::array::js_array_alloc_with_length(items.len() as u32));
        for (i, item) in items.iter().enumerate() {
            let text = js_string_from_bytes(item.as_ptr(), item.len() as u32);
            let text = crate::value::js_nanbox_string(text as i64);
            array.with_mut_ptr(|array: *mut crate::array::ArrayHeader| {
                crate::array::js_array_set_f64(array, i as u32, text);
            });
        }
        let array = array.with_mut_ptr(|array: *mut crate::array::ArrayHeader| {
            f64::from_bits(crate::value::JSValue::array_ptr(array).bits())
        });
        let value = error.value();
        unsafe {
            crate::object::exotic_expando::exotic_set_property(
                crate::value::js_nanbox_get_pointer(value) as usize,
                crate::object::exotic_expando::ExoticKind::Error,
                key,
                array,
                value,
            );
        }
        error.error()
    }

    /// `TypeError(message)` with an own enumerable `code` (Node's internal
    /// `ERR_*` errors: `Object.keys(e)` is `["code"]`).
    pub fn type_error_with_own_code(message: &[u8], code: &[u8]) -> Self {
        Self::with_own_code(js_typeerror_new, message, code)
    }

    /// `TypeError(message)` with own enumerable string properties in `props`
    /// order, raised from Node's C++ layer: no `[CODE]` header in its stack
    /// (`new URL` failing: `Object.keys(e)` is `["code", "input", "base"]`).
    pub fn type_error_with_own_strings(message: &[u8], props: &[(&str, &str)]) -> Self {
        Self::with_own_strings(js_typeerror_new, message, props)
    }

    /// `RangeError(message)` raised from Node's C++ layer, as
    /// [`Self::type_error_with_own_strings`].
    pub fn range_error_with_own_strings(message: &[u8], props: &[(&str, &str)]) -> Self {
        Self::with_own_strings(js_rangeerror_new, message, props)
    }

    fn with_own_strings(
        make: extern "C" fn(*mut StringHeader) -> *mut ErrorHeader,
        message: &[u8],
        props: &[(&str, &str)],
    ) -> Self {
        let scope = crate::gc::RuntimeHandleScope::new();
        let msg = js_string_from_bytes(message.as_ptr(), message.len() as u32);
        let err = scope.root_raw_mut_ptr(make(msg));
        for &(key, text) in props {
            let text = js_string_from_bytes(text.as_ptr(), text.len() as u32);
            let text = scope.root_nanbox_f64(crate::value::js_nanbox_string(text as i64));
            err.with_mut_ptr(|err: *mut u8| {
                crate::node_submodules::set_error_user_prop(
                    err as usize,
                    key,
                    text.get_nanbox_f64(),
                )
            });
        }
        err.with_mut_ptr(Self::of)
    }

    /// `RangeError(message)` with an own enumerable `code`.
    pub fn range_error_with_own_code(message: &[u8], code: &[u8]) -> Self {
        Self::with_own_code(js_rangeerror_new, message, code)
    }

    fn with_own_code(
        make: extern "C" fn(*mut StringHeader) -> *mut ErrorHeader,
        message: &[u8],
        code: &[u8],
    ) -> Self {
        let node_internal = code.starts_with(b"ERR_");
        let scope = crate::gc::RuntimeHandleScope::new();
        let code_ptr = js_string_from_bytes(code.as_ptr(), code.len() as u32);
        let code = scope.root_nanbox_f64(crate::value::js_nanbox_string(code_ptr as i64));
        let msg = js_string_from_bytes(message.as_ptr(), message.len() as u32);
        let err = scope.root_raw_mut_ptr(make(msg));
        err.with_mut_ptr(|err: *mut u8| {
            crate::node_submodules::set_error_user_prop(err as usize, "code", code.get_nanbox_f64())
        });
        if node_internal {
            // SAFETY: `err` roots the live Error just built.
            err.with_mut_ptr(|err| unsafe { error_mark_node_internal(err) });
        }
        err.with_mut_ptr(Self::of)
    }

    /// An error of `kind` (0 = Error, 1 = TypeError, 2 = RangeError) whose
    /// `.code` is `code` (as [`js_error_value_with_code`]).
    pub fn with_code(message: &str, code: &str, kind: i32) -> Self {
        // SAFETY: both slices are valid UTF-8 byte ranges for the call.
        CoreError::mint(unsafe {
            js_error_value_with_code(
                message.as_ptr(),
                message.len(),
                code.as_ptr(),
                code.len(),
                kind,
            )
        })
    }
}

/// Generic "throw a JS Error subclass carrying a Node `.code`" FFI entry
/// point for out-of-crate callers (e.g. `perry-ext-http`'s http2
/// settings helpers) that have no direct access to `perry-runtime`'s Rust
/// API. Diverges via `js_throw`.
///
/// # Safety
/// Same pointer validity requirements as [`js_error_value_with_code`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_throw_error_with_code(
    msg_ptr: *const u8,
    msg_len: usize,
    code_ptr: *const u8,
    code_len: usize,
    kind: i32,
) -> ! {
    crate::exception::throw_core(CoreError::mint(js_error_value_with_code(
        msg_ptr, msg_len, code_ptr, code_len, kind,
    )))
}

/// Build a Node-style *system* `Error` value carrying `.message`, `.code`
/// (a Node `E*` string like `"ECONNREFUSED"`), `.syscall` (the failing call,
/// e.g. `"connect"`) and `.errno` (the libuv-negative number). This is the
/// shape Node hands to `socket`/`request` `'error'` listeners for transport
/// failures, so consumers branching on `err.code === 'ECONNREFUSED'` work.
///
/// Like [`js_error_value_with_code`], building + registering through this
/// single extern symbol guarantees the message→{code,syscall,errno} side-table
/// registrations and the later `.code`/`.syscall`/`.errno` getter reads resolve
/// through the same runtime copy (the getters live in
/// `object::field_get_set`). The `code`/`syscall` strings are interned to
/// `&'static str` so they outlive the call.
///
/// # Safety
/// `msg_ptr`/`code_ptr`/`syscall_ptr` must each point to the corresponding
/// `*_len` valid bytes, or be null with their length `0`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_node_system_error_value(
    msg_ptr: *const u8,
    msg_len: usize,
    code_ptr: *const u8,
    code_len: usize,
    syscall_ptr: *const u8,
    syscall_len: usize,
    errno: f64,
) -> f64 {
    let msg = js_string_from_bytes(msg_ptr, msg_len as u32);
    if !code_ptr.is_null() && code_len > 0 {
        let bytes = std::slice::from_raw_parts(code_ptr, code_len);
        if let Ok(s) = std::str::from_utf8(bytes) {
            crate::node_submodules::register_error_code_pub(msg, intern_error_code(s));
        }
    }
    if !syscall_ptr.is_null() && syscall_len > 0 {
        let bytes = std::slice::from_raw_parts(syscall_ptr, syscall_len);
        if let Ok(s) = std::str::from_utf8(bytes) {
            crate::node_submodules::register_error_syscall(msg, intern_error_code(s));
        }
    }
    crate::node_submodules::register_error_errno(msg, errno as i32);
    let err = js_error_new_with_message(msg);
    crate::value::js_nanbox_pointer(err as i64)
}

// These FFI entries are referenced only from extension archives (linked after
// the runtime's bitcode is optimized), so the auto-optimize LTO pass would
// otherwise dead-strip them (see project_auto_optimize_keepalive_3320). The
// `#[used]` anchors pin them.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_ERROR_VALUE_WITH_CODE: unsafe extern "C" fn(
    *const u8,
    usize,
    *const u8,
    usize,
    i32,
) -> f64 = js_error_value_with_code;

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_NODE_SYSTEM_ERROR_VALUE: unsafe extern "C" fn(
    *const u8,
    usize,
    *const u8,
    usize,
    *const u8,
    usize,
    f64,
) -> f64 = js_node_system_error_value;

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_THROW_ERROR_WITH_CODE: unsafe extern "C" fn(
    *const u8,
    usize,
    *const u8,
    usize,
    i32,
) -> ! = js_throw_error_with_code;

/// Throw `ERR_PERRY_UNIMPLEMENTED` for a registered-but-stub API. Used
/// by the stub-elimination epic's strict mode (#4918/#4919): a runtime
/// stub calls [`crate::stub_diag::perry_runtime_stub`] to warn, then —
/// if `PERRY_STRICT_STUBS=1` — diverges here instead of returning a
/// fake value. `api` is the JS-facing name; `issue` an optional tag.
pub fn throw_unimplemented_stub(api: &str, issue: Option<&str>) -> ! {
    let msg = match issue {
        Some(tag) => format!(
            "{} is not implemented in Perry (stub); set PERRY_STRICT_STUBS=0 to allow the fake result — tracking {}",
            api, tag
        ),
        None => format!(
            "{} is not implemented in Perry (stub); set PERRY_STRICT_STUBS=0 to allow the fake result",
            api
        ),
    };
    let code = b"ERR_PERRY_UNIMPLEMENTED";
    // SAFETY: both slices are valid UTF-8 byte ranges living for the
    // duration of the call; kind 0 = generic Error.
    unsafe {
        js_throw_error_with_code(msg.as_ptr(), msg.len(), code.as_ptr(), code.len(), 0);
    }
}

/// Convenience for runtime stub sites: warn (first-call) and, under
/// `PERRY_STRICT_STUBS`, throw `ERR_PERRY_UNIMPLEMENTED`. Returns
/// normally in non-strict mode so the caller proceeds with its
/// deterministic/fake fallback. (#4918/#4919)
pub fn stub_warn_or_throw(api: &'static str, reason: &'static str, issue: Option<&'static str>) {
    crate::stub_diag::perry_runtime_stub(api, reason, issue);
    if crate::stub_diag::strict_stubs_enabled() {
        throw_unimplemented_stub(api, issue);
    }
}

/// Create a new SyntaxError with a message
#[unsafe(no_mangle)]
pub extern "C" fn js_syntaxerror_new(message: *mut StringHeader) -> *mut ErrorHeader {
    unsafe { alloc_error(ERROR_KIND_SYNTAX_ERROR, b"SyntaxError", message, true) }
}

/// Create a new EvalError with a message
#[unsafe(no_mangle)]
pub extern "C" fn js_evalerror_new(message: *mut StringHeader) -> *mut ErrorHeader {
    unsafe { alloc_error(ERROR_KIND_EVAL_ERROR, b"EvalError", message, true) }
}

/// Create a new URIError with a message
#[unsafe(no_mangle)]
pub extern "C" fn js_urierror_new(message: *mut StringHeader) -> *mut ErrorHeader {
    unsafe { alloc_error(ERROR_KIND_URI_ERROR, b"URIError", message, true) }
}

/// Create a new AggregateError with an errors array and a message
#[unsafe(no_mangle)]
pub extern "C" fn js_aggregateerror_new(
    errors: *mut crate::array::ArrayHeader,
    message: *mut StringHeader,
) -> *mut ErrorHeader {
    // Allocating the error can collect: hold the errors array across it.
    let scope = crate::gc::RuntimeHandleScope::new();
    let errors = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(errors as i64));
    unsafe {
        let ptr = alloc_error(
            ERROR_KIND_AGGREGATE_ERROR,
            b"AggregateError",
            message,
            !message.is_null(),
        );
        error_set_errors(
            ptr,
            crate::value::js_nanbox_get_pointer(errors.get_nanbox_f64())
                as *mut crate::array::ArrayHeader,
        );
        ptr
    }
}

/// ECMA-262 InstallErrorCause: Get(options, "cause") runs only after
/// HasProperty says it is present, and a present cause is installed even when
/// it is `undefined`.
unsafe fn apply_cause_from_options(error: *mut ErrorHeader, options: f64) {
    if !crate::object::value_is_object_like(options) {
        return;
    }
    // The traps and the key allocation can collect: root the error and the
    // options across them.
    let scope = crate::gc::RuntimeHandleScope::new();
    let error_h = scope.root_raw_mut_ptr(error);
    let options_h = scope.root_nanbox_f64(options);
    let key_h = scope
        .root_nanbox_f64(crate::value::js_nanbox_string(
            js_string_from_bytes(b"cause".as_ptr(), 5) as i64,
        ));
    if crate::proxy::js_reflect_has(options_h.get_nanbox_f64(), key_h.get_nanbox_f64()).to_bits()
        != crate::value::TAG_TRUE
    {
        return;
    }
    let cause = crate::proxy::js_reflect_get(
        options_h.get_nanbox_f64(),
        key_h.get_nanbox_f64(),
        options_h.get_nanbox_f64(),
    );
    error_h.with_mut_ptr(|error| error_set_cause(error, cause));
}

/// #5127: apply the ES2022 `cause` option to a user `Error` *subclass*
/// instance when its constructor forwards `super(message, options)`. Such an
/// instance is a generic heap object (not an `ErrorHeader`) — the super-call
/// codegen sets `message`/`name` as object properties — so the cause must be
/// installed as a (non-enumerable) own `cause` property on the object too.
/// This is ECMA-262 InstallErrorCause (20.5.8.1): when `options` is an
/// object, HasProperty(options, "cause") runs first and Get runs only when
/// it is true; a present cause is installed whatever its value, `undefined`
/// and inherited ones included (#16248). Non-object options are ignored.
#[unsafe(no_mangle)]
pub extern "C" fn js_error_apply_cause_to_object(
    obj: *mut crate::object::ObjectHeader,
    options: f64,
) {
    if !unsafe { crate::object::value_is_object_like(options) } {
        return;
    }
    // The `has`/`get` traps and the key allocation can collect: root the
    // instance, the options and the key across them.
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj_h = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(obj as i64));
    let options_h = scope.root_nanbox_f64(options);
    let key_h = scope
        .root_nanbox_f64(crate::value::js_nanbox_string(
            js_string_from_bytes(b"cause".as_ptr(), 5) as i64,
        ));
    if crate::proxy::js_reflect_has(options_h.get_nanbox_f64(), key_h.get_nanbox_f64()).to_bits()
        != crate::value::TAG_TRUE
    {
        return;
    }
    let cause = crate::proxy::js_reflect_get(
        options_h.get_nanbox_f64(),
        key_h.get_nanbox_f64(),
        options_h.get_nanbox_f64(),
    );
    // CreateNonEnumerableDataPropertyOrThrow: a definition, so an inherited
    // `cause` setter never runs.
    let descriptor = crate::object::object_ops::DescView::data(&scope, cause, true, false, true);
    unsafe {
        if !crate::object::object_ops::define_own_property_decoded(
            &scope,
            &obj_h,
            &key_h,
            &descriptor,
        ) {
            crate::object::object_ops::throw_definition_rejected(&scope, &obj_h, &key_h);
        }
    }
}

/// #2836: allocate an Error (or native subclass) carrying a `{ cause }`
/// option read from an arbitrary runtime options value. `kind` selects the
/// ERROR_KIND_* discriminant so `instanceof TypeError`/etc. keep working.
#[unsafe(no_mangle)]
pub extern "C" fn js_error_new_kind_with_options(
    kind: u32,
    message: *mut StringHeader,
    options: f64,
) -> *mut ErrorHeader {
    let name: &[u8] = match kind {
        ERROR_KIND_TYPE_ERROR => b"TypeError",
        ERROR_KIND_RANGE_ERROR => b"RangeError",
        ERROR_KIND_REFERENCE_ERROR => b"ReferenceError",
        ERROR_KIND_SYNTAX_ERROR => b"SyntaxError",
        ERROR_KIND_EVAL_ERROR => b"EvalError",
        ERROR_KIND_URI_ERROR => b"URIError",
        _ => b"Error",
    };
    unsafe {
        let resolved_kind = if name == b"Error" {
            ERROR_KIND_ERROR
        } else {
            kind
        };
        let ptr = alloc_error(resolved_kind, name, message, !message.is_null());
        apply_cause_from_options(ptr, options);
        ptr
    }
}

fn error_kind_name(kind: u32) -> (&'static [u8], u32) {
    match kind {
        ERROR_KIND_TYPE_ERROR => (b"TypeError", ERROR_KIND_TYPE_ERROR),
        ERROR_KIND_RANGE_ERROR => (b"RangeError", ERROR_KIND_RANGE_ERROR),
        ERROR_KIND_REFERENCE_ERROR => (b"ReferenceError", ERROR_KIND_REFERENCE_ERROR),
        ERROR_KIND_SYNTAX_ERROR => (b"SyntaxError", ERROR_KIND_SYNTAX_ERROR),
        ERROR_KIND_AGGREGATE_ERROR => (b"AggregateError", ERROR_KIND_AGGREGATE_ERROR),
        ERROR_KIND_EVAL_ERROR => (b"EvalError", ERROR_KIND_EVAL_ERROR),
        ERROR_KIND_URI_ERROR => (b"URIError", ERROR_KIND_URI_ERROR),
        _ => (b"Error", ERROR_KIND_ERROR),
    }
}

fn coerce_error_message_value(value: f64) -> Option<*mut StringHeader> {
    let jsv = crate::value::JSValue::from_bits(value.to_bits());
    if jsv.is_undefined() {
        return None;
    }
    if unsafe { crate::symbol::js_is_symbol(value) != 0 } {
        let msg = js_string_from_bytes(b"Cannot convert a Symbol value to a string".as_ptr(), 41);
        crate::exception::throw_core(crate::error::CoreError::type_error(msg));
    }
    Some(crate::builtins::js_string_coerce(value))
}

crate::cteval!(pure);
#[unsafe(no_mangle)]
pub extern "C" fn js_error_new_from_value(value: f64) -> *mut ErrorHeader {
    js_error_new_kind_from_value(ERROR_KIND_ERROR, value)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_error_new_kind_from_value(kind: u32, value: f64) -> *mut ErrorHeader {
    let (name, resolved_kind) = error_kind_name(kind);
    unsafe {
        match coerce_error_message_value(value) {
            Some(message) => alloc_error(resolved_kind, name, message, true),
            None => alloc_error(resolved_kind, name, std::ptr::null_mut(), false),
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_error_new_with_cause_from_value(value: f64, cause: f64) -> *mut ErrorHeader {
    // The message conversion (a `toString` runs JS) and the error allocation
    // can run a moving collection: `cause` is read from its root after them.
    let scope = crate::gc::RuntimeHandleScope::new();
    let cause_buf = [cause];
    let cause = scope.root_args(&cause_buf);
    unsafe {
        let ptr = js_error_new_from_value(value);
        error_set_cause(ptr, cause.at(0));
        ptr
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_error_new_kind_with_options_from_value(
    kind: u32,
    value: f64,
    options: f64,
) -> *mut ErrorHeader {
    // `options` is read after the error is allocated, and the allocation (and
    // the key string / property read inside `apply_cause_from_options`) can
    // run a moving collection: root both across it.
    let scope = crate::gc::RuntimeHandleScope::new();
    let options_h = scope.root_nanbox_f64(options);
    let err = js_error_new_kind_from_value(kind, value);
    let err_h = scope.root_raw_mut_ptr(err);
    unsafe {
        let options = options_h.get_nanbox_f64();
        err_h.with_mut_ptr(|err| apply_cause_from_options(err, options));
    }
    err_h.with_mut_ptr(|err| err)
}

/// #2838/#2836: full `new AggregateError(errors, message?, options?)`
/// constructor. Consumes the `errors` iterable synchronously (throwing
/// `TypeError` when it is omitted or non-iterable), stores `.message`, and
/// applies the `{ cause }` option from `options` if present.
///
/// `errors`, `message` and `options` all arrive as raw NaN-boxed values. The
/// iterable must not be pre-coerced to an array pointer — Sets / strings /
/// generators must reach `materialize_iterable` intact. `message` is coerced here like
/// every other Error constructor's message: an inline SSO message
/// (`new AggregateError(e, String(n))`) is not a `*StringHeader` (#11519).
#[unsafe(no_mangle)]
pub extern "C" fn js_aggregateerror_new_full(
    errors: f64,
    message: f64,
    options: f64,
) -> *mut ErrorHeader {
    // Every operand is rooted: the error allocation, the `cause` read and the
    // iterable walk can each collect. The order is the spec's (20.5.7.1.1):
    // message, then InstallErrorCause, then IterableToList.
    let scope = crate::gc::RuntimeHandleScope::new();
    let errors_h = scope.root_nanbox_f64(errors);
    let options_h = scope.root_nanbox_f64(options);
    let err = js_error_new_kind_from_value(ERROR_KIND_AGGREGATE_ERROR, message);
    let err_h = scope.root_raw_mut_ptr(err);
    unsafe {
        let options = options_h.get_nanbox_f64();
        err_h.with_mut_ptr(|err| apply_cause_from_options(err, options));
    }
    // #2838: the Promise combinators' iterable converter accepts exactly the
    // iterables AggregateError does and fails on the rest.
    let errors = errors_h.get_nanbox_f64();
    let arr = match crate::promise::combinators::combinator_iterable_to_array(errors) {
        Ok(arr) => arr,
        Err(reason) => crate::exception::throw_open(reason),
    };
    let arr_h = scope.root_raw_mut_ptr(arr);
    unsafe {
        err_h.with_mut_ptr(|err| arr_h.with_mut_ptr(|arr| error_set_errors(err, arr)));
    }
    err_h.with_mut_ptr(|err| err)
}

/// `Error.isError(value)` (ECMA-262 20.5.2.1) and node's
/// `util.types.isNativeError`: the value has [[ErrorData]]. That is an
/// `ErrorHeader` cell, a DOMException, or an instance of a program class that
/// extends a builtin Error: the latter is an ordinary object cell, so a caller
/// that reads `ErrorHeader` fields asks [`ptr_is_native_error`] instead.
#[unsafe(no_mangle)]
pub extern "C" fn js_error_is_error(value: f64) -> f64 {
    f64::from_bits(if has_error_data(value) {
        crate::value::TAG_TRUE
    } else {
        crate::value::TAG_FALSE
    })
}

fn has_error_data(value: f64) -> bool {
    let jsval = crate::value::JSValue::from_bits(value.to_bits());
    if !jsval.is_pointer() {
        return false;
    }
    let ptr = jsval.as_pointer::<u8>();
    if ptr.is_null() || !crate::object::is_valid_obj_ptr(ptr) {
        return false;
    }
    unsafe {
        if ptr_is_native_error(ptr as usize)
            || crate::event_target_hook_slots::is_dom_exception_object(ptr.cast())
        {
            return true;
        }
        let Some(header) = crate::value::addr_class::try_read_gc_header(ptr as usize) else {
            return false;
        };
        if crate::gc_type_is_not_object!(header.obj_type) {
            return false;
        }
        let class_id = (*ptr.cast::<crate::object::ObjectHeader>()).class_id;
        class_id != 0 && crate::object::extends_builtin_error(class_id)
    }
}

/// `value instanceof Error`, the test node's own sources make on an error
/// argument (`process.emitWarning`, the unhandled `error` event): the realm's
/// %Error.prototype% is on the value's chain, whatever made the value.
pub(crate) fn is_error_instance(value: f64) -> bool {
    crate::object::js_instanceof(value, CLASS_ID_ERROR).to_bits() == crate::value::TAG_TRUE
}

/// node's `isError` (lib/internal/util.js): [[ErrorData]] of any realm, or
/// %Error.prototype% on the chain.
pub(crate) fn is_error_like(value: f64) -> bool {
    has_error_data(value) || is_error_instance(value)
}

/// Get the message property of an Error
#[unsafe(no_mangle)]
pub extern "C" fn js_error_get_message(error: *mut ErrorHeader) -> *mut StringHeader {
    unsafe {
        if error.is_null() {
            return js_string_from_bytes(b"".as_ptr(), 0);
        }
        (*error).message
    }
}

/// Get the name property of an Error
#[unsafe(no_mangle)]
pub extern "C" fn js_error_get_name(error: *mut ErrorHeader) -> *mut StringHeader {
    unsafe {
        if error.is_null() {
            return js_string_from_bytes(b"Error".as_ptr(), 5);
        }
        (*error).name
    }
}

pub(crate) unsafe fn js_error_has_own_property(error: *mut ErrorHeader, key: &str) -> bool {
    if error.is_null() {
        return false;
    }
    // Whether it is there, not what it holds: a getter does not run.
    crate::object::exotic_expando::exotic_has_own_property(
        crate::object::exotic_expando::ExoticKind::Error,
        error as usize,
        key,
    ) || js_error_has_builtin_own_property(error, key)
}

/// The Error cell's own builtin slots (`message`, `cause`, `errors`, `stack`).
/// `stack` is own until a delete.
pub(crate) unsafe fn js_error_has_builtin_own_property(error: *mut ErrorHeader, key: &str) -> bool {
    if error.is_null() {
        return false;
    }
    match key {
        "message" => ((*error).flags & ERROR_FLAG_HAS_MESSAGE) != 0,
        "cause" => ((*error).flags & ERROR_FLAG_HAS_CAUSE) != 0,
        "errors" => ((*error).flags & ERROR_FLAG_HAS_ERRORS) != 0,
        "stack" => ((*error).flags & ERROR_FLAG_STACK_DELETED) == 0,
        _ => false,
    }
}

/// The value of an Error cell's own builtin slot. `stack` can allocate.
pub(crate) unsafe fn builtin_slot_value(error: *mut ErrorHeader, key: &str) -> Option<f64> {
    if !js_error_has_builtin_own_property(error, key) {
        return None;
    }
    Some(match key {
        "message" => crate::value::js_nanbox_string(js_error_get_message(error) as i64),
        "stack" => crate::value::js_nanbox_string(js_error_get_stack(error) as i64),
        "cause" => (*error).cause,
        "errors" => crate::value::js_nanbox_pointer((*error).errors as i64),
        _ => return None,
    })
}

/// A deleted builtin slot's payload is no longer a strong GC edge.
#[cfg(feature = "native-host-objects")]
pub(crate) unsafe fn forget_builtin_payload(error: *mut ErrorHeader, key: &str) {
    let pointer_slot = match key {
        "message" => std::ptr::addr_of_mut!((*error).message) as usize,
        "errors" => std::ptr::addr_of_mut!((*error).errors) as usize,
        "stack" => std::ptr::addr_of_mut!((*error).stack) as usize,
        "cause" => {
            crate::gc::runtime_store_gc_jsvalue_slot(
                error as usize,
                std::ptr::addr_of_mut!((*error).cause) as usize,
                crate::value::TAG_UNDEFINED,
            );
            return;
        }
        _ => return,
    };
    crate::gc::runtime_store_gc_ptr_slot(error as usize, pointer_slot, 0);
    if key == "stack" {
        crate::gc::runtime_store_gc_ptr_slot(
            error as usize,
            std::ptr::addr_of_mut!((*error).frames) as usize,
            0,
        );
    }
}

/// Clear an Error instance's spec-visible own-slot presence after a
/// successful configurable-property deletion. It can collect.
pub(crate) unsafe fn js_error_delete_builtin_own_property(error: *mut ErrorHeader, key: &str) {
    if error.is_null() {
        return;
    }
    #[cfg(feature = "native-host-objects")]
    if crate::gc::host_active() {
        // Native metadata overrides stay in the ordinary expando bag and are
        // removed by the successful Delete path before this hook runs.
        match key {
            "message" => (*error).flags &= !ERROR_FLAG_HAS_MESSAGE,
            "cause" => (*error).flags &= !ERROR_FLAG_HAS_CAUSE,
            "errors" => (*error).flags &= !ERROR_FLAG_HAS_ERRORS,
            "stack" => (*error).flags |= ERROR_FLAG_STACK_DELETED,
            _ => {}
        }
        forget_builtin_payload(error, key);
        return;
    }
    match key {
        "message" if (*error).flags & ERROR_FLAG_HAS_MESSAGE != 0 => {
            (*error).flags &= !ERROR_FLAG_HAS_MESSAGE;
            // The slot's readers take a string: `Error.prototype.message`.
            let scope = crate::gc::RuntimeHandleScope::new();
            let error = scope.root_raw_mut_ptr(error);
            let empty = js_string_from_bytes(b"".as_ptr(), 0);
            error.with_mut_ptr::<ErrorHeader, _>(|error| {
                crate::gc::runtime_store_gc_ptr_slot(
                    error as usize,
                    std::ptr::addr_of_mut!((*error).message) as usize,
                    empty as usize,
                );
            });
        }
        "cause" => {
            (*error).flags &= !ERROR_FLAG_HAS_CAUSE;
            crate::gc::runtime_store_gc_jsvalue_slot(
                error as usize,
                std::ptr::addr_of_mut!((*error).cause) as usize,
                crate::value::TAG_UNDEFINED,
            );
        }
        "errors" => {
            (*error).flags &= !ERROR_FLAG_HAS_ERRORS;
            (*error).errors = std::ptr::null_mut();
        }
        "stack" => (*error).flags |= ERROR_FLAG_STACK_DELETED,
        _ => {}
    }
}

/// The attributes of an Error's own builtin slot that no store or definition
/// has given any: `{writable, configurable}`, less what an integrity level took.
pub(crate) unsafe fn builtin_slot_attrs(error: *const ErrorHeader) -> crate::object::PropertyAttrs {
    let flags = (*crate::gc::header_from_trusted_user_ptr(error.cast()))._reserved;
    crate::object::PropertyAttrs::new(
        flags & crate::gc::OBJ_FLAG_FROZEN == 0,
        false,
        flags & (crate::gc::OBJ_FLAG_FROZEN | crate::gc::OBJ_FLAG_SEALED) == 0,
    )
}

/// Get the stack property of an Error.
///
/// #9486: this is where `.stack` is BUILT. `alloc_error` stores only the
/// captured return addresses, so the first read of an error's `.stack`
/// formats the head from the error's current `name`/`message` (what V8 does —
/// a subclass constructor assigns `this.name` after `super()` returns) and
/// resolves the captured frames to names, then memoises the result into the
/// `stack` field. Every later read returns that string.
///
/// This is the single choke point: nothing else may read `(*error).stack`
/// directly, because before this runs it is null.
#[unsafe(no_mangle)]
pub extern "C" fn js_error_get_stack(error: *mut ErrorHeader) -> *mut StringHeader {
    unsafe {
        if error.is_null() {
            return js_string_from_bytes(b"".as_ptr(), 0);
        }
        materialize_error_stack(error)
    }
}

fn throw_builtin_not_constructor(name: &'static str) -> ! {
    let message = format!("{name} is not a constructor");
    let msg = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg))
}

#[unsafe(no_mangle)]
pub extern "C" fn js_throw_symbol_constructor_type_error() -> f64 {
    throw_builtin_not_constructor("Symbol")
}

#[unsafe(no_mangle)]
pub extern "C" fn js_throw_bigint_constructor_type_error() -> f64 {
    throw_builtin_not_constructor("BigInt")
}

#[unsafe(no_mangle)]
pub extern "C" fn js_throw_strict_eval_arguments_syntax_error() -> f64 {
    let message = b"Unexpected eval or arguments in strict mode";
    let msg = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::syntax_error(msg))
}

/// PerformEval early errors (super outside its context / undeclared private
/// name in eval code) — a SyntaxError thrown when the eval call evaluates.
#[unsafe(no_mangle)]
pub extern "C" fn js_throw_eval_syntax_error(message: f64) -> f64 {
    let message = value_to_lossy_string(message);
    let msg = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::syntax_error(msg))
}

// #1561-style force-keep: only generated IR calls this.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_THROW_EVAL_SYNTAX_ERROR: extern "C" fn(f64) -> f64 = js_throw_eval_syntax_error;

#[unsafe(no_mangle)]
pub extern "C" fn js_throw_restricted_function_property_assignment() -> f64 {
    crate::fs::validate::throw_type_error_with_code(
        "Restricted function property assignment",
        "ERR_INVALID_ARG_TYPE",
    )
}

// #1561-style force-keep: only generated IR calls this.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_THROW_RESTRICTED_FN_PROP_ASSIGN: extern "C" fn() -> f64 =
    js_throw_restricted_function_property_assignment;

#[unsafe(no_mangle)]
pub extern "C" fn js_throw_math_constructor_type_error() -> f64 {
    throw_builtin_not_constructor("Math")
}

#[unsafe(no_mangle)]
pub extern "C" fn js_throw_json_constructor_type_error() -> f64 {
    throw_builtin_not_constructor("JSON")
}

#[unsafe(no_mangle)]
pub extern "C" fn js_throw_illegal_constructor_type_error() -> f64 {
    // Node: `TypeError [ERR_ILLEGAL_CONSTRUCTOR]: Illegal constructor`. The
    // code is a static string: the registered-code throw every runtime coded
    // error with a fixed code uses (this throw is linked into every binary).
    crate::fs::validate::throw_type_error_with_code(
        "Illegal constructor",
        "ERR_ILLEGAL_CONSTRUCTOR",
    )
}

fn value_to_lossy_string(value: f64) -> String {
    let string = crate::builtins::js_string_coerce(value);
    if string.is_null() {
        return String::new();
    }
    unsafe {
        let len = (*string).byte_len as usize;
        let data = (string as *const u8).add(std::mem::size_of::<StringHeader>());
        String::from_utf8_lossy(std::slice::from_raw_parts(data, len)).into_owned()
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_throw_type_error_const_assignment(_name: f64) -> f64 {
    // V8's message omits the binding name.
    let msg = "Assignment to constant variable.";
    let msg_str = js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg_str))
}

#[unsafe(no_mangle)]
pub extern "C" fn js_throw_reference_error_unresolvable_assignment(name: f64) -> f64 {
    let name = value_to_lossy_string(name);
    let msg = if name.is_empty() {
        "Assignment to undeclared variable.".to_string()
    } else {
        format!("{} is not defined", name)
    };
    let msg_str = js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::reference_error(msg_str))
}

fn throw_reference_error_message(message: &'static [u8]) -> ! {
    let msg = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::reference_error(msg))
}

crate::cteval!(pure);
/// Temporal Dead Zone ReferenceError. Thrown when a lexical `let`/`const`/
/// `class` binding is read, `typeof`-d, or compound-assigned before its
/// declaration has been evaluated — i.e. while its box still holds the
/// `TAG_TDZ` sentinel. `name` is the NaN-boxed binding name (or `undefined`
/// for legacy unnamed box reads).
/// Message matches V8/Node byte-for-byte: `Cannot access 'x' before
/// initialization`.
#[unsafe(no_mangle)]
pub extern "C" fn js_throw_reference_error_tdz(name: f64) -> f64 {
    let unnamed = name.to_bits() == crate::value::TAG_UNDEFINED;
    let name = value_to_lossy_string(name);
    let msg = if unnamed || name.is_empty() {
        "Cannot access uninitialized variable before initialization".to_string()
    } else {
        format!("Cannot access '{}' before initialization", name)
    };
    let msg_str = js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::reference_error(msg_str))
}

/// Keepalive anchor for the auto-optimize whole-program build (generated-code-
/// and runtime-only callee).
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_THROW_REFERENCE_ERROR_TDZ: extern "C" fn(f64) -> f64 = js_throw_reference_error_tdz;

#[unsafe(no_mangle)]
pub extern "C" fn js_throw_reference_error_unresolved_get() -> f64 {
    throw_reference_error_message(b"identifier is not defined")
}

mod global_ref;
pub use global_ref::{
    js_global_assign_existing_or_throw, js_global_get_optional, js_global_get_or_throw_unresolved,
    js_global_update,
};

#[unsafe(no_mangle)]
pub extern "C" fn js_throw_reference_error_unresolved_assignment() -> f64 {
    throw_reference_error_message(b"assignment to undeclared variable")
}

/// `delete super.prop` / `delete super[expr]` is always a ReferenceError — a
/// super reference can never be the target of `delete` (spec: the
/// UnaryExpression `delete` evaluates the SuperProperty reference, and
/// `Reference.[[Base]]` carries `thisValue` with `IsSuperReference` true, so
/// the `delete` algorithm throws before attempting the delete). The args are
/// evaluated for their side effects first by codegen.
#[unsafe(no_mangle)]
pub extern "C" fn js_throw_reference_error_super_delete() -> f64 {
    throw_reference_error_message(b"Unsupported reference to 'super'")
}

crate::cteval!(pure);
/// A derived constructor whose body never calls `super()` leaves `this`
/// uninitialized; the implicit `return this` (or any `this` access) throws a
/// ReferenceError per ECMAScript. Refs class/subclass/builtin-objects/*/
/// super-must-be-called.
#[unsafe(no_mangle)]
pub extern "C" fn js_throw_reference_error_this_before_super() -> f64 {
    throw_reference_error_message(
        b"Must call super constructor in derived class before accessing 'this' or returning from derived constructor",
    )
}

crate::cteval!(pure);
/// `super()` ran a second time in one derived constructor: `this` is already
/// bound.
#[unsafe(no_mangle)]
pub extern "C" fn js_throw_reference_error_super_called_twice() -> f64 {
    throw_reference_error_message(b"Super constructor may only be called once")
}

fn throw_capture_stack_trace_target_type_error() -> ! {
    let message = b"The \"targetObject\" argument must be an object";
    let msg = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg))
}

// ───────────────────────── V8 CallSite shim ─────────────────────────
// Packages like `depd` and `source-map-support` set `Error.prepareStackTrace`
// and then call CallSite METHODS (`getFileName`, `getLineNumber`, …) on the
// "structured stack trace" array V8 passes as the 2nd argument. Perry doesn't
// capture real JS frames yet, so these return spec-compatible placeholders
// (`getFileName()` may legitimately be `null`; line/column 0). The point is the
// API SHAPE — without callable CallSite methods, `obj.stack.slice(1)[i]
// .getFileName()` throws `(string).getFileName is not a function` and modules
// like `next/dist/compiled/send` (bundled depd) crash at eager init.

extern "C" fn callsite_undefined(
    _c: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}
extern "C" fn callsite_null(
    _c: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    f64::from_bits(crate::value::TAG_NULL)
}
extern "C" fn callsite_zero(
    _c: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    0.0
}
extern "C" fn callsite_false(
    _c: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    f64::from_bits(crate::value::TAG_FALSE)
}
extern "C" fn callsite_true(
    _c: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    f64::from_bits(crate::value::TAG_TRUE)
}
extern "C" fn callsite_to_string(
    _c: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let s = js_string_from_bytes(b"<anonymous>".as_ptr(), 11);
    crate::value::js_nanbox_string(s as i64)
}

fn attach_call_site_method(
    obj: *mut crate::object::ObjectHeader,
    name: &str,
    fp: *const crate::closure::JsFunctionInfo,
) {
    // Singleton (per body, permanent) closure — never collected/moved, so
    // the CallSite's method field stays valid across GC cycles.
    let closure = crate::closure::js_closure_alloc_singleton(fp);
    if closure.is_null() {
        return;
    }
    let key = js_string_from_bytes(name.as_ptr(), name.len() as u32);
    let value = crate::value::js_nanbox_pointer(closure as i64);
    crate::object::js_object_set_field_by_name(obj, key, value);
}

fn make_call_site() -> f64 {
    let obj = crate::object::js_object_alloc(0, 20);
    let undef = crate::fn_info!(callsite_undefined, 0; with_declared(0));
    let null = crate::fn_info!(callsite_null, 0; with_declared(0));
    let zero = crate::fn_info!(callsite_zero, 0; with_declared(0));
    let f = crate::fn_info!(callsite_false, 0; with_declared(0));
    let t = crate::fn_info!(callsite_true, 0; with_declared(0));
    attach_call_site_method(obj, "getFileName", undef);
    attach_call_site_method(obj, "getScriptNameOrSourceURL", undef);
    attach_call_site_method(obj, "getLineNumber", zero);
    attach_call_site_method(obj, "getColumnNumber", zero);
    attach_call_site_method(obj, "getEnclosingLineNumber", zero);
    attach_call_site_method(obj, "getEnclosingColumnNumber", zero);
    attach_call_site_method(obj, "getFunctionName", null);
    attach_call_site_method(obj, "getMethodName", null);
    attach_call_site_method(obj, "getTypeName", null);
    attach_call_site_method(obj, "getFunction", undef);
    attach_call_site_method(obj, "getThis", undef);
    attach_call_site_method(obj, "getEvalOrigin", undef);
    attach_call_site_method(obj, "getPosition", zero);
    attach_call_site_method(obj, "isNative", f);
    attach_call_site_method(obj, "isEval", f);
    attach_call_site_method(obj, "isToplevel", t);
    attach_call_site_method(obj, "isConstructor", f);
    attach_call_site_method(obj, "isAsync", f);
    attach_call_site_method(obj, "isPromiseAll", f);
    attach_call_site_method(
        obj,
        "toString",
        crate::fn_info!(callsite_to_string, 0; with_declared(0)),
    );
    crate::value::js_nanbox_pointer(obj as i64)
}

/// Build a structured-stack array of `n` (clamped) CallSite objects.
fn build_structured_stack(n: usize) -> f64 {
    let n = n.clamp(1, 64);
    // All CallSites carry identical placeholder data, so share ONE object across
    // every slot. Returned to the caller (GC-rooted like any native-call result).
    let cs = make_call_site();
    let cs_jsv = crate::value::JSValue::from_bits(cs.to_bits());
    let mut arr = crate::array::js_array_alloc(n as u32);
    for _ in 0..n {
        arr = crate::array::js_array_push(arr, cs_jsv);
    }
    f64::from_bits(crate::value::JSValue::array_ptr(arr).bits())
}

/// If the global `Error.prepareStackTrace` has been overridden with a user
/// function (i.e. it is no longer Perry's default thunk), return its NaN-boxed
/// closure value; otherwise `None`.
fn error_prepare_stack_trace_override() -> Option<f64> {
    let ctor = crate::object::ERROR_CONSTRUCTOR_PTR.with(|c| c.get());
    if ctor == 0 {
        return None;
    }
    let key = js_string_from_bytes(b"prepareStackTrace".as_ptr(), 17);
    let val =
        crate::object::js_object_get_field_by_name(ctor as *const crate::object::ObjectHeader, key);
    if !val.is_pointer() {
        return None;
    }
    let val_f64 = f64::from_bits(val.bits());
    let ptr = crate::value::js_nanbox_get_pointer(val_f64) as usize;
    if !crate::closure::is_closure_ptr(ptr) {
        return None;
    }
    let fp = unsafe { (*(ptr as *const crate::closure::ClosureHeader)).code() } as usize;
    if fp == crate::object::default_prepare_stack_trace_func_ptr() {
        return None;
    }
    Some(val_f64)
}

#[path = "error_capture_stack.rs"]
mod capture_stack;
use capture_stack::install_lazy_stack_accessor;

/// `Error.captureStackTrace(target[, constructorOpt])`.
///
/// Capture the source frames at this call and install a non-enumerable lazy
/// accessor. Formatting and `Error.prepareStackTrace` lookup happen on read.
#[unsafe(no_mangle)]
pub extern "C" fn js_error_capture_stack_trace(target: f64, _constructor_opt: f64) -> f64 {
    #[cfg(perry_contract_checks)]
    crate::contracts::runtime_write_named(
        target,
        b"stack",
        f64::from_bits(0x7FFF_0000_0000_0000),
        "Error.captureStackTrace",
    );
    let target_value = crate::value::JSValue::from_bits(target.to_bits());
    if !target_value.is_pointer() {
        throw_capture_stack_trace_target_type_error();
    }

    unsafe {
        let target_ptr = target_value.as_pointer::<crate::object::ObjectHeader>()
            as *mut crate::object::ObjectHeader;
        if target_ptr.is_null() || !crate::object::is_valid_obj_ptr(target_ptr as *const u8) {
            throw_capture_stack_trace_target_type_error();
        }

        // Install a lazy `stack` getter (V8 semantics): on read it consults the
        // current `Error.prepareStackTrace` and returns `prepareStackTrace(this,
        // [CallSite, …])` — the contract `depd` / `source-map-support` rely on —
        // or the coarse string when there is no override. A getter RETURNS the
        // value to its caller (GC-rooted), unlike a stored nursery array which a
        // minor GC would reclaim the instant `captureStackTrace` returns.
        install_lazy_stack_accessor(target);
    }

    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// Read a `StringHeader`'s UTF-8 bytes into an owned `String` (lossy on
/// invalid UTF-8). Empty on null.
unsafe fn read_string_header_owned(ptr: *const StringHeader) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let len = (*ptr).byte_len as usize;
    let data = (ptr as *const u8).add(std::mem::size_of::<StringHeader>());
    let bytes = std::slice::from_raw_parts(data, len);
    String::from_utf8_lossy(bytes).into_owned()
}

/// `Error.prototype.toString()` — ECMAScript §20.5.3.4. Returns `name` when
/// `message` is empty, `message` when `name` is empty, otherwise
/// `"{name}: {message}"`. This applies to both explicit `e.toString()` and string coercion
/// (`String(e)`, template literals), matching Node byte-for-byte (#2135).
#[unsafe(no_mangle)]
pub extern "C" fn js_error_to_string(error: *mut ErrorHeader) -> *mut StringHeader {
    unsafe {
        // Each property read allocates its key, and `error` is a bare pointer.
        let scope = crate::gc::RuntimeHandleScope::new();
        let handle = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(error as i64));
        let current =
            || crate::value::js_nanbox_get_pointer(handle.get_nanbox_f64()) as *mut ErrorHeader;
        let code = crate::node_submodules::error_code_for_error(current());
        let name = error_to_string_part(&current, "name", js_error_get_name, "Error");
        let message = error_to_string_part(&current, "message", js_error_get_message, "");
        // Node's internal errors print their code whatever the message.
        if let Some(code) = code {
            let result = format!("{name} [{code}]: {message}");
            return js_string_from_bytes(result.as_ptr(), result.len() as u32);
        }
        let result = if name.is_empty() {
            message
        } else if message.is_empty() {
            name
        } else {
            format!("{name}: {message}")
        };
        js_string_from_bytes(result.as_ptr(), result.len() as u32)
    }
}

unsafe fn error_to_string_part(
    error: &impl Fn() -> *mut ErrorHeader,
    key: &str,
    fallback: extern "C" fn(*mut ErrorHeader) -> *mut StringHeader,
    undefined_default: &str,
) -> String {
    if let Some(value) = crate::node_submodules::error_user_prop(error() as usize, key) {
        let value_jsv = crate::value::JSValue::from_bits(value.to_bits());
        if value_jsv.is_undefined() {
            return undefined_default.to_string();
        }
        return read_string_header_owned(crate::value::js_jsvalue_to_string(value));
    }
    read_string_header_owned(fallback(error()))
}

/// Get the cause property of an Error (raw f64 NaN-boxed value)
#[unsafe(no_mangle)]
pub extern "C" fn js_error_get_cause(error: *mut ErrorHeader) -> f64 {
    unsafe {
        const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
        if error.is_null() {
            return f64::from_bits(TAG_UNDEFINED);
        }
        (*error).cause
    }
}

/// Get the errors array of an AggregateError (raw ArrayHeader pointer).
///
/// `error` must come from a value whose tag names an object; compiled code
/// reads `obj.errors` as an ordinary property. A caller that re-applies
/// `POINTER_TAG` to the result is only sound when `obj` is a genuine native
/// error: the `errors` field lives at a fixed byte offset in
/// `ErrorHeader`, so applying it to a *regular* user object reads an unrelated
/// property slot. Observed in the wild: a plain object whose `+48` slot held
/// NaN-boxed `undefined`
/// (`0x7FFC_0000_0000_0001`); codegen OR-ed `POINTER_TAG` onto it to produce
/// `0x7FFD_0000_0000_0001` — a handle-band id (`raw = 1`), not a heap array —
/// which `for…of` then mis-iterated ("Iterator result is not an object").
///
/// So: only read the fixed `ErrorHeader.errors` slot for an actual native
/// error. For any other receiver, resolve the `errors` own-property
/// *generically* and hand back its clean pointer (or null) so the caller's
/// `POINTER_TAG` re-tag reconstitutes the real array — or a null receiver that
/// `for…of` rejects as not-iterable, exactly as the dynamic property read
/// would have.
#[unsafe(no_mangle)]
pub extern "C" fn js_error_get_errors(error: *mut ErrorHeader) -> *mut crate::array::ArrayHeader {
    unsafe {
        if error.is_null() {
            return std::ptr::null_mut();
        }
        // Reject the small-handle band and implausible addresses before any
        // dereference (these are not heap objects).
        let addr = error as usize;
        if !crate::value::addr_class::is_plausible_heap_addr(addr) {
            return std::ptr::null_mut();
        }
        // Native error objects are the `GC_TYPE_ERROR` cells `alloc_error`
        // makes; only those have the `errors` field at a fixed offset.
        // (Matches the validation in `js_error_is_error`.)
        if ptr_is_native_error(error as usize) {
            return (*error).errors;
        }
        // Not a native error — resolve `.errors` as an ordinary own property
        // and return its clean (untagged) pointer payload. A non-pointer value
        // (undefined / number / …) yields null, which the caller's re-tag turns
        // into a null receiver that `for…of` rejects as not iterable.
        let key = js_string_from_bytes(b"errors".as_ptr(), 6);
        let value = crate::object::js_object_get_field_by_name(
            error as *const crate::object::ObjectHeader,
            key,
        );
        if value.is_pointer() {
            crate::value::js_nanbox_get_pointer(f64::from_bits(value.bits()))
                as *mut crate::array::ArrayHeader
        } else {
            std::ptr::null_mut()
        }
    }
}

/// Get the error kind discriminator (TypeError, RangeError, etc.)
#[unsafe(no_mangle)]
pub extern "C" fn js_error_get_kind(error: *mut ErrorHeader) -> u32 {
    unsafe {
        if error.is_null() {
            return ERROR_KIND_ERROR;
        }
        (*error).error_kind
    }
}

/// Issue #462: property access against `undefined` / `null` must throw
/// `TypeError` per spec. Codegen emits a tag check before the IC fast
/// path; on a TAG_UNDEFINED or TAG_NULL receiver, it calls this helper.
///
/// Issue #596: route through Perry's setjmp/longjmp exception machinery
/// so a user `try { obj.prop } catch (e) { ... }` (or the same shape
/// post-await inside an async fn body) catches the throw instead of
/// the program exiting with the diagnostic. Constructs a real
/// `TypeError` with the V8-shaped message and calls `js_throw` —
/// which longjmps to the nearest enclosing setjmp catch frame, OR
/// prints the uncaught diagnostic + exits 1 if `TRY_DEPTH == 0`
/// (preserving the prior user-visible behavior for unhandled cases).
///
/// `receiver_is_null` distinguishes "Cannot read properties of null"
/// from "Cannot read properties of undefined" (matches V8's wording).
/// `prop_name_ptr` / `prop_name_len` carry the static property name.
/// `C-unwind` is required because `js_throw` may use the system-unwinder
/// fallback to reach generated code's landing pad.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn js_throw_type_error_property_access(
    receiver_is_null: u32,
    prop_name_ptr: *const u8,
    prop_name_len: usize,
) -> ! {
    let receiver = if receiver_is_null != 0 {
        "null"
    } else {
        "undefined"
    };
    let prop = if prop_name_ptr.is_null() || prop_name_len == 0 {
        ""
    } else {
        unsafe {
            let bytes = std::slice::from_raw_parts(prop_name_ptr, prop_name_len);
            std::str::from_utf8(bytes).unwrap_or("")
        }
    };
    let msg = format!(
        "Cannot read properties of {} (reading '{}')",
        receiver, prop
    );
    let msg_str = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg_str))
}

/// Issue #510: calling a method on a primitive whose name doesn't
/// resolve on the auto-boxed prototype must throw `TypeError: <expr>
/// is not a function` per spec. Two call sites:
///
///   1. `crates/perry-codegen/src/lower_string_method.rs`'s
///      unknown-method catch-all — when the receiver's static type
///      narrows to `String` (any-typed local refined from a string
///      initializer) and the method name isn't in the hand-handled
///      set. Pre-fix the catch-all silently returned the receiver,
///      so `s.lengt()` evaluated to `s` and execution continued.
///
///   2. `crates/perry-runtime/src/object.rs::js_native_call_method`
///      catch-all — when the receiver is a non-string primitive
///      (number / int32 / bool / bigint) and dispatch is exhausted.
///      Pre-fix the catch-all returned `NULL_OBJECT_BYTES` and
///      execution continued.
///
/// `receiver_kind_*` carries a short label (`"string"` / `"number"` /
/// `"boolean"` / `"bigint"`) used for the diagnostic; pass null/0
/// to omit it. `prop_name_*` carries the called method name.
#[unsafe(no_mangle)]
// This helper is called both directly from generated code and from the native
// method-dispatch tower. A generated `try` catches its TypeError through the
// system unwinder when the fast exception walker declines across separately
// loaded provider/app images, so every Rust ABI frame between the callsite and
// `js_throw` must permit foreign unwinding.
pub extern "C-unwind" fn js_throw_type_error_not_a_function(
    receiver_kind_ptr: *const u8,
    receiver_kind_len: usize,
    prop_name_ptr: *const u8,
    prop_name_len: usize,
) -> ! {
    let kind = if receiver_kind_ptr.is_null() || receiver_kind_len == 0 {
        ""
    } else {
        unsafe {
            let bytes = std::slice::from_raw_parts(receiver_kind_ptr, receiver_kind_len);
            std::str::from_utf8(bytes).unwrap_or("")
        }
    };
    let prop = if prop_name_ptr.is_null() || prop_name_len == 0 {
        ""
    } else {
        unsafe {
            let bytes = std::slice::from_raw_parts(prop_name_ptr, prop_name_len);
            std::str::from_utf8(bytes).unwrap_or("")
        }
    };
    // #596: route through Perry's exception machinery so the user's
    // `try { primVal.bogus() } catch (e) { ... }` catches the throw
    // rather than the program exiting. Falls back to print-and-exit
    // via `js_throw`'s `TRY_DEPTH == 0` path when there's no handler.
    let msg = if kind.is_empty() {
        format!("{} is not a function", prop)
    } else {
        format!("({}).{} is not a function", kind, prop)
    };
    let msg_str = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg_str))
}

/// `new <primitive>(…)` where the callee is a primitive value (number, string,
/// boolean, null, undefined, bigint) → `TypeError: <x> is not a constructor`.
///
/// Codegen calls this for `new`-callee shapes whose value is a NaN-boxed
/// primitive the runtime construct path can't always tag-distinguish — most
/// importantly plain `f64` numbers, whose bit pattern overlaps the raw pointer
/// encoding (`new 1`, `new 1.5`). The thrown TypeError is catchable via Perry's
/// exception machinery, matching `try { new 1 } catch (e) { … }`.
///
/// `C-unwind` is required because this generated-code boundary can propagate
/// that catchable exception through the system unwinder. Plain `extern "C"`
/// turns the throw into `panic_cannot_unwind` with the debug runtime.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_throw_not_a_constructor(
    callee_text: *const std::ffi::c_char,
) -> f64 {
    crate::object::class_registry::throw_named_not_constructor(callee_text);
    crate::object::class_registry::throw_named_not_constructor(c"(intermediate value)".as_ptr());
    unreachable!()
}

const _: unsafe extern "C-unwind" fn(*const std::ffi::c_char) -> f64 = js_throw_not_a_constructor;

/// Issue #615: writes to read-only / frozen / sealed / non-extensible
/// objects must throw a TypeError under strict mode (per spec). TS files
/// are strict-by-default, so Perry treats every property write as if
/// "use strict" were in effect. The runtime call sites in
/// `js_object_set_field_by_name` (and the index-set helpers) call this when the
/// freeze/seal/writable check trips, so `try { obj.x = 1 } catch { ... }` fires for
/// `Object.freeze` / `Object.seal` / `Object.preventExtensions` /
/// `Object.defineProperty(..., writable:false)` round-trips.
///
/// `kind`:
///   0 → "Cannot assign to read only property '<key>' of object" (writable:false / frozen overwrite)
///   1 → "Cannot add property '<key>', object is not extensible"  (sealed / preventExtensions / frozen new key)
///   2 → "Cannot delete property '<key>' of #<Object>"             (sealed / frozen delete)
#[unsafe(no_mangle)]
pub extern "C" fn js_throw_type_error_immutable_write(
    kind: u32,
    key_ptr: *const u8,
    key_len: usize,
) -> ! {
    let key = if key_ptr.is_null() || key_len == 0 {
        ""
    } else {
        unsafe {
            let bytes = std::slice::from_raw_parts(key_ptr, key_len);
            std::str::from_utf8(bytes).unwrap_or("")
        }
    };
    let msg = match kind {
        0 => format!(
            "Cannot assign to read only property '{}' of object '#<Object>'",
            key
        ),
        1 => format!("Cannot add property {}, object is not extensible", key),
        2 => format!("Cannot delete property '{}' of #<Object>", key),
        _ => format!("Cannot modify object: '{}'", key),
    };
    let msg_str = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg_str))
}

/// Convenience wrapper for the runtime — accepts the key as a
/// Rust `&str` and re-routes through the FFI throw helper above. Not
/// `#[unsafe(no_mangle)]` because callers are runtime modules, not codegen.
pub(crate) fn throw_immutable_write(kind: u32, key: &str) -> ! {
    js_throw_type_error_immutable_write(kind, key.as_ptr(), key.len())
}

/// The TypeError of a strict write that `receiver` refused: a key it does not
/// have cannot be added to an object that is not extensible, any other key is
/// read-only. `key` is a property key, a Symbol included.
///
/// A Proxy decides by its traps, which this must not run again: its write
/// counts as read-only. A deferred namespace refuses every write, and naming its
/// property or its `toString` would evaluate the module, which a write must not.
#[cold]
pub(crate) fn throw_refused_write(receiver: f64, key: f64) -> ! {
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver);
    let key = scope.root_nanbox_f64(key);
    if crate::object::deferred_namespace::is_deferred(receiver.get_nanbox_f64()) {
        let name = unsafe {
            crate::object::object_ops::describe_value_for_type_error(key.get_nanbox_f64())
        };
        crate::collection_iter::throw_type_error(&format!(
            "Cannot assign to property '{name}' of [object Deferred Module]"
        ));
    }
    if crate::object::is_es_module_namespace(receiver.get_nanbox_f64()) {
        let name = unsafe {
            crate::object::object_ops::describe_value_for_type_error(key.get_nanbox_f64())
        };
        crate::collection_iter::throw_type_error(&format!(
            "Cannot assign to property '{name}' of [object Module]"
        ));
    }
    if let Some(holder) = getter_only_holder(receiver.get_nanbox_f64(), key.get_nanbox_f64()) {
        throw_getter_only_of(holder, key.get_nanbox_f64());
    }
    let is_new = crate::proxy_hooks::proxy_is_proxy(receiver.get_nanbox_f64()) == 0
        && crate::value::js_is_truthy(crate::object::js_object_is_extensible(
            receiver.get_nanbox_f64(),
        )) == 0
        && crate::object::js_object_get_own_property_descriptor(
            receiver.get_nanbox_f64(),
            key.get_nanbox_f64(),
        )
        .to_bits()
            == crate::value::TAG_UNDEFINED;
    let name =
        unsafe { crate::object::object_ops::describe_value_for_type_error(key.get_nanbox_f64()) };
    if !is_new && let Some(noun) = object_display_name(receiver.get_nanbox_f64()) {
        crate::collection_iter::throw_type_error(&format!(
            "Cannot assign to read only property '{name}' of object '{noun}'"
        ));
    }
    throw_immutable_write(u32::from(is_new), &name)
}

/// The TypeError of a strict write of `key` to `receiver` that an accessor
/// without a setter refused.
#[cold]
pub(crate) fn throw_getter_only(receiver: f64, key: &str) -> ! {
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver);
    let key = js_string_from_bytes(key.as_ptr(), key.len() as u32);
    let key = scope.root_nanbox_f64(crate::value::js_nanbox_string(key as i64));
    let holder = getter_only_holder(receiver.get_nanbox_f64(), key.get_nanbox_f64())
        .unwrap_or_else(|| receiver.get_nanbox_f64());
    throw_getter_only_of(holder, key.get_nanbox_f64())
}

/// The object of `receiver`'s chain that holds `key`, when it holds it as an
/// accessor without a setter. No user code runs: a Proxy ends the walk.
#[cold]
fn getter_only_holder(receiver: f64, key: f64) -> Option<f64> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let cur = scope.root_nanbox_f64(receiver);
    let key = scope.root_nanbox_f64(key);
    for _ in 0..1000 {
        if crate::proxy_hooks::proxy_is_proxy(cur.get_nanbox_f64()) != 0
            || !crate::JSValue::from_bits(cur.get_nanbox_f64().to_bits()).is_pointer()
        {
            return None;
        }
        let own = crate::object::js_object_get_own_property_descriptor(
            cur.get_nanbox_f64(),
            key.get_nanbox_f64(),
        );
        if own.to_bits() != crate::value::TAG_UNDEFINED {
            let own = scope.root_nanbox_f64(own);
            let field = |name: &[u8]| {
                unsafe {
                    crate::value::js_get_property(
                        own.get_nanbox_f64(),
                        name.as_ptr() as i64,
                        name.len() as i64,
                    )
                }
                .to_bits()
            };
            return (field(b"get") != crate::value::TAG_UNDEFINED
                && field(b"set") == crate::value::TAG_UNDEFINED)
                .then(|| cur.get_nanbox_f64());
        }
        cur.set_nanbox_f64(crate::object::js_object_get_prototype_of(
            cur.get_nanbox_f64(),
        ));
    }
    None
}

#[cold]
fn throw_getter_only_of(holder: f64, key: f64) -> ! {
    let scope = crate::gc::RuntimeHandleScope::new();
    let holder = scope.root_nanbox_f64(holder);
    let name = unsafe { crate::object::object_ops::describe_value_for_type_error(key) };
    let noun = value_display_name(holder.get_nanbox_f64());
    crate::collection_iter::throw_type_error(&format!(
        "Cannot set property {name} of {noun} which has only a getter"
    ))
}

/// A value as V8 names it in a message, with no code of the program run: a
/// function by its source text, an ordinary object by [`object_display_name`],
/// any other value by [`render_incompatible_receiver`].
///
/// [`render_incompatible_receiver`]: crate::object::render_incompatible_receiver
#[cold]
pub(crate) fn value_display_name(holder: f64) -> String {
    if !crate::JSValue::from_bits(holder.to_bits()).is_pointer() {
        return crate::object::render_incompatible_receiver(holder.to_bits());
    }
    if let Some(text) = crate::object::class_object_source_text(holder) {
        return shortened_source(text);
    }
    let addr = crate::value::js_nanbox_get_pointer(holder) as usize;
    if crate::closure::is_closure_ptr(addr) {
        return shortened_source(crate::node_vm::function_source_for_closure(addr));
    }
    if crate::regex::regexp_data_of(holder).is_some() {
        return crate::object::render_incompatible_receiver(holder.to_bits());
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let holder = scope.root_nanbox_f64(holder);
    object_display_name(holder.get_nanbox_f64()).unwrap_or_else(|| {
        crate::object::render_incompatible_receiver(holder.get_nanbox_f64().to_bits())
    })
}

/// V8 keeps the first 111 and the last 2 units of a text over 128.
fn shortened_source(text: String) -> String {
    let count = text.chars().count();
    if count <= 128 {
        return text;
    }
    let head: String = text.chars().take(111).collect();
    let tail: String = text.chars().skip(count - 2).collect();
    format!("{head}...<omitted>...{tail}")
}

/// An ordinary object as Node names it: `#<Account>` by its class or the
/// constructor it inherits, else, or with a `toString` of its own,
/// `[object Tag]`; `None` for every other value. No user code runs.
#[cold]
pub(crate) fn object_display_name(receiver: f64) -> Option<String> {
    use crate::object::property_ops::put_value::{
        class_instance_display_name, data_to_string_tag, has_default_to_string,
        inherited_constructor_name,
    };
    let value = crate::JSValue::from_bits(receiver.to_bits());
    // SAFETY: the checked reader takes any word.
    let is_object = value.is_pointer()
        && unsafe {
            crate::value::addr_class::try_read_gc_header(value.as_pointer::<u8>() as usize)
        }
        .is_some_and(|header| crate::gc_type_is_object!(header.obj_type));
    if !is_object {
        return None;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver);
    let name = has_default_to_string(receiver.get_nanbox_f64())
        .then(|| {
            class_instance_display_name(receiver.get_nanbox_f64())
                .or_else(|| inherited_constructor_name(receiver.get_nanbox_f64()))
        })
        .flatten();
    Some(match name {
        Some(name) => format!("#<{name}>"),
        None => {
            let tag = data_to_string_tag(receiver.get_nanbox_f64());
            format!("[object {}]", tag.as_deref().unwrap_or("Object"))
        }
    })
}

/// A strict write to read-only data property `key` of `obj`, which is named by
/// [`object_display_name`].
///
/// # Safety
/// `obj` is a live ordinary object.
pub(crate) unsafe fn throw_frozen_write(obj: *const crate::ObjectHeader, key: &str) -> ! {
    let receiver = crate::value::js_nanbox_pointer(obj as i64);
    if let Some(noun) = object_display_name(receiver) {
        crate::collection_iter::throw_type_error(&format!(
            "Cannot assign to read only property '{key}' of object '{noun}'"
        ));
    }
    throw_immutable_write(0, key)
}

// #2836/#2838/#2904: keep the codegen-emitted error FFIs alive through the
// auto-optimize whole-program-bitcode link. These `#[unsafe(no_mangle)]` fns are
// reachable only from generated `.o`; without `#[used]` anchors the
// internalize+dead-strip pass drops them and the default `perry file.ts -o`
// link fails (see project_auto_optimize_keepalive_3320).
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_ERROR_NEW_KIND_WITH_OPTIONS: extern "C" fn(
    u32,
    *mut StringHeader,
    f64,
) -> *mut ErrorHeader = js_error_new_kind_with_options;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_AGGREGATEERROR_NEW_FULL: extern "C" fn(f64, f64, f64) -> *mut ErrorHeader =
    js_aggregateerror_new_full;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_ERROR_IS_ERROR: extern "C" fn(f64) -> f64 = js_error_is_error;

#[path = "error_stack_frames.rs"]
mod stack_frames;
#[cfg(unix)]
pub(crate) use stack_frames::native_stack;
pub(crate) use stack_frames::{
    MAX_CAPTURED_FRAMES, capture_frames_payload, capture_ips, describe_chain,
    frames_payload_to_lines, join_stack, materialize_error_stack,
};

#[path = "error_subclass_stack.rs"]
mod subclass_stack;
pub(crate) use subclass_stack::has_captured_subclass_stack;
pub use subclass_stack::js_error_subclass_capture_stack;
#[cfg(feature = "native-host-objects")]
pub(crate) use {
    capture_stack::is_stack_accessor_closure, subclass_stack::is_subclass_stack_accessor_closure,
};

#[cfg(test)]
#[path = "error_tostring_tests.rs"]
mod tostring_tests;

#[cfg(test)]
#[path = "error_header_tests.rs"]
mod header_unification_tests;

#[cfg(test)]
#[path = "error_module_frame_label_tests.rs"]
mod module_frame_label_tests;
