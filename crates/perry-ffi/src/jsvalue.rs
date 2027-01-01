//! `JsValue` + object/array helpers for native binding wrappers
//! that need to construct JavaScript values at runtime (added in
//! v0.5.x of the perry-ffi v0.5 surface — non-breaking; pure
//! additions).
//!
//! Database drivers (mysql2, pg, sqlite, ioredis, mongodb), HTTP
//! clients (fetch, axios), and most non-trivial wrappers need to
//! return rows-as-objects, result sets as arrays, parse config
//! objects, and so on. This module exposes the minimum surface
//! that closes those use cases while keeping perry-runtime's
//! NaN-boxing tags hidden behind type-safe constructors.
//!
//! # NaN-boxing
//!
//! Perry encodes every JS value into 64 bits using NaN-boxing.
//! Numbers are real `f64`s; everything else lives in the high
//! 16 bits' tag space:
//!
//! ```text
//! TAG_UNDEFINED = 0x7FFC_0000_0000_0001
//! TAG_NULL      = 0x7FFC_0000_0000_0002
//! TAG_FALSE     = 0x7FFC_0000_0000_0003
//! TAG_TRUE      = 0x7FFC_0000_0000_0004
//! SHORT_STRING_TAG = 0x7FF9  (SSO — inline string ≤5 bytes; len in
//!                             bits 40..=46, data in bits 0..=39). With bit 47
//!                             set the word is a long string the runtime still
//!                             appends to: it counts as a heap string here, and
//!                             `as_string_ptr` asks the runtime for its header
//! BIGINT_TAG    = 0x7FFA  (lower 48 = ptr)
//! POINTER_TAG   = 0x7FFD  (lower 48 = ptr to ObjectHeader / ArrayHeader / etc.)
//! 0x7FFE        runtime-internal words, never a JS value (a Number is
//!               always a plain double)
//! STRING_TAG    = 0x7FFF  (lower 48 = ptr to StringHeader)
//! ```
//!
//! These tag values are part of perry-ffi's stable API — a
//! perry-runtime renumbering bumps perry-ffi major.

use crate::{ArrayHeader, ObjectHeader, StringHeader, alloc_string};

const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
const TAG_NULL: u64 = 0x7FFC_0000_0000_0002;
const TAG_FALSE: u64 = 0x7FFC_0000_0000_0003;
const TAG_TRUE: u64 = 0x7FFC_0000_0000_0004;
const STRING_TAG: u64 = 0x7FFF_0000_0000_0000;
const SHORT_STRING_TAG: u64 = 0x7FF9_0000_0000_0000;
/// `SHORT_STRING_TAG` with bit 47: a growing string (see the module docs).
const GROWING_STRING_TAG: u64 = SHORT_STRING_TAG | 1 << 47;
const GROWING_STRING_TAG_MASK: u64 = TAG_MASK | 1 << 47;
const SHORT_STRING_LEN_SHIFT: u64 = 40;
const SHORT_STRING_LEN_MASK: u64 = 0x0000_FF00_0000_0000;
const SHORT_STRING_DATA_MASK: u64 = 0x0000_00FF_FFFF_FFFF;
const POINTER_TAG: u64 = 0x7FFD_0000_0000_0000;
const TAG_MASK: u64 = 0xFFFF_0000_0000_0000;
const POINTER_MASK: u64 = 0x0000_FFFF_FFFF_FFFF;

/// Maximum UTF-8 byte length stored directly inside an SSO [`JsValue`].
pub const SHORT_STRING_MAX_LEN: usize = 5;

/// A NaN-boxed JavaScript value, as it crosses the FFI boundary.
///
/// `JsValue` is `#[repr(transparent)]` over `u64`, so it travels in an
/// integer register. A manifest `"jsvalue"` parameter or return, and a
/// `"bytes"` return, travel as `f64` in a float register instead: declare the
/// exported function with `f64` and convert with [`JsValue::from_abi`] and
/// [`JsValue::to_abi`]. An export declared `-> JsValue` returns garbage.
#[repr(transparent)]
#[derive(Copy, Clone, PartialEq, Eq)]
pub struct JsValue(pub u64);

impl JsValue {
    /// `undefined`.
    pub const UNDEFINED: Self = Self(TAG_UNDEFINED);
    /// `null`.
    pub const NULL: Self = Self(TAG_NULL);
    /// `true`.
    pub const TRUE: Self = Self(TAG_TRUE);
    /// `false`.
    pub const FALSE: Self = Self(TAG_FALSE);

    /// Construct from a Rust `bool`.
    #[inline]
    pub const fn from_bool(b: bool) -> Self {
        Self(if b { TAG_TRUE } else { TAG_FALSE })
    }

