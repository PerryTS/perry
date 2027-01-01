//! V8 structured-clone wire-format codec for `child_process` advanced IPC (#2130).
//!
//! When `fork(modulePath, args, { serialization: 'advanced' })` is used, Node's
//! IPC channel switches from newline-delimited JSON to V8's `ValueSerializer`
//! format (the same bytes `v8.serialize` / `v8.deserialize` produce). Because a
//! Perry-forked child runs under the real `node` binary (see [`super::fork`]),
//! Perry's *parent* side must speak that exact format so the child's
//! `process.send` / `process.on('message')` interoperate.
//!
//! Wire shape (verified against Node v25 `v8.serialize`):
//!   * Header: `0xFF` then the format version as an unsigned LEB128 varint
//!     (version 15 today).
//!   * Each value is a one-byte tag optionally followed by tag-specific data.
//!   * Integers use zig-zag LEB128; doubles are little-endian `f64`.
//!   * **Buffers and TypedArrays are written as *host objects*** (tag `\`,
//!     `0x5C`) — `v8.DefaultSerializer` sets `treatArrayBufferViewsAsHostObjects`,
//!     so the payload is `varint(typeIndex) varint(byteLength) rawBytes` rather
//!     than the native `kArrayBufferView` framing. The type index matches Node's
//!     `arrayBufferViewTypes` table (Buffer = 10, see [`v8_index_for_kind`]).
//!
//! On the message-framing layer (handled in [`super::reactor`]) each serialized
//! payload is prefixed with a 4-byte big-endian length, matching Node's
//! `writeChannelMessage` / `parseChannelMessages`.
//!
//! GC is suppressed for the whole encode/decode (as `JSON.parse` does): the
//! walk holds raw `ObjectHeader*` / `ArrayHeader*` across allocations, so a
//! moving collection mid-codec would invalidate them. IPC messages are small
//! and bounded, so a brief suppression window is safe.
//!
//! Coverage: undefined, null, booleans, int32/double numbers, strings
//! (one-byte / two-byte), dense + sparse arrays, plain objects, `Date`, BigInt,
//! `Buffer`, and all TypedArray kinds. A function, a symbol and any other value
//! that no clone can hold is refused, as in Node. The read side honors
//! `kObjectReference`, so cyclic / shared graphs sent by a node child round-trip.

use super::*;

const V8_LATEST_VERSION: u32 = 15;

// Serialization tags (subset of v8 `SerializationTag` we emit/handle).
const TAG_VERSION: u8 = 0xFF;
const TAG_PADDING: u8 = b'\0';
const TAG_UNDEFINED: u8 = b'_';
const TAG_THE_NULL: u8 = b'0';
const TAG_TRUE: u8 = b'T';
const TAG_FALSE: u8 = b'F';
const TAG_INT32: u8 = b'I';
const TAG_UINT32: u8 = b'U';
const TAG_DOUBLE: u8 = b'N';
const TAG_BIGINT: u8 = b'Z';
const TAG_UTF8_STRING: u8 = b'S';
const TAG_ONE_BYTE_STRING: u8 = b'"';
const TAG_TWO_BYTE_STRING: u8 = b'c';
const TAG_OBJECT_REFERENCE: u8 = b'^';
const TAG_BEGIN_JS_OBJECT: u8 = b'o';
const TAG_END_JS_OBJECT: u8 = b'{';
const TAG_BEGIN_SPARSE_ARRAY: u8 = b'a';
const TAG_END_SPARSE_ARRAY: u8 = b'@';
const TAG_BEGIN_DENSE_ARRAY: u8 = b'A';
const TAG_END_DENSE_ARRAY: u8 = b'$';
const TAG_DATE: u8 = b'D';
const TAG_REGEXP: u8 = b'R';
const TAG_BEGIN_JS_MAP: u8 = b';';
const TAG_END_JS_MAP: u8 = b':';
const TAG_BEGIN_JS_SET: u8 = b'\'';
const TAG_END_JS_SET: u8 = b',';
const TAG_ERROR: u8 = b'r';
const TAG_ERROR_MESSAGE: u8 = b'm';
const TAG_ERROR_CAUSE: u8 = b'c';
const TAG_ERROR_STACK: u8 = b's';
const TAG_ERROR_END: u8 = b'.';
const TAG_ARRAY_BUFFER: u8 = b'B';
const TAG_ARRAY_BUFFER_TRANSFER: u8 = b't';
const TAG_HOST_OBJECT: u8 = b'\\';

const NODE_BUFFER_VIEW_INDEX: u64 = 10;

/// Node's child_process host-object discriminator for a plain `ArrayBufferView`
/// (vs. a transferred OS handle). Always `0` for Buffers / TypedArrays.
const HOST_VIEW_DISCRIMINATOR: u64 = 0;

/// RAII guard mirroring `JSON.parse`'s GC-suppression window: raw heap pointers
/// held across the codec must not be relocated by a moving collection.
struct GcSuppressGuard;

// A ChildProcess whose IPC channel uses `serialization: "advanced"` hands its
// 'message' listeners the values `read_value` makes, Dates among them
// (`js_date_new_from_timestamp` below). spawn / exec / execFile / fork birth
// it; the whole-program facts drop it for a call whose options are proven
// not to request advanced serialization (R-TOP-HOLDS, family_reach.rs).
crate::realm_decl! { "%ChildProcessAdvancedIpc%", kind = birth_site, births = [Date]; }

impl GcSuppressGuard {
    fn new() -> Self {
        crate::gc::gc_suppress();
        GcSuppressGuard
    }
}
impl Drop for GcSuppressGuard {
    fn drop(&mut self) {
        crate::gc::gc_unsuppress();
        crate::gc::gc_bump_malloc_trigger();
    }
}

/// Node `arrayBufferViewTypes` index for a Perry typed-array `KIND_*`. The
/// ordering is Node's, NOT Perry's: Buffer is inserted at index 10, pushing the
/// BigInt views to 11/12. Verified empirically against `v8.serialize`.
fn v8_index_for_kind(kind: u8) -> u64 {
    use crate::typedarray_hook_slots::*;
    match kind {
        KIND_INT8 => 0,
        KIND_UINT8 => 1,
        KIND_UINT8_CLAMPED => 2,
        KIND_INT16 => 3,
        KIND_UINT16 => 4,
        KIND_INT32 => 5,
        KIND_UINT32 => 6,
        KIND_FLOAT32 => 7,
        KIND_FLOAT64 => 8,
        // 9 = DataView, 10 = Buffer (handled separately)
        KIND_BIGINT64 => 11,
        KIND_BIGUINT64 => 12,
        _ => 1,
    }
}

/// Inverse of [`v8_index_for_kind`]; `None` for Buffer (10), DataView (9), or an
/// unknown index — the caller builds those specially.
fn kind_for_v8_index(idx: u64) -> Option<u8> {
    use crate::typedarray_hook_slots::*;
    Some(match idx {
        0 => KIND_INT8,
        1 => KIND_UINT8,
        2 => KIND_UINT8_CLAMPED,
        3 => KIND_INT16,
        4 => KIND_UINT16,
        5 => KIND_INT32,
        6 => KIND_UINT32,
        7 => KIND_FLOAT32,
        8 => KIND_FLOAT64,
        11 => KIND_BIGINT64,
        12 => KIND_BIGUINT64,
        _ => return None,
    })
}

// ============================================================
// Serializer
// ============================================================

struct Serializer {
    out: Vec<u8>,
    depth: u32,
    /// Written objects by address, held weakly: see [`Serializer::rekey_refs`].
    refs: std::collections::HashMap<usize, u64>,
    /// The next reference id. Not `refs.len()`: a dead object leaves `refs`,
    /// but its id stays taken on the wire.
    next_ref: u64,
    /// [`crate::array::array_growth_epoch`] when `refs` last held live heads.
    array_epoch: u64,
    /// `transferArrayBuffer(id, buffer)` registrations: the NaN-boxed buffer
    /// (a GC root, see [`scan_v8_serde_roots`]) and its transfer id.
    transfers: Vec<(u64, u32)>,
    /// Whether a `KeyObject` or `CryptoKey` is refused. Otherwise it is written
    /// as an object without properties, which is what a child process gets.
    refuse_keys: bool,
    /// Why the value cannot be written. Nothing is written after it, and the
    /// caller throws it once the codec's state is settled: a throw runs no
    /// destructor.
    refusal: Option<Refusal>,
    /// How many getters ran. A walk that sees it change reads the rest by name.
    getter_runs: u64,
    /// The keys still to write of each object being written, with their
    /// positions: a getter can rewrite an object's own list.
    keys: Vec<(f64, u32)>,
}

#[derive(Clone, Copy)]
enum Refusal {
    Key(f64),
    NotCloneable(f64),
    /// What a getter threw.
    Thrown(crate::exception::Caught),
}

