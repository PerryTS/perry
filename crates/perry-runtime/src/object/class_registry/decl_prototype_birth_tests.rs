//! A declared class's prototype is born in its final shape, linked from the
//! class's function object, and found again from either end in O(1).

use super::*;
use crate::codegen_abi::{LayoutWord, ShapeId};
use crate::object::shapes::LayoutFacts;

extern "C" fn entry_a(
    _: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    1.0
}

extern "C" fn entry_b(
    _: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    2.0
}

extern "C" fn method_body(_this: f64) -> f64 {
    0.0
}

fn register(cid: u32, name: &[u8]) {
    {
        let mut guard = crate::object::REGISTERED_CLASS_IDS.write().unwrap();
        guard
            .get_or_insert_with(crate::fast_hash::new_ptr_hash_set)
            .insert(cid);
    }
    unsafe {
        crate::object::js_register_class_name(cid, name.as_ptr(), name.len() as u32);
        crate::object::js_register_class_length(cid, 0);
    }
}

unsafe fn register_method(cid: u32, name: &[u8], entry: Option<usize>) {
    super::js_register_class_method_with_entry(
        cid as i64,
        name.as_ptr(),
        name.len() as i64,
        method_body as *const () as usize as i64,
        0,
        0,
        0,
        entry.unwrap_or(0) as i64,
    );
}

fn infos() -> (usize, usize) {
    (
        crate::fn_info!(entry_a, 0; with_flags(crate::codegen_abi::FN_PERMANENT_IMAGE)) as usize,
        crate::fn_info!(entry_b, 0; with_flags(crate::codegen_abi::FN_PERMANENT_IMAGE)) as usize,
    )
}

extern "C" fn entry_c(
    _: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    3.0
}

extern "C" fn entry_d(
    _: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    4.0
}

/// Method infos of a staticlib (or `PERRY_CONSTFN_SHAPE=0`) image: entry-
/// backed bodies without `FN_PERMANENT_IMAGE`, so no ConstFn lane names them.
fn non_permanent_infos() -> (usize, usize) {
    (
        crate::fn_info!(entry_c, 0) as usize,
        crate::fn_info!(entry_d, 0) as usize,
    )
}

fn born_final_builds() -> u32 {
    super::decl_prototype_birth::BORN_FINAL_BUILDS.with(std::cell::Cell::get)
}

fn object_of(value: f64) -> *mut ObjectHeader {
    let v = crate::value::JSValue::from_bits(value.to_bits());
    assert!(v.is_pointer(), "a prototype object");
    v.as_pointer::<ObjectHeader>() as *mut ObjectHeader
}

unsafe fn slot(obj: *const ObjectHeader, i: usize) -> u64 {
    std::ptr::read(
        ((obj as *const u8).add(std::mem::size_of::<ObjectHeader>()) as *const u64).add(i),
    )
}

#[test]
fn a_declared_prototype_is_born_in_its_final_linked_shape() {
    let cid = 0x6E41;
    register(cid, b"Born");
    let (a, b) = infos();
    unsafe {
        register_method(cid, b"a", Some(a));
        register_method(cid, b"b", Some(b));
    }
    let before = born_final_builds();
    let proto = object_of(class_decl_prototype_value(cid));
    assert_eq!(
        born_final_builds(),
        before + 1,
        "the born-final path built it"
    );

    // Linked from the class, found from the object, built once.
    assert_eq!(class_decl_prototype_object(cid), proto);
    assert_eq!(
        class_id_for_decl_prototype_object(proto as usize),
        Some(cid)
    );
    assert_eq!(object_of(class_decl_prototype_value(cid)), proto);
    assert_eq!(
        born_final_builds(),
        before + 1,
        "a second demand builds nothing"
    );

    unsafe {
        let d = crate::object::shapes::object_shape_descriptor(proto).expect("shaped");
        assert_eq!(d.logical_key_count, 3);
        assert_eq!(d.live_inline_slot_count, 3);
        assert_eq!(d.hole_count, 0);
        let keys = d.keys_view();
        for (pos, name) in [b"constructor".as_slice(), b"a", b"b"].iter().enumerate() {
            assert!(
                crate::string::js_string_key_matches_bytes(keys.get(pos as u32), name),
                "key {pos} in ClassBody order"
            );
            assert_eq!(
                crate::object::key_attrs::keys_entry(
                    d.keys as usize as *const crate::ArrayHeader,
                    pos as u32
                ),
                crate::object::key_attrs::ENTRY_NON_ENUMERABLE,
                "key {pos} is {{ writable, !enumerable, configurable }}"
            );
        }
        // Slot 0 is the class itself; each method slot names its own body.
        assert_eq!(
            slot(proto, 0),
            crate::object::class_constructor_ref_value(cid).to_bits()
        );
        let record = crate::object::shapes::shape_record_for_word(
            crate::object::shapes::object_shape_stamp(proto),
        )
        .expect("record");
        assert_eq!(record.constfn_info(0), None);
        assert_eq!(record.constfn_info(1), Some(a as u64));
        assert_eq!(record.constfn_info(2), Some(b as u64));
        assert_eq!(
            slot(proto, 1),
            crate::object::class_prototype_method_value_for_name(cid, "a").to_bits()
        );
        // Linked to Object.prototype through the shape's identity.
        assert_eq!(
            crate::object::shapes::object_prototype_word(proto),
            crate::object::object_prototype_intrinsic_bits().expect("Object.prototype")
        );
        assert_eq!(
            crate::object::shapes::object_proto_id(proto),
            d.proto_id,
            "the shape names the link the object records"
        );
    }
}

