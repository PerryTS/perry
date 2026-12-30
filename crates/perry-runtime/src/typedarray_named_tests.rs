use super::*;

struct Reset(u8);
impl Drop for Reset {
    fn drop(&mut self) {
        PERRY_TYPED_NAMED_PROPS_INVALIDATED.store(self.0, Ordering::Relaxed);
    }
}
fn pristine() -> Reset {
    Reset(PERRY_TYPED_NAMED_PROPS_INVALIDATED.swap(0, Ordering::Relaxed))
}
fn boxed(addr: usize) -> JSValue {
    JSValue::pointer(addr as *mut u8)
}

#[test]
fn byte_owner_and_offset_view_have_a_positive_metadata_leaf() {
    let _reset = pristine();
    unsafe {
        let b = crate::buffer::js_buffer_alloc(12, 0);
        let view = crate::buffer::js_buffer_slice(b, 3, 9);
        assert_eq!(try_get(boxed(b as usize), b"length"), Some(12.0));
        assert_eq!(try_get(boxed(view as usize), b"length"), Some(6.0));
        assert_eq!(try_get(boxed(view as usize), b"byteLength"), Some(6.0));
        assert_eq!(try_get(boxed(view as usize), b"byteOffset"), Some(3.0));
        assert_eq!(try_get(boxed(b as usize), b"other"), None);
    }
}

#[test]
fn own_metadata_withdraws_the_leaf_before_publication() {
    let _reset = pristine();
    unsafe {
        let b = crate::buffer::js_buffer_alloc(12, 0);
        assert_eq!(try_get(boxed(b as usize), b"length"), Some(12.0));
        crate::buffer::buffer_define_own_data_prop(b as usize, "length", 91.0);
        assert_eq!(try_get(boxed(b as usize), b"length"), None);
        let key = crate::string::intern_ascii_literal(b"length");
        assert_eq!(get(boxed(b as usize).bits(), key), Some(91.0));
    }
}

#[test]
fn an_ordinary_object_never_receives_a_typed_metadata_leaf() {
    let _reset = pristine();
    unsafe {
        let object = crate::object::js_object_alloc(0, 0);
        assert_eq!(try_get(boxed(object as usize), b"length"), None);
        assert_eq!(try_get(JSValue::number(12.0), b"length"), None);
        assert_eq!(try_get(JSValue::null(), b"byteLength"), None);
    }
}

/// The check of a proven `length` read stops for an own `length`, an own
/// prototype and a written built-in one, and for nothing else in the bag.
#[test]
fn the_length_witness_reads_the_bag_not_the_link() {
    let _reset = pristine();
    unsafe {
        let holds = |b: *mut crate::buffer::BufferHeader| js_typed_length_witness(b as i64) == 1;
        let b = crate::buffer::js_buffer_alloc(12, 0);
        assert!(holds(b), "no bag");
        crate::buffer::ensure_buffer_ab_alias(b as usize);
        assert!(!crate::buffer::store::bag(b as usize).is_null());
        assert!(holds(b), "the materialized ArrayBuffer");
        crate::buffer::buffer_define_own_data_prop(b as usize, "note", 1.0);
        assert!(holds(b), "a property of another name");
        PERRY_TYPED_NAMED_PROPS_INVALIDATED.store(1, Ordering::Relaxed);
        assert!(!holds(b), "a written built-in prototype");
        PERRY_TYPED_NAMED_PROPS_INVALIDATED.store(0, Ordering::Relaxed);
        crate::buffer::buffer_define_own_data_prop(b as usize, "length", 3.0);
        assert!(!holds(b), "an own length");
        let c = crate::buffer::js_buffer_alloc(12, 0);
        crate::buffer::store::bag_set(
            c as usize,
            crate::buffer::store::PROTOTYPE_KEY,
            crate::value::js_nanbox_pointer(b as i64),
            true,
        );
        assert!(!holds(c), "an own prototype");
    }
}