impl Refusal {
    /// The refusal in a root of `scope`, for the end of the GC guard can collect.
    fn rooted(self, scope: &crate::gc::RuntimeHandleScope) -> impl FnOnce() {
        let rooted = match self {
            Self::Key(value) | Self::NotCloneable(value) => Ok(scope.root_nanbox_f64(value)),
            Self::Thrown(caught) => Err(caught.root(scope)),
        };
        move || match rooted {
            Err(caught) => crate::exception::rethrow_caught(caught.caught()),
            Ok(value) if matches!(self, Self::Key(_)) => refuse_host_object(value.get_nanbox_f64()),
            Ok(value) => refuse_clone(value.get_nanbox_f64()),
        }
    }
}

const MAX_DEPTH: u32 = 512;

impl Serializer {
    fn new() -> Self {
        Serializer {
            out: Vec::with_capacity(64),
            depth: 0,
            refs: std::collections::HashMap::new(),
            next_ref: 0,
            array_epoch: crate::array::array_growth_epoch(),
            transfers: Vec::new(),
            refuse_keys: true,
            refusal: None,
            getter_runs: 0,
            keys: Vec::new(),
        }
    }

    /// Whether nothing deeper is written. Getters can make objects without end,
    /// so then it is refused, and otherwise cut.
    fn at_depth_limit(&mut self) -> bool {
        if self.depth < MAX_DEPTH {
            return false;
        }
        if self.getter_runs == 0 {
            self.out.push(TAG_UNDEFINED);
            return true;
        }
        let overflow = || -> () {
            let message = crate::string::js_string_from_str("Maximum call stack size exceeded");
            crate::exception::throw_core(crate::error::CoreError::range_error(message))
        };
        let thrown = crate::exception::catch_thrown(overflow).err();
        self.refusal = thrown.map(Refusal::Thrown);
        true
    }

    fn write_header(&mut self) {
        self.out.push(TAG_VERSION);
        self.write_varint(V8_LATEST_VERSION as u64);
    }

    fn write_varint(&mut self, mut value: u64) {
        loop {
            let mut byte = (value & 0x7F) as u8;
            value >>= 7;
            if value != 0 {
                byte |= 0x80;
            }
            self.out.push(byte);
            if value == 0 {
                break;
            }
        }
    }

    fn write_zigzag(&mut self, value: i64) {
        let zz = ((value << 1) ^ (value >> 63)) as u64;
        self.write_varint(zz);
    }

    fn write_double(&mut self, value: f64) {
        self.out.extend_from_slice(&value.to_bits().to_le_bytes());
    }

    fn write_reference_or_register(&mut self, raw: usize) -> bool {
        if let Some(&id) = self.refs.get(&raw) {
            self.out.push(TAG_OBJECT_REFERENCE);
            self.write_varint(id);
            true
        } else {
            self.refs.insert(raw, self.next_ref);
            self.next_ref += 1;
            false
        }
    }

    /// Re-key each object `new_addr` gives another address. A class serializer
    /// keeps `refs` across JS calls, where an array can grow and a collection
    /// can move or free any object.
    fn rekey_refs(&mut self, mut new_addr: impl FnMut(usize) -> usize) {
        let moved: Vec<(usize, usize)> = self
            .refs
            .keys()
            .map(|&old| (old, new_addr(old)))
            .filter(|(old, new)| old != new)
            .collect();
        // All out before any goes in: one object's new address can be
        // another's old one.
        let moved: Vec<(usize, u64)> = moved
            .into_iter()
            .filter_map(|(old, new)| Some((new, self.refs.remove(&old)?)))
            .collect();
        self.refs.extend(moved);
    }

    /// Key every array that grew since it was written by its live head.
    fn resolve_grown_refs(&mut self) {
        self.rekey_refs(|addr| {
            crate::value::resolve_value_forwarding(crate::value::POINTER_TAG | addr as u64)
        });
    }

    fn write_value(&mut self, value: f64) {
        if self.refusal.is_some() {
            return;
        }
        let bits = value.to_bits();
        let jsval = JSValue::from_bits(bits);

        if jsval.is_undefined() {
            self.out.push(TAG_UNDEFINED);
            return;
        }
        if jsval.is_null() {
            self.out.push(TAG_THE_NULL);
            return;
        }
        if jsval.is_bool() {
            self.out
                .push(if jsval.as_bool() { TAG_TRUE } else { TAG_FALSE });
            return;
        }
        if jsval.is_number() {
            self.write_number(value);
            return;
        }
        if jsval.is_any_string() {
            self.write_string(value);
            return;
        }
        if jsval.is_bigint() {
            self.write_bigint(value);
            return;
        }
        if jsval.is_handle() {
            self.write_registry_object();
            return;
        }
        if jsval.is_pointer() {
            let raw = (bits & crate::value::POINTER_MASK) as usize;
            if self.write_heap_value(value, raw) {
                return;
            }
        }
        self.refusal = Some(Refusal::NotCloneable(value));
    }

    /// A Headers, a Blob or another value of the native registry: an object
    /// without own properties.
    fn write_registry_object(&mut self) {
        self.next_ref += 1;
        self.out.extend([TAG_BEGIN_JS_OBJECT, TAG_END_JS_OBJECT]);
        self.write_varint(0);
    }

    /// `owner[key]`, which can run a getter. `None` once the value is refused:
    /// no more program code runs then.
    fn read_property(&mut self, owner: f64, key: f64) -> Option<f64> {
        if self.refusal.is_some() {
            return None;
        }
        self.getter_runs += 1;
        let read = || crate::value::js_dyn_index_get(owner, key);
        crate::exception::catch_thrown(read)
            .map_err(|caught| self.refusal = Some(Refusal::Thrown(caught)))
            .ok()
    }

    /// Writes the enumerable named properties of an array, and gives their
    /// number. `length` is that of the elements already written.
    fn write_named_properties(
        &mut self,
        arr: *const crate::array::ArrayHeader,
        length: u32,
    ) -> u64 {
        let arr = live_array(arr);
        let names = unsafe {
            if !crate::array::array_has_named_properties_resolved(arr) {
                return 0;
            }
            crate::array::array_named_property_enumeration_names(arr, true, length)
        };
        let owner = crate::value::js_nanbox_pointer(arr as i64);
        let mut count = 0;
        for name in names {
            let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
            let key = crate::value::js_nanbox_string(key as i64);
            // A getter before this one can have deleted it.
            if crate::object::js_object_has_own(owner, key).to_bits() != TAG_TRUE_F64.to_bits() {
                continue;
            }
            let Some(value) = self.read_property(owner, key) else {
                break;
            };
            self.write_value(key);
            self.write_value(value);
            count += 1;
        }
        count
    }

    fn write_heap_value(&mut self, value: f64, raw: usize) -> bool {
        if crate::value::addr_class::is_handle_band(raw) {
            self.write_registry_object();
            return true;
        }
        // A slot written before an array grew (`a.push(a)`) still names the old
        // head. Identity (`refs`) and the length read need the live one.
        let raw = crate::value::resolve_value_forwarding(value.to_bits());
        let value = crate::value::js_nanbox_pointer(raw as i64);
        if crate::value::addr_class::is_proxy_cell(raw) {
            return false;
        }
        if crate::buffer::is_registered_buffer(raw) {
            if self.write_reference_or_register(raw) {
                return true;
            }
            if crate::buffer::is_array_buffer(raw) {
                // A transferred buffer is written as its transfer id; the
                // receiving side supplies the buffer (V8 kArrayBufferTransfer).
                let transfer = self
                    .transfers
                    .iter()
                    .find(|(bits, _)| (bits & crate::value::POINTER_MASK) as usize == raw);
                if let Some(&(_, id)) = transfer {
                    self.out.push(TAG_ARRAY_BUFFER_TRANSFER);
                    self.write_varint(id as u64);
                } else {
                    self.write_array_buffer(raw as *const crate::buffer::BufferHeader);
                }
            } else {
                self.write_host_buffer(value);
            }
            return true;
        }
        if let Some(kind) = crate::typedarray_hook_slots::lookup_typed_array_kind(raw) {
            if self.write_reference_or_register(raw) {
                return true;
            }
            self.write_host_typed_array(value, kind);
            return true;
        }
        if crate::map::is_registered_map(raw) {
            if self.at_depth_limit() {
                return true;
            }
            if self.write_reference_or_register(raw) {
                return true;
            }
            self.write_map(raw as *const crate::map::MapHeader);
            return true;
        }
        if crate::set::is_registered_set(raw) {
            if self.at_depth_limit() {
                return true;
            }
            if self.write_reference_or_register(raw) {
                return true;
            }
            self.write_set(raw as *const crate::set::SetHeader);
            return true;
        }
        if crate::array::js_array_is_array(value).to_bits() == TAG_TRUE_F64.to_bits() {
            if self.at_depth_limit() {
                return true;
            }
            if self.write_reference_or_register(raw) {
                return true;
            }
            // A plain Array is written from itself: `js_array_from_value` is
            // `Array.from`, whose copy turns every hole into `undefined` and
            // reads a sparse Array's gap index by index. Anything else that
            // IsArray (a lazy array) is still read through that copy.
            let plain = crate::value::addr_class::pointer_value_header(value.to_bits())
                .is_some_and(|header| crate::gc_type_is_array!(header.obj_type));
            let array = if plain {
                raw as *mut crate::array::ArrayHeader
            } else {
                crate::array::js_array_from_value(value)
            };
            self.write_dense_array(array);
            return true;
        }
        if crate::regex::regexp_data_of(crate::value::js_nanbox_pointer(
            (raw as *const crate::regex::RegExpHeader) as i64,
        ))
        .is_some()
        {
            if self.write_reference_or_register(raw) {
                return true;
            }
            self.write_regexp(raw as *const crate::regex::RegExpHeader);
            return true;
        }
        // `write_error` reads `ErrorHeader` fields: an error cell only.
        if unsafe { crate::error::ptr_is_native_error(raw) } {
            if self.at_depth_limit() {
                return true;
            }
            if self.write_reference_or_register(raw) {
                return true;
            }
            self.write_error(raw as *mut crate::error::ErrorHeader);
            return true;
        }
        if crate::date::is_date_value(value) {
            if self.write_reference_or_register(raw) {
                return true;
            }
            self.out.push(TAG_DATE);
            self.write_double(crate::date_hook_slots::js_date_get_time(value));
            return true;
        }
        if let Some(header) = unsafe { crate::value::addr_class::try_read_gc_header(raw) } {
            if matches!(
                header.obj_type,
                crate::gc_array_type_pat!() | crate::gc::GC_TYPE_LAZY_ARRAY
            ) {
                if self.at_depth_limit() {
                    return true;
                }
                if self.write_reference_or_register(raw) {
                    return true;
                }
                self.write_dense_array(raw as *mut crate::array::ArrayHeader);
                return true;
            }
            if opaque_name(value).is_some() {
                return false;
            }
            if crate::gc_type_is_object!(header.obj_type) {
                if self.at_depth_limit() {
                    return true;
                }
                if self.write_reference_or_register(raw) {
                    return true;
                }
                if self.refuse_keys && crate::validators::is_key(value) {
                    self.refusal = Some(Refusal::Key(value));
                    return true;
                }
                self.write_object(raw as *const ObjectHeader);
                return true;
            }
        }
        false
    }

