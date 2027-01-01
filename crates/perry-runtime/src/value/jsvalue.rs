//! The `JSValue` NaN-boxed value type, its construct/inspect/coerce
//! methods, and the `Debug`/`Default` impls.

use super::*;

/// A JavaScript value using NaN-boxing representation
#[derive(Clone, Copy)]
#[repr(transparent)]
pub struct JSValue {
    pub(super) bits: u64,
}

impl JSValue {
    /// Create undefined value
    #[inline]
    pub const fn undefined() -> Self {
        Self {
            bits: TAG_UNDEFINED,
        }
    }

    /// Create null value
    #[inline]
    pub const fn null() -> Self {
        Self { bits: TAG_NULL }
    }

    /// Create a boolean value
    #[inline]
    pub const fn bool(value: bool) -> Self {
        Self {
            bits: if value { TAG_TRUE } else { TAG_FALSE },
        }
    }

    /// Create an f64 number value
    #[inline]
    pub fn number(value: f64) -> Self {
        // Raw-byte ingress (typed arrays, DataView, Buffer, clone, FFI)
        // canonicalizes NaN payloads, so a computed number never carries a
        // tag pattern; boxing is the bit pattern itself.
        Self {
            bits: value.to_bits(),
        }
    }

    /// Create a pointer value (for heap-allocated objects)
    #[inline]
    pub fn pointer(ptr: *const u8) -> Self {
        // Honest pointers: the argument is a GC-headed object. A native
        // registry id is boxed by `handle`; the out-of-line, unknown-word
        // constructor `js_nanbox_pointer` routes the id band itself. Contract
        // builds abort on an id-band payload here; release builds pay
        // nothing at the hundreds of inlined boxing sites.
        #[cfg(perry_check_contracts)]
        crate::entry_contracts::assert_heap_payload(ptr as usize, "JSValue::pointer");
        debug_assert!(
            (ptr as u64) <= POINTER_MASK,
            "Pointer too large for NaN-boxing"
        );
        Self {
            bits: POINTER_TAG | (ptr as u64 & POINTER_MASK),
        }
    }

    /// A native registry id, never a heap address or V8 handle.
    #[inline]
    pub fn handle(id: usize) -> Self {
        debug_assert!(crate::value::addr_class::is_small_handle(id));
        let bits = HANDLE_TAG | id as u64;
        if crate::gc::satb_marking() {
            crate::gc::perry_ffi_gc_handle_handed_out(bits);
        }
        Self { bits }
    }

    #[inline]
    pub fn is_handle(&self) -> bool {
        // On the top 16 bits: a 16-bit immediate rather than a 64-bit tag.
        self.bits >> 48 == HANDLE_TAG >> 48
    }

    #[inline]
    pub fn as_handle(&self) -> usize {
        debug_assert!(self.is_handle(), "Value is not a native handle");
        (self.bits & POINTER_MASK) as usize
    }

    /// Check if this is a number (not a tagged value)
    #[inline]
    pub fn is_number(&self) -> bool {
        // Perry-owned tags occupy the positive qNaN band 0x7FF9..=0x7FFF and
        // HANDLE_TAG's mirror 0xFFF9. Numeric ingress canonicalizes every
        // other NaN payload, so the sign-closed band is one mask and compare,
        // the same test emitted code uses.
        self.bits & !(1u64 << 63) < SHORT_STRING_TAG
    }

    /// Check if this is undefined
    #[inline]
    pub fn is_undefined(&self) -> bool {
        self.bits == TAG_UNDEFINED
    }

    /// Check if this is null
    #[inline]
    pub fn is_null(&self) -> bool {
        self.bits == TAG_NULL
    }

    /// Check if this is a boolean
    #[inline]
    pub fn is_bool(&self) -> bool {
        self.bits == TAG_TRUE || self.bits == TAG_FALSE
    }

    /// A `POINTER_TAG` word: a GC-headed heap allocation whose header may be
    /// read. This is a *representation* test. A native handle (`HANDLE_TAG`)
    /// is a JavaScript object too but has no header, so it fails here; a site
    /// that asks "is this an object reference?" for JavaScript semantics uses
    /// [`is_reference`](Self::is_reference) instead (#12540).
    #[inline]
    pub fn is_pointer(&self) -> bool {
        self.bits >> 48 == POINTER_TAG >> 48
    }

