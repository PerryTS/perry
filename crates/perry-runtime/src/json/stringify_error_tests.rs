//! An Error cell serializes as an ordinary object in every JSON.stringify
//! mode: its own properties live in the exotic property bag (an fs error's
//! `errno`/`code`/`syscall`/`path`), not in an ObjectHeader.

use super::super::replacer::js_json_stringify_full;
use super::*;

fn parse(text: &str) -> f64 {
    let input = crate::js_string_from_bytes(text.as_ptr(), text.len() as u32);
    unsafe { f64::from_bits(crate::json::js_json_parse(input).bits()) }
}

fn text(bits: i64) -> String {
    let value = JSValue::from_bits(bits as u64);
    if value.is_short_string() {
        let mut bytes = [0; crate::value::SHORT_STRING_MAX_LEN];
        let n = value.short_string_to_buf(&mut bytes);
        return String::from_utf8(bytes[..n].to_vec()).unwrap();
    }
    let ptr = (bits as u64 & POINTER_MASK) as *const StringHeader;
    unsafe { str_from_header(ptr) }
        .expect("JSON.stringify must return a string")
        .to_string()
}

struct GcSuppressed;
impl Drop for GcSuppressed {
    fn drop(&mut self) {
        crate::gc::gc_unsuppress();
    }
}

unsafe fn fs_error() -> f64 {
    let message = b"ENOENT: no such file or directory, open '/x'";
    let message = crate::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    let error = crate::error::js_error_new_with_message(message);
    crate::io_error::attach_fs_error_props(error, "ENOENT", -2, "open", Some("/x"), None);
    crate::value::js_nanbox_pointer(error as i64)
}

const OWN: &str = r#"{"errno":-2,"code":"ENOENT","syscall":"open","path":"/x"}"#;

#[test]
fn fs_error_serializes_in_every_mode() {
    crate::gc::gc_suppress();
    let _guard = GcSuppressed;
    let null = f64::from_bits(TAG_NULL);
    unsafe {
        let error = fs_error();
        let element = crate::array::js_array_alloc(1);
        let element = crate::array::js_array_push_f64(element, error);
        let element = crate::value::js_nanbox_pointer(element as i64);

        assert_eq!(text(js_json_stringify_full(error, null, null)), OWN);
        assert_eq!(
            text(js_json_stringify_full(element, null, null)),
            format!("[{OWN}]"),
            "an Error element is an object, not a string"
        );
        assert_eq!(
            text(js_json_stringify_full(error, null, 1.0)),
            "{\n \"errno\": -2,\n \"code\": \"ENOENT\",\n \"syscall\": \"open\",\n \"path\": \"/x\"\n}"
        );
        // A property list selects the keys and reads them through [[Get]]:
        // `name` and `message` are inherited/non-enumerable yet listed.
        assert_eq!(
            text(js_json_stringify_full(
                error,
                parse(r#"["path","code","name"]"#),
                null
            )),
            r#"{"path":"/x","code":"ENOENT","name":"Error"}"#
        );
        assert_eq!(
            text(js_json_stringify_full(element, parse(r#"["code"]"#), null)),
            r#"[{"code":"ENOENT"}]"#
        );
    }
}

#[test]
fn error_without_own_properties_is_an_empty_object_element() {
    crate::gc::gc_suppress();
    let _guard = GcSuppressed;
    let null = f64::from_bits(TAG_NULL);
    unsafe {
        let message = crate::js_string_from_bytes(b"m".as_ptr(), 1);
        let error = crate::error::js_typeerror_new(message);
        let element = crate::array::js_array_alloc(2);
        let element = crate::array::js_array_push_f64(element, 1.0);
        let element =
            crate::array::js_array_push_f64(element, crate::value::js_nanbox_pointer(error as i64));
        let element = crate::value::js_nanbox_pointer(element as i64);
        assert_eq!(text(js_json_stringify_full(element, null, null)), "[1,{}]");
        assert_eq!(
            text(js_json_stringify_full(element, null, 1.0)),
            "[\n 1,\n {}\n]"
        );
    }
}
