//! Roles belong to the compiler/native descriptor; numeric role reuse is an error.
use super::*;

#[test]
fn anonymous_only_descriptor_precedes_its_first_shape() {
    const CID: u32 = 0x32a0_0001;
    static DECL: ClassDeclaration = ClassDeclaration::anonymous();
    unsafe { js_register_class_declaration(CID, &DECL) };
    let current = class_declaration(CID).expect("anonymous-only descriptor exists");
    assert!(
        std::ptr::eq(current, &DECL),
        "registration retains compiler constant"
    );
    assert!(current.is_anonymous());
    assert!(!current.is_declared());
    assert!(current.members().is_empty());
    assert_eq!(
        crate::object::shapes::class_proto_id(CID),
        crate::object::shapes::PROTO_ID_DEFAULT
    );
    let obj = crate::object::js_object_alloc(CID, 0);
    assert!(unsafe { crate::object::shapes::object_is_plain_record(obj) });
}

#[test]
fn a_late_declared_collision_is_rejected_without_changing_a_live_literal() {
    const CID: u32 = 0x32a0_0002;
    static ANON: ClassDeclaration = ClassDeclaration::anonymous();
    static DECLARED: ClassDeclaration = ClassDeclaration::native(&[]);
    register_class_declaration(CID, &ANON).unwrap();
    let old = class_declaration(CID).unwrap();
    let obj = crate::object::js_object_alloc(CID, 0);
    assert!(
        unsafe { crate::object::shapes::object_is_plain_record(obj) },
        "live receiver before conflicting registration"
    );
    let shape = unsafe { crate::object::shapes::object_shape_stamp(obj) };
    let error = register_class_declaration(CID, &DECLARED).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("reused for anonymous and declared roles")
    );
    assert_eq!(error.class_id, CID);
    assert_eq!(
        register_declared_identity(CID),
        Err(ClassRoleConflict { class_id: CID }),
        "name registration must reject the same collision"
    );
    assert!(
        std::ptr::eq(old, class_declaration(CID).unwrap()),
        "failed registration cannot replace the owner"
    );
    assert!(old.is_anonymous() && !old.is_declared());
    assert_eq!(
        unsafe { crate::object::shapes::object_shape_stamp(obj) },
        shape
    );
    assert!(unsafe { crate::object::shapes::object_is_plain_record(obj) });
}

#[test]
fn a_reversed_collision_retains_declared_payload_and_member_retirement_keeps_identity() {
    let _no_move = crate::gc::GcSuppressScope::new();
    extern "C" fn body(_: f64) -> f64 {
        17.0
    }
    static MEMBERS: [ClassMemberDecl; 1] =
        [ClassMemberDecl::native_method("m", body as *const u8, 0)];
    static DECLARED: ClassDeclaration = ClassDeclaration::native(&MEMBERS);
    static ANON: ClassDeclaration = ClassDeclaration::anonymous();
    const CID: u32 = 0x32a0_0003;
    register_class_declaration(CID, &DECLARED).unwrap();
    let obj = crate::object::js_object_alloc(CID, 0);
    assert!(!unsafe { crate::object::shapes::object_is_plain_record(obj) });
    assert_eq!(
        register_class_declaration(CID, &ANON),
        Err(ClassRoleConflict { class_id: CID })
    );
    let d = class_declaration(CID).unwrap();
    assert!(std::ptr::eq(d, &DECLARED));
    assert!(!d.is_anonymous() && d.is_declared());
    assert_eq!(d.members().len(), 1);
    assert_eq!(d.members()[0].code, MEMBERS[0].code);
    assert!(
        crate::object::class_has_own_method(CID, "m"),
        "the member must be live before retirement"
    );
    let holder = crate::value::js_nanbox_get_pointer(crate::object::class_decl_prototype_value(CID))
        as *mut crate::object::ObjectHeader;
    let key = crate::string::js_string_from_bytes(b"m".as_ptr(), 1);
    assert_eq!(crate::object::js_object_delete_field(holder, key), 1);
    assert!(
        !crate::object::class_has_own_method(CID, "m"),
        "the live property must actually retire"
    );
    assert!(
        class_declaration(CID).unwrap().is_declared(),
        "retirement cannot erase identity"
    );
    assert!(!unsafe { crate::object::shapes::object_is_plain_record(obj) });
}