#[test]
fn a_subclass_prototype_links_its_parents() {
    let (pa, pb) = (0x6E42, 0x6E43);
    register(pa, b"Base");
    register(pb, b"Derived");
    let (a, b) = infos();
    unsafe {
        register_method(pa, b"a", Some(a));
        register_method(pb, b"b", Some(b));
        crate::object::js_register_class_parent(pb, pa);
    }
    let before = born_final_builds();
    let derived = object_of(class_decl_prototype_value(pb));
    assert_eq!(
        born_final_builds(),
        before + 2,
        "both born final, parent first"
    );
    let base = class_decl_prototype_object(pa);
    assert!(!base.is_null());
    unsafe {
        assert_eq!(
            crate::object::shapes::object_prototype_word(derived),
            crate::value::js_nanbox_pointer(base as i64).to_bits()
        );
    }
}

#[test]
fn a_prototype_the_registry_does_not_fully_describe_takes_the_general_path() {
    let cid = 0x6E44;
    register(cid, b"Mixed");
    let (a, _) = infos();
    unsafe {
        register_method(cid, b"a", Some(a));
        // No entry: the name trampoline, which no shape lane can name.
        register_method(cid, b"old", None);
    }
    let before = born_final_builds();
    let proto = object_of(class_decl_prototype_value(cid));
    assert_eq!(born_final_builds(), before, "the general path built it");
    assert_eq!(class_decl_prototype_object(cid), proto);
    assert_eq!(
        class_id_for_decl_prototype_object(proto as usize),
        Some(cid)
    );
}

#[test]
fn a_general_prototype_birth_keeps_guards_until_ordinary_mutation() {
    let cid = 0x6E47;
    register(cid, b"GeneralGuard");
    let (a, _) = infos();
    unsafe {
        register_method(cid, b"a", Some(a));
        register_method(cid, b"old", None);
    }
    let before = born_final_builds();
    let scope = crate::gc::RuntimeHandleScope::new();
    let proto = scope.root_raw_mut_ptr(object_of(class_decl_prototype_value(cid)));
    assert_eq!(born_final_builds(), before, "the general path built it");
    let pristine =
        proto.with_const_ptr(|p| unsafe { crate::object::shapes::object_shape_stamp(p) });
    let key = crate::string::js_string_from_bytes(b"a".as_ptr(), 1);
    proto.with_mut_ptr::<ObjectHeader, _>(|p| {
        crate::object::js_object_set_field_by_name(p, key, 3.0)
    });
    assert_ne!(
        pristine,
        proto.with_const_ptr(|p| unsafe { crate::object::shapes::object_shape_stamp(p) }),
        "the holder shape must retire on an ordinary overwrite"
    );
}

