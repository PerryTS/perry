use super::*;

#[derive(Clone, Copy)]
enum BufferSetSource {
    Buffer(*const BufferHeader),
    TypedArray(*const crate::typedarray_hook_slots::TypedArrayHeader),
    Array(*const ArrayHeader),
    Object(*const crate::object::ObjectHeader),
    /// A primitive string, one single-unit string per element.
    String,
    Empty,
}

#[inline]
fn js_value_to_number(value: f64) -> f64 {
    // ToNumber: an object's `valueOf` / `toString` / `Symbol.toPrimitive` runs.
    crate::builtins::js_number_coerce(value)
}

#[inline]
fn to_integer_or_zero(value: f64) -> i64 {
    let number = js_value_to_number(value);
    if number.is_nan() {
        0
    } else if number == f64::INFINITY {
        i64::MAX
    } else if number == f64::NEG_INFINITY {
        i64::MIN
    } else {
        number.trunc() as i64
    }
}

#[inline]
fn to_uint8(value: f64) -> u8 {
    // The shared element conversion: ToNumber (a BigInt or a Symbol throws),
    // then ToUint8.
    crate::typedarray_hook_slots::jsvalue_to_uint8(value)
}

#[inline]
fn pointer_addr_from_value(value: f64) -> Option<usize> {
    let bits = value.to_bits();
    let top16 = bits >> 48;
    if top16 == 0x7FFD {
        return Some((bits & crate::value::POINTER_MASK) as usize);
    }

    // A few runtime paths pass heap pointers as raw f64 bit patterns. Only
    // accept those when the allocator owns the word and its header says binary
    // data (#10694: the brand is the type byte); object/array fallback requires
    // the normal POINTER_TAG form.
    if top16 == 0 {
        let addr = bits as usize;
        if crate::buffer::header_is_owned(addr)
            && (crate::buffer::is_registered_buffer(addr)
                || crate::typedarray_hook_slots::lookup_typed_array_kind(addr).is_some())
        {
            return Some(addr);
        }
    }

    None
}