    fn write_number(&mut self, value: f64) {
        // Emit a compact int32 when the double is an exact, non-negative-zero
        // integer in i32 range — matching V8's Smi fast path.
        if value.fract() == 0.0
            && value >= i32::MIN as f64
            && value <= i32::MAX as f64
            && value.to_bits() != 0x8000_0000_0000_0000
        {
            self.out.push(TAG_INT32);
            self.write_zigzag(value as i64);
        } else {
            self.out.push(TAG_DOUBLE);
            self.write_double(value);
        }
    }

    fn write_string(&mut self, value: f64) {
        let bytes = string_bytes(value);
        if bytes.iter().all(|&b| b < 0x80) {
            // Pure ASCII: a one-byte string is byte-identical in latin1.
            self.out.push(TAG_ONE_BYTE_STRING);
            self.write_varint(bytes.len() as u64);
            self.out.extend_from_slice(&bytes);
        } else {
            // Non-ASCII: re-encode UTF-8 → UTF-16LE so a node child reconstructs
            // the exact code units (one-byte strings are latin1-only).
            let s = String::from_utf8_lossy(&bytes);
            let mut utf16 = Vec::with_capacity(bytes.len());
            for u in s.encode_utf16() {
                utf16.extend_from_slice(&u.to_le_bytes());
            }
            self.out.push(TAG_TWO_BYTE_STRING);
            self.write_varint(utf16.len() as u64);
            self.out.extend_from_slice(&utf16);
        }
    }

    fn write_bigint(&mut self, value: f64) {
        let ptr = JSValue::from_bits(value.to_bits()).as_bigint_ptr();
        let negative = crate::bigint_hooks::js_bigint_is_negative(ptr) != 0;
        // Read the magnitude as big-endian bytes (negate first if needed), then
        // reverse to the little-endian order V8's bigint digits use.
        let mag_ptr = if negative {
            crate::bigint_hooks::js_bigint_neg(ptr) as *const crate::bigint::BigIntHeader
        } else {
            ptr
        };
        let nbytes = unsafe { (*mag_ptr).limb_count * 8 };
        let be_buf = crate::bigint_hooks::js_bigint_to_buffer(mag_ptr, nbytes as i32);
        let mut le: Vec<u8> = if be_buf.is_null() {
            Vec::new()
        } else {
            let mut v = crate::buffer::bytes::no_gc(|scope| {
                crate::buffer::bytes::bytes(crate::value::js_nanbox_pointer(be_buf as i64), scope)
                    .map(<[u8]>::to_vec)
                    .unwrap_or_default()
            });
            v.reverse();
            v
        };
        while le.last() == Some(&0) {
            le.pop();
        }
        // V8 stores bigint digits as 64-bit words.
        let word_bytes = le.len().div_ceil(8) * 8;
        le.resize(word_bytes, 0);
        let bitfield = ((word_bytes as u64) << 1) | (negative as u64);
        self.out.push(TAG_BIGINT);
        self.write_varint(bitfield);
        self.out.extend_from_slice(&le);
    }

    /// Write a Node `ArrayBufferView` host object. Node's child_process
    /// serializer (`ChildProcessSerializer._writeHostObject`) prefixes the view
    /// with a `0` discriminator (distinguishing it from a transferred OS
    /// handle), then `varint(typeIndex) varint(byteLength) rawBytes`. Verified
    /// against `internal/child_process/serialization.js`'s on-wire output.
    fn write_host_view(&mut self, type_index: u64, bytes: &[u8]) {
        self.out.push(TAG_HOST_OBJECT);
        self.write_varint(HOST_VIEW_DISCRIMINATOR);
        self.write_varint(type_index);
        self.write_varint(bytes.len() as u64);
        self.out.extend_from_slice(bytes);
    }

    fn write_host_buffer(&mut self, value: f64) {
        crate::buffer::bytes::no_gc(|scope| {
            let bytes = crate::buffer::bytes::bytes(value, scope).unwrap_or(&[]);
            self.write_host_view(NODE_BUFFER_VIEW_INDEX, bytes);
        });
    }

    fn write_array_buffer(&mut self, buffer: *const crate::buffer::BufferHeader) {
        crate::buffer::bytes::no_gc(|scope| {
            let bytes =
                crate::buffer::bytes::bytes(crate::value::js_nanbox_pointer(buffer as i64), scope)
                    .unwrap_or(&[]);
            self.out.push(TAG_ARRAY_BUFFER);
            self.write_varint(bytes.len() as u64);
            self.out.extend_from_slice(bytes);
        });
    }

    fn write_host_typed_array(&mut self, value: f64, kind: u8) {
        crate::buffer::bytes::no_gc(|scope| {
            let bytes = crate::buffer::bytes::bytes(value, scope).unwrap_or(&[]);
            self.write_host_view(v8_index_for_kind(kind), bytes);
        });
    }

    fn write_dense_array(&mut self, arr: *mut crate::array::ArrayHeader) {
        if self.at_depth_limit() {
            return;
        }
        // A hole (`[1, , 3]`) or a sparse Array (`a[3000000] = 1`) is a sparse
        // record, as V8 writes it: the dense form would turn every hole into
        // an `undefined` element (`0 in clone` true) and spell out millions
        // of them.
        if let Some(holey) = unsafe { holey_plain_array(arr) } {
            self.write_sparse_array(holey);
            return;
        }
        self.depth += 1;
        let len = unsafe { (*arr).length } as usize;
        self.out.push(TAG_BEGIN_DENSE_ARRAY);
        self.write_varint(len as u64);
        for i in 0..len {
            let live = live_array(arr);
            let elem = if unsafe { crate::array::array_has_element_accessors_resolved(live) } {
                self.read_property(crate::value::js_nanbox_pointer(live as i64), i as f64)
            } else {
                Some(crate::array::js_array_get_f64(live, i as u32))
            };
            let Some(elem) = elem else {
                break;
            };
            self.write_value(elem);
        }
        let named = self.write_named_properties(arr, len as u32);
        self.out.push(TAG_END_DENSE_ARRAY);
        self.write_varint(named);
        self.write_varint(len as u64);
        self.depth -= 1;
    }

    /// V8's sparse array record: the length, each own element as an
    /// (index, value) pair in index order, then the pair count and the length
    /// again. The elements are read with no slot past the store
    /// (`array_for_each_own_slot_at`).
    fn write_sparse_array(&mut self, arr: *const crate::array::ArrayHeader) {
        self.depth += 1;
        let len = unsafe { (*arr).length };
        self.out.push(TAG_BEGIN_SPARSE_ARRAY);
        self.write_varint(u64::from(len));
        let mut count = 0u64;
        unsafe {
            let current = || live_array(arr);
            crate::array::array_for_each_own_slot_at(current, |index, value| {
                let live = current();
                let value = if crate::array::array_has_element_accessors_resolved(live) {
                    let owner = crate::value::js_nanbox_pointer(live as i64);
                    self.read_property(owner, f64::from(index))
                } else {
                    Some(value)
                };
                let Some(value) = value else {
                    return false;
                };
                self.write_value(f64::from(index));
                self.write_value(value);
                count += 1;
                self.refusal.is_none()
            });
        }
        count += self.write_named_properties(arr, len);
        self.out.push(TAG_END_SPARSE_ARRAY);
        self.write_varint(count);
        self.write_varint(u64::from(len));
        self.depth -= 1;
    }