#[test]
fn the_reverse_lookup_answers_only_the_linked_object() {
    let cid = 0x6E45;
    register(cid, b"Rev");
    let (a, _) = infos();
    unsafe { register_method(cid, b"a", Some(a)) };
    let proto = object_of(class_decl_prototype_value(cid));
    // An instance carries the same class id but is not the linked object.
    let instance = crate::object::js_object_alloc(cid, 1);
    assert_eq!(class_id_for_decl_prototype_object(instance as usize), None);
    assert_eq!(class_id_for_decl_prototype_object(0), None);
    assert_eq!(class_id_for_decl_prototype_object(0x10), None);
    // A class function object is not an ordinary object.
    let class = crate::object::class_value::class_value_ptr(cid) as usize;
    assert_eq!(class_id_for_decl_prototype_object(class), None);
    assert_eq!(
        class_id_for_decl_prototype_object(proto as usize),
        Some(cid)
    );
}

#[test]
fn static_declaration_holders_state_their_real_parent_identity() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    let (base, child) = (0x6E4B, 0x6E4C);
    register(base, b"StaticParentBase");
    register(child, b"StaticParentChild");
    crate::object::js_register_class_parent(child, base);
    // Complete holder content, including its private declaration identity.
    super::registration::js_register_class_prototype_shape(
        base,
        crate::object::shapes::SHAPE_ID_BASE + 991,
    );
    super::registration::js_register_class_prototype_shape(
        child,
        crate::object::shapes::SHAPE_ID_BASE + 992,
    );
    let p = object_of(class_decl_prototype_value(child));
    let b = class_decl_prototype_object(base);
    for obj in [p, b] {
        unsafe {
            let descriptor = crate::object::shapes::object_shape_descriptor(obj).unwrap();
            assert_eq!(
                crate::object::shapes::object_proto_id(obj),
                descriptor.proto_id
            );
        }
    }
    let other = crate::object::js_object_alloc(0, 0);
    crate::object::js_object_set_prototype_of(
        crate::value::js_nanbox_pointer(p as i64),
        crate::value::js_nanbox_pointer(other as i64),
    );
    unsafe {
        let descriptor = crate::object::shapes::object_shape_descriptor(p).unwrap();
        assert_ne!(
            descriptor.proto_id,
            crate::object::shapes::PROTO_ID_CLASS | u64::from(base)
        );
        assert_eq!(
            crate::object::shapes::object_proto_id(p),
            descriptor.proto_id
        );
    }
}

// The linker descriptor is the compiler's immutable candidate, not the
// runtime parent edge. A changed edge and another evaluation of a template
// must each independently revoke the requested prototype shape.
const CHECKED_CHILD: u32 = 60_281;
const CHECKED_PARENT: u32 = 60_282;
static EMPTY_KEYS: [crate::object::layout_desc::PerryLayoutKey; 0] = [];
static EMPTY_INDEX: [u32; 1] = [u32::MAX];
#[used(linker)]
#[cfg_attr(
    target_vendor = "apple",
    unsafe(link_section = "__DATA,__perry_layouts")
)]
#[cfg_attr(target_os = "windows", unsafe(link_section = ".perrylay$m"))]
#[cfg_attr(
    not(any(target_vendor = "apple", target_os = "windows", target_family = "wasm")),
    unsafe(link_section = "perry_layouts")
)]
static mut CHECKED_LAYOUT: crate::object::layout_desc::PerryLayoutDesc =
    crate::object::layout_desc::PerryLayoutDesc {
        image_keys: std::ptr::null_mut(),
        shape_id: std::sync::atomic::AtomicU32::new(0),
        gc_plan: 0,
        family: 0x41574202,
        variant: 0,
        kind: 0,
        integrity: 0,
        slot_count: 0,
        layout_id: crate::object::runtime_layouts::test_layout_word(10),
        rep: 0,
        proto: std::ptr::null(),
        keys: EMPTY_KEYS.as_ptr(),
        key_count: 0,
        index_mask: 0,
        index: EMPTY_INDEX.as_ptr(),
        class_id: CHECKED_CHILD,
        parent_class_id: CHECKED_PARENT,
        methods: std::ptr::null(),
        gc_header_word: crate::object::layout_desc::layout_gc_header_word(0),
        chain_image: std::ptr::null(),
        _tail_pad: [0; crate::object::layout_desc::LAYOUT_DESC_TAIL_PAD],
    };
static CHECKED_DECLARATION: super::declarations::ClassDeclaration =
    super::declarations::ClassDeclaration {
        instance_layout: std::ptr::addr_of!(CHECKED_LAYOUT),
        ..super::declarations::ClassDeclaration::native(&[])
    };

