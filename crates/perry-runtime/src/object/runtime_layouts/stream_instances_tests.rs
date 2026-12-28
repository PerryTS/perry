use super::*;
use crate::object::layout_desc::PerryLayoutDesc;
use crate::object::*;

/// The `(atom, slot)` pairs of a descriptor, in key order.
unsafe fn slots(desc: *const PerryLayoutDesc) -> Vec<(*const StaticAtom, u32)> {
    let d = &*desc;
    (0..d.key_count as usize)
        .map(|i| {
            let key = &*d.keys.add(i);
            (key.atom, key.slot)
        })
        .collect()
}

/// Prefix stability: every key of `base` is a key of `sub` at the same slot,
/// and `sub`'s other keys take the slots after the base's.
unsafe fn extends(base: *const PerryLayoutDesc, sub: *const PerryLayoutDesc) -> Result<(), String> {
    let base = slots(base);
    let sub = slots(sub);
    for &(atom, slot) in &base {
        match sub.iter().find(|&&(a, _)| a == atom) {
            Some(&(_, s)) if s == slot => {}
            Some(&(_, s)) => return Err(format!("base slot {slot} moved to {s}")),
            None => return Err(format!("base slot {slot} missing")),
        }
    }
    for &(atom, slot) in &sub {
        if !base.iter().any(|&(a, _)| a == atom) && (slot as usize) < base.len() {
            return Err(format!("appended key takes base slot {slot}"));
        }
    }
    Ok(())
}

#[test]
fn stream_instance_layouts_are_prefix_stable() {
    crate::gc::initialize_runtime_fixture();
    let emitter = EVENT_EMITTER::desc();
    unsafe {
        for desc in [
            EVENT_EMITTER::desc(),
            LEGACY_STREAM::desc(),
            READABLE::desc(),
            WRITABLE::desc(),
            DUPLEX::desc(),
            TRANSFORM::desc(),
            PASSTHROUGH::desc(),
            INCOMING_MESSAGE::desc(),
            SERVER_RESPONSE::desc(),
        ] {
            assert_ne!(layout_id(desc), 0, "the layout registers");
            extends(emitter, desc).unwrap();
        }
        extends(READABLE::desc(), DUPLEX::desc()).unwrap();
        extends(READABLE::desc(), INCOMING_MESSAGE::desc()).unwrap();
        extends(DUPLEX::desc(), TRANSFORM::desc()).unwrap();
        extends(TRANSFORM::desc(), PASSTHROUGH::desc()).unwrap();
    }
}

runtime_atom!(
    PREFIX_STATE,
    "prefixtest_state",
    "707265666978746573745f7374617465"
);
// The emitter's keys with a subclass key enumerated between them, stored by
// position: the base keys move.
runtime_layout!(
    PREFIX_MOVED,
    untyped,
    0x7f0000b2,
    0,
    crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
    [
        NP_ATOM_U_EVENTS,
        PREFIX_STATE,
        NP_ATOM_U_EVENTS_COUNT,
        NP_ATOM_U_MAX_LISTENERS,
    ]
);

#[test]
fn prefix_stability_check_rejects_a_moved_base_slot() {
    unsafe {
        assert_eq!(
            extends(EVENT_EMITTER::desc(), PREFIX_MOVED::desc()),
            Err("base slot 1 moved to 2".to_string())
        );
    }
}

unsafe fn string(value: crate::JSValue) -> String {
    let mut sso = [0; crate::value::SHORT_STRING_MAX_LEN];
    String::from_utf8(
        crate::string::js_string_key_bytes(value, &mut sso)
            .expect("string key")
            .to_vec(),
    )
    .unwrap()
}

unsafe fn own_names(value: f64) -> Vec<String> {
    let own = js_object_get_own_property_names(value);
    let array = (own.to_bits() & crate::value::POINTER_MASK) as *mut crate::ArrayHeader;
    (0..crate::array::js_array_length(array))
        .map(|i| string(crate::array::js_array_get(array, i)))
        .collect()
}

fn undefined() -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

fn object(value: f64) -> *mut ObjectHeader {
    (value.to_bits() & crate::value::POINTER_MASK) as *mut ObjectHeader
}

