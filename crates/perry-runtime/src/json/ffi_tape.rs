//! The `--target web` FFI copy of a value without JSON text: a tape the page reads
//! word by word (`untape` in perry-host.js) instead of `JSON.parse` with a reviver.
//!
//! It covers what an argument usually is, a tree of plain records and dense arrays of
//! primitives and closures, and builds what `JSON.parse(JSON.stringify(value))` with
//! the function markers would. Anything else answers `false`, and the caller sends
//! the JSON instead: a class instance, a `toJSON` (own or inherited), an accessor, an
//! index key, an array whose prototype chain was written to, a page object, a bigint,
//! a string that is not UTF-8, or more than [`MAX_DEPTH`] levels (which a cycle
//! reaches).
//!
//! The walk reads the heap without allocating on it, so the caller suppresses the
//! collector around it and every pointer stays put. For the same reason it declines
//! until the JSON path has made the realm's first default-prototype lookup.

use super::*;

/// Every tape item is one tag byte, then its payload (integers little-endian).
pub(crate) const TAPE_NULL: u8 = 0;
pub(crate) const TAPE_FALSE: u8 = 1;
pub(crate) const TAPE_TRUE: u8 = 2;
/// An `f64`.
pub(crate) const TAPE_NUMBER: u8 = 3;
/// A `u32` byte length, then UTF-8.
pub(crate) const TAPE_STRING: u8 = 4;
/// The `i32` id and `u32` length of a closure handed to the page.
pub(crate) const TAPE_FUNCTION: u8 = 5;
/// A `u32` count, then that many items.
pub(crate) const TAPE_ARRAY: u8 = 6;
/// A `u32` count, then that many pairs of a key (as a string's payload) and an item.
pub(crate) const TAPE_OBJECT: u8 = 7;

const MAX_DEPTH: u32 = 32;

/// Appends the tape of `bits` to `out`. `hand_out` gives the id and length of a
/// closure; a `None` from it gives up.
///
/// # Safety
/// `bits` is a live value of this program, and nothing collects during the call.
pub(crate) unsafe fn write_tape(
    bits: u64,
    out: &mut Vec<u8>,
    hand_out: &mut dyn FnMut(f64) -> Option<(i32, u32)>,
) -> bool {
    let mut global_proof = false;
    item(bits, out, hand_out, &mut global_proof, 0)
}

unsafe fn item(
    bits: u64,
    out: &mut Vec<u8>,
    hand_out: &mut dyn FnMut(f64) -> Option<(i32, u32)>,
    global_proof: &mut bool,
    depth: u32,
) -> bool {
    let value = JSValue::from_bits(bits);
    match bits {
        TAG_NULL => out.push(TAPE_NULL),
        TAG_TRUE => out.push(TAPE_TRUE),
        TAG_FALSE => out.push(TAPE_FALSE),
        _ if value.is_number() => {
            let n = f64::from_bits(bits);
            // JSON writes a non-finite number as null, and -0 as 0.
            if n.is_finite() {
                out.push(TAPE_NUMBER);
                out.extend_from_slice(&(n + 0.0).to_le_bytes());
            } else {
                out.push(TAPE_NULL);
            }
        }
        _ if value.is_any_string() => {
            out.push(TAPE_STRING);
            return string(bits, out);
        }
        _ if value.is_pointer() && crate::closure::is_closure_bits(bits) => {
            let Some((id, length)) = hand_out(f64::from_bits(bits)) else {
                return false;
            };
            out.push(TAPE_FUNCTION);
            out.extend_from_slice(&id.to_le_bytes());
            out.extend_from_slice(&length.to_le_bytes());
        }
        _ if value.is_pointer() && depth < MAX_DEPTH => {
            if let Some(arr) = dense_array(bits) {
                return array(arr, out, hand_out, global_proof, depth + 1);
            }
            return object(bits, out, hand_out, global_proof, depth + 1);
        }
        _ => return false,
    }
    true
}

unsafe fn string(bits: u64, out: &mut Vec<u8>) -> bool {
    let mut scratch = [0; crate::value::SHORT_STRING_MAX_LEN];
    let Some((data, len)) =
        crate::string::str_bytes_from_jsvalue(f64::from_bits(bits), &mut scratch)
    else {
        return false;
    };
    let bytes = if data.is_null() {
        &[][..]
    } else {
        std::slice::from_raw_parts(data, len as usize)
    };
    // A lone surrogate (WTF-8) needs JSON's `\u` escape to reach the page intact.
    if std::str::from_utf8(bytes).is_err() {
        return false;
    }
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(bytes);
    true
}