#[test]
fn static_prototype_requires_the_candidate_parent_and_its_canonical_holder() {
    crate::gc::initialize_runtime_fixture();
    let _lock = crate::gc::global_side_table_test_lock();
    let scope = crate::gc::RuntimeHandleScope::new();
    register(CHECKED_PARENT, b"CheckedParent");
    register(CHECKED_CHILD, b"CheckedChild");
    unsafe {
        super::declarations::js_register_class_declaration(CHECKED_CHILD, &CHECKED_DECLARATION)
    };
    crate::object::js_register_class_parent(CHECKED_CHILD, CHECKED_PARENT);
    let canonical = scope.root_nanbox_f64(class_decl_prototype_value(CHECKED_PARENT));
    // No guard needed a seed: the family still supplies the exact candidate.
    let requested = ShapeId(crate::object::shapes::SHAPE_ID_BASE + 1991);
    assert!(crate::object::shapes::shape_record_by_id(requested).is_none());
    let matches =
        |bits| super::decl_prototype_birth::static_parent_matches(CHECKED_CHILD, requested, bits);
    assert!(
        matches(canonical.get_nanbox_f64().to_bits()),
        "the admitted case is live"
    );
    let other =
        scope.root_raw_mut_ptr(crate::object::object_alloc_prototype_old(CHECKED_PARENT, 0));
    let other_bits = other
        .with_mut_ptr::<ObjectHeader, _>(|p| crate::value::js_nanbox_pointer(p as i64).to_bits());
    assert!(
        !matches(other_bits),
        "same template id, different parent prototype"
    );
    assert!(
        !matches(crate::value::TAG_NULL),
        "extends null is a different edge"
    );
    crate::object::class_registry::register_class(CHECKED_CHILD, CHECKED_PARENT + 1);
    assert!(
        !matches(canonical.get_nanbox_f64().to_bits()),
        "changed actual parent, original canonical holder"
    );
    crate::object::class_registry::register_class(CHECKED_CHILD, CHECKED_PARENT);
    assert!(
        matches(canonical.get_nanbox_f64().to_bits()),
        "restoring the edge restores the proof"
    );
    use crate::object::shapes;
    let seed = |id, parent| {
        shapes::shape_descriptor_ensure_with_holes(
            std::ptr::null(),
            LayoutFacts {
                logical_key_count: 0,
                live_inline_slot_count: 3,
                semantic_generation: (1u64 << 63) | u64::from(CHECKED_CHILD),
                object_kind: shapes::ShapeObjectKind::Ordinary,
                hole_count: 0,
                proto_id: shapes::PROTO_ID_CLASS | u64::from(parent),
            },
            shapes::ReceiverFacts::NONE,
            Some(id),
        )
        .unwrap()
    };
    assert_eq!(
        shapes::shape_record_for_word(seed(requested, CHECKED_PARENT)).map(|r| r.identity()),
        Some(requested)
    );
    assert!(
        matches(canonical.get_nanbox_f64().to_bits()),
        "a seeded candidate also admits"
    );
    let wrong = ShapeId(requested.0 + 1);
    assert_eq!(
        shapes::shape_record_for_word(seed(wrong, CHECKED_PARENT + 1)).map(|r| r.identity()),
        Some(wrong)
    );
    assert!(
        !super::decl_prototype_birth::static_parent_matches(
            CHECKED_CHILD,
            wrong,
            canonical.get_nanbox_f64().to_bits()
        ),
        "a seed must agree with the family's candidate parent"
    );
}

#[test]
fn static_root_parent_uses_the_realm_intrinsic_identity() {
    crate::gc::initialize_runtime_fixture();
    let _lock = crate::gc::global_side_table_test_lock();
    use crate::object::shapes;
    let cid = 0x6e90;
    register(cid, b"CheckedRoot");
    let requested = ShapeId(shapes::SHAPE_ID_BASE + 1995);
    shapes::shape_descriptor_ensure_with_holes(
        std::ptr::null(),
        LayoutFacts {
            logical_key_count: 0,
            live_inline_slot_count: 3,
            semantic_generation: (1u64 << 63) | u64::from(cid),
            object_kind: shapes::ShapeObjectKind::Ordinary,
            hole_count: 0,
            proto_id: shapes::PROTO_ID_DEFAULT,
        },
        shapes::ReceiverFacts::NONE,
        Some(requested),
    )
    .unwrap();
    let canonical = super::global_object_prototype_bits().unwrap();
    assert!(super::decl_prototype_birth::static_parent_matches(
        cid, requested, canonical
    ));
    assert!(!super::decl_prototype_birth::static_parent_matches(
        cid,
        requested,
        crate::value::TAG_NULL,
    ));
    let other = crate::object::object_alloc_prototype_old(cid, 0);
    assert!(!super::decl_prototype_birth::static_parent_matches(
        cid,
        requested,
        crate::value::js_nanbox_pointer(other as i64).to_bits(),
    ));
}