#[test]
fn direct_births_are_born_on_their_layouts_in_node_order() {
    crate::gc::initialize_runtime_fixture();
    let scope = crate::gc::RuntimeHandleScope::new();
    let births: [(extern "C" fn(f64) -> f64, *const PerryLayoutDesc, &[&str]); 5] = [
        (
            crate::node_stream::js_event_emitter_object_new,
            EVENT_EMITTER::desc(),
            &["_events", "_eventsCount", "_maxListeners"],
        ),
        (
            crate::node_stream::js_node_stream_readable_new,
            READABLE::desc(),
            &["_events", "_readableState", "_maxListeners"],
        ),
        (
            crate::node_stream::js_node_stream_writable_new,
            WRITABLE::desc(),
            &["_events", "_writableState", "_maxListeners"],
        ),
        (
            crate::node_stream::js_node_stream_duplex_new,
            DUPLEX::desc(),
            &[
                "_events",
                "_readableState",
                "_writableState",
                "allowHalfOpen",
                "_maxListeners",
            ],
        ),
        (
            crate::node_stream::js_node_stream_transform_new,
            TRANSFORM::desc(),
            &[
                "_events",
                "_readableState",
                "_writableState",
                "allowHalfOpen",
                "_maxListeners",
                "_eventsCount",
            ],
        ),
    ];
    for (new, desc, names) in births {
        let value = scope.root_nanbox_f64(new(undefined()));
        unsafe {
            let obj = object(value.get_nanbox_f64());
            assert_eq!(
                (*obj).parent_class_id,
                layout_id(desc),
                "born on its layout"
            );
            assert!(!crate::object::overflow::has_overflow(obj));
            assert_eq!(own_names(value.get_nanbox_f64()), names);
            let mode = runtime_symbol_value(&NP_SYMBOL_SHAPE_MODE);
            let observed = crate::object::js_object_get_property_key(value.get_nanbox_f64(), mode);
            assert_eq!(
                observed.to_bits(),
                if desc == EVENT_EMITTER::desc() {
                    crate::value::TAG_FALSE
                } else {
                    crate::value::TAG_TRUE
                }
            );
        }
    }
}

/// A fill of an optional member appends, as node's `[[Set]]` does: in place
/// when it is the last key, else through the ordered overflow.
#[test]
fn filled_optional_members_enumerate_last() {
    crate::gc::initialize_runtime_fixture();
    let scope = crate::gc::RuntimeHandleScope::new();
    unsafe {
        let r = scope.root_nanbox_f64(crate::node_stream::js_node_stream_readable_new(undefined()));
        let count = crate::string::intern_ascii_literal(b"_eventsCount");
        js_object_set_field_by_name(object(r.get_nanbox_f64()), count, 1.0);
        assert_eq!(
            own_names(r.get_nanbox_f64()),
            ["_events", "_readableState", "_maxListeners", "_eventsCount"]
        );
        assert!(!crate::object::overflow::has_overflow(object(
            r.get_nanbox_f64()
        )));
        let read = crate::string::intern_ascii_literal(b"_read");
        js_object_set_field_by_name(object(r.get_nanbox_f64()), read, 2.0);
        assert_eq!(
            own_names(r.get_nanbox_f64()),
            [
                "_events",
                "_readableState",
                "_maxListeners",
                "_eventsCount",
                "_read"
            ]
        );
        assert_eq!(
            js_object_get_field_by_name_f64(object(r.get_nanbox_f64()), read),
            2.0
        );
    }
}

#[test]
fn legacy_stream_takes_the_emitter_birth() {
    crate::gc::initialize_runtime_fixture();
    let scope = crate::gc::RuntimeHandleScope::new();
    let ctor = scope.root_nanbox_f64(crate::object::bound_native_callable_export_value(
        "stream", "Stream",
    ));
    let proto = crate::closure::closure_get_dynamic_prop(
        (ctor.get_nanbox_u64() & crate::value::POINTER_MASK) as usize,
        "prototype",
    );
    let stream = scope.root_nanbox_f64(crate::node_stream::new_legacy_stream(proto, undefined()));
    unsafe {
        assert_eq!(
            own_names(stream.get_nanbox_f64()),
            ["_events", "_eventsCount", "_maxListeners"]
        );
        assert_eq!(
            (*object(stream.get_nanbox_f64())).parent_class_id,
            layout_id(LEGACY_STREAM::desc())
        );
        assert_eq!(
            js_object_get_prototype_of(stream.get_nanbox_f64()).to_bits(),
            proto.to_bits()
        );
    }
}

