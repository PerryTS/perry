use super::*;
use crate::array::{js_array_alloc, js_array_push_f64};
use crate::object::{js_object_alloc, js_object_set_field_by_name};
use crate::string::{js_string_from_bytes, js_string_from_wtf8_bytes};
use crate::value::JSValue;

extern "C" fn identity_replacer(
    _closure: *const crate::ClosureHeader,
    _this: crate::closure::JsThis,
    _key: f64,
    value: f64,
) -> f64 {
    value
}

fn decode_full_result(bits: i64) -> String {
    let val = JSValue::from_bits(bits as u64);
    if val.is_short_string() {
        let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
        let n = val.short_string_to_buf(&mut scratch);
        return std::str::from_utf8(&scratch[..n]).unwrap().to_string();
    }
    assert!(
        val.is_string(),
        "expected string result, got bits={bits:#x}"
    );
    unsafe { str_from_header(val.as_string_ptr()) }
        .expect("JSON.stringify output must be valid UTF-8")
        .to_string()
}

#[test]
fn str_from_header_rejects_wtf8_lone_surrogate() {
    // Issue #16299: `str_from_header` must never construct a `&str` over
    // WTF-8 lone-surrogate bytes via `from_utf8_unchecked`.
    let bytes: [u8; 6] = [0x41, 0x41, 0x41, 0xED, 0xA0, 0x80];
    let lone = js_string_from_wtf8_bytes(bytes.as_ptr(), bytes.len() as u32);
    assert_eq!(
        unsafe { str_from_header(lone) },
        None,
        "WTF-8 lone surrogate must not be exposed as &str"
    );
}

#[test]
fn stringify_wtf8_lone_surrogate_across_all_paths() {
    // Matches Node 26.12.1 for `const s = String.fromCharCode(65, 65, 65, 0xd800)`:
    //   JSON.stringify(s)                   -> `"AAA\ud800"`
    //   JSON.stringify([s])                 -> `["AAA\ud800"]`
    //   JSON.stringify({ k: s, [s]: 1 })    -> `{"k":"AAA\ud800","AAA\ud800":1}`
    //   JSON.stringify({ [s]: s }, null, 2) -> `{\n  "AAA\ud800": "AAA\ud800"\n}`
    //   JSON.stringify({ [s]: s }, id)      -> `{"AAA\ud800":"AAA\ud800"}`
    //   JSON.stringify({ k: s, [s]: 1 }, [s]) -> `{"AAA\ud800":1}`
    let bytes: [u8; 6] = [0x41, 0x41, 0x41, 0xED, 0xA0, 0x80];
    let scope = crate::gc::RuntimeHandleScope::new();
    let lone_ptr = js_string_from_wtf8_bytes(bytes.as_ptr(), bytes.len() as u32);
    let lone = scope.root_raw_const_ptr(lone_ptr);
    let lone_val = nanbox_string_f64(lone_ptr);

    // 1. Standalone string value
    let out_str = unsafe { js_json_stringify(lone_val, TYPE_UNKNOWN) };
    assert_eq!(unsafe { str_from_header(out_str) }, Some("\"AAA\\ud800\""));

    // 2. Array element (primitive array fast path)
    let arr = js_array_alloc(1);
    let arr = js_array_push_f64(arr, lone_val);
    let arr_val = f64::from_bits(POINTER_TAG | (arr as u64 & POINTER_MASK));
    let out_arr = unsafe { js_json_stringify(arr_val, TYPE_UNKNOWN) };
    assert_eq!(
        unsafe { str_from_header(out_arr) },
        Some("[\"AAA\\ud800\"]")
    );

    // 3. Object value and object key
    let obj = js_object_alloc(0, 2);
    let k_ptr = js_string_from_bytes(b"k".as_ptr(), 1);
    let lone_cur = lone.get_raw_const_ptr::<StringHeader>();
    let lone_cur_val = nanbox_string_f64(lone_cur);
    js_object_set_field_by_name(obj, k_ptr, lone_cur_val);
    js_object_set_field_by_name(obj, lone_cur, 1.0_f64);
    let obj_handle = scope.root_raw_const_ptr(obj);
    let obj_val = f64::from_bits(POINTER_TAG | (obj as u64 & POINTER_MASK));

    let out_obj = unsafe { js_json_stringify(obj_val, TYPE_UNKNOWN) };
    assert_eq!(
        unsafe { str_from_header(out_obj) },
        Some("{\"k\":\"AAA\\ud800\",\"AAA\\ud800\":1}")
    );

    // 4. Pretty-printed object (spacer = 2)
    let undef = f64::from_bits(TAG_UNDEFINED);
    let obj_val = obj_handle.with_const_ptr(|p: *const crate::ObjectHeader| {
        f64::from_bits(POINTER_TAG | (p as u64 & POINTER_MASK))
    });
    let out_pretty = unsafe { js_json_stringify_full(obj_val, undef, 2.0) };
    assert_eq!(
        decode_full_result(out_pretty),
        "{\n  \"k\": \"AAA\\ud800\",\n  \"AAA\\ud800\": 1\n}"
    );

    // 5. Function replacer
    let replacer = crate::closure::js_closure_alloc(crate::fn_info!(identity_replacer, 2), 0);
    let replacer_val = f64::from_bits(POINTER_TAG | (replacer as u64 & POINTER_MASK));
    let obj_val = obj_handle.with_const_ptr(|p: *const crate::ObjectHeader| {
        f64::from_bits(POINTER_TAG | (p as u64 & POINTER_MASK))
    });
    let out_fn = unsafe { js_json_stringify_full(obj_val, replacer_val, undef) };
    assert_eq!(
        decode_full_result(out_fn),
        "{\"k\":\"AAA\\ud800\",\"AAA\\ud800\":1}"
    );

    // 6. Array replacer / property list containing lone-surrogate key
    let wl = js_array_alloc(1);
    let lone_cur_val = nanbox_string_f64(lone.get_raw_const_ptr::<StringHeader>());
    let wl = js_array_push_f64(wl, lone_cur_val);
    let wl_val = f64::from_bits(POINTER_TAG | (wl as u64 & POINTER_MASK));
    let obj_val = obj_handle.with_const_ptr(|p: *const crate::ObjectHeader| {
        f64::from_bits(POINTER_TAG | (p as u64 & POINTER_MASK))
    });
    let out_wl = unsafe { js_json_stringify_full(obj_val, wl_val, undef) };
    assert_eq!(decode_full_result(out_wl), "{\"AAA\\ud800\":1}");
}

