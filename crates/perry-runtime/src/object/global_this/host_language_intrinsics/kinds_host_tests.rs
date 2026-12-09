//! Host-mode tests of the language (6 Boolean, 7 BigInt, 8 WeakRef), binary
//! (3 DataView, 4..=14 typed arrays) and Error (5 AggregateError) factory
//! kinds a Feather realm creates at startup.
use crate::object::host_objects::HostObjectResult;
use crate::value::{JSValue, POINTER_MASK, TAG_NULL, TAG_UNDEFINED};

fn on_host_thread(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(move || {
            crate::gc::install_test_host();
            f()
        })
        .unwrap()
        .join()
        .unwrap();
}
fn ok(result: HostObjectResult) -> u64 {
    if result.status != 0 {
        let text = crate::error::js_error_get_message(
            (result.bits & POINTER_MASK) as *mut crate::error::ErrorHeader,
        );
        let bytes = unsafe {
            std::slice::from_raw_parts(crate::string::string_data(text), (*text).byte_len as usize)
        };
        panic!(
            "host intrinsic completion {}: {}",
            result.status,
            String::from_utf8_lossy(bytes)
        );
    }
    result.bits
}
fn object(parent: u64) -> u64 {
    let raw = crate::object::js_object_alloc(0, 0);
    crate::object::prototype_chain::object_set_static_prototype(raw as usize, parent);
    crate::value::js_nanbox_pointer(raw as i64).to_bits()
}
fn get(target: u64, name: &str) -> u64 {
    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    crate::proxy::js_reflect_get_with_explicit_receiver(
        f64::from_bits(target),
        crate::value::js_nanbox_string(key as i64),
        f64::from_bits(target),
    )
    .to_bits()
}
fn proto_of(value: u64) -> u64 {
    crate::object::js_object_get_prototype_of(f64::from_bits(value)).to_bits()
}
fn callable(value: u64) -> bool {
    crate::object::value_is_callable(f64::from_bits(value))
}

#[test]
fn language_kinds_six_seven_eight_build_their_prototypes_and_constructors() {
    on_host_thread(|| {
        let _keep = crate::gc::RuntimeHandleScope::new();
        let object_proto = _keep.root_nanbox_u64(object(TAG_NULL));
        let function_proto = _keep.root_nanbox_u64(object(object_proto.get_nanbox_u64()));
        use super::super::{
            perry_host_language_intrinsic_new_v1 as intrinsic,
            perry_host_language_prototype_new_v1 as prototype,
        };
        // %Boolean.prototype% is a Boolean object with [[BooleanData]] false.
        let boolean_proto = _keep.root_nanbox_u64(ok(prototype(6, object_proto.get_nanbox_u64())));
        assert_eq!(
            crate::builtins::boxed_primitive_payload(boolean_proto.get_nanbox_f64())
                .map(|(_, v)| v.to_bits()),
            Some(JSValue::bool(false).bits())
        );
        assert_eq!(
            proto_of(boolean_proto.get_nanbox_u64()),
            object_proto.get_nanbox_u64()
        );
        for kind in [7, 8] {
            let proto = ok(prototype(kind, object_proto.get_nanbox_u64()));
            assert!(crate::builtins::boxed_primitive_payload(f64::from_bits(proto)).is_none());
            assert_eq!(proto_of(proto), object_proto.get_nanbox_u64());
        }
        let bigint_proto = _keep.root_nanbox_u64(ok(prototype(7, object_proto.get_nanbox_u64())));
        let weakref_proto = _keep.root_nanbox_u64(ok(prototype(8, object_proto.get_nanbox_u64())));
        for (kind, proto, members) in [
            (6, &boolean_proto, &["toString", "valueOf"][..]),
            (
                7,
                &bigint_proto,
                &["toString", "valueOf", "toLocaleString"][..],
            ),
            (8, &weakref_proto, &["deref"][..]),
        ] {
            let ctor = ok(intrinsic(
                kind,
                object_proto.get_nanbox_u64(),
                function_proto.get_nanbox_u64(),
                proto.get_nanbox_u64(),
            ));
            assert_eq!(
                get(ctor, "prototype"),
                proto.get_nanbox_u64(),
                "kind {kind}"
            );
            assert_eq!(
                get(proto.get_nanbox_u64(), "constructor"),
                ctor,
                "kind {kind}"
            );
            assert_eq!(f64::from_bits(get(ctor, "length")), 1.0);
            for name in members {
                let member = get(proto.get_nanbox_u64(), name);
                assert!(callable(member), "kind {kind} {name}");
                assert!(
                    crate::object::host_functions::perry_host_function_is_native_intrinsic_v1(
                        member
                    )
                );
            }
        }
        let bigint = ok(intrinsic(
            7,
            object_proto.get_nanbox_u64(),
            function_proto.get_nanbox_u64(),
            bigint_proto.get_nanbox_u64(),
        ));
        assert!(callable(get(bigint, "asIntN")) && callable(get(bigint, "asUintN")));
    });
}

