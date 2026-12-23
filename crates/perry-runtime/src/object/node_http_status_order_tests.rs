//! STREAMB2. Q2: an out-of-order fill of the response layout's optional
//! `statusMessage` (after `statusCode`, node's `writeHead` order) steps the
//! response to the fill-last sibling key list: no overflow, every key at its
//! slot, the payload slot still the runtime base's, and node's key order.
//! Q1: `state.readingMore = v` on a state whose shape proves the sealed
//! `%ReadableStatePrototype%` setter is that setter's action.
use super::*;
use crate::value::{POINTER_MASK, POINTER_TAG, STRING_TAG};

fn on_a_fresh_thread(body: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(body)
        .expect("spawn status-order test thread")
        .join()
        .expect("status-order test thread panicked");
}

unsafe fn key(name: &str) -> *const crate::StringHeader {
    let hash = crate::object::key_bytes_hash(name.as_ptr(), name.len());
    crate::string::js_string_pool_atom(name.as_ptr(), name.len() as u32, hash, 0)
        as *const crate::StringHeader
}

unsafe fn get(obj: usize, name: &str) -> u64 {
    let boxed = f64::from_bits(POINTER_TAG | obj as u64);
    crate::proxy::js_reflect_get(boxed, f64::from_bits(STRING_TAG | key(name) as u64), boxed)
        .to_bits()
}

unsafe fn set(obj: usize, name: &str, value: f64) {
    crate::object::js_object_set_field_by_name(obj as *mut ObjectHeader, key(name), value);
}

/// `Object.keys(obj)`, filtered to the names containing `status`.
unsafe fn status_keys(obj: usize) -> Vec<String> {
    let keys = crate::object::js_object_keys(obj as *const ObjectHeader);
    let mut out = Vec::new();
    for i in 0..crate::array::js_array_length(keys) {
        let value = JSValue::from_bits(crate::array::js_array_get_f64_unchecked(keys, i).to_bits());
        let mut sso = [0u8; crate::value::SHORT_STRING_MAX_LEN];
        let name = crate::string::js_string_key_bytes(value, &mut sso)
            .map(|b| String::from_utf8_lossy(b).into_owned())
            .unwrap_or_default();
        if name.contains("status") {
            out.push(name);
        }
    }
    out
}

fn word(obj: usize) -> u32 {
    unsafe { (*(obj as *const ObjectHeader)).parent_class_id }
}

#[test]
fn an_out_of_order_status_fill_steps_to_the_fill_last_sibling() {
    on_a_fresh_thread(|| unsafe {
        static FAMILY: crate::native_payload::NativePayloadFamily =
            crate::native_payload::NativePayloadFamily {
                class_id: crate::native_class_ids::HTTP_SERVER_RESPONSE,
                links_owner: false,
                name: "ServerResponse",
                constructor_export: None,
                constructor_length: 0,
                install_prototype: no_methods,
            };
        fn no_methods(_: &mut crate::native_payload::PayloadPrototype) {}
        let _no_move = crate::gc::GcSuppressScope::new();
        let layout = crate::object::runtime_layouts::SERVER_RESPONSE::WORD;
        let proto = super::ensure_http_prototype(super::HttpProto::ServerResponse);
        let birth = || {
            let req = crate::object::js_object_create(f64::from_bits(crate::value::TAG_NULL));
            let res = super::js_node_http_server_response_birth(proto, req);
            assert!(crate::native_payload::payload_cell_of_value(res).is_none());
            assert_eq!(js_node_http_response_layout_receiver(res), 0);
            assert!(crate::native_payload::attach_to_object(
                res, &FAMILY, 7u64, 0
            ));
            assert_eq!(js_node_http_response_layout_receiver(res), 1);
            (res.to_bits() & POINTER_MASK) as usize
        };

        // statusMessage then statusCode: both in layout order, in place.
        let a = birth();
        assert_eq!(word(a), layout);
        set(a, "statusMessage", 1.0);
        set(a, "statusCode", 202.0);
        assert_eq!(word(a), layout, "in-order fills keep the layout word");
        assert_eq!(status_keys(a), ["statusMessage", "statusCode"]);

        // statusCode then statusMessage (node's writeHead order): the second
        // fill has a later key present and steps to the fill-last sibling.
        let b = birth();
        let cell = crate::native_payload::payload_cell_of_object(b as *const ObjectHeader);
        assert!(cell.is_some());
        set(b, "statusCode", 201.0);
        assert_eq!(word(b), layout, "statusCode alone is in order");
        set(b, "statusMessage", 2.0);
        assert!(
            !crate::object::overflow::has_overflow(b as *const ObjectHeader),
            "the out-of-order fill takes no overflow"
        );
        let sibling = word(b);
        assert_ne!(sibling, layout, "the fill moves to the sibling key list");
        assert!(!crate::object::layout_desc::word_is_shadowed(sibling));
        assert_eq!(status_keys(b), ["statusCode", "statusMessage"]);
        assert_eq!(get(b, "statusCode"), 201.0f64.to_bits());
        assert_eq!(get(b, "statusMessage"), 2.0f64.to_bits());
        assert_eq!(
            crate::object::shapes::runtime_base_of_word(sibling),
            layout,
            "every layout key keeps its slot: the response layout is the base"
        );
        assert_eq!(
            crate::native_payload::payload_cell_of_object(b as *const ObjectHeader),
            cell,
            "the payload is read from the base layout's slot"
        );
        // A write to a present key stays a slot write on the sibling.
        set(b, "statusCode", 404.0);
        assert_eq!(word(b), sibling);
        assert_eq!(get(b, "statusCode"), 404.0f64.to_bits());

        // The next response in the same order follows the edge.
        let c = birth();
        set(c, "statusCode", 200.0);
        set(c, "statusMessage", 3.0);
        assert_eq!(word(c), sibling, "the fill-last edge names the same shape");
        assert!(!crate::object::overflow::has_overflow(
            c as *const ObjectHeader
        ));

        // Delete, then re-add: the key enumerates last again.
        assert_eq!(
            crate::object::delete_rest::js_object_delete_field(
                c as *mut ObjectHeader,
                key("statusCode")
            ),
            1
        );
        assert_eq!(status_keys(c), ["statusMessage"]);
        set(c, "statusCode", 500.0);
        assert_eq!(status_keys(c), ["statusMessage", "statusCode"]);
        assert_eq!(get(c, "statusCode"), 500.0f64.to_bits());
    });
}