#[test]
fn literal_method_dispatch_declines_but_a_declared_method_still_runs() {
    let _no_move = crate::gc::GcSuppressScope::new();
    const LITERAL_CID: u32 = 0x32a0_0004;
    const DECLARED_CID: u32 = 0x32a0_0005;
    static LITERAL: ClassDeclaration = ClassDeclaration::anonymous();
    extern "C" fn method(_: f64) -> f64 {
        29.0
    }
    static MEMBERS: [ClassMemberDecl; 1] =
        [ClassMemberDecl::native_method("m", method as *const u8, 0)];
    static DECLARED: ClassDeclaration = ClassDeclaration::native(&MEMBERS);
    register_class_declaration(LITERAL_CID, &LITERAL).unwrap();
    register_class_declaration(DECLARED_CID, &DECLARED).unwrap();
    for (cid, expected) in [
        (LITERAL_CID, None),
        (crate::object::native_module::NATIVE_MODULE_CLASS_ID, None),
        (DECLARED_CID, Some(29.0)),
    ] {
        let receiver = crate::object::js_object_alloc(cid, 0);
        assert_eq!(
            unsafe { crate::object::shapes::receiver_has_class_identity(receiver) },
            expected.is_some(),
            "the shape/header must distinguish native module and literal holders from classes"
        );
        let value = crate::value::js_nanbox_pointer(receiver as i64);
        let result = unsafe {
            crate::object::native_call_method::try_dispatch_instance_method_value(
                value,
                b"m".as_ptr().cast(),
                1,
                std::ptr::null(),
                0,
            )
        };
        assert_eq!(result, expected);
    }
    assert_eq!(
        crate::object::shapes::identity_prototype_word(
            crate::object::shapes::PROTO_ID_CLASS | u64::from(LITERAL_CID)
        ),
        0,
        "a declined literal cannot acquire a class prototype"
    );
}

#[test]
fn a_descriptor_without_an_anonymous_flag_cannot_bypass_role_conflicts() {
    static DECLARED: ClassDeclaration = ClassDeclaration {
        flags: 0,
        ..ClassDeclaration::native(&[])
    };
    static ANONYMOUS: ClassDeclaration = ClassDeclaration::anonymous();
    assert!(DECLARED.is_declared());
    const DECLARED_FIRST: u32 = 0x32a0_0006;
    const ANONYMOUS_FIRST: u32 = 0x32a0_0007;
    register_class_declaration(DECLARED_FIRST, &DECLARED).unwrap();
    assert_eq!(
        register_class_declaration(DECLARED_FIRST, &ANONYMOUS),
        Err(ClassRoleConflict {
            class_id: DECLARED_FIRST
        })
    );
    assert!(std::ptr::eq(
        class_declaration(DECLARED_FIRST).unwrap(),
        &DECLARED
    ));
    register_class_declaration(ANONYMOUS_FIRST, &ANONYMOUS).unwrap();
    assert_eq!(
        register_class_declaration(ANONYMOUS_FIRST, &DECLARED),
        Err(ClassRoleConflict {
            class_id: ANONYMOUS_FIRST
        })
    );
    assert!(std::ptr::eq(
        class_declaration(ANONYMOUS_FIRST).unwrap(),
        &ANONYMOUS
    ));
}