#[test]
fn a_refused_static_request_keeps_the_general_born_final_shape() {
    crate::gc::initialize_runtime_fixture();
    let _lock = crate::gc::global_side_table_test_lock();
    let cid = 0x6e91;
    register(cid, b"RefusedStaticRequest");
    let requested = ShapeId(crate::object::shapes::SHAPE_ID_BASE + 1996);
    assert!(crate::object::shapes::shape_record_by_id(requested).is_none());
    let declaration = Box::leak(Box::new(super::declarations::ClassDeclaration {
        birth_shape: requested,
        birth_layout_word: LayoutWord(crate::object::static_shapes::fixtures::fixture_word(
            requested.0,
        )),
        ..super::declarations::ClassDeclaration::native(&[])
    }));
    unsafe {
        super::declarations::js_register_class_declaration(cid, declaration);
    }
    assert!(!super::decl_prototype_birth::static_parent_matches(
        cid,
        requested,
        crate::value::TAG_NULL,
    ));
    // The builder's caller has already minted the class function object.
    let _ = class_constructor_ref_value(cid);
    let value = super::decl_prototype_birth::decl_prototype_born_final(cid, crate::value::TAG_NULL)
        .expect("the actual-parent shape needs no compiled identity");
    let obj = object_of(value);
    unsafe {
        assert_ne!((*obj).parent_class_id, requested.0);
        assert_eq!(
            crate::object::shapes::object_proto_id(obj),
            crate::object::shapes::PROTO_ID_NULL
        );
        assert_eq!(slot(obj, 0), class_constructor_ref_value(cid).to_bits());
    }
}

#[test]
fn a_prototype_of_non_permanent_bodies_is_born_final_without_lanes() {
    let born = 0x6E92;
    register(born, b"NonPermanent");
    let (c, d) = non_permanent_infos();
    unsafe {
        register_method(born, b"a", Some(c));
        register_method(born, b"b", Some(d));
    }
    let before = born_final_builds();
    let proto = object_of(class_decl_prototype_value(born));
    assert_eq!(
        born_final_builds(),
        before + 1,
        "a body without a permanent image is still born final"
    );
    unsafe {
        let d = crate::object::shapes::object_shape_descriptor(proto).expect("shaped");
        assert_eq!(d.logical_key_count, 3);
        assert_eq!(d.hole_count, 0);
        let keys = d.keys_view();
        for (pos, name) in [b"constructor".as_slice(), b"a", b"b"].iter().enumerate() {
            assert!(
                crate::string::js_string_key_matches_bytes(keys.get(pos as u32), name),
                "key {pos} in ClassBody order"
            );
            assert_eq!(
                crate::object::key_attrs::keys_entry(
                    d.keys as usize as *const crate::ArrayHeader,
                    pos as u32
                ),
                crate::object::key_attrs::ENTRY_NON_ENUMERABLE,
                "key {pos} is {{ writable, !enumerable, configurable }}"
            );
        }
        let record = crate::object::shapes::shape_record_for_word(
            crate::object::shapes::object_shape_stamp(proto),
        )
        .expect("record");
        for i in 0..3 {
            assert_eq!(record.constfn_info(i), None, "slot {i} has no lane");
        }
        assert_eq!(
            slot(proto, 1),
            crate::object::class_prototype_method_value_for_name(born, "a").to_bits()
        );
        assert_eq!(
            slot(proto, 2),
            crate::object::class_prototype_method_value_for_name(born, "b").to_bits()
        );
        assert_eq!(
            crate::object::shapes::object_prototype_word(proto),
            crate::object::object_prototype_intrinsic_bits().expect("Object.prototype")
        );
    }
}