    /// Construct a Number from a native `f64`, canonicalizing all NaN payloads
    /// before they can collide with the NaN-box tag vocabulary.
    #[inline]
    pub fn from_number(n: f64) -> Self {
        Self(if n.is_nan() {
            f64::NAN.to_bits()
        } else {
            n.to_bits()
        })
    }

    /// Construct a Number from a 32-bit integer. Encoded as the raw `f64`
    /// (exact for every i32), like `napi_create_int32`: a JS Number has one
    /// encoding in every JS-visible value, so a field, element or return
    /// value proven to hold a Number is read as a plain double.
    #[inline]
    pub const fn from_int32(n: i32) -> Self {
        Self((n as f64).to_bits())
    }

    /// Wrap a `*mut StringHeader` returned from
    /// [`crate::alloc_string`] (or another allocation primitive).
    #[inline]
    pub fn from_string_ptr(p: *mut StringHeader) -> Self {
        Self(STRING_TAG | (p as u64 & POINTER_MASK))
    }

    /// Wrap an `*mut ObjectHeader`, `*mut ArrayHeader`, or any
    /// other runtime-allocated heap pointer that the JS side sees
    /// as an object reference.
    #[inline]
    pub fn from_object_ptr<T>(p: *mut T) -> Self {
        // POINTER_TAG always names a GC-headed object: an id-band payload is
        // a registry id (HANDLE_TAG) and zero is null.
        let addr = p as u64 & POINTER_MASK;
        if addr < crate::RECEIVER_HANDLE_FLOOR as u64 {
            return if addr == 0 {
                Self::NULL
            } else {
                Self::from_handle(addr)
            };
        }
        Self(POINTER_TAG | addr)
    }

    /// A native registry id, distinct from heap addresses and V8 handles.
    #[inline]
    pub fn from_handle(id: u64) -> Self {
        let word = perry_abi::HANDLE_TAG | (id & POINTER_MASK);
        crate::handle_lifecycle::note_handed_out(word);
        Self(word)
    }

    /// True when the value carries a native registry id.
    #[inline]
    pub const fn is_handle(self) -> bool {
        self.0 & TAG_MASK == perry_abi::HANDLE_TAG
    }

    /// The raw NaN-boxed bits. Used when round-tripping through a
    /// promise resolution or any other extern function that takes
    /// `u64`.
    #[inline]
    pub const fn bits(self) -> u64 {
        self.0
    }

    /// Reconstruct a `JsValue` from raw bits. Inverse of [`bits`].
    #[inline]
    pub const fn from_bits(b: u64) -> Self {
        Self(b)
    }

    /// The value as the `f64` a manifest `"jsvalue"` export returns.
    #[inline]
    pub const fn to_abi(self) -> f64 {
        f64::from_bits(self.0)
    }

    /// The value a manifest `"jsvalue"` parameter carries as `f64`.
    #[inline]
    pub const fn from_abi(value: f64) -> Self {
        Self(value.to_bits())
    }

    // ── type predicates ────────────────────────────────────────

    /// True if the value is `undefined`.
    #[inline]
    pub const fn is_undefined(self) -> bool {
        self.0 == TAG_UNDEFINED
    }

    /// True if the value is `null`.
    #[inline]
    pub const fn is_null(self) -> bool {
        self.0 == TAG_NULL
    }

    /// True if the value is `true` or `false`.
    #[inline]
    pub const fn is_bool(self) -> bool {
        self.0 == TAG_TRUE || self.0 == TAG_FALSE
    }

    /// True if the value is a heap JS string (`STRING_TAG`) — i.e.
    /// a real `*mut StringHeader`. This is the STRICT check: it does
    /// NOT match inline SSO short strings (`SHORT_STRING_TAG`).
    ///
    /// ⚠ #1781 footgun — do NOT branch
    /// `if v.is_string() { read ptr } else { reject / treat as pointer }`
    /// on a value that could be *any* string. An inline SSO short
    /// string (len 0..=5, `SHORT_STRING_TAG = 0x7FF9`) fails this
    /// strict check and silently falls into the else-branch — so
    /// `socket.write("hi")` and short HTTP bodies got dropped. When a
    /// value may be any string representation, gate on
    /// [`is_any_string`](Self::is_any_string) and materialize it with
    /// `js_get_string_pointer_unified`, which turns either repr into a
    /// real heap `*StringHeader`.
    #[inline]
    pub const fn is_string(self) -> bool {
        (self.0 & TAG_MASK) == STRING_TAG || self.is_growing_string()
    }

    const fn is_growing_string(self) -> bool {
        (self.0 & GROWING_STRING_TAG_MASK) == GROWING_STRING_TAG
    }