/// A prototype derived from `EventEmitter.prototype` is not the sealed one:
/// the birth takes the ordinary `init` on `Object.create(proto)`.
#[test]
fn emitter_birth_declines_a_derived_prototype() {
    crate::gc::initialize_runtime_fixture();
    let scope = crate::gc::RuntimeHandleScope::new();
    let base = crate::node_stream::event_emitter_prototype_value("EventEmitter");
    let derived = scope.root_nanbox_f64(crate::object::js_object_create(base));
    let emitter = scope.root_nanbox_f64(crate::node_stream::new_event_emitter(
        derived.get_nanbox_f64(),
        undefined(),
    ));
    unsafe {
        assert_ne!(
            (*object(emitter.get_nanbox_f64())).parent_class_id,
            layout_id(EVENT_EMITTER::desc())
        );
        assert_eq!(
            js_object_get_prototype_of(emitter.get_nanbox_f64()).to_bits(),
            derived.get_nanbox_u64()
        );
        assert_eq!(
            own_names(emitter.get_nanbox_f64()),
            ["_events", "_eventsCount", "_maxListeners"]
        );
    }
}

/// A write to a sealed prototype of the chain (its shadow bit) sends the
/// birth down the ordinary construction, with the same own keys.
#[test]
fn readable_birth_declines_a_written_chain() {
    // A fresh thread: the write stays on its own agent prototypes.
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(readable_birth_declines_a_written_chain_body)
        .unwrap()
        .join()
        .unwrap();
}

fn readable_birth_declines_a_written_chain_body() {
    crate::gc::initialize_runtime_fixture();
    let scope = crate::gc::RuntimeHandleScope::new();
    unsafe {
        let ee = scope.root_nanbox_f64(crate::node_stream::event_emitter_prototype_value(
            "EventEmitter",
        ));
        let key = crate::string::intern_ascii_literal(b"layouttest_written");
        js_object_set_field_by_name(object(ee.get_nanbox_f64()), key, 1.0);
        let r = scope.root_nanbox_f64(crate::node_stream::js_node_stream_readable_new(undefined()));
        assert_ne!(
            (*object(r.get_nanbox_f64())).parent_class_id,
            layout_id(READABLE::desc())
        );
        assert_eq!(
            own_names(r.get_nanbox_f64()),
            ["_events", "_readableState", "_maxListeners"]
        );
    }
}

#[test]
fn fresh_stream_keys_match_node_26_12_1() {
    use crate::node_stream::*;
    use crate::object::property_ops::reflect_misc::js_reflect_own_keys;
    crate::gc::initialize_runtime_fixture();
    let scope = crate::gc::RuntimeHandleScope::new();
    extern "C" fn legacy(_: f64) -> f64 {
        let ctor = crate::object::bound_native_callable_export_value("stream", "Stream");
        unsafe { crate::object::js_new_function_construct(ctor, std::ptr::null(), 0) }
    }
    let makers: [(&str, extern "C" fn(f64) -> f64); 7] = [
        ("EventEmitter", js_event_emitter_object_new),
        ("Stream", legacy),
        ("Readable", js_node_stream_readable_new),
        ("Writable", js_node_stream_writable_new),
        ("Duplex", js_node_stream_duplex_new),
        ("Transform", js_node_stream_transform_new),
        ("PassThrough", js_node_stream_passthrough_new),
    ];
    for (name, make) in makers {
        let instance = scope.root_nanbox_f64(make(undefined()));
        let keys = scope.root_raw_mut_ptr(crate::object::js_object_keys_value(
            instance.get_nanbox_f64(),
        ));
        let own = scope.root_nanbox_f64(js_reflect_own_keys(instance.get_nanbox_f64()));
        for (label, array) in [
            ("keys", keys.get_raw_mut_ptr::<crate::ArrayHeader>()),
            (
                "own",
                (own.get_nanbox_u64() & crate::value::POINTER_MASK) as *mut crate::ArrayHeader,
            ),
        ] {
            let array = scope.root_raw_mut_ptr(array);
            let mut names = Vec::new();
            for index in 0..crate::array::js_array_length(array.get_raw_mut_ptr()) {
                let v = crate::array::js_array_get_f64(array.get_raw_mut_ptr(), index);
                let text = crate::string::with_string_value_bytes(v, |b| {
                    String::from_utf8_lossy(b).into_owned()
                })
                .unwrap_or_else(|| unsafe {
                    let s =
                        crate::symbol::js_symbol_to_string(v) as *const crate::string::StringHeader;
                    string(crate::JSValue::string_ptr(s as *mut _))
                });
                names.push(text);
            }
            let expected = match (name, label) {
                ("EventEmitter", "keys") => "_events|_eventsCount|_maxListeners",
                ("EventEmitter", "own") => {
                    "_events|_eventsCount|_maxListeners|Symbol(shapeMode)|Symbol(kCapture)"
                }
                ("Stream", "keys") => "_events|_eventsCount|_maxListeners",
                ("Stream", "own") => {
                    "_events|_eventsCount|_maxListeners|Symbol(shapeMode)|Symbol(kCapture)"
                }
                ("Readable", "keys") => "_events|_readableState|_maxListeners",
                ("Readable", "own") => {
                    "_events|_readableState|_maxListeners|Symbol(shapeMode)|Symbol(kCapture)"
                }
                ("Writable", "keys") => "_events|_writableState|_maxListeners",
                ("Writable", "own") => {
                    "_events|_writableState|_maxListeners|Symbol(shapeMode)|Symbol(kCapture)"
                }
                ("Duplex", "keys") => {
                    "_events|_readableState|_writableState|allowHalfOpen|_maxListeners"
                }
                ("Duplex", "own") => {
                    "_events|_readableState|_writableState|allowHalfOpen|_maxListeners|Symbol(shapeMode)|Symbol(kCapture)"
                }
                ("Transform", "keys") => {
                    "_events|_readableState|_writableState|allowHalfOpen|_maxListeners|_eventsCount"
                }
                ("Transform", "own") => {
                    "_events|_readableState|_writableState|allowHalfOpen|_maxListeners|_eventsCount|Symbol(shapeMode)|Symbol(kCapture)|Symbol(kCallback)"
                }
                ("PassThrough", "keys") => {
                    "_events|_readableState|_writableState|allowHalfOpen|_maxListeners|_eventsCount"
                }
                ("PassThrough", "own") => {
                    "_events|_readableState|_writableState|allowHalfOpen|_maxListeners|_eventsCount|Symbol(shapeMode)|Symbol(kCapture)|Symbol(kCallback)"
                }
                _ => unreachable!(),
            };
            assert_eq!(names.join("|"), expected, "{name} {label}");
        }
    }
}

