use super::*;

#[test]
fn incoming_initializer_fills_readable_state_and_socket_options() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    let read = |object, bytes: &'static [u8]| {
        crate::runtime_state_key::NamedStateKey {
            bytes,
            hash: crate::runtime_state_key::const_key_hash(bytes),
            memo: None,
        }
        .read_value(object)
    };
    unsafe {
        crate::object::native_module_registry::js_nm_install_stream();
        let receiver = boxed(crate::object::js_object_alloc(0, 0));
        let proto = crate::node_stream::stream_prototype_value("Readable");
        crate::object::prototype_chain::object_set_static_prototype(
            (receiver.to_bits() & crate::value::POINTER_MASK) as usize,
            proto.to_bits(),
        );
        let socket = boxed(crate::object::js_object_alloc(0, 1));
        crate::runtime_state_key::js_runtime_state_key_set(
            socket,
            b"readableHighWaterMark".as_ptr(),
            21,
            1234.0,
        );
        js_node_http_incoming_message_init(receiver, socket);
        let state = read(receiver, b"_readableState");
        assert!(JSValue::from_bits(state.to_bits()).is_pointer());
        assert_eq!(read(state, b"highWaterMark"), 1234.0);
        assert_eq!(
            read(state, b"readingMore").to_bits(),
            crate::value::TAG_TRUE
        );
        assert_eq!(read(receiver, b"socket").to_bits(), socket.to_bits());
        assert_eq!(read(receiver, b"client").to_bits(), socket.to_bits());
        assert_eq!(
            read(receiver, b"complete").to_bits(),
            crate::value::TAG_FALSE
        );
        let marker = boxed(crate::object::js_object_alloc(0, 0));
        for hwm in [marker, undefined()] {
            crate::runtime_state_key::js_runtime_state_key_set(
                socket,
                b"readableHighWaterMark".as_ptr(),
                b"readableHighWaterMark".len(),
                hwm,
            );
            let req = js_node_http_incoming_message_create(undefined());
            js_node_http_incoming_message_init(req, socket);
            let state = read(req, b"_readableState");
            assert_eq!(read(state, b"highWaterMark").to_bits(), hwm.to_bits());
        }
    }
}