#[test]
fn incoming_reads_the_current_state_after_the_socket_getter() {
    extern "C" fn hwm(_: *const ClosureHeader, this: crate::closure::JsThis) -> f64 {
        unsafe {
            let socket = (this.as_f64().to_bits() & POINTER_MASK) as usize;
            let request = JSValue::from_bits(get(socket, "request"));
            if !request.is_pointer() {
                return -1.0;
            }
            let state = f64::from_bits(get(socket, "replacement"));
            set(
                request.as_pointer::<ObjectHeader>() as usize,
                "_readableState",
                state,
            );
            let calls = f64::from_bits(get(socket, "calls"));
            set(socket, "calls", calls + 1.0);
            8765.0
        }
    }

    on_a_fresh_thread(|| unsafe {
        let _no_move = crate::gc::GcSuppressScope::new();
        let request = js_node_http_incoming_message_create(undefined());
        let replacement = crate::object::js_object_alloc(0, 0);
        let proto = crate::object::js_object_alloc(0, 0);
        let getter = crate::closure::js_closure_alloc(crate::fn_info!(hwm, 0), 0);
        crate::object::descriptor_state::set_builtin_accessor_descriptor(
            proto as usize,
            "readableHighWaterMark".to_string(),
            crate::object::AccessorDescriptor {
                get: crate::value::js_nanbox_pointer(getter as i64).to_bits(),
                set: 0,
            },
            crate::object::PropertyAttrs::new(false, false, true),
        );
        let socket = crate::object::js_object_create(boxed(proto));
        let addr = (socket.to_bits() & POINTER_MASK) as usize;
        set(addr, "request", request);
        set(addr, "replacement", boxed(replacement));
        set(addr, "calls", 0.0);
        js_node_http_incoming_message_init(request, socket);
        assert_eq!(get(addr, "calls"), 1.0f64.to_bits());
        assert_eq!(
            get(replacement as usize, "highWaterMark"),
            8765.0f64.to_bits()
        );
        assert_eq!(
            get(replacement as usize, "readingMore"),
            crate::value::TAG_TRUE
        );
    });
}