/// R-CLASS-DECL-IMAGE (gc ask): module init no longer re-publishes a class's
/// holder word, so a collection after a restarted run's seeds and before its
/// module init must leave a dead first-run prototype's word at the class's
/// birth word: the unbuilt holder for a declared class (its instances keep
/// their class surface, the method still runs, a missing name still fails)
/// and the empty word for a literal one. A prune that writes 0 makes the
/// declared class's instances plain records and fails here.
#[test]
fn a_collection_after_a_restart_returns_a_dead_prototype_word_to_its_birth_word() {
    crate::test_support::bootstrap_test_thread();
    extern "C" fn body(_: f64) -> f64 {
        41.0
    }
    static MEMBERS: [ClassMemberDecl; 1] =
        [ClassMemberDecl::native_method("m", body as *const u8, 0)];
    static DECLARED: ClassDeclaration = ClassDeclaration::native(&MEMBERS);
    static LITERAL: ClassDeclaration = ClassDeclaration::anonymous();
    // Ids of the dense compiled band, which a program image's classes use.
    const CID: u32 = 0x5136;
    const LITERAL_CID: u32 = 0x5137;
    let pid = |cid: u32| crate::object::shapes::PROTO_ID_CLASS | u64::from(cid);
    let word = |cid: u32| crate::object::shapes::identity_prototype_word(pid(cid));
    register_class_declaration(CID, &DECLARED).unwrap();
    register_class_declaration(LITERAL_CID, &LITERAL).unwrap();
    assert_eq!(word(CID), crate::value::TAG_UNDEFINED);
    assert_eq!(word(LITERAL_CID), 0);
    assert_eq!(class_identity_birth_word(CID), crate::value::TAG_UNDEFINED);
    assert_eq!(class_identity_birth_word(LITERAL_CID), 0);
    {
        // The first run's prototypes, held by nothing but their words.
        let _no_gc = crate::gc::GcSuppressScope::new();
        for cid in [CID, LITERAL_CID] {
            let proto = crate::object::js_object_alloc(0, 0);
            let bits = crate::value::js_nanbox_pointer(proto as i64).to_bits();
            crate::object::shapes::write_identity_word(pid(cid), bits);
            assert_eq!(word(cid), bits);
        }
    }
    crate::image_restart::perry_image_restart_v1();
    crate::gc::js_gc_collect();
    assert_eq!(
        word(CID),
        crate::value::TAG_UNDEFINED,
        "a declared class's word is its unbuilt holder again"
    );
    assert_eq!(
        word(LITERAL_CID),
        0,
        "a literal class's word is empty again"
    );
    let receiver = crate::object::js_object_alloc(CID, 0);
    assert!(!unsafe { crate::object::shapes::object_is_plain_record(receiver) });
    let value = crate::value::js_nanbox_pointer(receiver as i64);
    let call = |name: &[u8]| unsafe {
        crate::object::native_call_method::try_dispatch_instance_method_value(
            value,
            name.as_ptr().cast(),
            name.len(),
            std::ptr::null(),
            0,
        )
    };
    assert_eq!(
        call(b"m"),
        Some(41.0),
        "the method runs after the collection"
    );
    assert_eq!(call(b"missing"), None, "a missing name still fails");
}