#[test]
fn write_escaped_wtf8_bytes_quotes_surrogates_without_the_validated_flag() {
    for (validated, bytes, expected) in [
        (false, b"AAA\xed\xa0\x80".as_slice(), "\"AAA\\ud800\""),
        (true, b"AAA\xed\xa0\x80".as_slice(), "\"AAA\\ud800\""),
        (
            false,
            b"\xed\xa0\xbd\xed\xb1\x8d".as_slice(),
            "\"\u{1F44D}\"",
        ),
        (false, b"plain".as_slice(), "\"plain\""),
        (false, b"a\xffb".as_slice(), "\"a\u{FFFD}b\""),
    ] {
        let mut out = String::new();
        unsafe { write_escaped_wtf8_bytes(&mut out, bytes, validated) };
        assert_eq!(out, expected, "bytes={bytes:x?} validated={validated}");
    }
}

#[test]
fn lone_surrogate_gap_and_lookup_key_never_become_three_replacements() {
    let bytes = b"\xed\xa0\x80123456789";
    let gap = js_string_from_wtf8_bytes(bytes.as_ptr(), bytes.len() as u32);
    let arr = js_array_push_f64(js_array_alloc(1), 1.0);
    let arr_val = f64::from_bits(POINTER_TAG | (arr as u64 & POINTER_MASK));
    let out = unsafe {
        js_json_stringify_full(
            arr_val,
            f64::from_bits(TAG_UNDEFINED),
            nanbox_string_f64(gap),
        )
    };
    assert_eq!(decode_full_result(out), "[\n\u{FFFD}1234567891\n]");

    let json = "{\"\u{FFFD}\":1}";
    let json = js_string_from_bytes(json.as_ptr(), json.len() as u32);
    let key = js_string_from_wtf8_bytes(bytes.as_ptr(), 3);
    assert!(unsafe { js_json_get_number(json, key) }.is_nan());
}
