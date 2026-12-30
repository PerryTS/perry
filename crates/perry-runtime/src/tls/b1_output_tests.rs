use super::*;
use perry_codec::base64::Engine;

#[test]
fn secure_context_factory_and_constructor_share_registered_prototype() {
    crate::gc::gc_init();
    crate::object::static_shapes::js_shape_run_static_seed();
    let scope = crate::gc::RuntimeHandleScope::new();
    let constructor = scope.root_nanbox_f64(crate::object::bound_native_callable_export_value(
        "tls",
        "SecureContext",
    ));
    let property = |object, name: &str| unsafe {
        crate::value::js_get_property(object, name.as_ptr() as i64, name.len() as i64)
    };
    let prototype = scope.root_nanbox_f64(property(constructor.get_nanbox_f64(), "prototype"));
    assert_eq!(
        property(prototype.get_nanbox_f64(), "constructor").to_bits(),
        constructor.get_nanbox_f64().to_bits()
    );
    for create in [
        (|| js_tls_create_secure_context(f64::from_bits(TAG_UNDEFINED))) as fn() -> f64,
        || {
            let none = f64::from_bits(TAG_UNDEFINED);
            js_tls_secure_context_new(none, none, none, none)
        },
    ] {
        let context = scope.root_nanbox_f64(create());
        assert!(is_secure_context_instance(context.get_nanbox_f64()));
        assert_eq!(
            crate::object::js_object_get_prototype_of(context.get_nanbox_f64()).to_bits(),
            prototype.get_nanbox_f64().to_bits(),
            "both creation entries must bind the registered instance prototype"
        );
        assert_eq!(
            crate::object::js_instanceof_dynamic(
                context.get_nanbox_f64(),
                constructor.get_nanbox_f64()
            )
            .to_bits(),
            crate::value::TAG_TRUE
        );
        assert_eq!(
            property(context.get_nanbox_f64(), "constructor").to_bits(),
            constructor.get_nanbox_f64().to_bits()
        );
        let inner = scope.root_nanbox_f64(property(context.get_nanbox_f64(), "context"));
        assert!(object_ptr(inner.get_nanbox_f64()).is_some());
        let keys = scope.root_raw_mut_ptr(crate::object::js_object_keys_value(
            context.get_nanbox_f64(),
        ));
        assert_eq!(
            keys.with_mut_ptr(|keys| crate::array::js_array_length(keys)),
            1
        );
        let first = keys.with_mut_ptr(|keys| crate::array::js_array_get_f64(keys, 0));
        assert_eq!(value_to_string(first).as_deref(), Some("context"));
        crate::gc::gc_collect_minor();
        assert_eq!(
            crate::object::js_object_get_prototype_of(context.get_nanbox_f64()).to_bits(),
            prototype.get_nanbox_f64().to_bits(),
            "the instance-prototype edge must survive collection"
        );
    }
}

#[test]
fn a_secure_context_keeps_its_options_out_of_sight() {
    crate::gc::gc_init();
    crate::object::static_shapes::js_shape_run_static_seed();
    let scope = crate::gc::RuntimeHandleScope::new();
    let options = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 0));
    unsafe { set_rooted_object_field(&options, "ca", string_array(&["one", "two"])) };
    let options = options.with_mut_ptr(|options: *mut ObjectHeader| ptr_value(options));
    let context = scope.root_nanbox_f64(js_tls_create_secure_context(options));
    let object = |value| object_ptr(value).unwrap();
    let ca = get_field(object(context.get_nanbox_f64()), "ca");
    assert_eq!(ca.to_bits(), TAG_UNDEFINED);
    let heir = scope.root_nanbox_f64(crate::object::js_object_create(context.get_nanbox_f64()));
    for value in [&context, &heir] {
        assert!(js_tls_is_secure_context(value.get_nanbox_f64()));
        let fields = scope.root_nanbox_f64(js_tls_secure_context_fields(value.get_nanbox_f64()));
        let ca = get_field(object(fields.get_nanbox_f64()), "ca");
        let ca = scope.root_raw_mut_ptr(array_ptr(ca).unwrap());
        let texts = [0, 1].map(|index| {
            let get = |ca: *mut ArrayHeader| crate::array::js_array_get_f64(ca, index);
            value_to_utf8(ca.with_mut_ptr(get)).unwrap()
        });
        assert_eq!(texts, ["one", "two"]);
        let keys = crate::object::js_object_keys_value(fields.get_nanbox_f64());
        assert_eq!(crate::array::js_array_length(keys), 0);
    }
}

#[test]
fn certificate_raw_output_preserves_der() {
    crate::gc::gc_init();
    let encoded: String = roots::bundled_certificates()[0]
        .lines()
        .filter(|line| !line.starts_with("-----"))
        .collect();
    let der = perry_codec::base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .unwrap();
    let cert = certificate::certificate_object(&der);
    let raw = get_field(
        JSValue::from_bits(cert.to_bits())
            .as_pointer::<ObjectHeader>()
            .cast_mut(),
        "raw",
    );
    let ptr = JSValue::from_bits(raw.to_bits()).as_pointer::<crate::buffer::BufferHeader>();
    let actual =
        crate::buffer::bytes::ReadLease::new(crate::value::js_nanbox_pointer(ptr as i64)).unwrap();
    assert_eq!(&actual[..], der);
}