    fn write_map(&mut self, map: *const crate::map::MapHeader) {
        self.depth += 1;
        self.out.push(TAG_BEGIN_JS_MAP);
        let size = unsafe { (*map).size };
        // All read first, as in V8: a getter of one can change the map.
        let entries: Vec<[f64; 2]> = (0..size)
            .map(|i| {
                [
                    crate::map::js_map_entry_key_at(map, i),
                    crate::map::js_map_entry_value_at(map, i),
                ]
            })
            .collect();
        for value in entries.into_iter().flatten() {
            self.write_value(value);
        }
        self.out.push(TAG_END_JS_MAP);
        self.write_varint((size as u64) * 2);
        self.depth -= 1;
    }

    fn write_set(&mut self, set: *const crate::set::SetHeader) {
        self.depth += 1;
        self.out.push(TAG_BEGIN_JS_SET);
        let size = unsafe { (*set).size };
        // As in `write_map`.
        let values: Vec<f64> = (0..size)
            .map(|i| crate::set::js_set_value_at(set, i))
            .collect();
        for value in values {
            self.write_value(value);
        }
        self.out.push(TAG_END_JS_SET);
        self.write_varint(size as u64);
        self.depth -= 1;
    }

    fn write_regexp(&mut self, re: *const crate::regex::RegExpHeader) {
        self.out.push(TAG_REGEXP);
        let source = crate::regex::js_regexp_get_source(re);
        self.write_string(crate::value::js_nanbox_string(source as i64));
        let flags = crate::regex::original_flags(re);
        let flags = string_bytes(crate::value::js_nanbox_string(flags as i64));
        let mut bits = 0u64;
        for flag in flags {
            bits |= match flag {
                b'g' => 1,
                b'i' => 2,
                b'm' => 4,
                b'y' => 8,
                b'u' => 16,
                b's' => 32,
                b'd' => 128,
                b'v' => 256,
                _ => 0,
            };
        }
        self.write_varint(bits);
    }

    fn write_error(&mut self, error: *mut crate::error::ErrorHeader) {
        self.depth += 1;
        self.out.push(TAG_ERROR);
        let kind = unsafe { (*error).error_kind };
        let type_tag = match kind {
            crate::error::ERROR_KIND_TYPE_ERROR => Some(b'T'),
            crate::error::ERROR_KIND_RANGE_ERROR => Some(b'R'),
            crate::error::ERROR_KIND_REFERENCE_ERROR => Some(b'F'),
            crate::error::ERROR_KIND_SYNTAX_ERROR => Some(b'S'),
            crate::error::ERROR_KIND_EVAL_ERROR => Some(b'E'),
            crate::error::ERROR_KIND_URI_ERROR => Some(b'U'),
            _ => None,
        };
        if let Some(tag) = type_tag {
            self.out.push(tag);
        }
        if unsafe { (*error).flags & 1 != 0 } {
            self.out.push(TAG_ERROR_MESSAGE);
            let message = crate::error::js_error_get_message(error);
            self.write_string(crate::value::js_nanbox_string(message as i64));
        }
        if unsafe { crate::error::js_error_has_own_property(error, "cause") } {
            self.out.push(TAG_ERROR_CAUSE);
            self.write_value(crate::error::js_error_get_cause(error));
        }
        self.out.push(TAG_ERROR_STACK);
        let stack = crate::error::js_error_get_stack(error);
        self.write_string(crate::value::js_nanbox_string(stack as i64));
        self.out.push(TAG_ERROR_END);
        self.depth -= 1;
    }

    fn write_object(&mut self, obj: *const ObjectHeader) {
        if self.at_depth_limit() {
            return;
        }
        self.depth += 1;
        self.out.push(TAG_BEGIN_JS_OBJECT);
        let count = unsafe { self.write_object_fields(obj) };
        self.out.push(TAG_END_JS_OBJECT);
        self.write_varint(count);
        self.depth -= 1;
    }

    /// Walk an object's own enumerable fields, mirroring the JSON stringifier:
    /// names live in `keys_array`, values are positional (the key's storage
    /// slot, or its ordered overflow entry).
    unsafe fn write_object_fields(&mut self, obj: *const ObjectHeader) -> u64 {
        let getter_runs = self.getter_runs;
        let keys_arr_view = crate::object::object_keys(obj);
        let keys_arr = keys_arr_view.arr();
        let first_key = self.keys.len();
        let keys_len = if keys_arr.is_null() {
            0
        } else {
            keys_arr_view.count()
        };
        for f in 0..keys_len {
            let key = crate::array::js_array_get_f64(keys_arr, f);
            // A tombstoned key slot (#9029, flag-gated deletes) reads back as
            // undefined through `js_array_get_f64`'s hole canonicalization
            // (#323), and a symbol key is no part of a clone.
            if !JSValue::from_bits(key.to_bits()).is_any_string() {
                continue;
            }
            // An optional key whose slot holds the hole is absent, also when a
            // getter fills it during the walk.
            let entry = crate::object::key_attrs::keys_entry(keys_arr, f);
            if !crate::object::key_attrs::entry_is_private(entry)
                && entry & crate::object::key_attrs::ENTRY_NON_ENUMERABLE == 0
                && !crate::object::key_view::position_is_hole(obj, keys_arr_view, f)
            {
                self.keys.push((key, f));
            }
        }
        // A plain object's index keys live in its elements store and come
        // first; V8 writes them as numbers.
        let mut count = 0u64;
        let store = crate::array::plain_elements::store_of(obj);
        let bound = if store.is_null() { 0 } else { (*store).length };
        for index in 0..bound {
            // Read again for each: a getter can replace the store.
            let store = crate::array::plain_elements::store_of(obj);
            if store.is_null() {
                break;
            }
            if let Some(bits) = crate::array::plain_elements::get(store, index) {
                self.write_number(f64::from(index));
                self.write_value(f64::from_bits(bits));
                count += 1;
            }
        }
        let owner = crate::value::js_nanbox_pointer(obj as i64);
        for at in first_key..self.keys.len() {
            let (key, f) = self.keys[at];
            // A getter, also one of a value inside this object, can delete or
            // change the properties after it, so these are read by name.
            let val = if self.getter_runs != getter_runs {
                let own = crate::object::js_object_has_own(owner, key);
                if own.to_bits() != TAG_TRUE_F64.to_bits() {
                    continue;
                }
                self.read_property(owner, key)
            } else if crate::object::key_attrs::key_is_accessor_at(keys_arr, f) {
                self.read_property(owner, key)
            } else {
                // By key position: an ordered overflow's entry position is
                // not its key's slot.
                let value = crate::object::field_get_set::js_object_get_key_field(obj, f);
                Some(f64::from_bits(value.bits()))
            };
            let Some(val) = val else {
                break;
            };
            self.write_value(key);
            self.write_value(val);
            count += 1;
        }
        self.keys.truncate(first_key);
        count
    }
}

/// The live head of the array `arr`, which a getter can have grown.
fn live_array(arr: *const crate::array::ArrayHeader) -> *const crate::array::ArrayHeader {
    let live = crate::array::clean_arr_ptr(arr);
    if live.is_null() { arr } else { live }
}

/// V8's name of an object whose state no clone carries; `None` for another one.
fn opaque_name(value: f64) -> Option<&'static str> {
    use crate::object as types;
    use crate::weakref::WeakWrapperKind;
    // A test below reads `next`, which would run a Proxy's trap.
    if crate::proxy::js_proxy_is_proxy(value) != 0 {
        return None;
    }
    let is = |test: extern "C" fn(f64) -> f64| test(value).to_bits() == TAG_TRUE_F64.to_bits();
    let addr = (value.to_bits() & crate::value::POINTER_MASK) as usize;
    let is_object = crate::value::addr_class::pointer_value_header(value.to_bits())
        .is_some_and(|header| crate::gc_type_is_object!(header.obj_type));
    let weak = is_object.then(|| crate::weakref::weak_wrapper_kind(addr as *const ObjectHeader));
    if let Some(kind) = weak.flatten() {
        Some(match kind {
            WeakWrapperKind::WeakRef => "#<WeakRef>",
            WeakWrapperKind::FinalizationRegistry => "#<FinalizationRegistry>",
            WeakWrapperKind::WeakMap => "#<WeakMap>",
            WeakWrapperKind::WeakSet => "#<WeakSet>",
        })
    } else if is(types::js_util_types_is_promise) {
        Some("#<Promise>")
    } else if is(types::js_util_types_is_generator_object) {
        Some("[object Generator]")
    } else if is_object {
        // SAFETY: the header says that the cell is an object.
        match unsafe { (*(addr as *const ObjectHeader)).class_id } {
            crate::collection_iter_object::MAP_ITERATOR_CLASS_ID => Some("[object Map Iterator]"),
            crate::collection_iter_object::SET_ITERATOR_CLASS_ID => Some("[object Set Iterator]"),
            crate::array::ARRAY_ITERATOR_CLASS_ID | crate::buffer::BUFFER_ITERATOR_CLASS_ID => {
                Some("[object Array Iterator]")
            }
            crate::string::STRING_ITERATOR_CLASS_ID => Some("[object String Iterator]"),
            crate::regex::REGEXP_STRING_ITERATOR_CLASS_ID => {
                Some("[object RegExp String Iterator]")
            }
            crate::iterator_helpers::ITERATOR_HELPER_CLASS_ID => Some("[object Iterator Helper]"),
            _ => None,
        }
    } else {
        None
    }
}