    /// True for any string representation — a heap `STRING_TAG`
    /// pointer OR an inline `SHORT_STRING_TAG` SSO value. Use this
    /// (not [`is_string`](Self::is_string)) for representation-agnostic
    /// "is this a string?" checks, then materialize via
    /// `js_get_string_pointer_unified` to read the bytes.
    #[inline]
    pub const fn is_any_string(self) -> bool {
        let tag = self.0 & TAG_MASK;
        tag == STRING_TAG || tag == SHORT_STRING_TAG
    }

    /// True iff the value is specifically an inline SSO short string
    /// (`SHORT_STRING_TAG` — string of length 0..=5 stored in the
    /// NaN-box payload, no heap allocation).
    #[inline]
    pub const fn is_short_string(self) -> bool {
        (self.0 & GROWING_STRING_TAG_MASK) == SHORT_STRING_TAG
    }

    /// Copy an inline SSO string into `buffer` without allocating in the Perry
    /// heap, returning its UTF-8 byte length. Returns `None` when this value is
    /// not an inline string.
    ///
    /// This is preferable to materializing a `StringHeader` while a native
    /// wrapper is walking raw runtime pointers: materialization may collect and
    /// move the surrounding object or array before the wrapper finishes.
    #[inline]
    pub fn short_string_to_buf(self, buffer: &mut [u8; SHORT_STRING_MAX_LEN]) -> Option<usize> {
        if !self.is_short_string() {
            return None;
        }
        let len = ((self.0 & SHORT_STRING_LEN_MASK) >> SHORT_STRING_LEN_SHIFT) as usize;
        let bytes = (self.0 & SHORT_STRING_DATA_MASK).to_le_bytes();
        buffer[..len].copy_from_slice(&bytes[..len]);
        Some(len)
    }

    /// The bytes of an inline string as they leave the program, see
    /// [`crate::read_utf8`]. `None` for any other value.
    pub fn short_string_utf8(self) -> Option<Vec<u8>> {
        let mut buffer = [0; SHORT_STRING_MAX_LEN];
        let len = self.short_string_to_buf(&mut buffer)?;
        Some(perry_abi::wtf8::to_utf8(&buffer[..len]).into_owned())
    }

    /// Copy a string value — heap `STRING_TAG` or inline SSO — into an owned
    /// `String`, replacing invalid UTF-8 lossily. Returns `None` for every
    /// non-string value (#11519).
    ///
    /// Prefer this over `is_string()` + `as_string_ptr()`: that pair is
    /// heap-only, so a short string built at runtime (`"da" + "ta"`,
    /// `String(5)`, a template) silently reads as "not a string".
    #[inline]
    pub fn to_owned_string(self) -> Option<String> {
        if self.is_short_string() {
            let mut buf = [0u8; SHORT_STRING_MAX_LEN];
            let len = self.short_string_to_buf(&mut buf)?;
            return Some(
                String::from_utf8_lossy(&perry_abi::wtf8::to_utf8(&buf[..len])).into_owned(),
            );
        }
        if self.is_string() {
            // SAFETY: a STRING_TAG value carries a live `StringHeader`, and
            // `copy_string_from_raw` copies it out before returning.
            return Some(unsafe { crate::copy_string_from_raw(self.as_string_ptr()) });
        }
        None
    }

    /// True if the value is a heap object pointer (`POINTER_TAG` —
    /// covers ObjectHeader, ArrayHeader, ClosureHeader, etc).
    #[inline]
    pub const fn is_pointer(self) -> bool {
        (self.0 & TAG_MASK) == POINTER_TAG
    }

    /// True for an object reference: a heap object (`POINTER_TAG`) or a
    /// native handle id (`HANDLE_TAG`). The runtime's
    /// `JSValue::is_reference`: the test for "is this a JS object?" (#12540).
    #[inline]
    pub const fn is_reference(self) -> bool {
        self.is_pointer() || self.is_handle()
    }

    /// Always false: a JS Number has one encoding, the plain double, and no
    /// value is an INT32-tagged word. Kept so extension crates that call it
    /// keep compiling; use [`is_number`](Self::is_number).
    #[deprecated(note = "a JS Number is always a plain double; use is_number")]
    #[inline]
    pub const fn is_int32(self) -> bool {
        false
    }

    /// True if the value is a number: a plain double, the one encoding of a
    /// JS Number. Returns false for NaN-tagged values like undefined / null
    /// / strings.
    #[inline]
    pub fn is_number(self) -> bool {
        let bits = self.0;
        let high = bits & TAG_MASK;
        let tag_band = (0x7FF9_0000_0000_0000..=0x7FFF_0000_0000_0000).contains(&high);
        !tag_band && high != perry_abi::HANDLE_TAG
    }