#[test]
fn a_static_request_is_dropped_for_a_body_without_a_lane() {
    crate::gc::initialize_runtime_fixture();
    let _lock = crate::gc::global_side_table_test_lock();
    use crate::object::shapes;
    let cid = 0x6e94;
    register(cid, b"RequestNoLane");
    let (c, _) = non_permanent_infos();
    // The declaration names the members: one method `m` whose entry is a
    // body without a permanent image.
    let members: &'static [super::declarations::ClassMemberDecl] =
        Box::leak(Box::new([super::declarations::ClassMemberDecl {
            entry: c as *const u8,
            ..super::declarations::ClassMemberDecl::native_method("m", method_body as *const u8, 0)
        }]));
    // The compiler's identity for this holder, seeded with other facts (as
    // one naming a ConstFn lane on `m` would be).
    let requested = ShapeId(shapes::SHAPE_ID_BASE + 1997);
    shapes::shape_descriptor_ensure_with_holes(
        std::ptr::null(),
        LayoutFacts {
            logical_key_count: 0,
            live_inline_slot_count: 3,
            semantic_generation: (1u64 << 63) | u64::from(cid),
            object_kind: shapes::ShapeObjectKind::Ordinary,
            hole_count: 0,
            proto_id: shapes::PROTO_ID_DEFAULT,
        },
        shapes::ReceiverFacts::NONE,
        Some(requested),
    )
    .unwrap();
    let declaration = Box::leak(Box::new(super::declarations::ClassDeclaration {
        birth_shape: requested,
        birth_layout_word: LayoutWord(crate::object::static_shapes::fixtures::fixture_word(
            requested.0,
        )),
        ..super::declarations::ClassDeclaration::native(members)
    }));
    unsafe {
        super::declarations::js_register_class_declaration(cid, declaration);
    }
    let canonical = super::global_object_prototype_bits().unwrap();
    assert!(
        super::decl_prototype_birth::static_parent_matches(cid, requested, canonical),
        "the request itself is admitted"
    );
    let before = born_final_builds();
    let proto = object_of(class_decl_prototype_value(cid));
    assert_eq!(born_final_builds(), before + 1, "born final");
    unsafe {
        let record =
            shapes::shape_record_for_word(shapes::object_shape_stamp(proto)).expect("record");
        assert_ne!(
            record.identity(),
            requested,
            "a slot without a lane never adopts the compiler's identity"
        );
        assert_eq!(record.constfn_info(1), None);
        assert_eq!(
            shapes::object_prototype_word(proto),
            crate::object::object_prototype_intrinsic_bits().expect("Object.prototype")
        );
    }
}

/// R-CLASS-PROTO-IMAGE: a key list cell of the realm image, as codegen emits
/// it for a static prototype content (`layout_desc::emit_prototype_key_lists`):
/// `constructor, next, return`, every key `{ writable, !enumerable,
/// configurable }`, its attribute words in the front reserve cell. The slots
/// name the runtime's own image strings of those keys.
#[cfg(target_pointer_width = "64")]
mod proto_image {
    use crate::array::ArrayHeader;
    use crate::gc::GcHeader;
    use crate::object::layout_desc::{PerryLayoutKey, StaticAtom, layout_key_off};

    unsafe extern "C" {
        #[link_name = "perry_image_literal_0_636f6e7374727563746f72"]
        safe static CONSTRUCTOR: GcHeader;
        #[link_name = "perry_image_literal_0_6e657874"]
        safe static NEXT: GcHeader;
        #[link_name = "perry_image_literal_0_72657475726e"]
        safe static RETURN: GcHeader;
    }

    const fn atom(image: *const GcHeader, bytes: &[u8]) -> StaticAtom {
        StaticAtom {
            hash: crate::object::runtime_layouts::atom_hash(bytes),
            string: image
                .cast::<u8>()
                .wrapping_add(crate::gc::GC_HEADER_SIZE)
                .cast(),
            kind: crate::codegen_abi::ATOM_KIND_STRING,
            _pad: [0; 3],
            index: 0,
        }
    }

    static ATOMS: [StaticAtom; 3] = [
        atom(std::ptr::addr_of!(CONSTRUCTOR), b"constructor"),
        atom(std::ptr::addr_of!(NEXT), b"next"),
        atom(std::ptr::addr_of!(RETURN), b"return"),
    ];

    const fn key(i: usize) -> PerryLayoutKey {
        PerryLayoutKey {
            atom: &ATOMS[i],
            slot: i as u32,
            attrs: crate::object::key_attrs::ENTRY_NON_ENUMERABLE,
            _pad: 0,
            off: layout_key_off(i as u32),
        }
    }