    /// A reference value: a GC-headed heap word (`POINTER_TAG`, which also
    /// covers Symbol cells) or a native handle id (`HANDLE_TAG`: Headers,
    /// Blob, Request/Response, Web Streams, sockets, ...). This is the set
    /// `POINTER_TAG` named before honest pointers (#12529) split the handles
    /// out, and the one test every JavaScript-semantic dispatch branches on:
    /// ToPrimitive / ToNumber / ToString ladders, equality, inspection and
    /// serialization. Without it a handle falls through such a ladder into its
    /// "plain number" arm and arithmetic propagates the tag (#12540). Only
    /// [`is_pointer`](Self::is_pointer) proves a header is readable.
    #[inline]
    pub fn is_reference(&self) -> bool {
        is_reference_bits(self.bits)
    }

    /// The 48-bit payload of an [`is_reference`](Self::is_reference) value:
    /// the heap address of a `POINTER_TAG` word or the id of a handle.
    #[inline]
    pub fn reference_payload(&self) -> usize {
        debug_assert!(self.is_reference(), "Value is not a reference");
        (self.bits & POINTER_MASK) as usize
    }

    /// A string that [`as_string_ptr`](Self::as_string_ptr) gives a header
    /// for: a heap string, or a growing one, whose buffer that call closes.
    /// Inline SSO values return false. A caller that masks the payload itself
    /// asks `is_heap_string_bits` or converts with `flat_string_bits`. This is
    /// the legacy predicate that most call sites rely on: they
    /// follow `is_string()` with `as_string_ptr()` assuming a real
    /// `*mut StringHeader`. Keeping this strict avoids a massive
    /// audit during the SSO rollout; use `is_any_string()` when
    /// you want to accept both representations.
    ///
    /// ⚠ #1781 footgun — do NOT write
    /// `if v.is_string() { /* read ptr */ } else { /* treat as pointer
    /// / number / array */ }`. An inline SSO short string (len 0..=5,
    /// `SHORT_STRING_TAG = 0x7FF9`) fails this STRICT check and falls into
    /// the else-branch, where its payload bytes get masked to 48 bits and
    /// dereferenced (SIGSEGV — the fault address spells the string) or
    /// silently produce a wrong result. This blind spot has been patched
    /// piecemeal at least five times (Buffer.from, querystring, str.replace,
    /// js_is_truthy, the #1781 batch). When a value can be *any* runtime
    /// string, branch on [`is_any_string`](Self::is_any_string) +
    /// [`is_short_string`](Self::is_short_string) (decode via
    /// [`short_string_to_buf`](Self::short_string_to_buf)), or route the
    /// whole value through `js_get_string_pointer_unified`, which
    /// materializes SSO bytes onto the heap so downstream `*StringHeader`
    /// code is unchanged. Reading keys out of a `keys_array` is the one
    /// safe exception: stored keys are always heap `STRING_TAG`.
    #[inline]
    pub fn is_string(&self) -> bool {
        string_word::is_heap_string_bits(self.bits)
            || string_word::is_growing_string_bits(self.bits)
    }

    /// Accepts both heap `STRING_TAG` pointers and inline
    /// `SHORT_STRING_TAG` values. Use this for general "is this a
    /// string?" checks that don't care about representation —
    /// e.g., `typeof x === "string"`, string equality ops, string
    /// concatenation. Paired with `short_string_to_buf()` /
    /// `as_string_ptr()` on the respective branches to read the
    /// data.
    #[inline]
    pub fn is_any_string(&self) -> bool {
        string_word::is_string_bits(self.bits)
    }

    /// Check if this is specifically an inline SSO string.
    #[inline]
    pub fn is_short_string(&self) -> bool {
        string_word::is_short_string_bits(self.bits)
    }

    /// Check if this is a BigInt pointer
    #[inline]
    pub fn is_bigint(&self) -> bool {
        self.bits >> 48 == BIGINT_TAG >> 48
    }

    /// Get as f64 (panics if not a number)
    #[inline]
    pub fn as_number(&self) -> f64 {
        debug_assert!(self.is_number(), "Value is not a number");
        f64::from_bits(self.bits)
    }

    /// Get as bool (panics if not a boolean)
    #[inline]
    pub fn as_bool(&self) -> bool {
        debug_assert!(self.is_bool(), "Value is not a boolean");
        self.bits == TAG_TRUE
    }