/// Serialize a JS value to a V8 structured-clone payload (with header), for a
/// child process. Throws for a value that no clone can hold.
pub(crate) fn v8_serialize(value: f64) -> Vec<u8> {
    serialize(value, false)
}

/// [`v8_serialize`] for `node:v8`, which refuses a `KeyObject` or `CryptoKey`.
pub(crate) fn v8_serialize_or_throw(value: f64) -> Vec<u8> {
    serialize(value, true)
}

fn serialize(value: f64, refuse_keys: bool) -> Vec<u8> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let (out, refusal) = {
        let _gc = GcSuppressGuard::new();
        let mut ser = Serializer::new();
        ser.refuse_keys = refuse_keys;
        ser.write_header();
        ser.write_value(value);
        (ser.out, ser.refusal.map(|refusal| refusal.rooted(&scope)))
    };
    if let Some(throw) = refusal {
        drop(out);
        throw();
        unreachable!("a refusal throws");
    }
    out
}

/// V8's error for a value that no clone can hold.
fn refuse_clone(value: f64) -> ! {
    let description = if crate::proxy::js_proxy_is_revoked(value) != 0 {
        "null".to_string()
    } else if let Some(name) = opaque_name(value) {
        name.to_string()
    } else if crate::proxy::js_proxy_is_proxy(value) != 0
        && crate::array::js_array_is_array(value).to_bits() == TAG_TRUE_F64.to_bits()
    {
        "[object Array]".to_string()
    } else if unsafe { crate::symbol::js_is_symbol(value) } != 0 {
        let text = unsafe { crate::symbol::js_symbol_to_string(value) };
        let text = JSValue::string_ptr(text as *mut crate::string::StringHeader);
        String::from_utf8_lossy(&string_bytes(f64::from_bits(text.bits()))).into_owned()
    } else {
        let addr = (value.to_bits() & crate::value::POINTER_MASK) as usize;
        if JSValue::from_bits(value.to_bits()).is_pointer() && crate::closure::is_closure_ptr(addr)
        {
            crate::node_vm::function_source_for_closure(addr)
        } else {
            "#<Object>".to_string()
        }
    };
    let message = format!("{description} could not be cloned.");
    let message = crate::string::js_string_from_str(&message);
    crate::exception::throw_core(crate::error::CoreError::error(message))
}

fn refuse_host_object(value: f64) -> ! {
    let message = format!(
        "Unserializable host object: {}",
        crate::builtins::format_jsvalue(value, 0)
    );
    let message = crate::string::js_string_from_str(&message);
    crate::exception::throw_core(crate::error::CoreError::error(message))
}

// ============================================================
// Deserializer
// ============================================================

struct Deserializer<'a> {
    buf: &'a [u8],
    pos: usize,
    /// Objects in V8 id-assignment order, for `kObjectReference`.
    id_table: Vec<f64>,
    /// `(transfer id, NaN-boxed buffer)` pairs a `kArrayBufferTransfer` reads.
    transfers: &'a [(u32, u64)],
}