    // ── accessors ──────────────────────────────────────────────

    /// Decode as a Rust `bool`. Returns `false` for any non-bool
    /// value — callers should `is_bool()` first if the input might
    /// be undefined/null.
    #[inline]
    pub fn to_bool(self) -> bool {
        self.0 == TAG_TRUE
    }

    /// Decode as a Rust `f64`: a Number's bits. For non-numeric values
    /// returns NaN.
    #[inline]
    pub fn to_number(self) -> f64 {
        if self.is_number() {
            f64::from_bits(self.0)
        } else {
            f64::NAN
        }
    }

    /// Extract the i32 of a Number whose value is an exact i32 (the form
    /// `from_int32` builds). Returns 0 for any other value.
    #[inline]
    pub fn to_int32(self) -> i32 {
        if self.is_number() {
            let n = f64::from_bits(self.0);
            if n.fract() == 0.0 && n >= i32::MIN as f64 && n <= i32::MAX as f64 {
                return n as i32;
            }
        }
        0
    }

    /// The `*mut StringHeader` of a heap string ([`is_string`](Self::is_string)).
    /// Returns null for every other value. It never collects.
    #[inline]
    pub fn as_string_ptr(self) -> *mut StringHeader {
        if self.is_growing_string() {
            growing_string_header(self)
        } else if self.is_string() {
            (self.0 & POINTER_MASK) as *mut StringHeader
        } else {
            std::ptr::null_mut()
        }
    }

    /// Extract the heap pointer for a `POINTER_TAG`-tagged value.
    /// Generic `T` lets callers cast to whichever header they
    /// expect (`ObjectHeader`, `ArrayHeader`, etc.). Returns null
    /// for non-pointers.
    #[inline]
    pub fn as_pointer<T>(self) -> *mut T {
        if self.is_pointer() {
            (self.0 & POINTER_MASK) as *mut T
        } else {
            std::ptr::null_mut()
        }
    }

    /// True when this is a tagged heap pointer or a legacy bare pointer.
    #[inline]
    pub const fn is_pointer_or_raw(self) -> bool {
        self.is_pointer() || (self.0 >> 48 == 0 && self.0 >= 0x10000)
    }
}

impl std::fmt::Debug for JsValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.is_undefined() {
            write!(f, "JsValue::UNDEFINED")
        } else if self.is_null() {
            write!(f, "JsValue::NULL")
        } else if self.is_bool() {
            write!(f, "JsValue::from_bool({})", self.to_bool())
        } else if self.is_string() {
            write!(f, "JsValue::from_string_ptr({:p})", self.as_string_ptr())
        } else if self.is_pointer() {
            write!(f, "JsValue::from_object_ptr({:p})", self.as_pointer::<()>())
        } else {
            write!(f, "JsValue::from_number({})", self.to_number())
        }
    }
}

#[cfg(any(not(test), feature = "runtime-link"))]
fn growing_string_header(value: JsValue) -> *mut StringHeader {
    // SAFETY: a pure runtime entry that accepts any value.
    unsafe { js_ffi_arg_ptr(value.to_abi()) as *mut StringHeader }
}

/// The unit tests of this crate link no runtime, and make no growing string.
#[cfg(all(test, not(feature = "runtime-link")))]
fn growing_string_header(_: JsValue) -> *mut StringHeader {
    unreachable!("no runtime is linked")
}

// ── string arguments for `*const StringHeader` natives ───────────

unsafe extern "C" {
    fn js_object_record_set_by_bytes(
        obj: *mut ObjectHeader,
        key: *const u8,
        len: usize,
        value: JsValue,
    ) -> i32;
    fn js_ffi_arg_ptr(value: f64) -> i64;
}

/// Unbox `value` to the `*const StringHeader` a native entry expects (#11519);
/// null when it is no string.
///
/// An inline SSO string has no header behind its bits, so it is copied into a
/// per-thread scratch header; a heap string unboxes exactly as
/// `bits & POINTER_MASK` does. The scratch copy is recycled after 16 further
/// SSO arguments, so the callee must only read the string during the call
/// (copying it out if it keeps it) — the same contract every existing
/// `*const StringHeader` native already has for a GC-movable heap string.
#[inline]
pub fn string_arg_ptr(value: f64) -> *const StringHeader {
    if !JsValue::from_bits(value.to_bits()).is_any_string() {
        return std::ptr::null();
    }
    // SAFETY: `js_ffi_arg_ptr` is a pure runtime entry that accepts any value.
    unsafe { js_ffi_arg_ptr(value) as *const StringHeader }
}

