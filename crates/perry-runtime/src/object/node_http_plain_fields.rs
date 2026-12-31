//! The fields of a plain headers object, read by its layout.
use super::ObjectHeader;
use crate::JSValue;
use crate::codegen_abi::LayoutWord;

/// The own enumerable string-keyed data properties of a plain object, as
/// `(key, value)` words in `out`, in enumeration order; `-1` for any object
/// this cannot prove plain (attributes, accessors, overflow storage, an
/// array-index key) or with more than `cap` keys. Runs no code, allocates
/// nothing.
///
/// # Safety
/// `value` is a live value and `out` has room for `2 * cap` words.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_node_http_plain_fields(value: f64, out: *mut u64, cap: u32) -> i32 {
    let Some(obj) = crate::object::field_get_set::runtime_read_site::object_receiver(value) else {
        return -1;
    };
    // A key the layout keeps a slot for is absent while the slot holds the
    // hole (`key_view`); any other attribute is not plain.
    use crate::object::key_attrs::{SUMMARY_HOLES, attrs_live_in_keys, object_summary};
    // Keys outside the layout are in the overflow, which this does not read.
    if crate::object::overflow::has_overflow(obj) {
        return -1;
    }
    let holes = if attrs_live_in_keys(obj as usize) {
        let summary = object_summary(obj);
        if summary & !SUMMARY_HOLES != 0 {
            return -1;
        }
        summary != 0
    } else {
        if crate::object::object_has_descriptors(obj as usize) {
            return -1;
        }
        false
    };
    if !crate::object::shapes::shape_object_kind_for_word(LayoutWord((*obj).parent_class_id))
        .is_some_and(|kind| kind.is_ordinary_layout())
    {
        return -1;
    }
    let Some(shape) = crate::object::shapes::object_shape_descriptor(obj) else {
        return -1;
    };
    let keys = shape.keys as usize as *const crate::array::ArrayHeader;
    let count = shape.logical_key_count;
    if count == 0 {
        return 0;
    }
    if keys.is_null()
        || !crate::value::addr_class::is_above_handle_band(keys as usize)
        || count > cap
        || count > crate::object::object_inline_capacity(obj)
        || !crate::object::key_attrs::keys_plain_slots(keys, count)
    {
        return -1;
    }
    if !holes && !crate::object::key_attrs::keys_attrs(keys).is_null() {
        return -1;
    }
    let mut found = 0;
    let (names, len) = crate::object::keys_array_dense_slots_resolved(keys);
    if (count as usize) > len {
        return -1;
    }
    let fields = (obj as *const u8).add(std::mem::size_of::<ObjectHeader>()) as *const u64;
    for i in 0..count as usize {
        let (key, value) = ((*names.add(i)).to_bits(), *fields.add(i));
        if value == crate::value::TAG_HOLE && holes {
            continue;
        }
        if value == crate::value::TAG_HOLE || !JSValue::from_bits(key).is_any_string() {
            return -1;
        }
        *out.add(2 * found) = key;
        *out.add(2 * found + 1) = value;
        found += 1;
    }
    found as i32
}

/// The place of `name`, in any case, among the names of the dense array
/// `state`: they are every second element from `start` on. -1 without one.
/// Allocates nothing.
///
/// # Safety
/// `state` is a live dense array and `name` has `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_node_http_find_name(
    state: f64,
    start: u32,
    name: *const u8,
    len: usize,
) -> i32 {
    let array = JSValue::from_bits(state.to_bits()).as_pointer::<crate::array::ArrayHeader>();
    let (words, count) = crate::object::keys_array_dense_slots_resolved(array);
    let name = std::slice::from_raw_parts(name, len);
    let is_name = |word: JSValue| {
        if word.is_short_string() {
            let mut short = [0; crate::value::SHORT_STRING_MAX_LEN];
            let n = word.short_string_to_buf(&mut short);
            return short[..n].eq_ignore_ascii_case(name);
        }
        let string = word.as_string_ptr();
        word.is_string()
            && (*string).byte_len as usize == len
            && std::slice::from_raw_parts(crate::string::string_data(string), len)
                .eq_ignore_ascii_case(name)
    };
    (start as usize..count)
        .step_by(2)
        .position(|i| is_name(JSValue::from_bits((*words.add(i)).to_bits())))
        .map_or(-1, |at| at as i32)
}

/// `_header` and `finished` of a response the program added nothing to, in
/// `out`; false, having read nothing, for another one.
///
/// # Safety
/// `response` is a live value and `out` has room for two words.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_node_http_response_progress(response: f64, out: *mut u64) -> bool {
    use crate::object::runtime_layouts::response_slot as s;
    let obj = crate::object::field_get_set::runtime_read_site::object_receiver(response);
    let Some(obj) = obj.filter(|obj| super::node_http_prototypes::response_adds_nothing(*obj))
    else {
        return false;
    };
    let fields = (obj as *const u8).add(std::mem::size_of::<ObjectHeader>()) as *const u64;
    *out = *fields.add(s::HEADER as usize);
    *out.add(1) = *fields.add(s::FINISHED as usize);
    true
}