#[inline]
fn gc_type_at(addr: usize) -> Option<u8> {
    if addr < crate::gc::GC_HEADER_SIZE + 0x1000 {
        return None;
    }
    if !crate::object::is_valid_obj_ptr(addr as *const u8) {
        return None;
    }
    unsafe {
        let header =
            (addr as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
        Some((*header).obj_type)
    }
}

fn decode_buffer_set_source(value: f64) -> BufferSetSource {
    let js_value = crate::value::JSValue::from_bits(value.to_bits());
    if js_value.is_null() || js_value.is_undefined() {
        crate::node_submodules::diagnostics::throw_type_error_no_code(
            b"Cannot convert undefined or null to object",
        );
    }

    if js_value.is_any_string() {
        return BufferSetSource::String;
    }

    let Some(addr) = pointer_addr_from_value(value) else {
        return BufferSetSource::Empty;
    };

    if crate::buffer::is_registered_buffer(addr) {
        return BufferSetSource::Buffer(addr as *const BufferHeader);
    }

    if crate::typedarray_hook_slots::lookup_typed_array_kind(addr).is_some() {
        return BufferSetSource::TypedArray(
            addr as *const crate::typedarray_hook_slots::TypedArrayHeader,
        );
    }

    match gc_type_at(addr) {
        Some(crate::gc_array_type_pat!()) => BufferSetSource::Array(addr as *const ArrayHeader),
        Some(crate::gc_object_type_pat!()) => {
            BufferSetSource::Object(addr as *const crate::object::ObjectHeader)
        }
        _ => BufferSetSource::Empty,
    }
}

unsafe fn array_like_object_length(obj: *const crate::object::ObjectHeader) -> usize {
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj = scope.root_raw_const_ptr(obj);
    let key = crate::string::js_string_from_bytes(b"length".as_ptr(), 6);
    let value = obj.with_const_ptr(|obj| crate::object::js_object_get_field_by_name(obj, key));
    let number = js_value_to_number(f64::from_bits(value.bits()));
    if !number.is_finite() || number <= 0.0 {
        0
    } else {
        number.floor() as usize
    }
}

unsafe fn buffer_set_source_len(source: BufferSetSource) -> usize {
    match source {
        BufferSetSource::Buffer(ptr) => {
            if ptr.is_null() {
                0
            } else {
                super::store::validated_length(ptr as usize)
            }
        }
        BufferSetSource::TypedArray(ptr) => super::store::validated_length(ptr as usize),
        BufferSetSource::Array(ptr) => crate::array::js_array_length(ptr) as usize,
        BufferSetSource::Object(ptr) => array_like_object_length(ptr),
        BufferSetSource::String | BufferSetSource::Empty => 0,
    }
}

unsafe fn typed_array_lanes_as_bytes(
    ptr: *const crate::typedarray_hook_slots::TypedArrayHeader,
    source_len: usize,
) -> Vec<u8> {
    if let Some(kind) = crate::typedarray_hook_slots::lookup_typed_array_kind(ptr as usize)
        && crate::typedarray_hook_slots::bigint::is_bigint_kind(kind)
    {
        crate::typedarray_hook_slots::bigint::throw_bigint_number_mix();
    }
    (0..source_len as i32)
        .map(|i| to_uint8(crate::typedarray_hook_slots::js_typed_array_get(ptr, i)))
        .collect()
}

/// Byte-width typed sources can be copied together within one NoGc scope.
fn bulk_source_is_bytes(source: BufferSetSource) -> bool {
    match source {
        BufferSetSource::Buffer(ptr) => !ptr.is_null(),
        BufferSetSource::TypedArray(ptr) => matches!(
            crate::typedarray_hook_slots::lookup_typed_array_kind(ptr as usize),
            Some(
                crate::typedarray_hook_slots::KIND_INT8
                    | crate::typedarray_hook_slots::KIND_UINT8
                    | crate::typedarray_hook_slots::KIND_UINT8_CLAMPED
            )
        ),
        _ => false,
    }
}

/// Read the byte at `index`, resolving a registered view to its ultimate
/// backing buffer. Returns `None` for a null receiver or an out-of-range
/// index (`index < 0` or `index >= length`). Shared by the native i32
/// accessor (`js_buffer_get`) and the JS-value accessor
/// (`js_buffer_index_get_value`) so their read semantics never drift.
#[inline]
unsafe fn read_buffer_byte(buf_ptr: *const BufferHeader, index: i32) -> Option<u8> {
    if buf_ptr.is_null() || index < 0 || index as usize >= super::store::length(buf_ptr as usize) {
        return None;
    }
    let data = byte_access_data(buf_ptr);
    if super::is_shared_array_buffer(super::store::owner(buf_ptr as usize)) {
        // A pointer-backed view may alias a SAB on another agent. Relaxed
        // atomic bytes preserve ordinary shared-memory reads without allowing
        // the optimizer to treat their contents as loop-invariant.
        return Some(
            (*(data.add(index as usize) as *const std::sync::atomic::AtomicU8))
                .load(std::sync::atomic::Ordering::Relaxed),
        );
    }
    Some(*data.add(index as usize))
}

/// Resolve the current owner store immediately before a leaf element access.
#[inline]
pub(crate) unsafe fn byte_access_data(buf_ptr: *const BufferHeader) -> *mut u8 {
    super::store::data(buf_ptr as usize)
}

#[inline(always)]
pub(crate) fn admitted_u8_read(addr: usize, index: i32) -> Option<u8> {
    let obj_type = super::header::byte_cell_type(addr)?;
    if !matches!(
        obj_type & !0x20,
        crate::gc::GC_TYPE_BUFFER | crate::gc::GC_TYPE_BUFFER_UINT8ARRAY
    ) {
        return None;
    }
    unsafe { read_buffer_byte(addr as *const BufferHeader, index) }
}

/// Could `addr` be a cell `admitted_u8_read` / `admitted_u8_write` serve (a
/// Node `Buffer` owner or view)? One header load and one compare, so a
/// dispatcher can keep every other receiver off the out-of-line byte arm. A
/// filter only: the arm itself proves the cell before reading it.
#[inline(always)]
pub(crate) fn is_admitted_u8_cell(addr: usize) -> bool {
    unsafe { crate::value::addr_class::try_read_gc_header(addr) }
        .is_some_and(|header| header.obj_type & !0x20 == crate::gc::GC_TYPE_BUFFER)
}

#[inline(always)]
pub(crate) fn admitted_u8_write(addr: usize, index: i32, byte: u8) -> bool {
    let Some(obj_type) = super::header::byte_cell_type(addr) else {
        return false;
    };
    if !matches!(
        obj_type & !0x20,
        crate::gc::GC_TYPE_BUFFER | crate::gc::GC_TYPE_BUFFER_UINT8ARRAY
    ) {
        return false;
    }
    if index < 0 || index as usize >= unsafe { super::store::length(addr) } {
        return false;
    }
    js_buffer_set(addr as *mut BufferHeader, index, byte as i32);
    true
}

/// Get a byte at the specified index. Native i32 accessor: an out-of-range
/// index yields the `0` sentinel because every caller here has proven the
/// index in bounds or consumes the byte in a native integer context. A
/// JS-value `buf[i]` read must instead yield `undefined` for out-of-range —
/// use `js_buffer_index_get_value` for that (#6088).
#[unsafe(no_mangle)]
pub extern "C" fn js_buffer_get(buf_ptr: *const BufferHeader, index: i32) -> i32 {
    unsafe { read_buffer_byte(buf_ptr, index).map_or(0, |byte| byte as i32) }
}

/// `buf[i]` / `uint8array[i]` read as a JS value. Perry's `Uint8Array` is
/// Buffer-backed, so both share this accessor. An out-of-range canonical
/// integer index reads `undefined` — the ECMAScript IntegerIndexedExotic
/// `[[Get]]` semantics — NOT the `0` byte-sentinel of the native
/// `js_buffer_get` (#6088). Negative and fractional keys never reach here
/// (codegen routes them to the dynamic-key helper); an in-range read returns
/// the byte as a plain (non-NaN) f64, which is its own NaN-boxed JS number.
#[unsafe(no_mangle)]
pub extern "C" fn js_buffer_index_get_value(buf_ptr: *const BufferHeader, index: i32) -> f64 {
    match unsafe { read_buffer_byte(buf_ptr, index) } {
        Some(byte) => byte as f64,
        None => f64::from_bits(crate::value::TAG_UNDEFINED),
    }
}

// #6088: force-keep the JS-value buffer index getter under LTO /
// auto-optimize. It has zero internal Rust callers — codegen emits the only
// call (in `perry-codegen/src/expr/index_get.rs`), so a whole-program bitcode
// link is otherwise free to internalize and dead-strip it. The `#[used]`
// anchor pins it (mirrors `KEEP_JS_TYPED_ARRAY_INDEX_GET_DYNAMIC`).
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_BUFFER_INDEX_GET_VALUE: extern "C" fn(*const BufferHeader, i32) -> f64 =
    js_buffer_index_get_value;

/// Set a byte at the specified index
#[unsafe(no_mangle)]
pub extern "C" fn js_buffer_set(buf_ptr: *mut BufferHeader, index: i32, value: i32) {
    if buf_ptr.is_null() || index < 0 {
        return;
    }
    unsafe { store_byte(buf_ptr, index as usize, (value & 0xFF) as u8) }
}

/// Store `byte` at `index`; an index outside the view stores nothing.
unsafe fn store_byte(buf_ptr: *mut BufferHeader, index: usize, byte: u8) {
    unsafe {
        if index >= super::store::length(buf_ptr as usize) {
            return;
        }
        let data = byte_access_data(buf_ptr);
        if super::is_shared_array_buffer(super::store::owner(buf_ptr as usize)) {
            (*(data.add(index) as *const std::sync::atomic::AtomicU8))
                .store(byte, std::sync::atomic::Ordering::Relaxed);
            return;
        }
        *data.add(index) = byte;
    }
}

/// `buf[index] = value` for a `Buffer` / `Uint8Array` with a JS value: the
/// element store of an integer-indexed object (TypedArraySetElement).
/// `ToNumber(value)` first, for every index (an invalid one included): an
/// object's `valueOf` / `toString` / `Symbol.toPrimitive` runs, a BigInt or a
/// Symbol throws a TypeError and nothing is stored. Then `ToUint8` (modulo
/// 2^8, not a saturating cast) and the store, if `index` is still inside the
/// view: the conversion may have detached, shrunk or moved it, so the bound
/// is the one `js_buffer_set` reads after it.
///
/// Every runtime byte store that receives a JS value goes through here; the
/// raw `js_buffer_set` takes an already-converted integer.
pub(crate) fn js_buffer_set_value(buf_ptr: *mut BufferHeader, index: i32, value: f64) {
    if buf_ptr.is_null() {
        return;
    }
    let v = crate::value::JSValue::from_bits(value.to_bits());
    if v.is_number() {
        let byte = crate::typedarray_hook_slots::jsvalue_to_uint8(value);
        js_buffer_set(buf_ptr, index, i32::from(byte));
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let buf = scope.root_raw_mut_ptr(buf_ptr);
    let byte = crate::typedarray_hook_slots::jsvalue_to_uint8(value);
    buf.with_mut_ptr::<BufferHeader, _>(|buf_ptr| js_buffer_set(buf_ptr, index, i32::from(byte)));
}

/// Copy bytes from source buffer into target buffer at given offset.
/// Implements Uint8Array.prototype.set(source, offset)
#[unsafe(no_mangle)]
pub extern "C" fn js_buffer_set_from(
    target: *mut BufferHeader,
    source: *const BufferHeader,
    offset: i32,
) {
    let source = crate::value::addr_class::receiver_addr(source as u64);
    if source == 0 {
        return;
    }
    let source_value = f64::from_bits(crate::value::JSValue::pointer(source as *const u8).bits());
    js_buffer_set_from_value(target, source_value, offset as f64);
}

/// Copy array-like or typed-array bytes into a Buffer/Uint8Array receiver.
/// Implements the Uint8Array.prototype.set(source, offset) behavior used by
/// Buffer instances and BufferHeader-backed Uint8Array values.
#[unsafe(no_mangle)]
pub extern "C" fn js_buffer_set_from_value(
    target: *mut BufferHeader,
    source_value: f64,
    offset_value: f64,
) -> f64 {
    match super::from::buffer_receiver(target) {
        Some(target) => unsafe { set_from_value(target, source_value, offset_value) },
        None => f64::from_bits(crate::value::TAG_UNDEFINED),
    }
}

/// `%TypedArray%.prototype.set` with an offset below zero or a source past the
/// end (23.2.3.26): node's engine throws a plain RangeError, for a Buffer too
/// (`Buffer.prototype` owns no `set`).
fn throw_set_out_of_bounds() -> ! {
    crate::typedarray_hook_slots::throw_range_error(b"offset is out of bounds")
}

/// [`js_buffer_set_from_value`] of a receiver the caller has classified.
///
/// # Safety
/// `target` is a byte cell.
pub(crate) unsafe fn set_from_value(
    target: *mut BufferHeader,
    source_value: f64,
    offset_value: f64,
) -> f64 {
    let roots = crate::gc::RuntimeHandleScope::new();
    let target_root = roots.root_raw_mut_ptr(target);
    let source_root = roots.root_nanbox_u64(source_value.to_bits());
    let offset = to_integer_or_zero(offset_value);
    let source = decode_buffer_set_source(f64::from_bits(source_root.get_nanbox_u64()));

    unsafe {
        if offset < 0 {
            throw_set_out_of_bounds();
        }
        let target_len = super::store::validated_length(target as usize);
        let units = match source {
            BufferSetSource::String => crate::string::with_string_value_bytes(
                f64::from_bits(source_root.get_nanbox_u64()),
                crate::punycode::decode_wtf8_to_utf16_units,
            )
            .unwrap_or_default(),
            _ => Vec::new(),
        };
        let source_len = units.len() + buffer_set_source_len(source);
        let offset = offset as usize;
        if offset
            .checked_add(source_len)
            .is_none_or(|end| end > target_len)
        {
            throw_set_out_of_bounds();
        }

        if bulk_source_is_bytes(source) {
            let source_value = f64::from_bits(source_root.get_nanbox_u64());
            let copied = super::bytes::no_gc(|_| {
                let src = super::bytes::span(source_value, false)?;
                let dst = super::bytes::span(
                    target_root.with_mut_ptr::<BufferHeader, _>(|target_root_ptr| {
                        crate::value::js_nanbox_pointer(target_root_ptr as i64)
                    }),
                    true,
                )?;
                if source_len > src.len
                    || offset
                        .checked_add(source_len)
                        .is_none_or(|end| end > dst.len)
                {
                    return Ok(false);
                }
                // Aliased JS views require memmove, without overlapping Rust borrows.
                ptr::copy(src.ptr, dst.ptr.add(offset), source_len);
                Ok::<_, super::bytes::NotBytes>(true)
            });
            match copied {
                Ok(true) => (),
                Ok(false) => throw_set_out_of_bounds(),
                Err(super::bytes::NotBytes::Frozen) => {
                    crate::typedarray_hook_slots::throw_type_error(
                        b"Cannot modify a frozen typed array",
                    )
                }
                Err(_) => crate::typedarray_hook_slots::throw_type_error(
                    b"Cannot perform set on a detached ArrayBuffer",
                ),
            }
            return f64::from_bits(crate::value::TAG_UNDEFINED);
        }
        // `store_byte` reads the bound after each conversion, which can run user
        // code: a throw keeps the earlier stores, and a receiver it detached or
        // shrank drops the later ones.
        let store = |i: usize, value: f64| {
            let byte = to_uint8(value);
            target_root.with_mut_ptr(|target| store_byte(target, offset + i, byte));
        };
        // Decoded again: reading the length can move the source.
        match decode_buffer_set_source(f64::from_bits(source_root.get_nanbox_u64())) {
            BufferSetSource::TypedArray(ptr) => {
                // The views can overlap, so every lane is read before a store.
                for (i, byte) in typed_array_lanes_as_bytes(ptr, source_len)
                    .into_iter()
                    .enumerate()
                {
                    target_root.with_mut_ptr(|target| store_byte(target, offset + i, byte));
                }
            }
            BufferSetSource::Array(array) => {
                // Reading and converting a number in an own dense slot runs no
                // user code, so the leading ones are stored together. A hole
                // ends them: it can reach a getter on the prototype.
                let source_value = f64::from_bits(source_root.get_nanbox_u64());
                let numbers: Vec<u8> = crate::array::dense_spread_source(source_value).map_or_else(
                    Vec::new,
                    |array| {
                        let slots = crate::array::array_elements_ptr(array) as *const u64;
                        let dense = source_len.min((*array).length as usize);
                        std::slice::from_raw_parts(slots, dense)
                            .iter()
                            .take_while(|&&slot| crate::value::JSValue::from_bits(slot).is_number())
                            .map(|&slot| to_uint8(f64::from_bits(slot)))
                            .collect()
                    },
                );
                target_root.with_mut_ptr::<BufferHeader, _>(|target| {
                    if offset + numbers.len() <= super::store::length(target as usize) {
                        ptr::copy_nonoverlapping(
                            numbers.as_ptr(),
                            byte_access_data(target).add(offset),
                            numbers.len(),
                        )
                    }
                });
                let source = roots.root_raw_const_ptr(array);
                for i in numbers.len()..source_len {
                    let value =
                        source.with_const_ptr(|ptr| crate::array::js_array_get_f64(ptr, i as u32));
                    store(i, value);
                }
            }
            BufferSetSource::Object(ptr) => {
                let source = roots.root_raw_const_ptr(ptr);
                for i in 0..source_len {
                    let key = i.to_string();
                    let key = crate::string::js_string_from_bytes(key.as_ptr(), key.len() as u32);
                    let value = source
                        .with_const_ptr(|ptr| crate::object::js_object_get_field_by_name(ptr, key));
                    store(i, f64::from_bits(value.bits()));
                }
            }
            BufferSetSource::String => {
                for (i, unit) in units.into_iter().enumerate() {
                    let unit = crate::string::string_from_code_unit(unit);
                    store(i, crate::value::js_nanbox_string(unit as i64));
                }
            }
            BufferSetSource::Buffer(_) | BufferSetSource::Empty => {}
        }
    }

    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// The index is relative to the original length. The indexed read observes
/// any detach or resize performed by the operand's valueOf.
pub(crate) unsafe fn buffer_at(addr: usize, index: f64) -> f64 {
    let len = super::store::validated_length(addr) as i64;
    let (index, buf) = crate::array::index_operand_across(addr as *const ArrayHeader, index);
    let mut idx = index as i64;
    if idx < 0 {
        idx += len;
    }
    if idx < 0 || idx >= len {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    js_buffer_index_get_value(buf.cast(), idx as i32)
}

/// Create a shared Buffer slice / Uint8Array subarray in constant space.
#[unsafe(no_mangle)]
pub extern "C" fn js_buffer_slice(
    buf_ptr: *const BufferHeader,
    start: i32,
    end: i32,
) -> *mut BufferHeader {
    if buf_ptr.is_null() {
        return buffer_alloc(0);
    }
    let len = unsafe { super::store::subarray_length(buf_ptr as usize) };
    let (start, length) = slice_bounds(len as i64, start, end);
    shared_view(buf_ptr, start, length)
}

/// A view of `length` bytes at `start` of `buf_ptr`, over the same store.
fn shared_view(buf_ptr: *const BufferHeader, start: u32, length: u32) -> *mut BufferHeader {
    let brand = if is_uint8array_buffer(buf_ptr as usize) {
        crate::gc::GC_TYPE_BUFFER_UINT8ARRAY
    } else {
        crate::gc::GC_TYPE_BUFFER
    };
    let addr = buf_ptr as usize;
    let (owner, offset) = unsafe { (super::store::owner(addr), super::store::view_offset(addr)) };
    super::store::new_view(brand, owner, offset + start, length, false)
}

/// The length `subarray` measures its indices with, read before it converts
/// them.
pub(crate) fn subarray_length(buf: *const BufferHeader) -> u32 {
    unsafe { super::store::subarray_length(buf as usize) as u32 }
}

/// [`js_buffer_slice`] whose index conversions ran program code after `len`
/// was read. The new view must fit the buffer as it is now; one that tracks
/// the length only needs its start inside.
pub(crate) fn subarray_after_conversions(
    buf: *const BufferHeader,
    len: u32,
    start: i32,
    end: i32,
    tracks_length: bool,
) -> *mut BufferHeader {
    let (start, length) = slice_bounds(len as i64, start, end);
    if super::detach::is_detached_buffer(buf as usize) {
        // The view constructor has the TypeError.
        return shared_view(buf, start, length);
    }
    let (offset, available) = unsafe { super::store::view_window(buf as usize) };
    let offset = offset + start as usize;
    if offset > available {
        crate::byte_cell_support::throw_range_error(
            format!("Start offset {offset} is outside the bounds of the buffer").as_bytes(),
        );
    }
    if tracks_length {
        return shared_view(buf, start, (available - offset) as u32);
    }
    if length as usize > available - offset {
        crate::byte_cell_support::throw_range_error(
            format!("Invalid typed array length: {length}").as_bytes(),
        );
    }
    shared_view(buf, start, length)
}

fn slice_bounds(len: i64, start: i32, end: i32) -> (u32, u32) {
    let bound = |index: i32| {
        if index < 0 {
            (len + index as i64).max(0)
        } else {
            (index as i64).min(len)
        }
    };
    let start = bound(start);
    (start as u32, (bound(end) - start).max(0) as u32)
}

/// ArrayBuffer/SharedArrayBuffer and Uint8Array `.slice()` copy their bytes;
/// Buffer `.slice()` alone has the shared semantics of `.subarray()`. The index
/// conversions can run program code after `len` was read: the copy has the size
/// `len` gives, and the bytes that a shrunk buffer lost are zero.
pub(crate) fn slice_copy_after_conversions(
    buf: *const BufferHeader,
    len: usize,
    start: i32,
    end: i32,
) -> *mut BufferHeader {
    let (start, length) = slice_bounds(len as i64, start, end);
    copy_byte_range(buf, start, length)
}

/// The receiver length is captured before index conversion and species lookup.
/// A length-tracking view can shrink before we borrow its bytes.
pub(crate) fn copy_byte_range(
    buf: *const BufferHeader,
    start: u32,
    length: u32,
) -> *mut BufferHeader {
    let scope = crate::gc::RuntimeHandleScope::new();
    let source = scope.root_raw_const_ptr(buf);
    let brand = if is_array_buffer(buf as usize) {
        crate::gc::GC_TYPE_BUFFER_ARRAY_BUFFER
    } else if is_shared_array_buffer(buf as usize) {
        crate::gc::GC_TYPE_BUFFER_SHARED_ARRAY_BUFFER
    } else if is_uint8array_buffer(buf as usize) {
        crate::gc::GC_TYPE_BUFFER_UINT8ARRAY
    } else {
        crate::gc::GC_TYPE_BUFFER
    };
    let result = super::store::store_alloc(brand, length, super::store::Init::Uninit);
    unsafe {
        super::store::set_length(result as usize, length);
        super::bytes::no_gc(|scope| {
            let src = super::bytes::bytes(
                source.with_const_ptr::<BufferHeader, _>(|source_ptr| {
                    crate::value::js_nanbox_pointer(source_ptr as i64)
                }),
                scope,
            )?;
            let dst =
                super::bytes::bytes_mut(crate::value::js_nanbox_pointer(result as i64), scope)?;
            let src = src.get(start as usize..).unwrap_or_default();
            let count = src.len().min(dst.len());
            dst[..count].copy_from_slice(&src[..count]);
            dst[count..].fill(0);
            Ok::<_, super::bytes::NotBytes>(())
        })
        .unwrap_or_else(|_| super::store::invalid_view());
    }
    result
}