impl<'a> Deserializer<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Deserializer {
            buf,
            pos: 0,
            id_table: Vec::new(),
            transfers: &[],
        }
    }

    fn read_byte(&mut self) -> Option<u8> {
        let b = *self.buf.get(self.pos)?;
        self.pos += 1;
        Some(b)
    }

    fn peek_byte(&self) -> Option<u8> {
        self.buf.get(self.pos).copied()
    }

    fn read_varint(&mut self) -> Option<u64> {
        let mut result: u64 = 0;
        let mut shift = 0;
        loop {
            let byte = self.read_byte()?;
            result |= ((byte & 0x7F) as u64) << shift;
            if byte & 0x80 == 0 {
                break;
            }
            shift += 7;
            if shift >= 64 {
                return None;
            }
        }
        Some(result)
    }

    fn read_zigzag(&mut self) -> Option<i64> {
        let v = self.read_varint()?;
        Some(((v >> 1) as i64) ^ -((v & 1) as i64))
    }

    fn read_double(&mut self) -> Option<f64> {
        let b = self.read_raw(8)?;
        let mut arr = [0u8; 8];
        arr.copy_from_slice(b);
        // External bytes become a JS Number here: every NaN read from them is
        // just NaN, as in node, so no payload can spell a NaN-box tag.
        Some(crate::array::canonical_raw_f64(f64::from_bits(
            u64::from_le_bytes(arr),
        )))
    }

    fn read_raw(&mut self, len: usize) -> Option<&'a [u8]> {
        if self.pos.checked_add(len)? > self.buf.len() {
            return None;
        }
        let s = &self.buf[self.pos..self.pos + len];
        self.pos += len;
        Some(s)
    }

    /// Consume a version header if one is present (any version is accepted)
    /// and return its version.
    fn read_header(&mut self) -> Option<u64> {
        if self.peek_byte() == Some(TAG_VERSION) {
            self.pos += 1;
            return self.read_varint();
        }
        None
    }

    fn read_value(&mut self) -> Option<f64> {
        loop {
            let tag = self.read_byte()?;
            return Some(match tag {
                TAG_PADDING | TAG_VERSION => continue,
                TAG_UNDEFINED => cp_undefined(),
                TAG_THE_NULL => TAG_NULL_F64,
                TAG_TRUE => TAG_TRUE_F64,
                TAG_FALSE => TAG_FALSE_F64,
                TAG_INT32 => int_to_value(self.read_zigzag()?),
                TAG_UINT32 => int_to_value(self.read_varint()? as i64),
                TAG_DOUBLE => self.read_double()?,
                TAG_ONE_BYTE_STRING => self.read_one_byte_string()?,
                TAG_UTF8_STRING => self.read_utf8_string()?,
                TAG_TWO_BYTE_STRING => self.read_two_byte_string()?,
                TAG_DATE => {
                    let ms = self.read_double()?;
                    let d = crate::date_hook_slots::js_date_new_from_timestamp(ms);
                    self.id_table.push(d);
                    d
                }
                TAG_BIGINT => self.read_bigint()?,
                TAG_BEGIN_JS_OBJECT => self.read_object()?,
                TAG_BEGIN_DENSE_ARRAY => self.read_dense_array()?,
                TAG_BEGIN_SPARSE_ARRAY => self.read_sparse_array()?,
                TAG_BEGIN_JS_MAP => self.read_map()?,
                TAG_BEGIN_JS_SET => self.read_set()?,
                TAG_REGEXP => self.read_regexp()?,
                TAG_ERROR => self.read_error()?,
                TAG_ARRAY_BUFFER => self.read_array_buffer()?,
                TAG_ARRAY_BUFFER_TRANSFER => {
                    let id = u32::try_from(self.read_varint()?).ok()?;
                    let (_, bits) = self.transfers.iter().find(|(t, _)| *t == id)?;
                    let buffer = f64::from_bits(*bits);
                    self.id_table.push(buffer);
                    buffer
                }
                TAG_HOST_OBJECT => self.read_host_object()?,
                TAG_OBJECT_REFERENCE => {
                    let id = self.read_varint()? as usize;
                    self.id_table.get(id).copied().unwrap_or_else(cp_undefined)
                }
                _ => cp_undefined(),
            });
        }
    }

    fn read_one_byte_string(&mut self) -> Option<f64> {
        let len = self.read_varint()? as usize;
        let bytes = self.read_raw(len)?;
        // latin1 → UTF-8.
        let s: String = bytes.iter().map(|&b| b as char).collect();
        Some(cp_box_string(&s))
    }

    fn read_utf8_string(&mut self) -> Option<f64> {
        let len = self.read_varint()? as usize;
        let bytes = self.read_raw(len)?;
        Some(cp_box_string_bytes(bytes))
    }

    fn read_two_byte_string(&mut self) -> Option<f64> {
        let len = self.read_varint()? as usize;
        let bytes = self.read_raw(len)?;
        let units: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_le_bytes(c))
            .collect();
        let s = String::from_utf16_lossy(&units);
        Some(cp_box_string(&s))
    }

    fn read_bigint(&mut self) -> Option<f64> {
        let bitfield = self.read_varint()?;
        let negative = (bitfield & 1) != 0;
        let byte_len = (bitfield >> 1) as usize;
        let bytes = self.read_raw(byte_len)?;
        // Exact for magnitudes up to 64 bits; wider values keep the low 64.
        let mut mag: u64 = 0;
        for (i, &b) in bytes.iter().take(8).enumerate() {
            mag |= (b as u64) << (i * 8);
        }
        let ptr = if negative {
            crate::bigint_hooks::js_bigint_from_i64((mag as i64).wrapping_neg())
        } else {
            crate::bigint_hooks::js_bigint_from_u64(mag)
        };
        Some(crate::value::js_nanbox_bigint(ptr as i64))
    }

    fn read_object(&mut self) -> Option<f64> {
        let obj = crate::object::js_object_alloc(0, 0);
        let boxed = cp_box_ptr(obj as *const u8);
        self.id_table.push(boxed);
        loop {
            if self.peek_byte() == Some(TAG_END_JS_OBJECT) {
                self.pos += 1;
                self.read_varint()?; // property count
                break;
            }
            let key = self.read_value()?;
            let val = self.read_value()?;
            let key_bytes = string_bytes(key);
            js_object_set_field_by_name(
                obj,
                js_string_from_bytes(key_bytes.as_ptr(), key_bytes.len() as u32),
                val,
            );
        }
        Some(boxed)
    }

    fn read_dense_array(&mut self) -> Option<f64> {
        let len = self.read_varint()? as usize;
        let arr = crate::array::js_array_alloc(len as u32);
        let boxed = cp_box_ptr(arr as *const u8);
        self.id_table.push(boxed);
        for _ in 0..len {
            let elem = self.read_value()?;
            // Capacity was reserved up front; push does not relocate.
            crate::array::js_array_push_f64(arr, elem);
        }
        while self
            .peek_byte()
            .is_some_and(|tag| tag != TAG_END_DENSE_ARRAY)
        {
            self.read_named_property(boxed)?;
        }
        if self.peek_byte() == Some(TAG_END_DENSE_ARRAY) {
            self.pos += 1;
            self.read_varint()?; // extra property count
            self.read_varint()?; // length
        }
        Some(boxed)
    }

    fn read_sparse_array(&mut self) -> Option<f64> {
        let total = self.read_varint()?;
        // The record's length is a claim of the input, not a size to reserve:
        // the elements arrive as pairs and the length is set at the end.
        let arr = crate::array::js_array_alloc(total.min(1024) as u32);
        let boxed = cp_box_ptr(arr as *const u8);
        self.id_table.push(boxed);
        loop {
            if self.peek_byte() == Some(TAG_END_SPARSE_ARRAY) {
                self.pos += 1;
                self.read_varint()?; // property count
                let length = self.read_varint()?;
                if length <= u64::from(u32::MAX) {
                    // Trailing holes: the length is the record's, not the
                    // last element's index + 1.
                    // The head after the stores (a growth leaves a forwarding stub).
                    let live = crate::array::clean_arr_ptr_mut(arr);
                    crate::array::js_array_set_length(live, length as f64);
                }
                break;
            }
            self.read_named_property(boxed)?;
        }
        Some(boxed)
    }

    /// Reads a key and a value into an array. The store is the ordinary
    /// `arr[key] = val`: a far index goes to the sparse layout and the gap stays
    /// holes.
    fn read_named_property(&mut self, array: f64) -> Option<()> {
        let key = self.read_value()?;
        let val = self.read_value()?;
        let name = JSValue::from_bits(key.to_bits());
        if name.is_number() || name.is_any_string() {
            crate::value::js_dyn_index_set(array, key, val);
        }
        Some(())
    }

    fn read_map(&mut self) -> Option<f64> {
        let map = crate::map::js_map_alloc(4);
        let boxed = cp_box_ptr(map as *const u8);
        self.id_table.push(boxed);
        while self.peek_byte() != Some(TAG_END_JS_MAP) {
            let key = self.read_value()?;
            let value = self.read_value()?;
            crate::map::js_map_set(map, key, value);
        }
        self.pos += 1;
        self.read_varint()?;
        Some(boxed)
    }

    fn read_set(&mut self) -> Option<f64> {
        let set = crate::set::js_set_alloc(4);
        let boxed = cp_box_ptr(set as *const u8);
        self.id_table.push(boxed);
        while self.peek_byte() != Some(TAG_END_JS_SET) {
            crate::set::js_set_add(set, self.read_value()?);
        }
        self.pos += 1;
        self.read_varint()?;
        Some(boxed)
    }

    fn read_regexp(&mut self) -> Option<f64> {
        let source = self.read_value()?;
        let flags = self.read_varint()?;
        let mut flag_bytes = Vec::with_capacity(8);
        for (flag, bit) in [
            (b'g', 1),
            (b'i', 2),
            (b'm', 4),
            (b'y', 8),
            (b'u', 16),
            (b's', 32),
            (b'd', 128),
            (b'v', 256),
        ] {
            if flags & bit != 0 {
                flag_bytes.push(flag);
            }
        }
        let source = crate::value::js_get_string_pointer_unified(source) as *const StringHeader;
        let flags =
            crate::string::js_string_from_bytes(flag_bytes.as_ptr(), flag_bytes.len() as u32);
        #[cfg(feature = "regex-engine")]
        {
            let re = crate::regex::hooked::new(source, flags);
            let boxed = cp_box_ptr(re as *const u8);
            self.id_table.push(boxed);
            Some(boxed)
        }
        #[cfg(not(feature = "regex-engine"))]
        {
            let _ = (source, flags);
            crate::fs::validate::throw_type_error_with_code(
                "RegExp values are not supported by this build's advanced IPC serializer",
                "ERR_INVALID_ARG_VALUE",
            );
        }
    }

    fn read_error(&mut self) -> Option<f64> {
        let kind = match self.peek_byte() {
            Some(b'T') => {
                self.pos += 1;
                crate::error::ERROR_KIND_TYPE_ERROR
            }
            Some(b'R') => {
                self.pos += 1;
                crate::error::ERROR_KIND_RANGE_ERROR
            }
            Some(b'F') => {
                self.pos += 1;
                crate::error::ERROR_KIND_REFERENCE_ERROR
            }
            Some(b'S') => {
                self.pos += 1;
                crate::error::ERROR_KIND_SYNTAX_ERROR
            }
            Some(b'E') => {
                self.pos += 1;
                crate::error::ERROR_KIND_EVAL_ERROR
            }
            Some(b'U') => {
                self.pos += 1;
                crate::error::ERROR_KIND_URI_ERROR
            }
            _ => crate::error::ERROR_KIND_ERROR,
        };
        let scope = crate::gc::RuntimeHandleScope::new();
        let error = scope.root_raw_mut_ptr(crate::error::js_error_new_kind_from_value(
            kind,
            cp_undefined(),
        ));
        let id = self.id_table.len();
        self.id_table.push(cp_box_ptr(
            error.get_raw_mut_ptr::<crate::error::ErrorHeader>() as *const u8,
        ));
        let mut message = cp_undefined();
        let mut stack = cp_undefined();
        while self.peek_byte() != Some(TAG_ERROR_END) {
            match self.read_byte()? {
                TAG_ERROR_MESSAGE => message = self.read_value()?,
                TAG_ERROR_STACK => stack = self.read_value()?,
                TAG_ERROR_CAUSE => {
                    let cause = self.read_value()?;
                    unsafe {
                        crate::error::error_set_cause(
                            error.get_raw_mut_ptr::<crate::error::ErrorHeader>(),
                            cause,
                        )
                    };
                }
                _ => return None,
            }
        }
        self.pos += 1;
        let error = error.get_raw_mut_ptr::<crate::error::ErrorHeader>();
        if !JSValue::from_bits(message.to_bits()).is_undefined() {
            let message = crate::value::js_get_string_pointer_unified(message)
                as *mut crate::string::StringHeader;
            if !message.is_null() {
                unsafe {
                    (*error).message = message;
                    (*error).flags |= 1;
                }
            }
        }
        let stack =
            crate::value::js_get_string_pointer_unified(stack) as *mut crate::string::StringHeader;
        if !stack.is_null() {
            unsafe { (*error).stack = stack };
        }
        let boxed = cp_box_ptr(error as *const u8);
        self.id_table[id] = boxed;
        Some(boxed)
    }

    fn read_array_buffer(&mut self) -> Option<f64> {
        let len = self.read_varint()? as usize;
        let bytes = self.read_raw(len)?;
        let v = crate::buffer::bytes::from_slice(crate::buffer::bytes::Brand::ArrayBuffer, bytes);
        self.id_table.push(v);
        Some(v)
    }

    fn read_host_object(&mut self) -> Option<f64> {
        // Node child_process host objects lead with a discriminator: 0 = a plain
        // ArrayBufferView (Buffer / TypedArray), which is all Perry handles.
        let discriminator = self.read_varint()?;
        if discriminator != HOST_VIEW_DISCRIMINATOR {
            // A transferred OS handle (socket/server) — Perry can't reconstruct
            // it; the remaining frame layout is handle-specific, so bail.
            return Some(cp_undefined());
        }
        let idx = self.read_varint()?;
        let len = self.read_varint()? as usize;
        let bytes = self.read_raw(len)?;
        let v = if idx == NODE_BUFFER_VIEW_INDEX {
            cp_make_buffer(bytes)
        } else if let Some(kind) = kind_for_v8_index(idx) {
            make_typed_array(kind, bytes)
        } else {
            // DataView (9) / unknown — fall back to a Buffer of the raw bytes.
            cp_make_buffer(bytes)
        };
        self.id_table.push(v);
        Some(v)
    }
}