    pub(super) static KEYS: [PerryLayoutKey; 3] = [key(0), key(1), key(2)];

    #[repr(C, align(8))]
    struct ListCell {
        gc: GcHeader,
        arr: ArrayHeader,
        /// The attribute cell's word, then one word per key.
        slots: [u64; 4],
    }

    #[repr(C, align(8))]
    struct AttrsCell {
        gc: GcHeader,
        arr: ArrayHeader,
        words: [u64; 3],
    }

    const fn header(reserved: u16, size: usize) -> GcHeader {
        GcHeader {
            obj_type: crate::gc::GC_TYPE_ARRAY,
            gc_flags: crate::value::addr_class::realm::IMAGE_CELL_FLAGS
                | crate::gc::GC_FLAG_SHAPE_SHARED,
            _reserved: reserved,
            size: size as u32,
        }
    }

    const fn array(length: u32) -> ArrayHeader {
        ArrayHeader {
            length,
            capacity: length,
            named: std::ptr::null_mut(),
            ek_prefix: 0,
            ek_kind: 0,
        }
    }

    #[used]
    #[cfg_attr(target_vendor = "apple", unsafe(link_section = "__DATA,__perry_realm"))]
    #[cfg_attr(target_os = "windows", unsafe(link_section = ".perryrealm$m"))]
    #[cfg_attr(
        not(any(target_vendor = "apple", target_os = "windows")),
        unsafe(link_section = "perry_realm")
    )]
    static mut LIST: ListCell = ListCell {
        gc: header(
            crate::gc::GC_LAYOUT_SIDE_MASK
                | crate::gc::GC_LAYOUT_ALL_POINTERS
                | crate::gc::GC_ARRAY_KEY_ATTRS,
            std::mem::size_of::<ListCell>(),
        ),
        arr: array(3),
        slots: [0; 4],
    };

    #[used]
    #[cfg_attr(target_vendor = "apple", unsafe(link_section = "__DATA,__perry_realm"))]
    #[cfg_attr(target_os = "windows", unsafe(link_section = ".perryrealm$m"))]
    #[cfg_attr(
        not(any(target_vendor = "apple", target_os = "windows")),
        unsafe(link_section = "perry_realm")
    )]
    static mut ATTRS: AttrsCell = AttrsCell {
        gc: header(
            crate::gc::GC_LAYOUT_POINTER_FREE,
            std::mem::size_of::<AttrsCell>(),
        ),
        arr: array(3),
        words: [0; 3],
    };

    static ONCE: std::sync::Once = std::sync::Once::new();

    /// The cell, its words written once (codegen emits them at link time; a
    /// Rust initializer cannot tag an address). The words are computed by the
    /// encoder codegen uses (`perry_abi::canonical_key_attribute_word`).
    pub(super) fn list() -> *mut ArrayHeader {
        ONCE.call_once(|| unsafe {
            let mut previous = 0;
            let attrs = std::ptr::addr_of_mut!(ATTRS);
            let list = std::ptr::addr_of_mut!(LIST);
            for (i, key) in KEYS.iter().enumerate() {
                let atom = &*key.atom;
                previous = perry_abi::canonical_key_attribute_word(
                    previous,
                    key.attrs,
                    1u16 << (atom.hash >> 60),
                    None,
                );
                (*attrs).words[i] = previous;
                (*list).slots[1 + i] = crate::JSValue::string_ptr(atom.string.cast_mut()).bits();
            }
            (*list).slots[0] = crate::value::POINTER_TAG
                | (std::ptr::addr_of_mut!((*attrs).arr) as u64 & crate::value::POINTER_MASK);
        });
        unsafe { std::ptr::addr_of_mut!((*std::ptr::addr_of_mut!(LIST)).arr) }
    }
}