    /// Get as pointer (panics if not a pointer)
    #[inline]
    pub fn as_pointer<T>(&self) -> *const T {
        debug_assert!(self.is_pointer(), "Value is not a pointer");
        (self.bits & POINTER_MASK) as *const T
    }

    /// Convert to f64, coercing if necessary
    pub fn to_number(&self) -> f64 {
        if self.is_number() {
            self.as_number()
        } else if self.is_bool() {
            if self.as_bool() { 1.0 } else { 0.0 }
        } else if self.is_null() {
            0.0
        } else if self.is_undefined() {
            f64::NAN
        } else {
            // Pointer types would need object-specific conversion
            f64::NAN
        }
    }

    /// Convert to boolean (JS truthiness)
    pub fn to_bool(&self) -> bool {
        if self.is_bool() {
            self.as_bool()
        } else if self.is_number() {
            let n = self.as_number();
            n != 0.0 && !n.is_nan()
        } else if self.is_null() || self.is_undefined() {
            false
        } else {
            // Pointers (objects) are truthy
            true
        }
    }

    /// Raw bits access (for debugging)
    #[inline]
    pub fn bits(&self) -> u64 {
        self.bits
    }

    /// Create from raw bits
    #[inline]
    pub fn from_bits(bits: u64) -> Self {
        Self { bits }
    }

    /// Create a string pointer value (uses STRING_TAG for type discrimination)
    #[inline]
    pub fn string_ptr(ptr: *mut crate::string::StringHeader) -> Self {
        debug_assert!(
            (ptr as u64) <= POINTER_MASK,
            "Pointer too large for NaN-boxing"
        );
        Self {
            bits: STRING_TAG | (ptr as u64 & POINTER_MASK),
        }
    }

    /// The value of a freshly produced string: the inline (SSO) form when the
    /// content is at most `SHORT_STRING_MAX_LEN` ASCII bytes, the heap pointer
    /// otherwise. Equal short ASCII strings are then equal bits. Use
    /// [`Self::string_ptr`] when the header itself must stay referenced (a
    /// root slot, an in-place builder).
    #[inline]
    pub fn string_value(ptr: *mut crate::string::StringHeader) -> Self {
        // SAFETY: `short_ascii_sso_bits` rejects null and forged low payloads
        // and only reads the header and at most five payload bytes.
        match unsafe { crate::string::short_ascii_sso_bits(ptr) } {
            Some(bits) => Self { bits },
            None => Self::string_ptr(ptr),
        }
    }

    /// Try to encode a byte slice as an inline SSO string. Returns
    /// `Some(Self)` when `bytes.len() <= SHORT_STRING_MAX_LEN`,
    /// `None` otherwise. Skips all heap allocation on success.
    ///
    /// Semantic note: strings containing U+0000 (the NUL byte) are
    /// fine — the NUL is stored verbatim in one of the 5 data bytes
    /// and the length field is authoritative. Length 0 (the empty
    /// string) is a valid SSO value with no data bytes read.
    #[inline]
    pub fn try_short_string(bytes: &[u8]) -> Option<Self> {
        if bytes.len() > SHORT_STRING_MAX_LEN {
            return None;
        }
        let mut payload: u64 = 0;
        for (i, &b) in bytes.iter().enumerate() {
            payload |= (b as u64) << (i * 8);
        }
        let len_bits = (bytes.len() as u64) << SHORT_STRING_LEN_SHIFT;
        Some(Self {
            bits: SHORT_STRING_TAG | len_bits | payload,
        })
    }

    /// Unconditional SSO constructor. Caller must ensure
    /// `bytes.len() <= SHORT_STRING_MAX_LEN`; debug-build panics on
    /// violation, release-build truncates silently.
    #[inline]
    pub fn short_string_unchecked(bytes: &[u8]) -> Self {
        debug_assert!(bytes.len() <= SHORT_STRING_MAX_LEN);
        Self::try_short_string(bytes).expect("short string must fit SHORT_STRING_MAX_LEN")
    }