/// A manifest `number?` argument: `None` for `undefined`, else the number.
/// The call site's guard lets nothing else through.
#[inline]
pub fn optional_number(value: f64) -> Option<f64> {
    (value.to_bits() != TAG_UNDEFINED).then_some(value)
}

// ── object / array allocation primitives ─────────────────────────

unsafe extern "C" {
    /// Allocate an empty JS array with the given initial capacity.
    /// Capacity is a hint for the runtime; the array can grow.
    pub fn js_array_alloc(capacity: u32) -> *mut ArrayHeader;

    /// Push a value onto the array. Returns the (possibly
    /// reallocated) array header pointer — always reassign:
    /// `arr = js_array_push(arr, value);`
    pub fn js_array_push(arr: *mut ArrayHeader, value: JsValue) -> *mut ArrayHeader;

    /// Read the element at `index`. Returns `JsValue::UNDEFINED`
    /// for out-of-bounds.
    pub fn js_array_get(arr: *const ArrayHeader, index: u32) -> JsValue;

    /// Number of elements in the array.
    pub fn js_array_length(arr: *const ArrayHeader) -> u32;

    /// Remove the first element with exactly `value`'s bits from an array the
    /// binding owns, in place and keeping the order; returns 0 when there is
    /// none. Runs no JS and cannot collect.
    pub fn js_array_remove_value(arr: *mut ArrayHeader, value: JsValue) -> u32;

    /// Write to `index` in-place. No bounds check — caller's
    /// responsibility.
    pub fn js_array_set(arr: *mut ArrayHeader, index: u32, value: JsValue);

    /// Allocate an object with the given shape. `packed_keys` is
    /// a null-byte-separated UTF-8 string ("foo\0bar\0baz" for an
    /// object with keys foo/bar/baz). `shape_id` is a hash that
    /// the runtime uses to dedupe shape metadata across allocs;
    /// see [`build_object_shape`] for the recommended derivation.
    pub fn js_object_alloc_with_shape(
        shape_id: u32,
        field_count: u32,
        packed_keys: *const u8,
        packed_keys_len: u32,
    ) -> *mut ObjectHeader;

    /// Read the field at `field_index` (0-based, in the order the
    /// shape declared them).
    pub fn js_object_get_field(obj: *const ObjectHeader, field_index: u32) -> JsValue;

    /// Number of LIVE inline field slots on `obj` — the exclusive upper bound
    /// for [`js_object_get_field`].
    ///
    /// The authoritative bound is the object's ShapeId descriptor; the header
    /// carries no count (#8113).
    pub fn js_object_live_slot_count(obj: *const ObjectHeader) -> u32;

    /// Write the field at `field_index`.
    pub fn js_object_set_field(obj: *mut ObjectHeader, field_index: u32, value: JsValue);

    fn js_object_alloc(class_id: u32, field_count: u32) -> *mut ObjectHeader;
    fn js_object_alloc_null_proto_ordinary(field_count: u32) -> *mut ObjectHeader;
    fn js_object_set_keys(obj: *mut ObjectHeader, keys_array: *mut ArrayHeader);
    fn js_object_record_get_by_bytes(
        obj: *const ObjectHeader,
        key: *const u8,
        len: usize,
    ) -> JsValue;
    fn js_object_get_field_by_name(obj: *const ObjectHeader, key: *const StringHeader) -> JsValue;

    #[link_name = "js_set_alloc"]
    fn runtime_js_set_alloc(capacity: u32) -> *mut RuntimeSetHeader;
    #[link_name = "js_set_add"]
    fn runtime_js_set_add(set: *mut RuntimeSetHeader, value: f64) -> *mut RuntimeSetHeader;
    #[link_name = "js_set_delete"]
    fn runtime_js_set_delete(set: *mut RuntimeSetHeader, value: f64) -> i32;
}

/// Opaque header for a runtime-owned JavaScript `Set`.
///
/// Native wrappers never inspect this layout; the type only prevents a set
/// pointer from being confused with an ordinary object pointer at the FFI
/// boundary.
#[repr(C)]
struct RuntimeSetHeader {
    _private: [u8; 0],
}

/// Allocate an empty JavaScript `Set` with an initial capacity hint.
///
/// The returned value is a normal NaN-boxed JavaScript object and must be kept
/// in a GC-visible slot whenever a native wrapper retains it across calls.
pub fn alloc_set(capacity: u32) -> JsValue {
    let set = unsafe { runtime_js_set_alloc(capacity) };
    if set.is_null() {
        JsValue::UNDEFINED
    } else {
        JsValue::from_object_ptr(set)
    }
}

