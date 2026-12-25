//! Every reader of bytes here returns the bytes of its argument or throws: an
//! empty copy in place of an error would be used like real bytes.
use super::*;
use perry_runtime::exception::catch_js_throw;

const LENGTH: usize = 20;

fn boxed<T>(cell: *const T) -> f64 {
    f64::from_bits(JSValue::pointer(cell.cast()).bits())
}

/// The value kinds that hold no bytes to read as data.
fn other_kinds() -> [(&'static str, f64); 7] {
    [
        ("object", boxed(js_object_alloc(0, 0))),
        ("array", boxed(perry_runtime::array::js_array_alloc(0))),
        ("map", boxed(perry_runtime::map::js_map_alloc(0))),
        ("number", 20.0),
        ("true", f64::from_bits(TAG_TRUE)),
        ("null", f64::from_bits(JSValue::null().bits())),
        ("undefined", f64::from_bits(JSValue::undefined().bits())),
    ]
}

#[test]
fn a_reader_returns_the_bytes_or_throws() {
    crate::test_runtime::initialize();
    let data = || boxed(unsafe { alloc_uint8array_from_slice(&[7; LENGTH]) });
    assert_eq!(unsafe { bytes_from_jsvalue(data().to_bits()) }, [7; LENGTH]);
    for (name, value) in other_kinds() {
        assert!(
            catch_js_throw(|| unsafe { bytes_from_jsvalue(value.to_bits()) }).is_err(),
            "bytes_from_jsvalue, {name}"
        );
    }

    let algorithm = |value: f64| unsafe {
        let object = js_object_alloc(0, 1);
        let member = perry_runtime::js_string_from_bytes(b"iv".as_ptr(), 2);
        js_object_set_field_by_name(object, member, value);
        boxed(object).to_bits()
    };
    let text = perry_runtime::js_string_from_bytes([b'a'; LENGTH].as_ptr(), LENGTH as u32);
    let text = f64::from_bits(JSValue::string_ptr(text).bits());
    let read = |value: f64| {
        let algorithm = algorithm(value);
        catch_js_throw(|| unsafe { object_field_bytes(algorithm, b"iv") })
    };
    assert_eq!(read(data()).unwrap().as_deref(), Some(&[7; LENGTH][..]));
    let empty = boxed(unsafe { alloc_uint8array_from_slice(&[]) });
    assert_eq!(read(empty).unwrap().as_deref(), Some(&[][..]));
    for (name, value) in other_kinds().into_iter().chain([("string", text)]) {
        if name == "undefined" {
            assert_eq!(read(value).unwrap(), None);
            let algorithm = algorithm(value);
            assert!(catch_js_throw(|| unsafe {
                required_field_bytes(algorithm, b"iv", "AeadParams")
            })
            .is_err());
        } else {
            assert!(read(value).is_err(), "object_field_bytes, {name}");
        }
    }
}