#[test]
fn reading_more_on_a_sealed_state_is_the_intrinsic_setter() {
    on_a_fresh_thread(|| unsafe {
        let _no_move = crate::gc::GcSuppressScope::new();
        let read = |object, bytes: &'static [u8]| {
            crate::runtime_state_key::NamedStateKey {
                bytes,
                hash: crate::runtime_state_key::const_key_hash(bytes),
                memo: None,
            }
            .read_value(object)
        };
        crate::object::native_module_registry::js_nm_install_stream();
        let receiver = boxed(crate::object::js_object_alloc(0, 0));
        let proto = crate::node_stream::stream_prototype_value("Readable");
        crate::object::prototype_chain::object_set_static_prototype(
            (receiver.to_bits() & POINTER_MASK) as usize,
            proto.to_bits(),
        );
        let socket = boxed(crate::object::js_object_alloc(0, 1));
        js_node_http_incoming_message_init(receiver, socket);
        let state = read(receiver, b"_readableState");
        let state_obj = (state.to_bits() & POINTER_MASK) as usize;
        assert_eq!(
            word(state_obj),
            crate::object::runtime_layouts::READABLE_STATE::WORD
        );
        assert_eq!(
            read(state, b"readingMore").to_bits(),
            crate::value::TAG_TRUE
        );
        let state_proto =
            crate::object::shapes::object_prototype_word(state_obj as *const ObjectHeader);
        let proto_obj = (state_proto & POINTER_MASK) as usize;
        assert_eq!(
            word(proto_obj),
            crate::object::runtime_layouts::READABLE_STATE_PROTO::WORD,
            "%ReadableStatePrototype% keeps its declared layout when sealed"
        );
        // The sealed chain proves the setter: its action, no [[Set]] walk.
        assert!(crate::node_stream::set_reading_more_on_sealed_state(
            state,
            f64::from_bits(crate::value::TAG_FALSE)
        ));
        assert_eq!(
            read(state, b"readingMore").to_bits(),
            crate::value::TAG_FALSE
        );
        assert!(crate::node_stream::set_reading_more_on_sealed_state(
            state, 1.0
        ));
        assert_eq!(
            read(state, b"readingMore").to_bits(),
            crate::value::TAG_TRUE
        );

        // An own key added to the state leaves the layout word: no proof.
        let state2_receiver = boxed(crate::object::js_object_alloc(0, 0));
        crate::object::prototype_chain::object_set_static_prototype(
            (state2_receiver.to_bits() & POINTER_MASK) as usize,
            proto.to_bits(),
        );
        js_node_http_incoming_message_init(state2_receiver, socket);
        let state2 = read(state2_receiver, b"_readableState");
        let state2_obj = (state2.to_bits() & POINTER_MASK) as usize;
        set(state2_obj, "streamb2Own", 1.0);
        assert_ne!(
            word(state2_obj),
            crate::object::runtime_layouts::READABLE_STATE::WORD
        );
        assert!(!crate::node_stream::set_reading_more_on_sealed_state(
            state2, 1.0
        ));

        // A program write to the prototype sets its shadow bit: the proof
        // is gone and the caller makes the ordinary [[Set]].
        set(proto_obj, "streamb2ProtoKey", 1.0);
        assert!(crate::object::layout_desc::word_is_shadowed(word(
            proto_obj
        )));
        assert!(!crate::node_stream::set_reading_more_on_sealed_state(
            state,
            f64::from_bits(crate::value::TAG_FALSE)
        ));
        crate::runtime_state_key::js_runtime_state_key_set(
            state,
            b"readingMore".as_ptr(),
            11,
            f64::from_bits(crate::value::TAG_FALSE),
        );
        assert_eq!(
            read(state, b"readingMore").to_bits(),
            crate::value::TAG_FALSE
        );
    });
}

