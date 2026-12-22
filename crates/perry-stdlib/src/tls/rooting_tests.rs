//! The options paths hold JS values across allocations. Each test collects at
//! one of those allocations and checks what the caller holds afterwards.
use super::*;
use perry_runtime::closure::js_closure_alloc;
use perry_runtime::gc;
use std::cell::Cell;

const KEY: &str =
    include_str!("../../../../tests/parity/node-suite/tls/fixtures/localhost-key.pem");
const CERT: &str =
    include_str!("../../../../tests/parity/node-suite/tls/fixtures/localhost-cert.pem");

thread_local! {
    static POINT: Cell<Option<Point>> = const { Cell::new(None) };
}

pub(super) fn collection_point(point: Point) {
    if POINT.get() == Some(point) {
        POINT.set(None);
        gc::gc_collect_minor();
    }
}

/// Runs `call` on a young object and collects at `point`. The object must have
/// moved, or the test proves nothing.
fn moving_test(point: Point, value: f64, call: impl FnOnce(f64)) {
    struct Restore(i32);
    impl Drop for Restore {
        fn drop(&mut self) {
            POINT.set(None);
            gc::js_gc_write_barriers_emitted(0);
            gc::js_gc_force_evacuation_test_override(self.0);
        }
    }
    let _restore = Restore(gc::js_gc_force_evacuation_test_override(1));
    gc::js_gc_write_barriers_emitted(1);
    let scope = RuntimeHandleScope::new();
    let witness = scope.root_nanbox_f64(value);
    POINT.set(Some(point));
    call(value);
    assert!(
        POINT.get().is_none(),
        "the collection point was not reached"
    );
    assert_ne!(value.to_bits(), witness.get_nanbox_f64().to_bits());
}

unsafe fn object(fields: &[(&str, f64)]) -> f64 {
    let scope = RuntimeHandleScope::new();
    let object = scope.root_nanbox_f64(js_nanbox_pointer(js_object_alloc(0, 0) as i64));
    let values: Vec<_> = fields
        .iter()
        .map(|(name, value)| (name, scope.root_nanbox_f64(*value)))
        .collect();
    for (name, value) in values {
        let key = scope.root_string_ptr(js_string_from_bytes(name.as_ptr(), name.len() as u32));
        let address = pointer_addr(object.get_nanbox_f64()).unwrap() as *mut ObjectHeader;
        key.with_const_ptr(|key| js_object_set_field_by_name(address, key, value.get_nanbox_f64()));
    }
    object.get_nanbox_f64()
}

unsafe fn text_object(fields: &[(&str, &str)]) -> f64 {
    let scope = RuntimeHandleScope::new();
    let values: Vec<_> = fields
        .iter()
        .map(|(name, text)| (*name, scope.root_nanbox_f64(nanbox_str(text))))
        .collect();
    let fields: Vec<_> = values
        .iter()
        .map(|(name, value)| (*name, value.get_nanbox_f64()))
        .collect();
    object(&fields)
}

#[test]
fn an_option_is_read_from_the_moved_object() {
    let _owner = turnloop_server_tests::own_the_loop_and_the_tls_event_queue();
    gc::gc_init();
    unsafe {
        let options = text_object(&[("servername", "a.long.host.example")]);
        moving_test(Point::FieldKey, options, |options| {
            let value = object_field(options, "servername");
            assert_eq!(
                value_to_string(value).as_deref(),
                Some("a.long.host.example")
            );
        });
    }
}

#[test]
fn the_private_key_is_read_after_the_certificate_moved_the_options() {
    let _owner = turnloop_server_tests::own_the_loop_and_the_tls_event_queue();
    gc::gc_init();
    unsafe {
        let options = text_object(&[("cert", CERT), ("key", KEY)]);
        moving_test(Point::ConfigCert, options, |options| {
            let built = build_server_config_from_options(options, ClientAuth::default());
            assert_eq!(built.err(), None);
        });
    }
}

extern "C" fn callback(_: *const ClosureHeader, _: perry_runtime::closure::JsThis) -> f64 {
    undefined()
}

fn callback_value() -> f64 {
    let closure = js_closure_alloc(perry_runtime::fn_info!(callback, 0; with_declared(0)), 1);
    js_nanbox_pointer(closure as i64)
}

#[test]
fn a_server_keeps_its_callbacks_and_listener_when_they_move() {
    let _owner = turnloop_server_tests::own_the_loop_and_the_tls_event_queue();
    gc::gc_init();
    unsafe {
        let scope = RuntimeHandleScope::new();
        let sni = scope.root_nanbox_f64(callback_value());
        let alpn = scope.root_nanbox_f64(callback_value());
        let listener = scope.root_nanbox_f64(callback_value());
        let options = object(&[
            ("SNICallback", sni.get_nanbox_f64()),
            ("ALPNCallback", alpn.get_nanbox_f64()),
        ]);
        moving_test(Point::CreateServer, options, |options| {
            let id = js_tls_create_server(
                options.to_bits() as i64,
                listener.get_nanbox_f64().to_bits() as i64,
            );
            let address = |value: f64| pointer_addr(value).unwrap() as i64;
            let stored = servers()
                .lock()
                .unwrap()
                .remove(&id)
                .map(|server| (server.sni_callback, server.alpn_callback));
            let heard = has_listener(id, address(listener.get_nanbox_f64()), false);
            clear_listeners(id);
            assert_eq!(
                stored,
                Some((
                    address(sni.get_nanbox_f64()),
                    address(alpn.get_nanbox_f64())
                ))
            );
            assert!(heard, "the listener address is stale");
        });
    }
}

#[test]
fn an_sni_error_is_read_after_the_hostname_copy_moved_it() {
    let _owner = turnloop_server_tests::own_the_loop_and_the_tls_event_queue();
    gc::gc_init();
    unsafe {
        let scope = RuntimeHandleScope::new();
        let undefined_bits = TAG_UNDEFINED_BITS as i64;
        let id = js_tls_create_server(undefined_bits, undefined_bits);
        let host = scope.root_nanbox_f64(nanbox_str("sni.example"));
        let error = scope.root_nanbox_f64(text_object(&[("message", "no such certificate")]));
        let completion = js_closure_alloc(
            perry_runtime::fn_info!(tls_sni_completion, 2; with_declared(2)),
            2,
        );
        perry_runtime::closure::closure_set_capture_word(completion, 0, id);
        perry_runtime::closure::js_closure_set_capture_f64(completion, 1, host.get_nanbox_f64());
        moving_test(Point::SniHostname, error.get_nanbox_f64(), |error| {
            tls_sni_completion(
                completion,
                perry_runtime::closure::plain_call_receiver(),
                error,
                undefined(),
            );
            let server = servers().lock().unwrap().remove(&id).unwrap();
            assert_eq!(
                server.sni_errors.get("sni.example").map(String::as_str),
                Some("no such certificate")
            );
        });
    }
}