    /// Extract the byte contents of an inline SSO string into a
    /// caller-provided buffer of at least `SHORT_STRING_MAX_LEN`
    /// bytes. Returns the actual length. Panics in debug builds if
    /// called on a non-SSO value.
    #[inline]
    pub fn short_string_to_buf(&self, buf: &mut [u8; SHORT_STRING_MAX_LEN]) -> usize {
        debug_assert!(self.is_short_string());
        buf.copy_from_slice(&self.bits.to_le_bytes()[..SHORT_STRING_MAX_LEN]);
        self.short_string_len()
    }

    /// Return the byte length of an SSO string (0..=5).
    #[inline]
    pub fn short_string_len(&self) -> usize {
        debug_assert!(self.is_short_string());
        short_string_parts(self.bits).0 as usize
    }

    /// JavaScript-visible UTF-16 length, without materializing a heap string.
    /// Keep the byte-length accessor for storage, hashing, and byte copying.
    #[inline]
    pub fn short_string_utf16_len(&self) -> u32 {
        let mut bytes = [0; SHORT_STRING_MAX_LEN];
        let len = self.short_string_to_buf(&mut bytes);
        crate::string::compute_utf16_len_wtf8(&bytes[..len])
    }

    /// Get string pointer (panics if not a string)
    #[inline]
    pub fn as_string_ptr(&self) -> *const crate::string::StringHeader {
        debug_assert!(self.is_string(), "Value is not a string");
        // The heap form first: after `is_string` the compiler knows that answer.
        if !string_word::is_heap_string_bits(self.bits) {
            return string_word::header_of_other(self.bits);
        }
        (self.bits & POINTER_MASK) as *const crate::string::StringHeader
    }

    /// Create a BigInt pointer value (uses BIGINT_TAG for type discrimination)
    #[inline]
    pub fn bigint_ptr(ptr: *mut crate::bigint::BigIntHeader) -> Self {
        debug_assert!(
            (ptr as u64) <= POINTER_MASK,
            "Pointer too large for NaN-boxing"
        );
        Self {
            bits: BIGINT_TAG | (ptr as u64 & POINTER_MASK),
        }
    }

    /// Get BigInt pointer (panics if not a BigInt)
    #[inline]
    pub fn as_bigint_ptr(&self) -> *const crate::bigint::BigIntHeader {
        debug_assert!(self.is_bigint(), "Value is not a BigInt");
        (self.bits & POINTER_MASK) as *const crate::bigint::BigIntHeader
    }

    /// Create an object pointer value
    #[inline]
    pub fn object_ptr(ptr: *mut u8) -> Self {
        Self::pointer(ptr)
    }

    /// Create an array pointer value
    #[inline]
    pub fn array_ptr(ptr: *mut crate::array::ArrayHeader) -> Self {
        Self::pointer(ptr as *const u8)
    }
}

impl std::fmt::Debug for JSValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.is_undefined() {
            write!(f, "undefined")
        } else if self.is_null() {
            write!(f, "null")
        } else if self.is_bool() {
            write!(f, "{}", self.as_bool())
        } else if self.is_number() {
            write!(f, "{}", self.as_number())
        } else if self.is_pointer() {
            write!(f, "<ptr {:p}>", self.as_pointer::<u8>())
        } else if self.is_handle() {
            write!(f, "<handle {}>", self.as_handle())
        } else {
            write!(f, "<unknown 0x{:016x}>", self.bits)
        }
    }
}

impl Default for JSValue {
    fn default() -> Self {
        Self::undefined()
    }
}

#[cfg(test)]
mod number_tag_interval_tests {
    use super::*;

    #[test]
    fn every_tag_and_payload_boundary_keeps_its_numeric_classification() {
        // The reference uses the tag model directly, independently of the
        // implementation's full-word interval. Include both signs, every
        // tag and payload boundaries, so tagged values never become numbers.
        for tag in 0..=u16::MAX {
            for payload in [0, 1, 0x1234_5678_9abc, 0xffff_ffff_fffe, 0xffff_ffff_ffff] {
                let bits = (u64::from(tag) << 48) | payload;
                // Sign-closed: HANDLE_TAG (0xFFF9) mirrors the positive band;
                // the other negative mirrors are non-canonical NaNs that
                // numeric ingress never produces.
                let expected = !(0x7ff9..=0x7fff).contains(&(tag & 0x7fff));
                assert_eq!(
                    JSValue::from_bits(bits).is_number(),
                    expected,
                    "{bits:016x}"
                );
            }
        }
    }
}