/// Add `value` to a JavaScript `Set` allocated by [`alloc_set`].
///
/// Returns the set value so callers can retain the runtime's current pointer.
/// Passing a non-pointer value is a no-op and returns `undefined`.
pub fn set_add(set: JsValue, value: JsValue) -> JsValue {
    let set_ptr = set.as_pointer::<RuntimeSetHeader>();
    if set_ptr.is_null() {
        return JsValue::UNDEFINED;
    }
    let updated = unsafe { runtime_js_set_add(set_ptr, f64::from_bits(value.bits())) };
    if updated.is_null() {
        JsValue::UNDEFINED
    } else {
        JsValue::from_object_ptr(updated)
    }
}

/// Delete `value` from a JavaScript `Set` allocated by [`alloc_set`].
///
/// Returns whether the value was present. Passing a non-pointer value is a
/// no-op that returns `false`.
pub fn set_delete(set: JsValue, value: JsValue) -> bool {
    let set_ptr = set.as_pointer::<RuntimeSetHeader>();
    !set_ptr.is_null()
        && unsafe { runtime_js_set_delete(set_ptr, f64::from_bits(value.bits())) != 0 }
}

/// Callback-free own-data lookup on an opaque binding record. No allocation
/// or prototype/accessor semantics; public property reads use object_field_by_name.
pub fn object_record_field(value: JsValue, key: &str) -> JsValue {
    if !value.is_pointer() {
        return JsValue::UNDEFINED;
    }
    unsafe { js_object_record_get_by_bytes(value.as_pointer(), key.as_ptr(), key.len()) }
}

/// Overwrite an existing own data field without allocation or JS callbacks.
/// # Safety
/// record is a rooted, mutable opaque binding record inaccessible to JS.
pub unsafe fn object_record_set(record: JsValue, key: &str, value: JsValue) -> bool {
    unsafe {
        record.is_pointer()
            && js_object_record_set_by_bytes(record.as_pointer(), key.as_ptr(), key.len(), value)
                != 0
    }
}

/// Compute `(packed_keys_bytes, shape_id)` for use with
/// [`js_object_alloc_with_shape`].
///
/// The `shape_id` is a stable hash of the keys; the runtime uses
/// it to share shape metadata across allocations of the same
/// object literal. The exact hash isn't part of the JS-visible
/// contract — the runtime treats `shape_id` as a hint and falls
/// back to packed-key comparison on collisions — but using
/// [`build_object_shape`] gives every wrapper the same hash for
/// the same key list, which improves shape sharing across
/// crates. `0x4646_0000` ("FF" prefix) namespaces perry-ffi-built
/// shapes from perry-stdlib's hand-rolled ones.
/// Allocate an empty ordinary object.
pub fn alloc_object() -> JsValue {
    let object = unsafe { js_object_alloc(0, 0) };
    if object.is_null() {
        JsValue::UNDEFINED
    } else {
        JsValue::from_object_ptr(object)
    }
}

/// Allocate a null-prototype object with the given fields.
///
/// Use this for Node objects such as request headers where inherited keys must
/// not be visible. Field order is preserved in the runtime keys array.
pub fn alloc_null_proto_object(fields: &[(&str, JsValue)]) -> JsValue {
    let obj = unsafe { js_object_alloc_null_proto_ordinary(fields.len() as u32) };
    if obj.is_null() {
        return JsValue::UNDEFINED;
    }
    let mut keys = unsafe { js_array_alloc(fields.len() as u32) };
    for (index, (key, value)) in fields.iter().enumerate() {
        unsafe { js_object_set_field(obj, index as u32, *value) };
        keys = unsafe { js_array_push(keys, JsValue::from_string_ptr(alloc_string(key).as_raw())) };
    }
    unsafe { js_object_set_keys(obj, keys) };
    JsValue::from_object_ptr(obj)
}

/// Read an own or inherited named field from an object value.
///
/// Untagged legacy pointers are accepted because older generated call paths
/// can still pass them. Non-object values return `undefined`.
///
/// `value` is parked in a [`crate::TransientRootScope`] for the duration,
/// because `alloc_string` below can collect and a moving collector then
/// rewrites the object this is about to read from. The receiver arrived as an
/// `f64` in a register or an FFI stack slot, which is not a root the collector
/// can see, so the pointer is taken **after** the allocation and read
/// back through the handle rather than kept across it.
pub fn object_field_by_name(value: JsValue, key: &str) -> JsValue {
    // A value that is not an object has no fields: answer before allocating
    // the key (an absent options argument costs no garbage).
    if !value.is_pointer_or_raw() {
        return JsValue::UNDEFINED;
    }
    let roots = crate::TransientRootScope::enter();
    let rooted = roots.root_nanbox(f64::from_bits(value.bits()));
    let key = alloc_string(key);
    // Re-read AFTER the allocation: this is the post-collection value.
    let value = JsValue::from_bits(rooted.get().to_bits());
    if !value.is_pointer() {
        return JsValue::UNDEFINED;
    }
    let obj = value.as_pointer::<ObjectHeader>();
    unsafe { js_object_get_field_by_name(obj, key.as_raw()) }
}