/// gc review of R-CLASS-DECL-IMAGE: a class declared only by name
/// registration (`js_register_class_name` -> `register_declared_identity`)
/// is born with the unbuilt holder (`publish_unbuilt_holder`), so a prune
/// returns its word to that same TAG_UNDEFINED. Its first use then builds the
/// holder again: `class_decl_prototype_value_selected`
/// (`class_identity_has_surface` reads TAG_UNDEFINED as declared, like any
/// non-zero word).
#[test]
fn a_name_registered_class_is_built_again_after_a_prune_of_its_word() {
    crate::test_support::bootstrap_test_thread();
    extern "C" fn body(_: f64) -> f64 {
        43.0
    }
    // Ids of the dense compiled band.
    const NAME_ONLY_CID: u32 = 0x5138;
    const NAMED_METHOD_CID: u32 = 0x5139;
    let pid = |cid: u32| crate::object::shapes::PROTO_ID_CLASS | u64::from(cid);
    let word = |cid: u32| crate::object::shapes::identity_prototype_word(pid(cid));
    unsafe {
        crate::object::js_register_class_name(NAME_ONLY_CID, b"NameOnly".as_ptr(), 8);
        crate::object::js_register_class_name(NAMED_METHOD_CID, b"NamedMethod".as_ptr(), 11);
        crate::object::class_registry::js_register_class_method(
            NAMED_METHOD_CID as i64,
            b"m".as_ptr(),
            1,
            body as *const () as usize as i64,
            0,
            0,
            0,
        );
    }
    for cid in [NAME_ONLY_CID, NAMED_METHOD_CID] {
        assert!(class_declaration(cid).is_some_and(ClassDeclaration::is_declared));
        assert_eq!(
            word(cid),
            crate::value::TAG_UNDEFINED,
            "name registration publishes the unbuilt holder"
        );
        assert_eq!(class_identity_birth_word(cid), crate::value::TAG_UNDEFINED);
    }
    {
        // The first run's prototypes, held by nothing but their words.
        let _no_gc = crate::gc::GcSuppressScope::new();
        for cid in [NAME_ONLY_CID, NAMED_METHOD_CID] {
            let proto = crate::object::js_object_alloc(0, 0);
            let bits = crate::value::js_nanbox_pointer(proto as i64).to_bits();
            crate::object::shapes::write_identity_word(pid(cid), bits);
        }
    }
    crate::image_restart::perry_image_restart_v1();
    crate::gc::js_gc_collect();
    for cid in [NAME_ONLY_CID, NAMED_METHOD_CID] {
        assert_eq!(
            word(cid),
            crate::value::TAG_UNDEFINED,
            "the pruned word is the birth word"
        );
    }
    for (cid, expected) in [(NAME_ONLY_CID, None), (NAMED_METHOD_CID, Some(43.0))] {
        // A new instance after the prune.
        let receiver = crate::object::js_object_alloc(cid, 0);
        assert!(!unsafe { crate::object::shapes::object_is_plain_record(receiver) });
        let value = crate::value::js_nanbox_pointer(receiver as i64);
        assert!(
            crate::value::js_is_truthy(crate::object::js_instanceof(value, cid)) != 0,
            "instanceof after the prune"
        );
        let result = unsafe {
            crate::object::native_call_method::try_dispatch_instance_method_value(
                value,
                b"m".as_ptr().cast(),
                1,
                std::ptr::null(),
                0,
            )
        };
        assert_eq!(
            result, expected,
            "the method runs (or is missing) after the prune"
        );
        let proto = crate::object::class_decl_prototype_value(cid);
        assert!(
            crate::value::JSValue::from_bits(proto.to_bits()).is_pointer(),
            "the holder is built again"
        );
        assert_eq!(word(cid), proto.to_bits(), "the built holder owns the word");
    }
}

/// R-CLASS-DECL-IMAGE: the dense index reads the program's declaration array
/// in place and copies it on the first runtime write to a dense id; the
/// image array itself is never written.
#[test]
fn the_image_declaration_array_is_copied_on_the_first_runtime_write() {
    static IMAGED: ClassDeclaration = ClassDeclaration::native(&[]);
    static LATER: ClassDeclaration = ClassDeclaration::native(&[]);
    let image: &'static [usize] =
        Box::leak(vec![0, &IMAGED as *const ClassDeclaration as usize, 0].into_boxed_slice());
    let mut index = ClassDeclarationIndex {
        dense: std::borrow::Cow::Borrowed(image),
        spill: Vec::new(),
    };
    assert!(std::ptr::eq(index.get(1).unwrap(), &IMAGED));
    assert!(index.get(2).is_none() && index.get(7).is_none());
    assert!(matches!(index.dense, std::borrow::Cow::Borrowed(_)));
    index.set(5, &LATER).unwrap();
    assert!(matches!(index.dense, std::borrow::Cow::Owned(_)));
    assert!(std::ptr::eq(index.get(1).unwrap(), &IMAGED));
    assert!(std::ptr::eq(index.get(5).unwrap(), &LATER));
    assert_eq!(
        image,
        &[0, &IMAGED as *const ClassDeclaration as usize, 0][..]
    );
    assert_eq!(
        index.entries().map(|(id, _)| id).collect::<Vec<_>>(),
        [1, 5]
    );
}