#[test]
fn http_constructors_copy_the_live_capture_symbol() {
    use crate::object::node_http_prototypes as http;
    crate::gc::initialize_runtime_fixture();
    let scope = crate::gc::RuntimeHandleScope::new();
    let default = scope.root_nanbox_f64(crate::node_stream::event_emitter_prototype_value(
        "EventEmitter",
    ));
    let key = runtime_symbol_value(&NP_SYMBOL_K_CAPTURE);
    let marker = scope.root_nanbox_f64(crate::object::js_object_create(f64::from_bits(
        crate::value::TAG_NULL,
    )));
    unsafe {
        let saved = scope.root_nanbox_f64(crate::object::js_object_get_property_key(
            default.get_nanbox_f64(),
            key,
        ));
        crate::object::js_object_set_property_key(
            default.get_nanbox_f64(),
            key,
            marker.get_nanbox_f64(),
        );
        let req = scope.root_nanbox_f64(http::js_node_http_incoming_message_create(undefined()));
        http::js_node_http_incoming_message_init(req.get_nanbox_f64(), undefined());
        let res = scope.root_nanbox_f64(http::js_node_http_server_response_birth(
            undefined(),
            req.get_nanbox_f64(),
        ));
        crate::object::js_object_set_property_key(
            default.get_nanbox_f64(),
            key,
            saved.get_nanbox_f64(),
        );
        for v in [&req, &res] {
            let capture = crate::object::js_object_get_property_key(v.get_nanbox_f64(), key);
            assert_eq!(capture.to_bits(), marker.get_nanbox_u64());
            let mode = runtime_symbol_value(&NP_SYMBOL_SHAPE_MODE);
            assert_eq!(
                crate::object::js_object_get_property_key(v.get_nanbox_f64(), mode).to_bits(),
                crate::value::TAG_TRUE
            );
        }
    }
}

#[test]
fn emitter_layout_before_initialization_preserves_program_key_order() {
    crate::gc::initialize_runtime_fixture();
    let scope = crate::gc::RuntimeHandleScope::new();
    let _ctor = scope.root_nanbox_f64(crate::node_stream::js_event_emitter_object_new(undefined()));
    unsafe {
        let obj = scope.root_raw_mut_ptr(crate::object::layout_desc::perry_alloc_layout(
            EVENT_EMITTER::desc(),
        ));
        let boxed =
            || crate::value::js_nanbox_pointer(obj.get_raw_mut_ptr::<ObjectHeader>() as i64);
        assert!(own_names(boxed()).is_empty(), "{:?}", own_names(boxed()));
        for name in [
            b"first".as_slice(),
            b"_maxListeners",
            b"_events",
            b"_eventsCount",
        ] {
            let key = crate::string::intern_ascii_literal(name);
            js_object_set_field_by_name(obj.get_raw_mut_ptr::<ObjectHeader>(), key, 7.0);
        }
        assert_eq!(
            own_names(boxed()),
            ["first", "_maxListeners", "_events", "_eventsCount"]
        );
    }
}