/// Deserialize a V8 structured-clone payload (header optional) to a JS value.
pub(crate) fn v8_deserialize(buf: &[u8]) -> f64 {
    let _gc = GcSuppressGuard::new();
    let mut de = Deserializer::new(buf);
    de.read_header();
    de.read_value().unwrap_or_else(cp_undefined)
}

// ============================================================
// Class API: `new v8.Serializer()` / `new v8.Deserializer(buf)` (#3680)
// ============================================================
//
// Node's `v8.Serializer` / `v8.Deserializer` (and the `Default*` subclasses)
// expose a stateful builder around the same structured-clone codec used by
// `v8.serialize` / `v8.deserialize`. A per-thread registry keeps the state of
// each live instance under an id that is never reused; the JS-visible value is
// a native-module namespace object that carries that id in field[1], and the
// state goes when that object dies ([`Instances`]). GC suppression is *not* held across
// calls (each method is a discrete JS call); instead each `write_value` /
// `read_value` wraps its own suppression window so raw heap pointers held
// during a single walk are never relocated.

use std::cell::RefCell;
use std::collections::BTreeMap;

thread_local! {
    static SERIALIZERS: RefCell<Instances<Serializer>> = const { RefCell::new(Instances::new()) };
    static DESERIALIZERS: RefCell<Instances<OwnedDeserializer>> =
        const { RefCell::new(Instances::new()) };
}

/// Instance states by id, each with the address of the JS object that names it
/// (`0` until [`v8_class_instance_own`]). The object is held weakly: the scanner
/// re-keys its address and the dead-owner prune drops its state.
struct Instances<T> {
    last_id: usize,
    live: BTreeMap<usize, (usize, T)>,
}

impl<T> Instances<T> {
    const fn new() -> Self {
        Instances {
            last_id: 0,
            live: BTreeMap::new(),
        }
    }

    /// Ids start at 1, so the `0` an unrelated receiver reads as names nothing.
    fn insert(&mut self, state: T) -> usize {
        self.last_id += 1;
        self.live.insert(self.last_id, (0, state));
        self.last_id
    }

    fn get(&self, id: usize) -> Option<&T> {
        self.live.get(&id).map(|(_, state)| state)
    }

    fn get_mut(&mut self, id: usize) -> Option<&mut T> {
        self.live.get_mut(&id).map(|(_, state)| state)
    }

    fn states(&mut self) -> impl Iterator<Item = &mut T> {
        self.live.values_mut().map(|(_, state)| state)
    }

    fn drop_dead(&mut self, is_dead: &dyn Fn(usize) -> bool) {
        self.live
            .retain(|_, (owner, _)| *owner == 0 || !is_dead(*owner));
    }
}

/// Tie the state `id` names to its JS object at `owner`.
pub(crate) fn v8_class_instance_own(serializer: bool, id: usize, owner: usize) {
    fn own<T>(instances: &RefCell<Instances<T>>, id: usize, owner: usize) {
        if let Some(entry) = instances.borrow_mut().live.get_mut(&id) {
            entry.0 = owner;
        }
    }
    if serializer {
        SERIALIZERS.with(|s| own(s, id, owner));
    } else {
        DESERIALIZERS.with(|d| own(d, id, owner));
    }
}

/// A `Deserializer` that owns its buffer (the codec's `Deserializer` borrows
/// `&[u8]`; the class API must keep the bytes alive across method calls).
struct OwnedDeserializer {
    buf: Vec<u8>,
    pos: usize,
    /// GC roots (see [`scan_v8_serde_roots`]): a later `readValue()` can refer
    /// back to a value the program already dropped.
    id_table: Vec<f64>,
    /// The version `readHeader()` read; `0` before it (Node's
    /// `getWireFormatVersion()`).
    version: u32,
    /// `transferArrayBuffer(id, buffer)` registrations: the transfer id and
    /// the NaN-boxed buffer (a GC root, see [`scan_v8_serde_roots`]).
    transfers: Vec<(u32, u64)>,
}

impl OwnedDeserializer {
    fn with<R>(&mut self, f: impl FnOnce(&mut Deserializer) -> R) -> R {
        let mut de = Deserializer {
            buf: &self.buf,
            pos: self.pos,
            id_table: std::mem::take(&mut self.id_table),
            transfers: &self.transfers,
        };
        let r = f(&mut de);
        let pos = de.pos;
        let id_table = std::mem::take(&mut de.id_table);
        self.pos = pos;
        self.id_table = id_table;
        // Nothing is left to refer back, so stop keeping the values alive.
        if self.pos >= self.buf.len() {
            self.id_table.clear();
        }
        r
    }
}

/// Keeps the transferred buffers and the values a deserializer can still refer
/// back to alive and current, and the serializers' weak `refs` keys current.
fn scan_v8_serde_roots(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    SERIALIZERS.with(|s| {
        let mut serializers = s.borrow_mut();
        for ser in serializers.states() {
            for (bits, _) in ser.transfers.iter_mut() {
                visitor.visit_nanbox_u64_slot(bits);
            }
        }
    });
    DESERIALIZERS.with(|d| {
        let mut deserializers = d.borrow_mut();
        for de in deserializers.states() {
            for (_, bits) in de.transfers.iter_mut() {
                visitor.visit_nanbox_u64_slot(bits);
            }
            for value in de.id_table.iter_mut() {
                visitor.visit_nanbox_f64_slot(value);
            }
        }
    });
}

/// Drop the state of dead instances, and forget the written objects that died,
/// before their addresses are reused.
///
/// The collector calls this in every program; an empty slot means no instance
/// was ever made.
pub(crate) fn prune_dead_v8_instances(is_dead: &dyn Fn(usize) -> bool) {
    if let Some(prune) = PRUNE_DEAD.peek() {
        prune(is_dead);
    }
}

type PruneDeadFn = fn(&dyn Fn(usize) -> bool);
static PRUNE_DEAD: crate::feature_hooks::Hook<PruneDeadFn> = crate::feature_hooks::Hook::empty();

fn prune_dead(is_dead: &dyn Fn(usize) -> bool) {
    DESERIALIZERS.with(|d| d.borrow_mut().drop_dead(is_dead));
    SERIALIZERS.with(|s| {
        let mut serializers = s.borrow_mut();
        serializers.drop_dead(is_dead);
        for ser in serializers.states().filter(|s| !s.refs.is_empty()) {
            // A growth stub is never dead itself: judge its live head.
            ser.resolve_grown_refs();
            ser.refs.retain(|&addr, _| !is_dead(addr));
        }
    });
}

/// Called before an instance is made: its roots and its prune.
fn register_gc_hooks() {
    PRUNE_DEAD.set(prune_dead);
    crate::gc::gc_register_mutable_root_scanner_named_once("v8_serde", scan_v8_serde_roots);
}

/// `serializer.transferArrayBuffer(id, buffer)`: later writes of `buffer`
/// emit `id` instead of its contents.
pub(crate) fn v8_class_serializer_transfer_array_buffer(id: usize, transfer_id: u32, buffer: f64) {
    SERIALIZERS.with(|s| {
        if let Some(ser) = s.borrow_mut().get_mut(id) {
            let bits = buffer.to_bits();
            match ser.transfers.iter_mut().find(|(b, _)| *b == bits) {
                Some(entry) => entry.1 = transfer_id,
                None => ser.transfers.push((bits, transfer_id)),
            }
        }
    });
}

/// `deserializer.transferArrayBuffer(id, buffer)`: a transfer of `id` reads
/// as `buffer` itself.
pub(crate) fn v8_class_deserializer_transfer_array_buffer(
    id: usize,
    transfer_id: u32,
    buffer: f64,
) {
    DESERIALIZERS.with(|d| {
        if let Some(de) = d.borrow_mut().get_mut(id) {
            match de.transfers.iter_mut().find(|(t, _)| *t == transfer_id) {
                Some(entry) => entry.1 = buffer.to_bits(),
                None => de.transfers.push((transfer_id, buffer.to_bits())),
            }
        }
    });
}

pub(crate) fn v8_class_deserializer_wire_format_version(id: usize) -> u32 {
    DESERIALIZERS.with(|d| d.borrow().get(id).map_or(0, |de| de.version))
}

/// Allocate a fresh `Serializer` and return its registry id.
pub(crate) fn v8_class_serializer_new() -> usize {
    register_gc_hooks();
    SERIALIZERS.with(|s| s.borrow_mut().insert(Serializer::new()))
}