#[cfg(target_pointer_width = "64")]
fn image_keys_declaration(
    cid: u32,
    name: &[u8],
    order: [&'static str; 2],
    image: bool,
) -> *mut ObjectHeader {
    register(cid, name);
    let (a, b) = infos();
    let members: &'static [super::declarations::ClassMemberDecl] = Box::leak(Box::new([
        super::declarations::ClassMemberDecl {
            entry: a as *const u8,
            ..super::declarations::ClassMemberDecl::native_method(
                order[0],
                method_body as *const u8,
                0,
            )
        },
        super::declarations::ClassMemberDecl {
            entry: b as *const u8,
            ..super::declarations::ClassMemberDecl::native_method(
                order[1],
                method_body as *const u8,
                0,
            )
        },
    ]));
    let declaration = Box::leak(Box::new(super::declarations::ClassDeclaration {
        prototype_keys: if image {
            proto_image::KEYS.as_ptr()
        } else {
            std::ptr::null()
        },
        prototype_image_keys: if image {
            proto_image::list()
        } else {
            std::ptr::null_mut()
        },
        ..super::declarations::ClassDeclaration::native(members)
    }));
    unsafe {
        super::declarations::js_register_class_declaration(cid, declaration);
    }
    let before = born_final_builds();
    let proto = object_of(class_decl_prototype_value(cid));
    assert_eq!(born_final_builds(), before + 1, "born final");
    proto
}

#[cfg(target_pointer_width = "64")]
unsafe fn prototype_keys(proto: *mut ObjectHeader) -> (usize, Vec<(Vec<u8>, u8)>) {
    let d = crate::object::shapes::object_shape_descriptor(proto).expect("shaped");
    let keys = d.keys_view();
    let list = d.keys as usize as *const crate::ArrayHeader;
    let names = (0..d.logical_key_count)
        .map(|pos| {
            let s = keys.get(pos).as_string_ptr();
            (
                std::slice::from_raw_parts(crate::string::string_data(s), (*s).byte_len as usize)
                    .to_vec(),
                crate::object::key_attrs::keys_entry(list, pos),
            )
        })
        .collect();
    (list as usize, names)
}

/// R-CLASS-PROTO-IMAGE identity: a declared prototype whose declaration
/// names an image key list cell of its keys is born on that cell (no list is
/// grown), and the list the general key-by-key growth computes for the same
/// keys and attributes in the same agent IS that cell. A declaration whose
/// members disagree with the cell is born on a grown list, in its own order.
#[cfg(target_pointer_width = "64")]
#[test]
fn an_image_prototype_key_list_is_the_list_the_keys_compute() {
    crate::gc::initialize_runtime_fixture();
    let _lock = crate::gc::global_side_table_test_lock();
    std::thread::spawn(|| {
        crate::test_support::bootstrap_test_thread();
        let cell = proto_image::list() as usize;
        let expected = vec![
            (
                b"constructor".to_vec(),
                crate::object::key_attrs::ENTRY_NON_ENUMERABLE,
            ),
            (
                b"next".to_vec(),
                crate::object::key_attrs::ENTRY_NON_ENUMERABLE,
            ),
            (
                b"return".to_vec(),
                crate::object::key_attrs::ENTRY_NON_ENUMERABLE,
            ),
        ];
        unsafe {
            // A declaration whose source order disagrees with the cell never
            // links it. Without a recorded source order members are ranked by
            // name (`order_class_string_members`), which would read
            // ["return", "next"] back as next, return: the cell's own order.
            for (order, name) in [&b"return"[..], &b"next"[..]].into_iter().enumerate() {
                super::registration::record_class_string_member_order(
                    0x6ea1,
                    name.to_vec(),
                    false,
                    order as u32,
                );
            }
            let swapped =
                image_keys_declaration(0x6ea1, b"ImageKeysSwapped", ["return", "next"], true);
            let (list, names) = prototype_keys(swapped);
            assert_ne!(list, cell, "a disagreeing cell is not linked");
            assert_eq!(names[1].0, b"return".to_vec());
            assert_eq!(names[2].0, b"next".to_vec());

            let imaged = image_keys_declaration(0x6ea2, b"ImageKeys", ["next", "return"], true);
            let (list, names) = prototype_keys(imaged);
            assert_eq!(list, cell, "the prototype's key list is the image cell");
            assert_eq!(names, expected);
            assert_eq!(
                slot(imaged, 1),
                crate::object::class_prototype_method_value_for_name(0x6ea2, "next").to_bits()
            );

            let grown = image_keys_declaration(0x6ea3, b"ImageKeysTwin", ["next", "return"], false);
            let (list, names) = prototype_keys(grown);
            assert_eq!(
                list, cell,
                "the list grown key by key for the same keys is the image cell"
            );
            assert_eq!(names, expected);
        }
    })
    .join()
    .unwrap();
}
