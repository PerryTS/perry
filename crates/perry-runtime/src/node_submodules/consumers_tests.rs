use super::*;
use std::sync::atomic::AtomicUsize;

static FAKE_READS: AtomicUsize = AtomicUsize::new(0);

unsafe extern "C" fn fake_reader_read(_reader: f64) -> *mut crate::Promise {
    FAKE_READS.fetch_add(1, Ordering::Relaxed);
    crate::promise::js_promise_new()
}

fn object_value(class_id: u32) -> f64 {
    let proto = crate::value::js_nanbox_pointer(crate::object::js_object_alloc(0, 0) as i64);
    if class_id == 0 {
        return proto;
    }
    unsafe { crate::native_payload::js_perry_slots_object_alloc(class_id, proto, 3) }
}

#[test]
fn only_native_readers_take_the_registered_read() {
    let saved = STREAM_CONSUMER_READER_READ.swap(fake_reader_read as *mut (), Ordering::AcqRel);
    FAKE_READS.store(0, Ordering::Relaxed);

    // A plain `{ read() {} }` reader keeps its own JavaScript `read()`.
    assert!(registered_reader_read_promise(object_value(0)).is_none());
    assert_eq!(FAKE_READS.load(Ordering::Relaxed), 0);

    for class_id in [
        crate::native_class_ids::WEB_RS_DEFAULT_READER,
        crate::native_class_ids::WEB_RS_BYOB_READER,
    ] {
        assert!(registered_reader_read_promise(object_value(class_id)).is_some());
    }
    assert_eq!(FAKE_READS.load(Ordering::Relaxed), 2);

    STREAM_CONSUMER_READER_READ.store(saved, Ordering::Release);
}