pub(crate) fn v8_class_serializer_write_header(id: usize) {
    SERIALIZERS.with(|s| {
        if let Some(ser) = s.borrow_mut().get_mut(id) {
            ser.write_header();
        }
    });
}

pub(crate) fn v8_class_serializer_write_value(id: usize, value: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let gc = GcSuppressGuard::new();
    // Taken out while it writes: a getter can use this table of serializers.
    let taken = SERIALIZERS.with(|s| {
        let mut live = s.borrow_mut();
        live.get_mut(id)
            .map(|ser| std::mem::replace(ser, Serializer::new()))
    });
    let Some(mut ser) = taken else {
        return;
    };
    // shortcut: every array growth between two writes re-reads all of
    // `refs`; index arrays by `array_identity_token` if that shows up.
    let epoch = crate::array::array_growth_epoch();
    if ser.array_epoch != epoch {
        ser.resolve_grown_refs();
        ser.array_epoch = epoch;
    }
    ser.write_value(value);
    let refusal = ser.refusal.take().map(|refusal| refusal.rooted(&scope));
    SERIALIZERS.with(|s| {
        if let Some(live) = s.borrow_mut().get_mut(id) {
            *live = ser;
        }
    });
    drop(gc);
    if let Some(throw) = refusal {
        throw();
    }
}

pub(crate) fn v8_class_serializer_write_uint32(id: usize, value: u32) {
    SERIALIZERS.with(|s| {
        if let Some(ser) = s.borrow_mut().get_mut(id) {
            ser.write_varint(value as u64);
        }
    });
}

pub(crate) fn v8_class_serializer_write_uint64(id: usize, hi: u32, lo: u32) {
    SERIALIZERS.with(|s| {
        if let Some(ser) = s.borrow_mut().get_mut(id) {
            ser.write_varint(((hi as u64) << 32) | (lo as u64));
        }
    });
}

pub(crate) fn v8_class_serializer_write_double(id: usize, value: f64) {
    SERIALIZERS.with(|s| {
        if let Some(ser) = s.borrow_mut().get_mut(id) {
            ser.write_double(value);
        }
    });
}

pub(crate) fn v8_class_serializer_write_raw_bytes(id: usize, bytes: &[u8]) {
    SERIALIZERS.with(|s| {
        if let Some(ser) = s.borrow_mut().get_mut(id) {
            ser.out.extend_from_slice(bytes);
        }
    });
}

/// Take the accumulated bytes. As in Node, later writes start a fresh buffer
/// and still refer back to the objects written before.
pub(crate) fn v8_class_serializer_release(id: usize) -> Vec<u8> {
    SERIALIZERS.with(|s| {
        s.borrow_mut()
            .get_mut(id)
            .map(|ser| std::mem::take(&mut ser.out))
            .unwrap_or_default()
    })
}

/// Allocate a fresh `Deserializer` over a copy of `bytes`; returns its id.
pub(crate) fn v8_class_deserializer_new(bytes: Vec<u8>) -> usize {
    register_gc_hooks();
    DESERIALIZERS.with(|d| {
        d.borrow_mut().insert(OwnedDeserializer {
            buf: bytes,
            pos: 0,
            id_table: Vec::new(),
            version: 0,
            transfers: Vec::new(),
        })
    })
}

pub(crate) fn v8_class_deserializer_read_header(id: usize) {
    DESERIALIZERS.with(|d| {
        if let Some(de) = d.borrow_mut().get_mut(id)
            && let Some(version) = de.with(|inner| inner.read_header())
        {
            de.version = u32::try_from(version).unwrap_or(u32::MAX);
        }
    });
}

/// `None` when the stream is truncated or names a transfer id nobody
/// registered (Node throws `Unable to deserialize cloned data.`).
pub(crate) fn v8_class_deserializer_read_value(id: usize) -> Option<f64> {
    let _gc = GcSuppressGuard::new();
    DESERIALIZERS.with(|d| {
        d.borrow_mut()
            .get_mut(id)
            .map_or(Some(cp_undefined()), |de| {
                de.with(|inner| inner.read_value())
            })
    })
}

/// `None` when the bytes run out (Node throws `ReadUint32() failed`).
pub(crate) fn v8_class_deserializer_read_uint32(id: usize) -> Option<u32> {
    DESERIALIZERS.with(|d| {
        d.borrow_mut()
            .get_mut(id)
            .and_then(|de| de.with(|inner| inner.read_varint()))
            .map(|v| v as u32)
    })
}

/// Read a 64-bit value as Node does: `[hi, lo]` u32 pair.
pub(crate) fn v8_class_deserializer_read_uint64(id: usize) -> Option<(u32, u32)> {
    DESERIALIZERS.with(|d| {
        d.borrow_mut()
            .get_mut(id)
            .and_then(|de| de.with(|inner| inner.read_varint()))
            .map(|v| ((v >> 32) as u32, (v & 0xFFFF_FFFF) as u32))
    })
}

pub(crate) fn v8_class_deserializer_read_double(id: usize) -> Option<f64> {
    DESERIALIZERS.with(|d| {
        d.borrow_mut()
            .get_mut(id)
            .and_then(|de| de.with(|inner| inner.read_double()))
    })
}

/// Advance the same cursor as readRawBytes, returning its starting offset.
pub(crate) fn v8_class_deserializer_read_offset(id: usize, len: usize) -> Option<usize> {
    DESERIALIZERS.with(|d| {
        d.borrow_mut().get_mut(id)?.with(|inner| {
            let start = inner.pos;
            inner.read_raw(len)?;
            Some(start)
        })
    })
}

/// Read `len` raw bytes from the deserializer's cursor; `None` past the end.
pub(crate) fn v8_class_deserializer_read_raw_bytes(id: usize, len: usize) -> Option<Vec<u8>> {
    DESERIALIZERS.with(|d| {
        d.borrow_mut()
            .get_mut(id)
            .and_then(|de| de.with(|inner| inner.read_raw(len).map(<[u8]>::to_vec)))
    })
}

// ============================================================
// Helpers
// ============================================================

/// Materialize a JS string value's UTF-8 bytes (SSO-safe).
fn string_bytes(value: f64) -> Vec<u8> {
    let ptr = crate::value::js_get_string_pointer_unified(value) as *const StringHeader;
    if ptr.is_null() || (ptr as usize) < 0x1000 {
        return Vec::new();
    }
    unsafe {
        let len = (*ptr).byte_len as usize;
        let data = (ptr as *const u8).add(std::mem::size_of::<StringHeader>());
        std::slice::from_raw_parts(data, len).to_vec()
    }
}

/// Build a JS number from a deserialized integer. Returned as a plain `f64`
/// double (JS's canonical number representation) rather than an INT32-tagged
/// value — the int32/uint32 wire ranges are exact in `f64`, and downstream
/// consumers (`JSON.stringify`, console formatting) handle plain doubles
/// uniformly.
fn int_to_value(v: i64) -> f64 {
    v as f64
}

/// Build a NaN-boxed typed array of `kind` from raw little-endian bytes.
fn make_typed_array(kind: u8, bytes: &[u8]) -> f64 {
    let elem_size = crate::typedarray_hook_slots::elem_size_for_kind(kind);
    let length = bytes.len().checked_div(elem_size).unwrap_or(0);
    let ta = crate::typedarray_hook_slots::js_typed_array_new_empty(kind as i32, length as i32);
    if ta.is_null() {
        return cp_undefined();
    }
    crate::buffer::bytes::no_gc(|scope| unsafe {
        if let Ok(dst) =
            crate::buffer::bytes::bytes_mut(crate::value::js_nanbox_pointer(ta as i64), scope)
        {
            let n = dst.len().min(bytes.len());
            dst[..n].copy_from_slice(&bytes[..n]);
        }
    });
    cp_box_ptr(ta as *const u8)
}

#[cfg(test)]
#[path = "v8_serde_canonical_tests.rs"]
mod canonical_tests;

#[cfg(test)]
#[path = "v8_serde_class_tests.rs"]
mod class_tests;

#[cfg(test)]
#[path = "v8_serde_forwarding_tests.rs"]
mod forwarding_tests;

/// The plain Array `arr` resolves to when it has a hole or is sparse
/// (`length > capacity`): the arrays the serializer writes as a sparse record.
unsafe fn holey_plain_array(
    arr: *mut crate::array::ArrayHeader,
) -> Option<*const crate::array::ArrayHeader> {
    // Both callers hand an Array (`IsArray` or an Array GC header); the
    // resolver answers null for anything that is no plain Array head. (A
    // header probe here declined Arrays born outside the collected heap.)
    let arr = crate::array::clean_arr_ptr(arr);
    if arr.is_null() {
        return None;
    }
    let len = (*arr).length;
    if len > (*arr).capacity {
        return Some(arr);
    }
    let slots = crate::array::array_elements_ptr(arr) as *const u64;
    (0..len as usize)
        .any(|i| *slots.add(i) == crate::value::TAG_HOLE)
        .then_some(arr)
}