#[test]
#[should_panic]
fn an_unknown_language_kind_still_fails() {
    // "unknown language prototype": kinds 0, 4, 5 and 9.. stay refused.
    on_host_thread(|| {
        let _ = super::super::perry_host_language_prototype_new_v1(9, object(TAG_NULL));
    });
}

#[test]
fn binary_kinds_three_to_fourteen_build_data_view_and_typed_arrays() {
    on_host_thread(|| {
        use crate::object::global_this::host_binary_intrinsics::{
            perry_host_binary_constructor_new_v1 as constructor,
            perry_host_binary_prototype_new_v1 as prototype,
        };
        let _keep = crate::gc::RuntimeHandleScope::new();
        let object_proto = _keep.root_nanbox_u64(object(TAG_NULL));
        let function_proto = _keep.root_nanbox_u64(object(object_proto.get_nanbox_u64()));
        let typed_proto = _keep.root_nanbox_u64(ok(prototype(2, object_proto.get_nanbox_u64())));
        // %TypedArray% (kind 2) needs the realm prototype provider; a plain
        // parent stands in for it here.
        let typed = _keep.root_nanbox_u64(object(function_proto.get_nanbox_u64()));
        let view_proto = _keep.root_nanbox_u64(ok(prototype(3, object_proto.get_nanbox_u64())));
        let view = ok(constructor(
            3,
            function_proto.get_nanbox_u64(),
            view_proto.get_nanbox_u64(),
            function_proto.get_nanbox_u64(),
        ));
        assert_eq!(f64::from_bits(get(view, "length")), 1.0);
        for name in ["getInt8", "setFloat64", "getBigUint64", "getFloat16"] {
            assert!(callable(get(view_proto.get_nanbox_u64(), name)), "{name}");
        }
        let sizes = [1.0, 1.0, 2.0, 2.0, 4.0, 4.0, 2.0, 4.0, 8.0, 8.0, 8.0];
        for kind in 4u32..=14 {
            let proto = _keep.root_nanbox_u64(ok(prototype(kind, typed_proto.get_nanbox_u64())));
            let ctor = ok(constructor(
                kind,
                function_proto.get_nanbox_u64(),
                proto.get_nanbox_u64(),
                typed.get_nanbox_u64(),
            ));
            assert_eq!(f64::from_bits(get(ctor, "length")), 3.0, "kind {kind}");
            let size = sizes[kind as usize - 4];
            assert_eq!(
                f64::from_bits(get(ctor, "BYTES_PER_ELEMENT")),
                size,
                "kind {kind}"
            );
            assert_eq!(
                f64::from_bits(get(proto.get_nanbox_u64(), "BYTES_PER_ELEMENT")),
                size,
                "kind {kind}"
            );
            assert_eq!(get(ctor, "prototype"), proto.get_nanbox_u64());
        }
    });
}

#[test]
fn error_kind_five_is_aggregate_error_with_length_two() {
    on_host_thread(|| {
        use crate::object::global_this::host_error_intrinsics::perry_host_error_constructor_new_v1 as constructor;
        let _keep = crate::gc::RuntimeHandleScope::new();
        let object_proto = _keep.root_nanbox_u64(object(TAG_NULL));
        let function_proto = _keep.root_nanbox_u64(object(object_proto.get_nanbox_u64()));
        let error_proto = _keep.root_nanbox_u64(object(object_proto.get_nanbox_u64()));
        let error = _keep.root_nanbox_u64(ok(constructor(
            0,
            function_proto.get_nanbox_u64(),
            function_proto.get_nanbox_u64(),
            error_proto.get_nanbox_u64(),
        )));
        assert!(callable(get(error.get_nanbox_u64(), "captureStackTrace")));
        assert_eq!(
            f64::from_bits(get(error.get_nanbox_u64(), "stackTraceLimit")),
            10.0
        );
        let aggregate_proto = object(error_proto.get_nanbox_u64());
        let aggregate = ok(constructor(
            5,
            function_proto.get_nanbox_u64(),
            error.get_nanbox_u64(),
            aggregate_proto,
        ));
        assert_eq!(f64::from_bits(get(aggregate, "length")), 2.0);
        assert_eq!(get(aggregate, "prototype"), aggregate_proto);
        assert_eq!(
            get(aggregate, "captureStackTrace"),
            get(error.get_nanbox_u64(), "captureStackTrace")
        );
        assert_eq!(get(aggregate, "name") & POINTER_MASK != 0, true);
        let _ = TAG_UNDEFINED;
    });
}