/// An object on a slot-permuted sibling list whose ordered overflow then
/// takes a key the layout does not name: a table entry's position is not its
/// key's slot, and every by-key store and read after that must still meet at
/// the key's own slot.
#[test]
fn an_ordered_overflow_over_a_permuted_list_stores_by_key_not_by_position() {
    on_a_fresh_thread(|| unsafe {
        let _no_move = crate::gc::GcSuppressScope::new();
        let proto = super::ensure_http_prototype(super::HttpProto::ServerResponse);
        let slot_of = |obj: usize, name: &str| {
            let record =
                crate::object::shapes::object_shape_record(obj as *const ObjectHeader).unwrap();
            let keys = record.keys_view();
            let pos = crate::object::keys_find_property_slot_by_bytes(
                keys,
                record.logical_key_count(),
                name.as_bytes(),
            )
            .unwrap();
            (pos, keys.storage_slot(pos))
        };
        let raw = |obj: usize, slot: u32| {
            *((obj as *const u8)
                .add(std::mem::size_of::<ObjectHeader>())
                .cast::<u64>()
                .add(slot as usize))
        };
        let birth = || {
            let req = crate::object::js_object_create(f64::from_bits(crate::value::TAG_NULL));
            let res = super::js_node_http_server_response_birth(proto, req);
            let obj = (res.to_bits() & POINTER_MASK) as usize;
            set(obj, "statusCode", 201.0);
            set(obj, "statusMessage", 2.0);
            let (pos, slot) = slot_of(obj, "statusCode");
            assert_ne!(pos, slot, "the sibling list is slot-permuted");
            set(obj, "zzUnnamed", 3.0);
            // A response extends its key list; the ordered overflow over the
            // permuted list is what this test is about.
            crate::object::overflow::ensure(obj as *mut ObjectHeader);
            assert!(crate::object::overflow::has_overflow(
                obj as *const ObjectHeader
            ));
            obj
        };
        let check = |obj: usize, step: &str, code: f64, message: f64, extra: f64| {
            for (name, want) in [("statusCode", code), ("statusMessage", message)] {
                let (_, slot) = slot_of(obj, name);
                assert_eq!(raw(obj, slot), want.to_bits(), "{step}: slot of {name}");
                assert_eq!(get(obj, name), want.to_bits(), "{step}: read of {name}");
                assert_eq!(
                    crate::object::js_object_get_own_field_or_undef(
                        f64::from_bits(POINTER_TAG | obj as u64),
                        name.as_ptr(),
                        name.len(),
                    )
                    .to_bits(),
                    want.to_bits(),
                    "{step}: own-field read of {name}"
                );
            }
            assert_eq!(get(obj, "zzUnnamed"), extra.to_bits(), "{step}: extra");
        };
        let define = |obj: usize, name: &str, value: f64| {
            crate::object::object_ops::define_property_force_store_value(
                obj as *mut ObjectHeader,
                key(name),
                value,
            );
        };

        let a = birth();
        check(a, "filled", 201.0, 2.0, 3.0);
        define(a, "statusCode", 404.0);
        check(a, "define first", 404.0, 2.0, 3.0);
        define(a, "statusMessage", 5.0);
        check(a, "define second", 404.0, 5.0, 3.0);
        define(a, "zzUnnamed", 6.0);
        check(a, "define extra", 404.0, 5.0, 6.0);

        // Attributes and integrity change the entry, never the slot.
        crate::object::key_attrs::apply_edits(
            a as *mut ObjectHeader,
            &[crate::object::key_attrs::AttrsEdit::Data(
                b"statusCode",
                0x05,
            )],
        );
        define(a, "statusCode", 405.0);
        check(a, "hidden", 405.0, 5.0, 6.0);
        crate::object::js_object_freeze(f64::from_bits(POINTER_TAG | a as u64));
        check(a, "frozen", 405.0, 5.0, 6.0);

        // The copy of every own field reads by key as well.
        let copy = crate::object::js_object_create(f64::from_bits(crate::value::TAG_NULL));
        crate::object::js_object_copy_own_fields(
            (copy.to_bits() & POINTER_MASK) as i64,
            f64::from_bits(POINTER_TAG | a as u64),
        );
        let copy = (copy.to_bits() & POINTER_MASK) as usize;
        assert_eq!(get(copy, "statusCode"), 405.0f64.to_bits());
        assert_eq!(get(copy, "statusMessage"), 5.0f64.to_bits());

        // The record writer of the native interface finds its key by bytes.
        let c = birth();
        let record = |name: &str, value: f64| {
            crate::object::js_object_record_set_by_bytes(
                c as *mut ObjectHeader,
                name.as_ptr(),
                name.len(),
                crate::JSValue::from_bits(value.to_bits()),
            )
        };
        assert_eq!(record("statusCode", 301.0), 1);
        check(c, "record first", 301.0, 2.0, 3.0);
        assert_eq!(record("zzUnnamed", 9.0), 1);
        check(c, "record extra", 301.0, 2.0, 9.0);

        // A store by slot number into a deleted key's hole adds that slot's
        // key again, not the key whose list position is the number.
        let d = birth();
        let (_, slot) = slot_of(d, "statusMessage");
        crate::object::js_object_delete_field(d as *mut ObjectHeader, key("statusMessage"));
        crate::object::js_object_set_field(
            d as *mut ObjectHeader,
            slot,
            crate::JSValue::from_bits(8.0f64.to_bits()),
        );
        check(d, "hole by slot", 201.0, 8.0, 3.0);

        // A deleted key defined again keeps its slot, its neighbour its value.
        let b = birth();
        crate::object::js_object_delete_field(b as *mut ObjectHeader, key("statusMessage"));
        set(b, "statusMessage", 7.0);
        define(b, "statusCode", 500.0);
        check(b, "re-added", 500.0, 7.0, 3.0);
    });
}
