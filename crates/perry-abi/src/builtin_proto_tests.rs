use super::*;

#[test]
fn each_family_sits_at_its_discriminant_and_the_host_family_follows_the_realm() {
    for (i, (family, _)) in BuiltinProto::ALL.iter().enumerate() {
        assert_eq!(*family as usize, i);
        assert_eq!(BuiltinProto::from_index(i), Some(*family));
        assert_eq!(family.realm_intrinsic(), i < BuiltinProto::REALM_INTRINSICS);
    }
    assert_eq!(BuiltinProto::from_index(BuiltinProto::ALL.len()), None);
    assert!(!BuiltinProto::Buffer.realm_intrinsic() && BuiltinProto::WeakSet.realm_intrinsic());
    assert_eq!(
        BuiltinProto::REALM[..],
        BuiltinProto::ALL[..BuiltinProto::REALM_INTRINSICS]
    );
}

#[test]
fn a_function_prototype_follows_async_generator_then_generator_then_async() {
    let of = FunctionProtoKind::of_flags;
    assert_eq!(of(0), FunctionProtoKind::Function);
    assert_eq!(of(crate::FN_ASYNC), FunctionProtoKind::AsyncFunction);
    assert_eq!(
        of(crate::FN_GENERATOR | crate::FN_ASYNC),
        FunctionProtoKind::Generator
    );
    assert_eq!(
        of(crate::FN_ASYNC_GENERATOR | crate::FN_GENERATOR | crate::FN_ASYNC),
        FunctionProtoKind::AsyncGenerator
    );
}