/// Compute `(packed_keys_bytes, shape_id)` for use with
/// [`js_object_alloc_with_shape`].
pub fn build_object_shape(keys: &[&str]) -> (Vec<u8>, u32) {
    let mut packed: Vec<u8> = Vec::new();
    let mut shape_id: u32 = 0x4646_0000;
    for (i, name) in keys.iter().enumerate() {
        if i > 0 {
            packed.push(0u8);
        }
        packed.extend_from_slice(name.as_bytes());
        for &b in name.as_bytes() {
            shape_id = shape_id.wrapping_mul(31).wrapping_add(b as u32);
        }
    }
    shape_id = shape_id.wrapping_add(keys.len() as u32);
    (packed, shape_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constants_round_trip() {
        assert!(JsValue::UNDEFINED.is_undefined());
        assert!(JsValue::NULL.is_null());
        assert!(JsValue::TRUE.is_bool());
        assert!(JsValue::TRUE.to_bool());
        assert!(!JsValue::FALSE.to_bool());
    }

    /// A long string the runtime still appends to shares the tag of an inline
    /// one, and must never be decoded as one.
    #[test]
    fn a_growing_string_is_a_heap_string() {
        let v = JsValue::from_bits(0x7FF9_8000_1234_5678);
        assert!(v.is_string() && v.is_any_string());
        assert!(!v.is_short_string() && !v.is_number() && !v.is_pointer());
        assert_eq!(v.short_string_to_buf(&mut [0; SHORT_STRING_MAX_LEN]), None);
    }

    #[test]
    fn number_round_trips() {
        for n in [0.0, 1.0, -1.5, std::f64::consts::PI, 1e300] {
            let v = JsValue::from_number(n);
            assert!(v.is_number(), "{} should be number, got {:?}", n, v);
            assert_eq!(v.to_number(), n);
        }
    }

    #[test]
    fn manifest_jsvalue_crosses_as_f64_bits() {
        #[inline(never)]
        extern "C" fn native(arg: f64, scale: f64) -> f64 {
            let value = JsValue::from_abi(arg);
            std::hint::black_box(std::hint::black_box(scale) * 2.5);
            value.to_abi()
        }
        for value in [
            JsValue::UNDEFINED,
            JsValue::NULL,
            JsValue::TRUE,
            JsValue::FALSE,
            JsValue::from_number(-0.0),
            JsValue::from_int32(-7),
            JsValue::from_bits(STRING_TAG | 0x1000),
            JsValue::from_bits(SHORT_STRING_TAG | (2 << SHORT_STRING_LEN_SHIFT) | 0x6869),
            JsValue::from_bits(POINTER_TAG | 0x2000),
            JsValue::from_handle(42),
            // A non-canonical NaN payload: `to_abi` must not canonicalize it.
            JsValue::from_bits(0x7FF8_0000_0000_0001),
            JsValue::from_bits(0xFFF0_0000_0000_0001),
        ] {
            assert_eq!(JsValue::from_abi(value.to_abi()).bits(), value.bits());
            let returned = native(value.to_abi(), 1.5);
            assert_eq!(returned.to_bits(), value.bits(), "{:#x}", value.bits());
        }
    }

    #[cfg(feature = "runtime-link")]
    #[test]
    fn null_proto_object_field_round_trips() {
        let object = alloc_null_proto_object(&[("status", JsValue::from_int32(204))]);
        assert_eq!(object_field_by_name(object, "status").to_int32(), 204);
        assert!(object_field_by_name(object, "missing").is_undefined());
    }

    #[test]
    fn int32_round_trips() {
        for n in [0, 1, -1, i32::MIN, i32::MAX] {
            let v = JsValue::from_int32(n);
            // One Number encoding: the raw f64 bits, never an INT32 word.
            assert_eq!(v.bits(), (n as f64).to_bits(), "{n}");
            assert_eq!(v.to_int32(), n);
            assert!(v.is_number());
            assert_eq!(v.to_number(), n as f64);
        }
    }

    #[test]
    fn type_predicates_disjoint() {
        let cases = [
            (JsValue::UNDEFINED, "undefined"),
            (JsValue::NULL, "null"),
            (JsValue::TRUE, "true"),
            (JsValue::FALSE, "false"),
            (JsValue::from_number(2.5), "number"),
            (JsValue::from_int32(42), "number"),
        ];
        for (val, kind) in cases {
            // Each value should match at most one main predicate
            // (excluding is_number).
            let mut count = 0;
            if val.is_undefined() {
                count += 1;
            }
            if val.is_null() {
                count += 1;
            }
            if val.is_bool() {
                count += 1;
            }
            if val.is_string() {
                count += 1;
            }
            if val.is_pointer() {
                count += 1;
            }
            // Numbers match only `is_number`, not the others — count stays
            // at 0.
            assert!(count <= 1, "{kind} matched multiple main predicates");
        }
    }

    /// A JS string has TWO NaN-box representations: a heap
    /// `STRING_TAG` (real `*StringHeader`) and an inline `SHORT_STRING_TAG`
    /// SSO value (string ≤5 bytes packed into the payload). `is_any_string`
    /// must match BOTH; the strict `is_string` matches only the heap repr.
    /// The footgun: branching on `is_string()` silently drops SSO short
    /// strings, so `socket.write("hi")` / `res.end("hi")` emit nothing.
    /// `is_short_string` must distinguish the SSO repr specifically.
    #[test]
    fn is_any_string_matches_both_string_reprs() {
        // An inline SSO value, built the way the runtime packs one: tag
        // 0x7FF9, length in bits 40..=47, data little-endian in bits 0..=39.
        // "hi" → len 2, payload 'h' | ('i' << 8).
        let sso_bits = SHORT_STRING_TAG | (2u64 << 40) | (b'h' as u64) | ((b'i' as u64) << 8);
        let sso = JsValue::from_bits(sso_bits);
        assert!(sso.is_any_string(), "SSO short string is a string");
        assert!(sso.is_short_string(), "SSO short string is the short repr");
        let mut decoded = [0; SHORT_STRING_MAX_LEN];
        assert_eq!(sso.short_string_to_buf(&mut decoded), Some(2));
        assert_eq!(&decoded[..2], b"hi");
        assert!(
            !sso.is_string(),
            "strict is_string() must NOT match SSO — this is the footgun"
        );
        assert!(!sso.is_pointer(), "SSO is not a heap pointer");

        // A heap STRING_TAG value (the payload pointer is never dereferenced
        // by these predicates, so a sentinel address is fine).
        let heap = JsValue::from_bits(STRING_TAG | 0x1234);
        assert!(heap.is_any_string(), "heap string is a string");
        assert!(heap.is_string(), "heap string matches strict is_string()");
        assert!(
            !heap.is_short_string(),
            "a heap STRING_TAG value is not the SSO repr"
        );
        assert_eq!(heap.short_string_to_buf(&mut decoded), None);

        // Non-strings: neither predicate fires.
        for (val, kind) in [
            (JsValue::UNDEFINED, "undefined"),
            (JsValue::NULL, "null"),
            (JsValue::from_number(2.5), "number"),
            (JsValue::TRUE, "bool"),
            (JsValue::from_int32(42), "number"),
            (JsValue::from_bits(POINTER_TAG | 0x5678), "pointer"),
        ] {
            assert!(!val.is_any_string(), "{kind} is not any string");
            assert!(!val.is_short_string(), "{kind} is not a short string");
        }
    }

    #[test]
    fn shape_hash_is_deterministic() {
        let (k1, s1) = build_object_shape(&["foo", "bar", "baz"]);
        let (k2, s2) = build_object_shape(&["foo", "bar", "baz"]);
        assert_eq!(k1, k2);
        assert_eq!(s1, s2);
        // Different key set → different hash (probabilistically).
        let (_, s3) = build_object_shape(&["foo", "qux", "baz"]);
        assert_ne!(s1, s3);
    }

    #[test]
    fn packed_keys_format() {
        let (packed, _) = build_object_shape(&["a", "bb", "ccc"]);
        assert_eq!(packed, b"a\0bb\0ccc");
    }
}

#[cfg(test)]
mod numeric_ingress_tests {
    use super::*;
    #[test]
    fn payload_nans_are_numbers_and_never_handles() {
        for bits in [
            0xfff9_0000_0000_0001_u64,
            0xffff_0000_1234_5678,
            0x7fff_0000_1234_5678,
        ] {
            let value = JsValue::from_number(f64::from_bits(bits));
            assert!(value.is_number());
            assert_eq!(value.bits(), f64::NAN.to_bits());
            assert!(value.to_number().is_nan());
        }
        assert!(!JsValue::from_bits(perry_abi::HANDLE_TAG | 1).is_number());
    }
}