/// An array whose elements are all its own dense slots, with no named properties.
unsafe fn dense_array(bits: u64) -> Option<*const crate::ArrayHeader> {
    let arr = (bits & POINTER_MASK) as *const crate::ArrayHeader;
    let header = crate::value::addr_class::try_read_tracked_gc_header(arr as usize)?;
    let header = header.as_ref();
    if crate::gc_type_is_not_array!(header.obj_type)
        || header.gc_flags & crate::gc::GC_FLAG_FORWARDED != 0
    {
        return None;
    }
    let fits = |extra: usize| {
        (header.size as usize)
            >= crate::gc::GC_HEADER_SIZE + std::mem::size_of::<crate::ArrayHeader>() + extra
    };
    if !fits(0)
        || (*arr).length > (*arr).capacity
        || !(*arr).named.is_null()
        || !fits((*arr).length as usize * 8)
    {
        return None;
    }
    Some(arr)
}

unsafe fn array(
    arr: *const crate::ArrayHeader,
    out: &mut Vec<u8>,
    hand_out: &mut dyn FnMut(f64) -> Option<(i32, u32)>,
    global_proof: &mut bool,
    depth: u32,
) -> bool {
    // Past this check no holder can supply `toJSON` or an index, so a hole is null.
    if super::stringify_tojson_probe::array_chain_may_have_to_json(arr) {
        return false;
    }
    if !*global_proof {
        *global_proof =
            super::stringify_tojson_probe::data_record_global_to_json_absent_without_gc();
        if !*global_proof {
            return false;
        }
    }
    let length = (*arr).length;
    let elements = crate::array::array_elements_ptr(arr).cast::<u64>();
    out.push(TAPE_ARRAY);
    out.extend_from_slice(&length.to_le_bytes());
    for i in 0..length as usize {
        let bits = *elements.add(i);
        if bits == crate::value::TAG_HOLE || bits == TAG_UNDEFINED {
            out.push(TAPE_NULL);
        } else if !item(bits, out, hand_out, global_proof, depth) {
            return false;
        }
    }
    true
}

unsafe fn object(
    bits: u64,
    out: &mut Vec<u8>,
    hand_out: &mut dyn FnMut(f64) -> Option<(i32, u32)>,
    global_proof: &mut bool,
    depth: u32,
) -> bool {
    let Some((obj, member)) =
        super::stringify_tojson_probe::plain_object_member(bits, global_proof)
    else {
        return false;
    };
    let obj = obj as *const crate::ObjectHeader;
    let keys = member.keys.arr();
    let count = member.keys.count();
    let header = &*crate::gc::header_from_trusted_user_ptr(obj.cast());
    if member.has_index_key
        || keys.is_null() && count != 0
        || count > member.live_slots
        || header._reserved & crate::gc::OBJ_FLAG_HAS_DESCRIPTORS != 0
        || (header.size as usize)
            < crate::gc::GC_HEADER_SIZE
                + crate::object::header::meta_form_alloc_bytes(count as usize)
        || crate::object::prototype_chain::object_static_prototype_is_linked(obj as usize)
        || count != 0 && crate::object::key_attrs::keys_have_slots(keys, count)
    {
        return false;
    }
    // A1_UNPROVEN: record-first: no proof of the object form at this slot read (kind-A/B question for S0f).
    let fields = crate::meta_slots_of!(crate::meta_obj_runtime_born!(obj as *mut _)).cast::<u64>();
    out.push(TAPE_OBJECT);
    let count_at = out.len();
    out.extend_from_slice(&0u32.to_le_bytes());
    let mut written = 0u32;
    for f in 0..count as usize {
        let key_bits = *crate::array::array_elements_ptr(keys).cast::<u64>().add(f);
        let bits = *fields.add(f);
        if key_bits == crate::value::TAG_HOLE || is_symbol_value(key_bits) || bits == TAG_UNDEFINED
        {
            continue;
        }
        let mut sso = [0; crate::value::SHORT_STRING_MAX_LEN];
        let Some(key) = super::stringify::object_key_str(key_bits, &mut sso) else {
            return false;
        };
        out.extend_from_slice(&(key.len() as u32).to_le_bytes());
        out.extend_from_slice(key.as_bytes());
        if !item(bits, out, hand_out, global_proof, depth) {
            return false;
        }
        written += 1;
    }
    out[count_at..count_at + 4].copy_from_slice(&written.to_le_bytes());
    true
}
